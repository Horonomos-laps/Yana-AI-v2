//! Production `flock-v1` locking primitive for Unix and Windows.
//!
//! The canonical lock is a stable regular file. It is never truncated,
//! renamed, reclaimed, or unlinked. Kernel ownership is tied to the acquired
//! file descriptor (Unix `flock(2)`) or exclusive share-mode handle (Windows
//! `share_mode(0)`) and is released on close or process death.
//!
//! `FlockGuard::clear_cloexec_for_exec` and the `guard lock-with` CLI
//! subcommand that uses it remain Unix-only: they hold the lock across
//! `Command::exec()`, a process-image-replacement primitive Windows has no
//! equivalent for.

mod acquire;

pub use acquire::acquire;
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::fs::File;
#[cfg(unix)]
use std::os::unix::io::AsRawFd;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

pub const LOCK_ROOT: &str = ".claude/state/locks";
pub const PROTOCOL_FILE: &str = ".claude/state/locking-protocol-version";
pub const MAINTENANCE_FILE: &str = ".claude/state/locking-maintenance";
pub const PROTOCOL_VERSION: &str = "flock-v1";
pub const TEST_MODE_ENV: &str = "YANA_LOCKING_PROTOCOL_MODE";

pub fn protocol_is_active(project_root: &Path) -> Result<()> {
    let maintenance = project_root.join(MAINTENANCE_FILE);
    if maintenance.exists() {
        bail!(
            "flock-v1 maintenance gate is active: {}; do not launch hooks",
            maintenance.display()
        );
    }
    if std::env::var(TEST_MODE_ENV).ok().as_deref() == Some("test") {
        return Ok(());
    }
    let marker = project_root.join(PROTOCOL_FILE);
    let value = std::fs::read_to_string(&marker)
        .with_context(|| format!("flock-v1 protocol marker missing: {}", marker.display()))?;
    if value.trim() != PROTOCOL_VERSION {
        bail!(
            "flock-v1 protocol marker mismatch at {} (expected {PROTOCOL_VERSION})",
            marker.display()
        );
    }
    Ok(())
}

pub fn project_root_from_env() -> Result<PathBuf> {
    let value = std::env::var("CLAUDE_PROJECT_DIR")
        .or_else(|_| std::env::var("YANA_PROJECT_ROOT"))
        .map_err(|_| {
            anyhow::anyhow!("flock-v1 requires explicit CLAUDE_PROJECT_DIR or YANA_PROJECT_ROOT")
        })?;
    normalize_absolute(Path::new(&value))
}

pub fn canonical_identity(resource: &str, project_root: &Path) -> Result<String> {
    if let Some(key) = resource.strip_prefix("key:") {
        return canonical_key(key);
    }
    let root = normalize_absolute(project_root)?;
    let input = Path::new(resource);
    let candidate = if input.is_absolute() {
        input.to_path_buf()
    } else {
        root.join(input)
    };
    let normalized = normalize_absolute(&candidate)?;
    let relative = normalized
        .strip_prefix(&root)
        .map_err(|_| anyhow::anyhow!("flock-v1 resource escapes project root: {resource}"))?;
    if relative.as_os_str().is_empty() {
        bail!("flock-v1 resource must name a file");
    }
    let utf8 = relative
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("flock-v1 resource is not UTF-8"))?;
    Ok(format!("path/{}", utf8.replace('\\', "/")))
}

fn normalize_absolute(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() {
        bail!("flock-v1 path must be absolute");
    }
    let mut normalized = PathBuf::from("/");
    for component in path.components() {
        match component {
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::Normal(value) => normalized.push(value),
            Component::Prefix(_) => bail!("flock-v1 only supports POSIX paths"),
        }
    }
    Ok(normalized)
}

fn canonical_key(key: &str) -> Result<String> {
    if key.is_empty() || key.starts_with('/') || key.contains('\0') {
        bail!("flock-v1 key must be a non-empty relative UTF-8 key");
    }
    let mut parts = Vec::new();
    for component in key.split('/') {
        match component {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    bail!("flock-v1 key escapes logical root");
                }
            }
            value => parts.push(value),
        }
    }
    if parts.is_empty() {
        bail!("flock-v1 key must name a resource");
    }
    Ok(format!("key/{}", parts.join("/")))
}

pub fn lock_name(identity: &str) -> String {
    let digest = Sha256::digest(identity.as_bytes());
    let suffix: String = digest
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let prefix: String = identity
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' {
                character
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    format!("{prefix}-{suffix}")
}

pub fn lock_path(project_root: &Path, identity: &str) -> PathBuf {
    project_root
        .join(LOCK_ROOT)
        .join(format!("{}.lock", lock_name(identity)))
}

pub struct FlockGuard {
    file: File,
}

impl FlockGuard {
    #[cfg(unix)]
    pub fn clear_cloexec_for_exec(&self) -> Result<()> {
        let fd = self.file.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        if flags == -1 {
            return Err(std::io::Error::last_os_error()).context("reading flock-v1 FD flags");
        }
        if unsafe { libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) } == -1 {
            return Err(std::io::Error::last_os_error()).context("clearing flock-v1 FD_CLOEXEC");
        }
        Ok(())
    }

    #[cfg(not(unix))]
    pub fn clear_cloexec_for_exec(&self) -> Result<()> {
        bail!("flock-v1's exec-replacement lock ('guard lock-with') is supported only on macOS and Linux")
    }
}

impl Drop for FlockGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

pub fn with_lock<T>(
    identity: &str,
    project_root: &Path,
    timeout: Duration,
    action: impl FnOnce() -> T,
) -> Result<T> {
    let _guard = acquire(identity, project_root, timeout)?;
    Ok(action())
}

#[cfg(all(test, unix))]
mod tests;

// Windows coverage is intentionally a narrower subset of the Unix module
// above, not a full port:
//   - `lock_file_inode_is_stable` relies on `std::os::unix::fs::MetadataExt`
//     (`.ino()`), which has no Windows equivalent exercised here (see the
//     `acquire()` Windows arm's doc comment: the dev()/ino() TOCTOU check
//     is deliberately not ported, matching the `ReceiptsLock` precedent).
//   - `symlinked_lock_root_fails_loud` relies on
//     `std::os::unix::fs::symlink`, which requires an account privilege most
//     CI runners don't grant by default on Windows, making the test
//     environment-fragile rather than reliably reproducible there.
// What IS covered: the same directory-residue rejection Unix gets, plus a
// concurrent-acquire test that proves the actual safety property
// `capability::lease::LeaseStore` depends on -- real mutual exclusion, not
// merely "the API returns Ok" -- matching the proof pattern
// `remote::lock::FileLock`'s own
// `concurrent_lockers_serialize_instead_of_both_succeeding_at_once` test uses.
#[cfg(all(test, windows))]
mod windows_tests;
