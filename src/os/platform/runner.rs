//! Bounded execution shared by host probes and local capabilities.

use std::process::{Command, ExitStatus};
use std::time::{Duration, Instant};

#[cfg(unix)]
mod capture;
#[cfg(unix)]
pub(crate) use capture::{
    capture, capture_interruptible, Capture, CaptureError, Limits, StopReason,
};
#[cfg(windows)]
mod windows;

const MAX_STDOUT: usize = 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// Run a fixed host probe, rejecting incomplete or oversized output.
pub fn run(
    command: Command,
    deadline: Instant,
    capture_stdout: bool,
) -> Option<(ExitStatus, Vec<u8>)> {
    #[cfg(unix)]
    {
        let limit = if capture_stdout { MAX_STDOUT } else { 0 };
        let result = capture(command, deadline, limit, 0).ok()?;
        (!result.stdout_truncated).then_some((result.status, result.stdout))
    }
    #[cfg(windows)]
    windows::run(command, deadline, capture_stdout)
}

#[cfg(test)]
#[test]
fn preserves_the_twenty_millisecond_poll_interval() {
    assert_eq!(POLL_INTERVAL, Duration::from_millis(20));
}

#[cfg(all(test, unix))]
mod tests;
