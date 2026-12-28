//! The person's choice, kept outside the project.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const MAX_RECORD_BYTES: u64 = 4096;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct IsolationRecord {
    enabled: bool,
    set_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder: Option<PathBuf>,
}

#[derive(Debug)]
pub(super) struct Store(PathBuf);

impl Store {
    pub(super) fn new(home: &Path) -> Result<Self> {
        let home = home.canonicalize().context("resolve account home")?;
        if !home.is_dir() {
            bail!("the account home is not a directory");
        }
        Ok(Self(home))
    }

    fn directory(&self, create: bool) -> Result<Option<PathBuf>> {
        let mut path = self.0.clone();
        for name in [".yana-ai", "isolation"] {
            path.push(name);
            if create {
                let mut builder = fs::DirBuilder::new();
                #[cfg(unix)]
                std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
                match builder.create(&path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => {
                        return Err(error).with_context(|| format!("create {}", path.display()))
                    }
                }
            }
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.is_dir() => {}
                Ok(_) => bail!(
                    "isolation store component is not a real directory: {}",
                    path.display()
                ),
                Err(error) if error.kind() == io::ErrorKind::NotFound && !create => {
                    return Ok(None)
                }
                Err(error) => {
                    return Err(error).with_context(|| format!("inspect {}", path.display()))
                }
            }
        }
        Ok(Some(path))
    }

    #[cfg(test)]
    pub(super) fn covering(&self, root: &Path) -> Result<Option<PathBuf>> {
        Ok(self.coverage(root)?.into_iter().next())
    }

    pub(super) fn coverage(&self, root: &Path) -> Result<Vec<PathBuf>> {
        let Some(directory) = self.directory(false)? else {
            return Ok(Vec::new());
        };
        let mut covered = Vec::new();
        for folder in root.ancestors() {
            let mut selected = None;
            for name in record_names(folder)? {
                if let Some(record) = read_record(&directory.join(&name))? {
                    let from_other_folder = name.starts_with("inode-")
                        && !record.enabled
                        && record.folder.as_deref() != Some(actual_spelling(folder)?.as_path());
                    if selected.is_none() && !from_other_folder {
                        selected = Some(record);
                    }
                }
            }
            if selected.is_some_and(|record| record.enabled) {
                covered.push(folder.to_path_buf());
            }
        }
        Ok(covered)
    }

    pub(super) fn write(&self, folder: &Path, enabled: bool, set_by: &str) -> Result<()> {
        let record = IsolationRecord {
            enabled,
            set_by: set_by.to_string(),
            folder: Some(actual_spelling(folder)?),
        };
        let bytes = serde_json::to_vec_pretty(&record)?;
        if bytes.len() as u64 > MAX_RECORD_BYTES {
            bail!("the isolation record is too large");
        }
        let directory = self
            .directory(true)?
            .context("isolation directory was not created")?;
        let path = directory.join(&record_names(folder)?[0]);
        let temporary = directory.join(format!(".isolation-{}.tmp", uuid::Uuid::new_v4()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options
            .open(&temporary)
            .context("create the temporary isolation record")?;
        let written = file.write_all(&bytes).and_then(|()| file.sync_all());
        drop(file);
        if let Err(error) = written.and_then(|()| fs::rename(&temporary, &path)) {
            fs::remove_file(&temporary).with_context(|| {
                format!("cannot clean up the temporary isolation record after {error}")
            })?;
            return Err(error).with_context(|| format!("write {}", path.display()));
        }
        Ok(())
    }
}

fn record_names(folder: &Path) -> Result<Vec<String>> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata =
            fs::metadata(folder).with_context(|| format!("identify {}", folder.display()))?;
        let identity = format!("inode-{:x}-{:x}.json", metadata.dev(), metadata.ino());
        let actual = actual_spelling(folder)?;
        let mut names = vec![identity, legacy_name(&actual)];
        if actual != folder {
            names.push(legacy_name(folder));
        }
        Ok(names)
    }
    #[cfg(not(unix))]
    Ok(vec![legacy_name(folder)])
}

fn legacy_name(path: &Path) -> String {
    let hash = format!("{:x}", Sha256::digest(path.to_string_lossy().as_bytes()));
    format!("{}.json", &hash[..32])
}

#[cfg(not(target_os = "macos"))]
fn actual_spelling(folder: &Path) -> Result<PathBuf> {
    Ok(folder.canonicalize()?)
}

#[cfg(target_os = "macos")]
fn actual_spelling(folder: &Path) -> Result<PathBuf> {
    use std::ffi::CStr;
    use std::os::{fd::AsRawFd, unix::ffi::OsStrExt};
    let directory = fs::File::open(folder).with_context(|| format!("open {}", folder.display()))?;
    let mut path = [0; libc::PATH_MAX as usize];
    // SAFETY: F_GETPATH writes a C string to a PATH_MAX byte buffer for this open descriptor.
    if unsafe { libc::fcntl(directory.as_raw_fd(), libc::F_GETPATH, path.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error()).context("resolve the directory's on-disk spelling");
    }
    let bytes = CStr::from_bytes_until_nul(&path)?.to_bytes();
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(bytes)))
}

fn read_record(path: &Path) -> Result<Option<IsolationRecord>> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_NONBLOCK,
    );
    #[cfg(not(unix))]
    if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink()) {
        bail!("isolation record cannot be a symlink: {}", path.display());
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("open {}", path.display())),
    };
    if !file.metadata()?.is_file() {
        bail!(
            "the isolation record must be a regular file: {}",
            path.display()
        );
    }
    let mut bytes = Vec::new();
    file.take(MAX_RECORD_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_RECORD_BYTES {
        bail!("the isolation record is too large: {}", path.display());
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .with_context(|| format!("invalid record {}", path.display()))
}

#[cfg(test)]
mod tests;
