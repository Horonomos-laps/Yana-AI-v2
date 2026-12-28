//! Files about a workspace in the person's private directory, never in the workspace itself.

use crate::evidence::signing;
use anyhow::{bail, ensure, Context, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

/// The file or folder in a private `directory` that belongs to the workspace at `root`.
pub(super) fn record_outside(directory: &Path, root: &Path, extension: &str) -> Result<PathBuf> {
    let repo = root
        .canonicalize()
        .context("cannot resolve the workspace")?;
    let directory = signing::resolve_existing_prefix(directory)?;
    ensure!(
        !directory.starts_with(&repo),
        "private records must be outside the workspace"
    );
    let identity = repo.to_str().context("the workspace path must be UTF-8")?;
    let hash = signing::sha256_hex(identity.as_bytes());
    Ok(directory.join(format!("{}.{extension}", &hash[..32])))
}

pub(super) fn check_name(name: &str) -> Result<()> {
    if name.trim().is_empty() || name.chars().any(char::is_control) {
        bail!("a name or a reason must be one plain, nonempty line");
    }
    Ok(())
}

/// The whole file, `None` when there is none. A link or anything else that is not a regular
/// file is an error, and so is more than `limit` bytes.
pub(super) fn read(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    let what = path.display();
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("cannot inspect {what}")),
    };
    ensure!(metadata.is_file(), "{what} must be a regular file");
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options
        .open(path)
        .with_context(|| format!("cannot open {what}"))?;
    ensure!(file.metadata()?.is_file(), "{what} must be a regular file");
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "{what} is too large");
    Ok(Some(bytes))
}

/// A new file only its owner can read. An error when something has that name.
pub(super) fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file: File = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}
