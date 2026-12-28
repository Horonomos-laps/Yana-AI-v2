//! Open a workspace log relative to its directory descriptor on Unix.

use anyhow::{bail, Context, Result};
use std::fs::{self, File};
use std::path::Path;

#[cfg(unix)]
pub(in crate::runtime) fn open(root: &Path, name: &str) -> Result<File> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::fs::OpenOptionsExt;

    let directory = root.join(".yana-ai");
    match fs::create_dir(&directory) {
        Ok(()) => crate::runtime::checkpoint::sync_dir(root)?,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(error) => return Err(error).context("cannot create receipt log directory"),
    }
    let dir = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(&directory)
        .context("cannot open receipt log directory")?;
    let name = CString::new(name)?;
    let flags = libc::O_RDWR
        | libc::O_CREAT
        | libc::O_APPEND
        | libc::O_NOFOLLOW
        | libc::O_NONBLOCK
        | libc::O_CLOEXEC;
    // SAFETY: dir is open, name is NUL terminated and mode is set for O_CREAT.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags, 0o600 as libc::c_int) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error()).context("cannot open receipt log");
    }
    // SAFETY: openat succeeded and transferred ownership of a new descriptor.
    Ok(unsafe { File::from_raw_fd(fd) })
}

#[cfg(not(unix))]
pub(in crate::runtime) fn open(_root: &Path, _name: &str) -> Result<File> {
    bail!("signed receipt logs require Unix file locks")
}

pub(in crate::runtime) fn check_visible(file: &File, path: &Path) -> Result<()> {
    let held = file.metadata()?;
    let visible = fs::symlink_metadata(path).context("cannot inspect receipt log path")?;
    if !held.is_file() || !visible.is_file() {
        bail!("receipt log must be a regular file");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if held.nlink() != 1 || (held.dev(), held.ino()) != (visible.dev(), visible.ino()) {
            bail!("receipt log was linked or replaced");
        }
    }
    Ok(())
}
