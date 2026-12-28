//! Execute approved argv using the existing command policy and program resolver.

use super::CapabilityError;
use std::path::Path;

#[cfg(unix)]
use super::{
    command::AGENT_CHILD_ENV,
    command_isolation::{refused, Policy},
    repo::canonical_root,
};
#[cfg(unix)]
use crate::os::platform::runner::{
    capture, capture_interruptible, Capture, CaptureError, Limits, StopReason,
};
#[cfg(unix)]
use program::outside_the_folder;
use std::time::Duration;
#[cfg(unix)]
use std::{
    ffi::{OsStr, OsString},
    process::Command,
    time::Instant,
};

#[cfg(unix)]
mod environment;
#[cfg(unix)]
mod program;
#[cfg(test)]
#[cfg(unix)]
mod tests;

#[cfg(unix)]
const MAX_COMMAND_OUTPUT_BYTES: usize = 32 * 1024;
/// Enough for `git status` in a large checkout on a busy machine.
#[cfg(unix)]
const OBSERVATION_TIMEOUT: Duration = Duration::from_secs(30);

/// Optional containment does not authorize unattended commands.
pub const COMMANDS_ARE_ISOLATED: bool = false;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutcome {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub truncated: bool,
    pub timed_out: bool,
    pub cancelled: bool,
}

/// Run argv that has already received approval from the caller.
pub fn execute_command(root: &Path, argv: &[String]) -> Result<CommandOutcome, CapabilityError> {
    CommandOutcome::execute_with(root, argv, CommandOutcome::DEFAULT_TIMEOUT, || false)
}

impl CommandOutcome {
    pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10 * 60);
    pub const MAX_TIMEOUT: Duration = Duration::from_secs(60 * 60);

    /// Run approved argv with a caller-supplied time limit and a nonblocking cancellation check.
    /// Interrupted commands return their captured output and set the corresponding outcome flag.
    pub fn execute_with(
        root: &Path,
        argv: &[String],
        timeout: Duration,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, CapabilityError> {
        if argv.is_empty() {
            return Err(CapabilityError::EmptyCommand);
        }
        if timeout > Self::MAX_TIMEOUT {
            return Err(CapabilityError::InvalidInput {
                detail: format!(
                    "command timeout cannot exceed {} seconds",
                    Self::MAX_TIMEOUT.as_secs()
                ),
            });
        }
        #[cfg(unix)]
        {
            let policy = Policy::current().map_err(refused)?;
            let path = std::env::var_os("PATH").unwrap_or_default();
            run_with(
                root,
                argv,
                &policy,
                &path,
                RunOptions {
                    timeout,
                    cancelled: &cancelled,
                    inherited: std::env::vars_os(),
                },
            )
        }
        #[cfg(not(unix))]
        {
            let _ = (root, cancelled);
            Err(CapabilityError::Unsupported {
                detail: "approved command execution requires a Unix host".into(),
            })
        }
    }
}

#[cfg(all(test, unix))]
pub(super) fn run(
    root: &Path,
    argv: &[String],
    policy: &Policy,
    path: &OsStr,
) -> Result<CommandOutcome, CapabilityError> {
    run_with(
        root,
        argv,
        policy,
        path,
        RunOptions {
            timeout: CommandOutcome::DEFAULT_TIMEOUT,
            cancelled: &|| false,
            inherited: [("HOME".into(), policy.home.clone().into_os_string())],
        },
    )
}

#[cfg(unix)]
struct RunOptions<'a, I> {
    timeout: Duration,
    cancelled: &'a dyn Fn() -> bool,
    inherited: I,
}

#[cfg(unix)]
fn run_with(
    root: &Path,
    argv: &[String],
    policy: &Policy,
    path: &OsStr,
    options: RunOptions<'_, impl IntoIterator<Item = (OsString, OsString)>>,
) -> Result<CommandOutcome, CapabilityError> {
    let program = argv.first().ok_or(CapabilityError::EmptyCommand)?;
    let root = canonical_root(root)?;
    if !root.is_dir() {
        return Err(CapabilityError::NotADirectory {
            requested: root.display().to_string(),
        });
    }
    let (program, child_path) = outside_the_folder(program, &root, &policy.home, path)?;
    let argv = std::iter::once(program)
        .chain(argv.iter().skip(1).cloned())
        .collect();
    let prepared = policy.prepare(&root, argv)?;
    let mut command = prepared.command(&root)?;
    environment::apply(
        &mut command,
        options.inherited,
        prepared.scratch().is_some(),
    );
    if let Some(scratch) = prepared.scratch() {
        command.env("HOME", &policy.home).env("TMPDIR", scratch);
    }
    command.env("PATH", child_path).env(AGENT_CHILD_ENV, "1");
    prepared.check_size(&command, &root)?;
    let result = capture_interruptible(
        command,
        Limits {
            deadline: Instant::now() + options.timeout,
            stdout: MAX_COMMAND_OUTPUT_BYTES,
            stderr: MAX_COMMAND_OUTPUT_BYTES,
            cancelled: options.cancelled,
        },
    );
    command_outcome(result)
}

#[cfg(unix)]
fn command_outcome(
    result: Result<Capture, CaptureError>,
) -> Result<CommandOutcome, CapabilityError> {
    let output = match result {
        Ok(output) => output,
        Err(CaptureError::Stopped(reason)) => {
            return Ok(CommandOutcome {
                stdout: String::new(),
                stderr: String::new(),
                exit_code: None,
                truncated: false,
                timed_out: reason == StopReason::TimedOut,
                cancelled: reason == StopReason::Cancelled,
            })
        }
        Err(error) => return Err(capture_error(error)),
    };
    Ok(CommandOutcome {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        exit_code: output.status.code(),
        truncated: output.stdout_truncated || output.stderr_truncated,
        timed_out: output.interruption == Some(StopReason::TimedOut),
        cancelled: output.interruption == Some(StopReason::Cancelled),
    })
}

#[cfg(unix)]
pub(super) fn run_prepared(
    command: Command,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<Capture, CapabilityError> {
    let deadline = Instant::now() + OBSERVATION_TIMEOUT;
    capture(command, deadline, stdout_limit, stderr_limit).map_err(capture_error)
}

#[cfg(unix)]
fn capture_error(error: CaptureError) -> CapabilityError {
    match error {
        CaptureError::Spawn(error) => CapabilityError::SpawnFailed {
            detail: error.to_string(),
        },
        CaptureError::Io(error) => CapabilityError::Io {
            detail: format!("collect command output: {error}"),
        },
        CaptureError::Stopped(reason) => CapabilityError::Timeout {
            detail: format!("observation stopped: {reason:?}"),
        },
    }
}
