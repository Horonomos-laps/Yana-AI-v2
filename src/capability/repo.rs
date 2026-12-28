//! Read-only observation of a project: list a tree, read a file, search text.
//!
//! Every path is resolved first, links included, and refused when it leads out of the project.

use super::bounded_read::read_text;
use super::envelope::encode;
use super::error::CapabilityError;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_TREE_ENTRIES: usize = 500;
const MAX_TREE_DEPTH: usize = 5;
const MAX_READ_BYTES: u64 = 256 * 1024;
const MAX_SEARCH_RESULTS: usize = 200;
const MAX_SEARCH_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_MATCH_CHARS: usize = 500;
/// Folders that hold generated or downloaded files, and git's own data.
const SKIPPED_DIRS: [&str; 5] = [".git", "target", "node_modules", ".venv", "__pycache__"];

pub(super) fn canonical_root(root: &Path) -> Result<PathBuf, CapabilityError> {
    root.canonicalize().map_err(|error| CapabilityError::Io {
        detail: format!("resolve repo root: {error}"),
    })
}

/// The real path of something that exists inside `root`.
pub fn resolve_existing(root: &Path, requested: &str) -> Result<PathBuf, CapabilityError> {
    resolve_in(&canonical_root(root)?, requested)
}

fn resolve_in(canonical_root: &Path, requested: &str) -> Result<PathBuf, CapabilityError> {
    let path =
        canonical_root
            .join(requested)
            .canonicalize()
            .map_err(|_| CapabilityError::NotFound {
                requested: requested.to_string(),
            })?;
    if !path.starts_with(canonical_root) {
        return Err(CapabilityError::PathEscape {
            requested: requested.to_string(),
        });
    }
    Ok(path)
}

fn io_error(error: std::io::Error) -> CapabilityError {
    CapabilityError::Io {
        detail: error.to_string(),
    }
}

fn is_skipped(name: Option<&std::ffi::OsStr>) -> bool {
    name.and_then(|name| name.to_str())
        .is_some_and(|name| SKIPPED_DIRS.contains(&name))
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

#[derive(Serialize)]
struct TreeEntry {
    path: String,
    kind: &'static str,
    size_bytes: Option<u64>,
}

pub fn repo_tree(root: &Path, requested: &str, depth: usize) -> Result<String, CapabilityError> {
    let root = canonical_root(root)?;
    let base = resolve_in(&root, requested)?;
    if !base.is_dir() {
        return Err(CapabilityError::NotADirectory {
            requested: requested.to_string(),
        });
    }
    let depth = depth.min(MAX_TREE_DEPTH);
    let mut entries = Vec::new();
    let truncated = walk(&root, &base, depth, &mut entries)?;
    encode(
        "repo.tree",
        serde_json::json!({"path": requested, "depth": depth, "entries": entries}),
        truncated,
    )
}

/// Adds what is in `current`, going `levels` folders deeper. True when the list is full. A link
/// is listed but not followed.
fn walk(
    root: &Path,
    current: &Path,
    levels: usize,
    out: &mut Vec<TreeEntry>,
) -> Result<bool, CapabilityError> {
    let mut children = fs::read_dir(current)
        .and_then(|entries| entries.collect::<Result<Vec<_>, _>>())
        .map_err(io_error)?;
    children.sort_by_key(|entry| entry.file_name());
    for child in children {
        if is_skipped(Some(&child.file_name())) {
            continue;
        }
        if out.len() >= MAX_TREE_ENTRIES {
            return Ok(true);
        }
        let path = child.path();
        let metadata = child.metadata().map_err(io_error)?;
        let is_dir = metadata.is_dir();
        out.push(TreeEntry {
            path: relative(root, &path),
            kind: if is_dir { "directory" } else { "file" },
            size_bytes: metadata.is_file().then_some(metadata.len()),
        });
        if is_dir && levels > 0 && walk(root, &path, levels - 1, out)? {
            return Ok(true);
        }
    }
    Ok(false)
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FileReadObservation {
    pub path: String,
    pub size_bytes: u64,
    pub content: String,
}

pub fn read_file_observation(
    root: &Path,
    requested: &str,
) -> Result<FileReadObservation, CapabilityError> {
    let path = resolve_existing(root, requested)?;
    let content = read_text(&path, requested, MAX_READ_BYTES)?;
    Ok(FileReadObservation {
        path: requested.to_string(),
        size_bytes: content.len() as u64,
        content,
    })
}

pub fn read_file(root: &Path, requested: &str) -> Result<String, CapabilityError> {
    encode("repo.read", read_file_observation(root, requested)?, false)
}

#[derive(Serialize)]
struct Match {
    path: String,
    line: usize,
    text: String,
}

/// Lines that contain `query`, ignoring letter case. Files that are too large, not text or not
/// readable are passed over, and so are links.
pub fn search_code(root: &Path, requested: &str, query: &str) -> Result<String, CapabilityError> {
    if query.trim().is_empty() {
        return Err(CapabilityError::InvalidInput {
            detail: "query must not be empty".into(),
        });
    }
    let root = canonical_root(root)?;
    let needle = query.to_lowercase();
    let mut stack = vec![resolve_in(&root, requested)?];
    let mut matches = Vec::new();
    // One match more than the limit is collected, so "truncated" is only said when it is true.
    while matches.len() <= MAX_SEARCH_RESULTS {
        let Some(path) = stack.pop() else { break };
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.is_dir() {
            push_children(&path, &mut stack);
        } else if metadata.is_file() {
            search_file(&root, &path, &needle, &mut matches);
        }
    }
    let truncated = matches.len() > MAX_SEARCH_RESULTS;
    matches.truncate(MAX_SEARCH_RESULTS);
    encode(
        "repo.search",
        serde_json::json!({"path": requested, "query": query, "matches": matches}),
        truncated,
    )
}

/// In reverse order, because the stack is taken from its end: results come out sorted.
fn push_children(directory: &Path, stack: &mut Vec<PathBuf>) {
    if is_skipped(directory.file_name()) {
        return;
    }
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    children.sort_unstable_by(|a, b| b.cmp(a));
    stack.extend(children);
}

fn search_file(root: &Path, path: &Path, needle: &str, matches: &mut Vec<Match>) {
    let Ok(text) = read_text(path, "", MAX_SEARCH_FILE_BYTES) else {
        return;
    };
    let room = (MAX_SEARCH_RESULTS + 1).saturating_sub(matches.len());
    let found = text
        .lines()
        .enumerate()
        .filter(|(_, line)| line.to_lowercase().contains(needle))
        .take(room)
        .map(|(index, line)| Match {
            path: relative(root, path),
            line: index + 1,
            text: line.chars().take(MAX_MATCH_CHARS).collect(),
        });
    matches.extend(found);
}

#[cfg(test)]
mod tests;
