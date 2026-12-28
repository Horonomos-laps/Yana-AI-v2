//! Which program an approved command starts, and the PATH its children see. Neither may come
//! from inside the project when only a name was approved.

use crate::capability::{program_path, CapabilityError};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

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

fn inside(path: &Path, directory: &Path) -> Result<bool, CapabilityError> {
    for ancestor in path.ancestors() {
        if same_inode(ancestor, directory)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn same_inode(first: &Path, second: &Path) -> Result<bool, CapabilityError> {
    use std::os::unix::fs::MetadataExt;
    let first = first.metadata().map_err(path_error)?;
    let second = second.metadata().map_err(path_error)?;
    Ok((first.dev(), first.ino()) == (second.dev(), second.ino()))
}

fn path_error(error: std::io::Error) -> CapabilityError {
    CapabilityError::Io {
        detail: format!("resolve command path: {error}"),
    }
}
