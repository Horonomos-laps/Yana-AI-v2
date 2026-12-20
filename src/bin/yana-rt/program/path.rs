use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

// Cover the whole checkout when invoked from a subdirectory. A dotfiles
// checkout at HOME does not make all projects under HOME part of that checkout.
pub(super) fn repository_bounds(cwd: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let cwd = cwd.canonicalize().ok()?;
    if let Some(enclosing) = cwd
        .ancestors()
        .find(|dir| Some(*dir) != home && dir.parent().is_some() && dir.join(".git").exists())
    {
        return Some(enclosing.to_path_buf());
    }
    Some(cwd)
}

pub(super) fn safe_path_dirs(path: Option<&OsStr>, repository: Option<&Path>) -> Vec<PathBuf> {
    let Some(repository) = repository else {
        return Vec::new();
    };
    std::env::split_paths(path.unwrap_or_default())
        .filter_map(|dir| canonical_outside_repository(&dir, repository))
        .filter(|dir| dir.is_dir())
        .collect()
}

pub(super) fn resolve_program_in(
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

fn canonical_outside_repository(path: &Path, repository: &Path) -> Option<PathBuf> {
    if !path.is_absolute() || path.starts_with(repository) {
        return None;
    }
    let canonical = path.canonicalize().ok()?;
    (!canonical.starts_with(repository)).then_some(canonical)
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
#[path = "path/tests.rs"]
mod tests;
