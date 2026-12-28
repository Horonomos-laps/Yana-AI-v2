//! Existing objects and names that protected entries resolve through.

use super::names::{self, GIT_SETTINGS};
use crate::capability::bounded_read::{open_regular, read_text};
use anyhow::{bail, Context, Result};
use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Component, Path, PathBuf};

const MAX_LINKS: usize = 40;
const MAX_ENTRIES: usize = 100_000;
const MAX_POINTER_BYTES: u64 = 4096;

fn metadata(path: &Path) -> Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("inspect {}", path.display())),
    }
}

/// Resolve even the existing part of a dangling link. Protect each link along the way, too.
fn destination(path: &Path, hops: &mut Vec<PathBuf>) -> Result<PathBuf> {
    let mut whole = path.to_path_buf();
    for _ in 0..MAX_LINKS {
        let mut resolved = PathBuf::new();
        let mut remaining = whole.components();
        let mut redirected = false;
        while let Some(part) = remaining.next() {
            match part {
                Component::ParentDir => {
                    resolved.pop();
                }
                Component::CurDir => {}
                _ => {
                    resolved.push(part);
                    if metadata(&resolved)?.is_some_and(|metadata| metadata.is_symlink()) {
                        let target = fs::read_link(&resolved)
                            .with_context(|| format!("read {}", resolved.display()))?;
                        hops.push(resolved.clone());
                        resolved.pop();
                        whole = resolved.join(target).join(remaining.as_path());
                        redirected = true;
                        break;
                    }
                }
            }
        }
        if !redirected {
            return Ok(resolved);
        }
    }
    bail!("too many links while resolving {}", path.display())
}

/// Names, targets and every target of a link inside them. Any incomplete scan is a refusal.
pub(super) fn with_targets(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    let mut targets = HashSet::new();
    let mut visited = HashSet::new();
    let mut pending: Vec<_> = paths.into_iter().map(|path| (path, true)).collect();
    let mut budget = MAX_ENTRIES;
    while let Some((path, protect)) = pending.pop() {
        spend(&mut budget)?;
        let mut hops = Vec::new();
        let target = destination(&path, &mut hops)?;
        if protect || !hops.is_empty() {
            if !path.components().any(|part| part == Component::ParentDir) {
                targets.insert(path);
            }
            targets.extend(hops);
            targets.insert(target.clone());
        }
        if visited.insert(target.clone())
            && metadata(&target)?.is_some_and(|metadata| metadata.is_dir())
        {
            for entry in
                fs::read_dir(&target).with_context(|| format!("search {}", target.display()))?
            {
                let entry = entry?;
                if entry.file_type()?.is_symlink() || entry.file_type()?.is_dir() {
                    pending.push((entry.path(), false));
                }
                spend(&mut budget)?;
            }
        }
    }
    let mut targets: Vec<_> = targets.into_iter().collect();
    targets.sort();
    Ok(targets)
}

fn spend(budget: &mut usize) -> Result<()> {
    *budget = budget
        .checked_sub(1)
        .context("the folder is too large to search for every linked setting")?;
    Ok(())
}

/// Scan every writable subtree, including generated files. A regular file with more than
/// one name might already be an alias for an inode outside the project.
#[derive(Debug, Default)]
pub(super) struct Protected {
    pub paths: Vec<PathBuf>,
    pub entries: Vec<PathBuf>,
    pub git_directories: Vec<PathBuf>,
}

pub(super) fn protected_entries(root: &Path, mut budget: usize) -> Result<Protected> {
    let root_metadata = fs::metadata(root)?;
    let mut found = Protected::default();
    let mut waiting = vec![root.to_path_buf()];
    while let Some(folder) = waiting.pop() {
        for entry in
            fs::read_dir(&folder).with_context(|| format!("search {}", folder.display()))?
        {
            spend(&mut budget)?;
            let entry = entry?;
            let path = entry.path();
            let metadata = entry
                .metadata()
                .with_context(|| format!("inspect {}", path.display()))?;
            check_writable_object(&root_metadata, &metadata, &path)?;
            let name = entry.file_name();
            if names::is_protected(&name) || names::is_core_wiring(&folder, &name) {
                found.paths.push(path.clone());
            } else if names::matches(&name, ".git") {
                git_paths(&path, &metadata, &mut found)?;
            }
            if metadata.is_dir() {
                waiting.push(path);
            }
        }
    }
    Ok(found)
}

#[cfg(unix)]
fn check_writable_object(root: &Metadata, entry: &Metadata, path: &Path) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    if (entry.is_file() && entry.nlink() > 1) || entry.dev() != root.dev() {
        bail!(
            "project contains a hard link or filesystem mount: {}",
            path.display()
        );
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_writable_object(_: &Metadata, _: &Metadata, _: &Path) -> Result<()> {
    bail!("cannot verify writable inode aliases on this platform")
}

fn git_paths(entry: &Path, metadata: &Metadata, found: &mut Protected) -> Result<()> {
    if metadata.is_file() {
        return gitfile(entry, found);
    }
    let mut links = Vec::new();
    let directory = if metadata.is_symlink() {
        destination(entry, &mut links)?
    } else {
        entry.to_path_buf()
    };
    found.entries.extend(links);
    if metadata.is_symlink() {
        // The link can end at a directory, a gitfile, or a name that does not exist yet.
        match self::metadata(&directory)? {
            Some(real) if real.is_dir() => {}
            Some(real) if real.is_file() => return gitfile(&directory, found),
            Some(_) => bail!("invalid Git metadata at {}", directory.display()),
            None => {
                found.paths.push(directory);
                return Ok(());
            }
        }
    } else if !metadata.is_dir() {
        bail!("invalid Git metadata at {}", directory.display());
    }
    found.entries.push(directory.clone());
    found.git_directories.push(directory.clone());
    for name in GIT_SETTINGS {
        let path = directory.join(name);
        if metadata.is_symlink() || self::metadata(&path)?.is_some() {
            found.paths.push(path);
        }
    }
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        if GIT_SETTINGS
            .iter()
            .any(|name| names::matches(&entry.file_name(), name))
        {
            found.paths.push(entry.path());
        }
    }
    found.paths.push(directory.join("objects/info"));
    common_path(&directory, found)
}

fn gitfile(entry: &Path, found: &mut Protected) -> Result<()> {
    let target = pointer(entry, "gitdir: ")?;
    let mut hops = Vec::new();
    let directory = destination(&target, &mut hops)?;
    found.entries.extend(hops);
    if !self::metadata(&directory)?.is_some_and(|metadata| metadata.is_dir()) {
        bail!(
            "Git pointer does not lead to a directory: {}",
            entry.display()
        );
    }
    found.paths.push(entry.to_path_buf());
    found.paths.push(directory.clone());
    found.git_directories.push(directory.clone());
    common_path(&directory, found)
}

fn common_path(directory: &Path, found: &mut Protected) -> Result<()> {
    let common = directory.join("commondir");
    if self::metadata(&common)?.is_some() {
        let path = pointer(&common, "")?;
        let mut hops = Vec::new();
        let target = destination(&path, &mut hops)?;
        found.entries.extend(hops);
        found.git_directories.push(target.clone());
        found.paths.push(target);
    }
    Ok(())
}

fn pointer(file: &Path, prefix: &str) -> Result<PathBuf> {
    let name = file.display().to_string();
    let text = read_text(open_regular(file), &name, MAX_POINTER_BYTES)?;
    let target = text
        .trim_end_matches(['\n', '\r'])
        .strip_prefix(prefix)
        .context("invalid Git directory pointer")?;
    if target.is_empty() || target.chars().any(char::is_control) {
        bail!("invalid Git directory pointer: {}", file.display());
    }
    // Keep the original spelling so that the subsequent scan also denies every hop.
    Ok(file.parent().context("pointer has no parent")?.join(target))
}

pub(super) fn read_only_paths(root: &Path) -> Result<Protected> {
    let mut protected = protected_entries(root, MAX_ENTRIES)?;
    protected.paths = with_targets(protected.paths)?;
    Ok(protected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_missing_place_still_has_a_destination() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        std::os::unix::fs::symlink("a/../missing/here", root.join("link")).unwrap();
        assert_eq!(
            destination(&root.join("link"), &mut Vec::new()).unwrap(),
            root.join("missing/here")
        );
    }

    #[test]
    fn an_empty_folder_has_nothing_to_protect() {
        let folder = tempfile::tempdir().unwrap();
        assert!(read_only_paths(folder.path()).unwrap().paths.is_empty());
    }
}
