//! Where the repository around a folder keeps its data. Pointers written in a checkout are
//! believed only when the place they name points back.

use crate::capability::bounded_read::{open_regular, read_text};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const MAX_POINTER_BYTES: u64 = 4096;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Location {
    /// The top folder of the checkout.
    pub(super) checkout: PathBuf,
    /// This checkout's own `HEAD` and index.
    pub(super) own: PathBuf,
    /// Objects and refs, shared by all worktrees of the repository.
    pub(super) common: PathBuf,
}

/// The nearest repository at or above `folder`, never above the account's home.
pub(super) fn find(folder: &Path, home: &Path) -> io::Result<Location> {
    for checkout in folder.ancestors() {
        let entry = checkout.join(".git");
        match fs::symlink_metadata(&entry) {
            Ok(found) if found.is_dir() => {
                return Ok(Location {
                    checkout: checkout.to_path_buf(),
                    own: entry.clone(),
                    common: entry,
                })
            }
            Ok(found) if found.is_file() => return linked_worktree(checkout, &entry),
            Ok(_) => return Err(unsupported(&entry)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        if checkout == home {
            break;
        }
    }
    Err(io::Error::other(format!(
        "no Git repository at or above {}",
        folder.display()
    )))
}

/// `git worktree add` writes three pointers: from the checkout to its own directory, from there
/// back to the checkout, and from there to the common directory. All three have to agree.
fn linked_worktree(checkout: &Path, entry: &Path) -> io::Result<Location> {
    let own = pointer(entry, "gitdir: ", checkout)?.canonicalize()?;
    let common_pointer = own.join("commondir");
    if fs::symlink_metadata(&common_pointer).is_err() {
        // A submodule, or a repository with a separate directory.
        return Err(unsupported(entry));
    }
    let common = pointer(&common_pointer, "", &own)?.canonicalize()?;
    let back = pointer(&own.join("gitdir"), "", &own)?;
    let points_back = back
        .parent()
        .is_some_and(|parent| parent.canonicalize().is_ok_and(|parent| parent == checkout))
        && back.file_name() == entry.file_name();
    if !points_back || own.parent() != Some(common.join("worktrees").as_path()) {
        return Err(io::Error::other(format!(
            "the worktree and its repository do not point at each other: {}",
            entry.display()
        )));
    }
    Ok(Location {
        checkout: checkout.to_path_buf(),
        own,
        common,
    })
}

fn pointer(file: &Path, prefix: &str, base: &Path) -> io::Result<PathBuf> {
    if !fs::symlink_metadata(file)?.is_file() {
        return Err(unsupported(file));
    }
    let text = read_text(open_regular(file), "Git pointer", MAX_POINTER_BYTES)
        .map_err(io::Error::other)?;
    let target = text
        .trim_end_matches(['\n', '\r'])
        .strip_prefix(prefix)
        .filter(|target| !target.is_empty() && !target.chars().any(char::is_control))
        .ok_or_else(|| unsupported(file))?;
    Ok(base.join(target))
}

fn unsupported(path: &Path) -> io::Error {
    io::Error::other(format!("unsupported Git metadata: {}", path.display()))
}
