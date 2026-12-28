//! Read-only observation of a project: list a tree, read a file, search text.
//!
//! Every path is resolved first, links included, and refused when it leads out of the project.

use super::bounded_read::read_text;
use super::dir_handle::Dir;
use super::envelope::encode;
use super::error::CapabilityError;
use super::swap_point::{reached, At};
use serde::Serialize;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, ErrorKind};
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

/// An open project folder. Paths are resolved first, which allows links that stay inside, and
/// then opened step by step without following any: a folder swapped for a link in between is an
/// error, not a way out.
pub(super) struct Project {
    path: PathBuf,
    dir: Dir,
}

impl Project {
    pub fn open(root: &Path) -> Result<Self, CapabilityError> {
        let path = canonical_root(root)?;
        let dir = Dir::open(&path).map_err(io_error)?;
        Ok(Self { path, dir })
    }

    /// Where `requested` really is, relative to the project.
    fn resolve(&self, requested: &str) -> Result<PathBuf, CapabilityError> {
        let path =
            self.path
                .join(requested)
                .canonicalize()
                .map_err(|_| CapabilityError::NotFound {
                    requested: requested.to_string(),
                })?;
        let relative = path
            .strip_prefix(&self.path)
            .map(Path::to_path_buf)
            .map_err(|_| CapabilityError::PathEscape {
                requested: requested.to_string(),
            })?;
        reached(At::ReadResolved);
        Ok(relative)
    }

    fn open_file(&self, relative: &Path) -> io::Result<File> {
        match (relative.parent(), relative.file_name()) {
            (Some(folder), Some(name)) => self.dir.descend(folder)?.open_file(name),
            _ => Err(ErrorKind::InvalidInput.into()),
        }
    }

    /// The text of one file, at most `limit` bytes.
    pub fn read(&self, requested: &str, limit: u64) -> Result<String, CapabilityError> {
        let relative = self.resolve(requested)?;
        read_text(self.open_file(&relative), requested, limit)
    }
}

/// The real path of something that exists inside `root`. Only for showing or comparing: to read
/// it, use the functions below, which cannot be sent elsewhere by a later swap.
pub fn resolve_existing(root: &Path, requested: &str) -> Result<PathBuf, CapabilityError> {
    let project = Project::open(root)?;
    Ok(project.path.join(project.resolve(requested)?))
}

fn io_error(error: std::io::Error) -> CapabilityError {
    CapabilityError::Io {
        detail: error.to_string(),
    }
}

fn is_skipped(name: &OsStr) -> bool {
    name.to_str()
        .is_some_and(|name| SKIPPED_DIRS.contains(&name))
}

fn sorted_names(folder: &Dir) -> io::Result<Vec<OsString>> {
    let mut names = folder.names()?;
    names.sort_unstable();
    Ok(names)
}

#[derive(Serialize)]
struct TreeEntry {
    path: String,
    kind: &'static str,
    size_bytes: Option<u64>,
}

pub fn repo_tree(root: &Path, requested: &str, depth: usize) -> Result<String, CapabilityError> {
    let project = Project::open(root)?;
    let base = project.resolve(requested)?;
    let folder = project
        .dir
        .descend(&base)
        .map_err(|_| CapabilityError::NotADirectory {
            requested: requested.to_string(),
        })?;
    let depth = depth.min(MAX_TREE_DEPTH);
    let mut entries = Vec::new();
    let truncated = walk(&folder, &base, depth, &mut entries).map_err(io_error)?;
    encode(
        "repo.tree",
        serde_json::json!({"path": requested, "depth": depth, "entries": entries}),
        truncated,
    )
}

/// Adds what is in `folder`, going `levels` folders deeper. True when the list is full. A link
/// is listed but not followed.
fn walk(
    folder: &Dir,
    relative: &Path,
    levels: usize,
    out: &mut Vec<TreeEntry>,
) -> io::Result<bool> {
    for name in sorted_names(folder)? {
        if is_skipped(&name) {
            continue;
        }
        if out.len() >= MAX_TREE_ENTRIES {
            return Ok(true);
        }
        let path = relative.join(&name);
        let info = folder.info(&name)?;
        out.push(TreeEntry {
            path: path.to_string_lossy().into_owned(),
            kind: if info.is_dir { "directory" } else { "file" },
            size_bytes: info.is_file.then_some(info.len),
        });
        if info.is_dir && levels > 0 && walk(&folder.subdir(&name)?, &path, levels - 1, out)? {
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
    let content = Project::open(root)?.read(requested, MAX_READ_BYTES)?;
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
    let project = Project::open(root)?;
    let base = project.resolve(requested)?;
    let mut search = Search {
        needle: query.to_lowercase(),
        matches: Vec::new(),
        folders: Vec::new(),
    };
    match project.dir.descend(&base) {
        Ok(_) => search.folders.push(base),
        Err(_) => search.file(project.open_file(&base), &base),
    }
    while let Some(relative) = search.folders.pop() {
        // A folder that cannot be opened or listed is passed over.
        if let Ok(folder) = project.dir.descend(&relative) {
            search.folder(&folder, &relative);
        }
    }
    let mut matches = search.matches;
    let truncated = matches.len() > MAX_SEARCH_RESULTS;
    matches.truncate(MAX_SEARCH_RESULTS);
    encode(
        "repo.search",
        serde_json::json!({"path": requested, "query": query, "matches": matches}),
        truncated,
    )
}

/// One match more than the limit is collected, so "truncated" is only said when it is true.
struct Search {
    needle: String,
    matches: Vec<Match>,
    /// Still to be searched, the next one last.
    folders: Vec<PathBuf>,
}

impl Search {
    fn room(&self) -> usize {
        (MAX_SEARCH_RESULTS + 1).saturating_sub(self.matches.len())
    }

    /// The files of one folder in order; its folders are left for later.
    fn folder(&mut self, folder: &Dir, relative: &Path) {
        if relative.file_name().is_some_and(is_skipped) || self.room() == 0 {
            return;
        }
        let mut deeper = Vec::new();
        for name in sorted_names(folder).unwrap_or_default() {
            let path = relative.join(&name);
            match folder.info(&name) {
                Ok(info) if info.is_dir => deeper.push(path),
                Ok(info) if info.is_file => self.file(folder.open_file(&name), &path),
                _ => {}
            }
        }
        self.folders.extend(deeper.into_iter().rev());
    }

    fn file(&mut self, opened: io::Result<File>, relative: &Path) {
        let room = self.room();
        if room == 0 {
            return;
        }
        let Ok(text) = read_text(opened, "", MAX_SEARCH_FILE_BYTES) else {
            return;
        };
        let found = text
            .lines()
            .enumerate()
            .filter(|(_, line)| line.to_lowercase().contains(&self.needle))
            .take(room)
            .map(|(index, line)| Match {
                path: relative.to_string_lossy().into_owned(),
                line: index + 1,
                text: line.chars().take(MAX_MATCH_CHARS).collect(),
            });
        self.matches.extend(found);
    }
}

#[cfg(test)]
mod tests;
