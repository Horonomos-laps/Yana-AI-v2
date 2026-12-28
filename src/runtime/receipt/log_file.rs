//! Open a workspace log relative to its directory descriptor on Unix.

use anyhow::{bail, Context, Result};
use std::fs::{self, File, TryLockError};
use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

const LOG_LOCK_WAIT: Duration = Duration::from_secs(3);
const LOCK_POLL: Duration = Duration::from_millis(20);

pub(in crate::runtime) fn lock(file: &File, label: &str) -> Result<()> {
    if !crate::filelock::lock_exclusive(file, LOG_LOCK_WAIT) {
        bail!(
            "timed out after {} seconds locking {label}",
            LOG_LOCK_WAIT.as_secs()
        );
    }
    Ok(())
}

#[cfg(unix)]
pub(in crate::runtime) fn open(root: &Path, name: &str) -> Result<File> {
    let directory = root.join(".yana-ai");
    match fs::create_dir(&directory) {
        Ok(()) => crate::runtime::checkpoint::sync_dir(root)?,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => (),
        Err(error) => return Err(error).context("cannot create receipt log directory"),
    }
    let dir = open_directory(&directory).context("cannot open receipt log directory")?;
    let flags = libc::O_RDWR | libc::O_APPEND;
    match open_at(&dir, name, flags | libc::O_CREAT | libc::O_EXCL) {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => open_at(&dir, name, flags),
        result => result,
    }
    .context("cannot open receipt log")
}

#[cfg(unix)]
fn open_directory(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;

    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

#[cfg(unix)]
fn open_at(dir: &File, name: &str, flags: libc::c_int) -> std::io::Result<File> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd};

    let name = CString::new(name)?;
    let flags = flags | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
    // SAFETY: dir is open, name is NUL terminated, and mode is set for O_CREAT.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags, 0o600 as libc::c_int) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: openat succeeded and transferred ownership of a new descriptor.
    Ok(unsafe { File::from_raw_fd(fd) })
}

pub(super) fn open_read(root: &Path, name: &str) -> Result<Option<File>> {
    let directory = root.join(".yana-ai");
    let path = directory.join(name);
    #[cfg(unix)]
    let opened = open_directory(&directory).and_then(|dir| open_at(&dir, name, libc::O_RDONLY));
    #[cfg(not(unix))]
    let opened = fs::symlink_metadata(&directory).and_then(|meta| {
        if !meta.is_dir() {
            return Err(std::io::Error::other(
                "receipt log directory is not a directory",
            ));
        }
        File::open(&path)
    });
    let file = match opened {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("cannot open {}", path.display())),
    };
    lock_shared(&file)?;
    check_visible(&file, &path)?;
    Ok(Some(file))
}

fn lock_shared(file: &File) -> Result<()> {
    let start = std::time::Instant::now();
    loop {
        match file.try_lock_shared() {
            Ok(()) => return Ok(()),
            Err(TryLockError::WouldBlock) if start.elapsed() < LOG_LOCK_WAIT => {
                std::thread::sleep(LOCK_POLL)
            }
            Err(TryLockError::WouldBlock) => bail!(
                "timed out after {} seconds locking receipt log for reading",
                LOG_LOCK_WAIT.as_secs()
            ),
            Err(TryLockError::Error(error)) => {
                return Err(error).context("cannot lock receipt log for reading")
            }
        }
    }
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
