//! Which program a command name really starts.
//!
//! A project you cloned can name a program in its configuration, and PATH may hold entries that
//! point into the project (`.` or `./node_modules/.bin`). The program that starts would then be
//! one the project supplied, while an approver sees only the name. So the lookup is done here,
//! ignoring such entries. The path found is what the approver is shown and what runs, and a child
//! process inherits a PATH filtered by the same rule.

use super::CapabilityError;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};

// Cover the whole checkout when invoked from a subdirectory. A dotfiles
// checkout at HOME does not make all projects under HOME part of that checkout.
pub fn repository_bounds(cwd: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let cwd = cwd.canonicalize().ok()?;
    if let Some(enclosing) = cwd
        .ancestors()
        .find(|dir| Some(*dir) != home && dir.parent().is_some() && dir.join(".git").exists())
    {
        return Some(enclosing.to_path_buf());
    }
    Some(cwd)
}

/// The person's home directory with links resolved, the form [`repository_bounds`] compares with.
pub fn canonical_home() -> Option<PathBuf> {
    std::env::var_os("HOME").and_then(|home| PathBuf::from(home).canonicalize().ok())
}

pub fn safe_path_dirs(path: Option<&OsStr>, repository: Option<&Path>) -> Vec<PathBuf> {
    let Some(repository) = repository else {
        return Vec::new();
    };
    std::env::split_paths(path.unwrap_or_default())
        .filter_map(|dir| canonical_outside_repository(&dir, repository))
        .filter(|dir| dir.is_dir())
        .collect()
}

/// `path` without the entries a project could use to supply a program. `None` when nothing is left.
pub fn safe_path_var(path: &OsStr, repository: &Path) -> Option<OsString> {
    let dirs = safe_path_dirs(Some(path), Some(repository));
    std::env::join_paths(dirs)
        .ok()
        .filter(|joined| !joined.is_empty())
}

pub fn resolve_program_in(
    fixed_paths: impl IntoIterator<Item = PathBuf>,
    fallback_name: Option<&str>,
    path_dirs: &[PathBuf],
    repository: Option<&Path>,
) -> Option<PathBuf> {
    // System paths remain usable even if cwd is / or HOME itself.
    if let Some(path) = fixed_paths
        .into_iter()
        .find(|path| path.is_absolute() && is_executable_file(path))
    {
        return Some(path);
    }

    let name = fallback_name?;
    let repository = repository?;
    path_dirs.iter().find_map(|dir| {
        let candidate = canonical_outside_repository(&dir.join(name), repository)?;
        is_executable_file(&candidate).then_some(candidate)
    })
}

/// A command with no path separator or drive marker: the kind that is looked up on PATH.
pub fn is_bare_name(command: &str) -> bool {
    !command.is_empty() && !matches!(command, "." | "..") && !command.contains(['/', '\\', ':'])
}

/// The absolute path that runs for `command`, decided before the working directory changes.
/// An absolute command is itself. A bare name is looked up outside the project only. A relative
/// path is refused: it would depend on the folder it is started in.
///
/// The result keeps the name the program was found under and is not resolved through links:
/// programs such as `rustup`'s proxies and `busybox` choose what to do by that name.
pub fn resolve_program(
    command: &str,
    repository: &Path,
    path: Option<&OsStr>,
) -> Result<String, CapabilityError> {
    if Path::new(command).is_absolute() {
        return Ok(command.to_string());
    }
    if !is_bare_name(command) {
        return Err(invalid(format!(
            "'{command}' is a relative path; give a program name or an absolute path"
        )));
    }
    safe_path_dirs(path, Some(repository))
        .iter()
        .map(|dir| dir.join(command))
        .filter(|candidate| {
            canonical_outside_repository(candidate, repository).is_some()
                && is_executable_file(candidate)
        })
        // A path that is not valid text cannot be shown to an approver: try the next one.
        .find_map(|candidate| candidate.to_str().map(str::to_string))
        .ok_or_else(|| {
            invalid(format!(
                "'{command}' was not found in PATH (relative entries and directories inside the repository are ignored); give an absolute path"
            ))
        })
}

fn invalid(detail: String) -> CapabilityError {
    CapabilityError::InvalidInput { detail }
}

/// The path with links resolved, unless it is relative, missing, inside the project, or reached
/// through a directory of the project.
fn canonical_outside_repository(path: &Path, repository: &Path) -> Option<PathBuf> {
    if !path.is_absolute() || path.starts_with(repository) {
        return None;
    }
    let through_repository = path.ancestors().skip(1).any(|dir| {
        dir.canonicalize()
            .map_or(true, |dir| dir.starts_with(repository))
    });
    let canonical = path.canonicalize().ok()?;
    (!through_repository && !canonical.starts_with(repository)).then_some(canonical)
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    metadata.is_file()
}

#[cfg(all(test, unix))]
mod lookup_tests;
#[cfg(all(test, unix))]
mod tests;
