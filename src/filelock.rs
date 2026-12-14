//! A small advisory lock on an open file, shared by the audit log and the installer.

use std::fs::File;
use std::time::Duration;

#[cfg(unix)]
const POLL: Duration = Duration::from_millis(20);

/// Try to take an exclusive lock, waiting up to `wait`. The lock is released when the file is
/// closed. Returns false if it could not be taken, and always false off Unix (callers carry on
/// without the lock and say so).
#[cfg(unix)]
pub fn lock_exclusive(file: &File, wait: Duration) -> bool {
    use std::os::unix::io::AsRawFd;
    let start = std::time::Instant::now();
    loop {
        // SAFETY: the descriptor belongs to `file`, which outlives this call.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return true;
        }
        if start.elapsed() >= wait {
            return false;
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(not(unix))]
pub fn lock_exclusive(_file: &File, _wait: Duration) -> bool {
    false
}
