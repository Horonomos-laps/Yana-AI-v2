use super::FlockGuard;
#[cfg(any(unix, windows))]
use super::{lock_name, protocol_is_active};
#[cfg(any(unix, windows))]
use anyhow::Context;
use anyhow::{bail, Result};
#[cfg(any(unix, windows))]
use std::fs::OpenOptions;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(unix)]
use std::os::unix::{fs::OpenOptionsExt, io::AsRawFd};
use std::path::Path;
#[cfg(any(unix, windows))]
use std::path::PathBuf;
use std::time::Duration;
#[cfg(any(unix, windows))]
use std::time::Instant;

#[cfg(any(unix, windows))]
const POLL_INTERVAL: Duration = Duration::from_millis(50);

#[cfg(any(unix, windows))]
fn ensure_lock_root(project_root: &Path) -> Result<PathBuf> {
    let mut current = project_root.to_path_buf();
    for component in [".claude", "state", "locks"] {
        current.push(component);
        match std::fs::create_dir(&current) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("creating flock-v1 directory {}", current.display()));
            }
        }
        let file_type = std::fs::symlink_metadata(&current)?.file_type();
        if file_type.is_symlink() || !file_type.is_dir() {
            bail!(
                "flock-v1 lock root component must be a real directory: {}",
                current.display()
            );
        }
    }
    Ok(current)
}

#[cfg(any(unix, windows))]
fn reject_non_regular_lock_path(path: &Path) -> Result<()> {
    if path.exists() && !path.symlink_metadata()?.file_type().is_file() {
        bail!(
            "flock-v1 lock path must be a regular file: {}",
            path.display()
        );
    }
    Ok(())
}

#[cfg(unix)]
pub fn acquire(identity: &str, project_root: &Path, timeout: Duration) -> Result<FlockGuard> {
    protocol_is_active(project_root)?;
    let path = ensure_lock_root(project_root)?.join(format!("{}.lock", lock_name(identity)));
    reject_non_regular_lock_path(&path)?;
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
        .with_context(|| format!("opening flock-v1 lock file {}", path.display()))?;
    let opened_metadata = file.metadata()?;
    let path_metadata = std::fs::symlink_metadata(&path)?;
    if !opened_metadata.file_type().is_file()
        || !path_metadata.file_type().is_file()
        || opened_metadata.dev() != path_metadata.dev()
        || opened_metadata.ino() != path_metadata.ino()
    {
        bail!(
            "flock-v1 lock path must remain the opened regular file: {}",
            path.display()
        );
    }
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| anyhow::anyhow!("flock-v1 timeout is too large"))?;
    loop {
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(FlockGuard { file });
        }
        let error = std::io::Error::last_os_error();
        let errno = error.raw_os_error();
        if errno != Some(libc::EWOULDBLOCK) && errno != Some(libc::EAGAIN) {
            return Err(error).context("acquiring flock-v1 lock");
        }
        if Instant::now() >= deadline {
            bail!("flock-v1 timed out acquiring '{identity}' after {timeout:?}");
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

// Same technique as `os::supervisor::acquire_receipts_lock` /
// `remote::lock::FileLock`'s Windows arm: `share_mode(0)` gives real
// kernel-exclusive mutual exclusion (not best-effort/advisory), the same
// safety property `flock(2)` gives on Unix -- which is what
// `capability::lease::LeaseStore` actually needs (its own doc comments:
// the lock exists to stop two concurrent budget-consuming callers from
// both reading the same remaining balance and both spending it).
//
// Deliberately does NOT port the Unix arm's dev()/ino() TOCTOU/symlink-swap
// check (`std::os::unix::fs::MetadataExt`-specific, no port here) --
// matches the already-shipped precedent in `ReceiptsLock`, which has no
// equivalent check either. The safety property that matters is preserved
// by `share_mode(0)` regardless.
#[cfg(windows)]
pub fn acquire(identity: &str, project_root: &Path, timeout: Duration) -> Result<FlockGuard> {
    use std::os::windows::fs::OpenOptionsExt;

    protocol_is_active(project_root)?;
    let path = ensure_lock_root(project_root)?.join(format!("{}.lock", lock_name(identity)));
    reject_non_regular_lock_path(&path)?;
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| anyhow::anyhow!("flock-v1 timeout is too large"))?;
    loop {
        let mut options = OpenOptions::new();
        options.create(true).read(true).write(true).share_mode(0);
        match options.open(&path) {
            Ok(file) => return Ok(FlockGuard { file }),
            Err(error) => {
                // ERROR_SHARING_VIOLATION == 32: another process holds the
                // exclusive handle; anything else is a real error.
                if error.raw_os_error() != Some(32) {
                    return Err(error)
                        .with_context(|| format!("opening flock-v1 lock file {}", path.display()));
                }
            }
        }
        if Instant::now() >= deadline {
            bail!("flock-v1 timed out acquiring '{identity}' after {timeout:?}");
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

#[cfg(not(any(unix, windows)))]
pub fn acquire(_identity: &str, _project_root: &Path, _timeout: Duration) -> Result<FlockGuard> {
    bail!("flock-v1 is supported only on macOS, Linux, and Windows")
}
