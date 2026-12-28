//! A folder of the project for chat's own files. They can hold secrets, so on Unix only their
//! owner can read them. No link is followed, and every read and write has a limit.
//!
//! The project can come from someone else, links included: each folder under the project and
//! each file is checked before it is used. A folder that another program swaps for a link
//! between that check and the use is not noticed.

use anyhow::{bail, ensure, Context, Result};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

pub(super) struct Folder {
    path: PathBuf,
}

impl Folder {
    /// `None` when it does not exist.
    pub fn open(root: &Path, names: &[&str]) -> Result<Option<Self>> {
        Self::walk(root, names, false)
    }

    /// Made when it does not exist, the last part of it readable by its owner only.
    pub fn create(root: &Path, names: &[&str]) -> Result<Self> {
        Self::walk(root, names, true)?.context("the folder was removed while it was made")
    }

    fn walk(root: &Path, names: &[&str], create: bool) -> Result<Option<Self>> {
        let mut path = root.canonicalize().context("cannot find the project")?;
        for (index, name) in names.iter().enumerate() {
            path.push(name);
            if create {
                make(&path, index + 1 == names.len())?;
            }
            match fs::symlink_metadata(&path) {
                Ok(found) if found.is_dir() => {}
                Ok(_) => bail!("{} is not a folder, or is a link", path.display()),
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
                Err(error) => {
                    return Err(error).with_context(|| format!("cannot open {}", path.display()))
                }
            }
        }
        Ok(Some(Self { path }))
    }

    pub fn path_of(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// The whole file, or `None` when it does not exist. More than `limit` bytes is an error.
    pub fn read(&self, name: &str, limit: u64) -> Result<Option<Vec<u8>>> {
        let path = self.path_of(name);
        let Some(file) = open_existing(&path, OpenOptions::new().read(true))? else {
            return Ok(None);
        };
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
        let mut file = match open_existing(&path, OpenOptions::new().read(true).append(true))? {
            Some(file) => file,
            None => private(OpenOptions::new().read(true).append(true).create_new(true))
                .open(&path)
                .with_context(|| format!("cannot create {}", path.display()))?,
        };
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
        if let Some(found) = look(&path)? {
            ensure!(found.is_file(), "{} is not a regular file", path.display());
        }
        let temporary = self.path_of(&format!(".{}.tmp", uuid::Uuid::new_v4()));
        let written = private(OpenOptions::new().write(true).create_new(true))
            .open(&temporary)
            .and_then(|mut file| {
                file.write_all(bytes)?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&temporary, &path));
        written
            .inspect_err(|_| {
                // The error that is reported is the first one.
                let _ = fs::remove_file(&temporary);
            })
            .with_context(|| format!("cannot write {}", path.display()))
    }

    /// Whether there was one to remove. A link is removed itself, not what it leads to.
    pub fn remove(&self, name: &str) -> Result<bool> {
        let path = self.path_of(name);
        match fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error).with_context(|| format!("cannot remove {}", path.display())),
        }
    }

    /// Regular files and when each was changed last. Names that are not text are left out.
    pub fn files(&self) -> Result<Vec<(String, SystemTime)>> {
        let mut files = Vec::new();
        for entry in fs::read_dir(&self.path).context("cannot list the folder")? {
            let entry = entry?;
            // Removed in the meantime, perhaps: then it is not in the list.
            let Ok(found) = entry.path().symlink_metadata() else {
                continue;
            };
            if let (true, Ok(name)) = (found.is_file(), entry.file_name().into_string()) {
                files.push((name, found.modified()?));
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

fn make(path: &Path, only_for_its_owner: bool) -> Result<()> {
    debug_assert!(matches!(
        path.components().next_back(),
        Some(Component::Normal(_))
    ));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    if only_for_its_owner {
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    }
    #[cfg(not(unix))]
    let _ = only_for_its_owner;
    match builder.create(path) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => {
            Err(error).with_context(|| format!("cannot create {}", path.display()))
        }
        _ => Ok(()),
    }
}

fn look(path: &Path) -> Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(found) => Ok(Some(found)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("cannot open {}", path.display())),
    }
}

/// Files of an earlier version could be read by others: opening one to use it ends that.
fn open_existing(path: &Path, options: &mut OpenOptions) -> Result<Option<File>> {
    let Some(found) = look(path)? else {
        return Ok(None);
    };
    ensure!(found.is_file(), "{} is not a regular file", path.display());
    let file = private(options)
        .open(path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    ensure!(
        file.metadata()?.is_file(),
        "{} is not a regular file",
        path.display()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if file.metadata()?.permissions().mode() & 0o077 != 0 {
            file.set_permissions(fs::Permissions::from_mode(0o600))
                .with_context(|| format!("cannot make {} private", path.display()))?;
        }
    }
    Ok(Some(file))
}

fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options
}

fn ends_a_line(file: &mut File) -> Result<bool> {
    let mut last = [0];
    file.seek(SeekFrom::End(-1))?;
    file.read_exact(&mut last)?;
    Ok(last == *b"\n")
}

#[cfg(test)]
mod tests;
