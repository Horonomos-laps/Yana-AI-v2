//! A folder of the project for chat's own files. They can hold secrets, so on Unix only their
//! owner can read them. No link is followed, and every read and write has a limit.
//!
//! The project can come from someone else, links included. The folder is held open
//! (`capability::dir_handle`), so on Unix one that is swapped for a link later changes nothing.

use crate::capability::dir_handle::Dir;
use anyhow::{ensure, Context, Result};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub(super) struct Folder {
    dir: Dir,
    /// For messages only.
    path: PathBuf,
}

impl Folder {
    /// `None` when it does not exist.
    pub fn open(root: &Path, names: &[&str]) -> Result<Option<Self>> {
        let (mut dir, mut path) = project(root)?;
        for name in names {
            path.push(name);
            dir = match dir.subdir(OsStr::new(name)) {
                Ok(dir) => dir,
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
                Err(error) => {
                    return Err(error).with_context(|| format!("cannot open {}", path.display()))
                }
            };
        }
        Ok(Some(Self { dir, path }))
    }

    /// Made when it does not exist, the last part of it readable by its owner only.
    pub fn create(root: &Path, names: &[&str]) -> Result<Self> {
        let (mut dir, mut path) = project(root)?;
        for (index, name) in names.iter().enumerate() {
            path.push(name);
            let name = OsStr::new(name);
            let made = if index + 1 == names.len() {
                dir.create_private_subdir(name)
            } else {
                dir.create_subdir(name)
            };
            dir = made.with_context(|| format!("cannot open or make {}", path.display()))?;
        }
        Ok(Self { dir, path })
    }

    pub fn path_of(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// The whole file, or `None` when it does not exist. More than `limit` bytes is an error.
    pub fn read(&self, name: &str, limit: u64) -> Result<Option<Vec<u8>>> {
        let path = self.path_of(name);
        let file = match self.dir.open_file(OsStr::new(name)) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(error).with_context(|| format!("cannot open {}", path.display()))
            }
        };
        keep_private(&file).with_context(|| format!("cannot make {} private", path.display()))?;
        let mut bytes = Vec::new();
        file.take(limit + 1)
            .read_to_end(&mut bytes)
            .with_context(|| format!("cannot read {}", path.display()))?;
        ensure!(
            bytes.len() as u64 <= limit,
            "{} is larger than {limit} bytes",
            path.display()
        );
        Ok(Some(bytes))
    }

    /// Adds one line. If the last line was cut off, by a crash for example, the new one still
    /// gets a line of its own. The file never grows over `limit` bytes.
    pub fn append_line(&self, name: &str, line: &[u8], limit: u64) -> Result<()> {
        let path = self.path_of(name);
        let mut file = self
            .dir
            .open_private_append(OsStr::new(name))
            .with_context(|| format!("cannot open {}", path.display()))?;
        keep_private(&file).with_context(|| format!("cannot make {} private", path.display()))?;
        let size = file.metadata()?.len();
        let mut bytes = Vec::with_capacity(line.len() + 2);
        if size > 0 && !ends_a_line(&mut file)? {
            bytes.push(b'\n');
        }
        bytes.extend_from_slice(line);
        bytes.push(b'\n');
        ensure!(
            size.saturating_add(bytes.len() as u64) <= limit,
            "{} would be larger than {limit} bytes",
            path.display()
        );
        // One call, so that lines of two programs do not get mixed.
        file.write_all(&bytes)
            .with_context(|| format!("cannot write {}", path.display()))
    }

    /// Replaces the file whole: a reader sees the old content or the new, never a part.
    pub fn replace(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let path = self.path_of(name);
        let name = OsStr::new(name);
        match self.dir.info(name) {
            Ok(found) => ensure!(found.is_file, "{} is not a regular file", path.display()),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("cannot open {}", path.display()))
            }
        }
        let temporary = format!(".{}.tmp", uuid::Uuid::new_v4());
        let temporary = OsStr::new(&temporary);
        self.dir
            .create_new(temporary, 0o600)
            .and_then(|mut file| {
                file.write_all(bytes)?;
                file.sync_all()
            })
            .and_then(|()| self.dir.rename(temporary, name))
            .inspect_err(|_| {
                // The error that is reported is the first one.
                let _ = self.dir.remove_file(temporary);
            })
            .with_context(|| format!("cannot write {}", path.display()))
    }

    /// Whether there was one to remove. A link is removed itself, not what it leads to.
    pub fn remove(&self, name: &str) -> Result<bool> {
        match self.dir.remove_file(OsStr::new(name)) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error)
                .with_context(|| format!("cannot remove {}", self.path_of(name).display())),
        }
    }

    /// Regular files and when each was changed last. Names that are not text are left out.
    pub fn files(&self) -> Result<Vec<(String, SystemTime)>> {
        let mut files = Vec::new();
        for name in self.dir.names().context("cannot list the folder")? {
            // Not a regular file, or removed in the meantime: then it is not in the list.
            let Ok(file) = self.dir.open_file(&name) else {
                continue;
            };
            if let Ok(name) = name.into_string() {
                files.push((name, file.metadata()?.modified()?));
            }
        }
        Ok(files)
    }
}

/// Whether `name` can be a part of a file name here and nothing else.
pub(super) fn is_plain_id(id: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    (1..=128).contains(&id.len()) && id.chars().all(plain)
}

fn project(root: &Path) -> Result<(Dir, PathBuf)> {
    let path = root.canonicalize().context("cannot find the project")?;
    let dir = Dir::open(&path).context("cannot open the project")?;
    Ok((dir, path))
}

/// Files of an earlier version could be read by others: opening one to use it ends that.
fn keep_private(file: &File) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if file.metadata()?.permissions().mode() & 0o077 != 0 {
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
    }
    #[cfg(not(unix))]
    let _ = file;
    Ok(())
}

fn ends_a_line(file: &mut File) -> Result<bool> {
    let mut last = [0];
    file.seek(SeekFrom::End(-1))?;
    file.read_exact(&mut last)?;
    Ok(last == *b"\n")
}

#[cfg(test)]
mod tests;
