//! Execute approved argv using the existing command policy and program resolver.

use super::CapabilityError;
use std::path::Path;

#[cfg(unix)]
use super::{
    command::AGENT_CHILD_ENV,
    command_isolation::{refused, Policy},
    program_path,
    repo::canonical_root,
};
#[cfg(unix)]
use crate::os::platform::runner::{capture, Capture, CaptureError};
#[cfg(unix)]
use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

#[cfg(unix)]
mod environment;
#[cfg(test)]
#[cfg(unix)]
mod tests;

#[cfg(unix)]
const MAX_COMMAND_OUTPUT_BYTES: usize = 32 * 1024;

/// Optional containment does not authorize unattended commands.
pub const COMMANDS_ARE_ISOLATED: bool = false;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutcome {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub truncated: bool,
}

/// Run argv that has already received approval from the caller.
pub fn execute_command(root: &Path, argv: &[String]) -> Result<CommandOutcome, CapabilityError> {
    if argv.is_empty() {
        return Err(CapabilityError::EmptyCommand);
    }
    #[cfg(unix)]
    {
        let policy = Policy::current().map_err(refused)?;
        let path = std::env::var_os("PATH").unwrap_or_default();
        run(root, argv, &policy, &path)
    }
    #[cfg(not(unix))]
    {
        let _ = root;
        Err(CapabilityError::Unsupported {
            detail: "approved command execution requires a Unix host".into(),
        })
    }
}

#[cfg(unix)]
pub(super) fn run(
    root: &Path,
    argv: &[String],
    policy: &Policy,
    path: &OsStr,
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
    let mut command = prepared.command(&root, &policy.home)?;
    environment::apply(&mut command);
    command.env("PATH", child_path).env(AGENT_CHILD_ENV, "1");
    let output = run_prepared(command, MAX_COMMAND_OUTPUT_BYTES, MAX_COMMAND_OUTPUT_BYTES)?;
    Ok(CommandOutcome {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        exit_code: output.status.code(),
        truncated: output.stdout_truncated || output.stderr_truncated,
    })
}

#[cfg(unix)]
pub(super) fn run_prepared(
    command: Command,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<Capture, CapabilityError> {
    let deadline = Instant::now() + Duration::from_secs(60);
    capture(command, deadline, stdout_limit, stderr_limit).map_err(|error| match error {
        CaptureError::Spawn(error) => CapabilityError::SpawnFailed {
            detail: error.to_string(),
        },
        CaptureError::Io(error) => CapabilityError::Io {
            detail: format!("collect command output: {error}"),
        },
        CaptureError::TimedOut => CapabilityError::Timeout {
            detail: "command exceeded 60 seconds".into(),
        },
    })
}

#[cfg(unix)]
pub(super) fn outside_the_folder(
    program: &str,
    root: &Path,
    home: &Path,
    path: &OsStr,
) -> Result<(String, OsString), CapabilityError> {
    let path = if path.is_empty() {
        OsStr::new("/usr/bin:/bin")
    } else {
        path
    };
    let project = program_path::repository_bounds(root, Some(home)).ok_or_else(|| {
        CapabilityError::SpawnFailed {
            detail: "cannot resolve project bounds".into(),
        }
    })?;
    let filesystem_root = project.parent().is_none();
    let at_home = same_inode(&project, home)?;
    let dirs = folder_safe_dirs(&project, path, at_home || filesystem_root)?;
    if dirs.is_empty() {
        return Err(CapabilityError::SpawnFailed {
            detail: "PATH has no directory outside the working folder".into(),
        });
    }
    let child_path = std::env::join_paths(&dirs).map_err(|error| CapabilityError::SpawnFailed {
        detail: format!("invalid child PATH: {error}"),
    })?;
    if program_path::is_bare_name(program) {
        if at_home || filesystem_root {
            let candidates = dirs.iter().map(|dir| dir.join(program));
            let program = program_path::resolve_program_in(candidates, None, &[], None)
                .and_then(|program| program.into_os_string().into_string().ok())
                .ok_or_else(|| CapabilityError::SpawnFailed {
                    detail: format!("'{program}' was not found in PATH"),
                })?;
            return Ok((program, child_path));
        }
        let resolved = program_path::resolve_program(program, &project, Some(&child_path))?;
        let real = Path::new(&resolved).canonicalize().map_err(path_error)?;
        if inside(&real, &project)? {
            return Err(CapabilityError::SpawnFailed {
                detail: format!("'{program}' resolves inside the project"),
            });
        }
        return Ok((resolved, child_path));
    }

    // A path explicitly supplied to the approval is resolved before the directory changes.
    let explicit = root.join(program);
    let directory = explicit
        .parent()
        .ok_or_else(|| CapabilityError::InvalidInput {
            detail: "command executable has no parent directory".into(),
        })?
        .canonicalize()
        .map_err(path_error)?;
    let name = explicit
        .file_name()
        .ok_or_else(|| CapabilityError::InvalidInput {
            detail: "command executable has no filename".into(),
        })?;
    let resolved = directory
        .join(name)
        .into_os_string()
        .into_string()
        .map_err(|_| CapabilityError::InvalidUtf8 {
            requested: "command executable".into(),
        })?;
    Ok((resolved, child_path))
}

#[cfg(unix)]
fn folder_safe_dirs(
    project: &Path,
    path: &OsStr,
    ordinary_directory: bool,
) -> Result<Vec<PathBuf>, CapabilityError> {
    if ordinary_directory {
        return Ok(std::env::split_paths(path)
            .filter(|dir| dir.is_absolute() && dir.is_dir())
            .collect());
    }
    let mut kept = Vec::new();
    for dir in program_path::safe_path_dirs(Some(path), Some(project)) {
        if !inside(&dir, project)? {
            kept.push(dir);
        }
    }
    Ok(kept)
}

#[cfg(unix)]
fn inside(path: &Path, directory: &Path) -> Result<bool, CapabilityError> {
    for ancestor in path.ancestors() {
        if same_inode(ancestor, directory)? {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(unix)]
fn same_inode(first: &Path, second: &Path) -> Result<bool, CapabilityError> {
    use std::os::unix::fs::MetadataExt;
    let first = first.metadata().map_err(path_error)?;
    let second = second.metadata().map_err(path_error)?;
    Ok((first.dev(), first.ino()) == (second.dev(), second.ino()))
}

#[cfg(unix)]
fn path_error(error: std::io::Error) -> CapabilityError {
    CapabilityError::Io {
        detail: format!("resolve command path: {error}"),
    }
}
