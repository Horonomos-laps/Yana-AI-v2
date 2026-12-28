//! Where a write would land. The folders on the way are opened one by one, no link is followed,
//! and the last one stays open: everything after the check happens in that same folder.

use super::protected;
use crate::capability::dir_handle::Dir;
use crate::capability::error::CapabilityError;
use crate::capability::repo::canonical_root;
use crate::capability::untrusted::is_invisible_format_char;
use std::ffi::{OsStr, OsString};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

#[derive(Debug)]
pub(super) struct Target {
    pub root: Dir,
    /// The open folder that holds the file.
    pub folder: Dir,
    pub name: OsString,
    /// From the project root, without `.`, `..` or links.
    pub relative: PathBuf,
    /// The same, from the root of the file system.
    pub path: PathBuf,
}

/// Refused: a path that leaves the project, a missing folder, a link anywhere below the root, a
/// protected file, and a name a person could not read correctly when approving it.
pub(super) fn resolve_for_write(root: &Path, requested: &str) -> Result<Target, CapabilityError> {
    if requested
        .chars()
        .any(|c| c.is_control() || is_invisible_format_char(c))
    {
        return Err(invalid(format!(
            "{requested:?} contains control or invisible characters"
        )));
    }
    let real_root = canonical_root(root)?;
    let inside = relative_to(root, &real_root, requested)?;
    let mut parts: Vec<Component> = inside.components().collect();
    let Some(Component::Normal(name)) = parts.pop() else {
        return Err(invalid(format!("'{requested}' has no file name component")));
    };
    let mut walk = Walk::start(&real_root, requested)?;
    parts.into_iter().try_for_each(|part| walk.step(part))?;
    walk.finish(&real_root, name)
}

/// The real path a write to `requested` would reach, or `None` when it would be refused. Lets a
/// caller judge a path by where it is, not by how it was spelled.
pub fn canonical_write_target(root: &Path, requested: &str) -> Option<PathBuf> {
    resolve_for_write(root, requested)
        .ok()
        .map(|target| target.path)
}

fn invalid(detail: String) -> CapabilityError {
    CapabilityError::InvalidInput { detail }
}

fn escape(requested: &str) -> CapabilityError {
    CapabilityError::PathEscape {
        requested: requested.to_string(),
    }
}

/// An absolute path is accepted when it is spelled below the project root.
fn relative_to(root: &Path, real_root: &Path, requested: &str) -> Result<PathBuf, CapabilityError> {
    let path = Path::new(requested);
    if !path.has_root() {
        return Ok(path.to_path_buf());
    }
    path.strip_prefix(real_root)
        .or_else(|_| path.strip_prefix(root))
        .map(Path::to_path_buf)
        .map_err(|_| escape(requested))
}

/// The folders opened so far; the first is the project root.
struct Walk<'a> {
    requested: &'a str,
    folders: Vec<Dir>,
    relative: PathBuf,
}

impl<'a> Walk<'a> {
    fn start(real_root: &Path, requested: &'a str) -> Result<Self, CapabilityError> {
        let root = Dir::open(real_root).map_err(|error| CapabilityError::Io {
            detail: format!("open project folder: {error}"),
        })?;
        Ok(Self {
            requested,
            folders: vec![root],
            relative: PathBuf::new(),
        })
    }

    fn step(&mut self, part: Component) -> Result<(), CapabilityError> {
        match part {
            Component::CurDir => Ok(()),
            // Exact, because no folder on the way is a link.
            Component::ParentDir if self.relative.pop() => {
                self.folders.pop();
                Ok(())
            }
            Component::Normal(name) => self.enter(name),
            _ => Err(escape(self.requested)),
        }
    }

    fn enter(&mut self, name: &OsStr) -> Result<(), CapabilityError> {
        let folder = self.last()?.subdir(name).map_err(|error| {
            let requested = self.requested;
            match error.kind() {
                ErrorKind::NotFound => CapabilityError::NotFound {
                    requested: format!("parent directory of '{requested}'"),
                },
                _ => invalid(format!(
                    "'{requested}': {name:?} is a link or not a folder; a write does not go through links ({error})"
                )),
            }
        })?;
        self.folders.push(folder);
        self.relative.push(name);
        Ok(())
    }

    fn last(&self) -> Result<&Dir, CapabilityError> {
        self.folders.last().ok_or_else(|| escape(self.requested))
    }

    fn finish(self, real_root: &Path, name: &OsStr) -> Result<Target, CapabilityError> {
        let requested = self.requested;
        let relative = self.relative.join(name);
        let failed = |error: io::Error| CapabilityError::Io {
            detail: format!("inspect '{requested}': {error}"),
        };
        let file = self.last()?.link_id(name).map_err(failed)?;
        let folders: io::Result<Vec<_>> = self.folders.iter().map(Dir::id).collect();
        let reached = protected::Reached {
            root: real_root,
            relative: &relative,
            folders: &folders.map_err(failed)?,
            file,
        };
        if protected::by_name(&relative) || reached.is_protected() {
            return Err(invalid(format!(
                "'{requested}' is a protected configuration file; an agent write cannot change it (edit it yourself)"
            )));
        }
        if self.last()?.is_link(name) {
            return Err(invalid(format!(
                "'{requested}' is a symlink — refusing to write through it"
            )));
        }
        let folder = self.last()?.try_clone().map_err(failed)?;
        let root = self.folders.into_iter().next();
        Ok(Target {
            root: root.ok_or_else(|| escape(requested))?,
            folder,
            name: name.to_os_string(),
            path: real_root.join(&relative),
            relative,
        })
    }
}

impl Target {
    /// Anything under this name counts, a dangling link and an unreadable file included.
    pub fn exists(&self) -> bool {
        let info = self.folder.info(&self.name);
        !matches!(info, Err(error) if error.kind() == ErrorKind::NotFound)
    }

    /// Whether the path still leads to the open folder. False when a folder on the way was moved
    /// or swapped; writing would still stay in the project, but not where a person was told.
    pub fn is_in_place(&self) -> bool {
        let folder = self.relative.parent().unwrap_or(Path::new(""));
        let now = self.root.descend(folder).and_then(|folder| folder.id());
        matches!((now, self.folder.id()), (Ok(now), Ok(then)) if now == then)
    }
}
