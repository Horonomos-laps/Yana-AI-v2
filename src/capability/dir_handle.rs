//! Folders held open while they are used, so that a folder swapped for a link in the meantime
//! cannot send a read or a write somewhere else.
//!
//! On Unix every step is relative to an open folder and follows no link. Elsewhere the standard
//! library offers no such call: `portable` works with paths, checks for links first, and does
//! NOT close the gap between that check and the use.

use std::io;
use std::path::{Component, Path};

#[cfg(any(test, not(unix)))]
mod portable;
#[cfg(unix)]
mod unix;

#[cfg(not(unix))]
pub(crate) use portable::Dir;
#[cfg(unix)]
pub(crate) use unix::Dir;

/// What a name in a folder is, without following a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EntryInfo {
    pub is_dir: bool,
    pub is_file: bool,
    pub len: u64,
}

/// Device and file number: the same for every name of one file or folder.
pub(crate) type FileId = (u64, u64);

impl Dir {
    /// The folder at `relative`, one step at a time. Only plain names are accepted.
    pub fn descend(&self, relative: &Path) -> io::Result<Dir> {
        let mut current = self.try_clone()?;
        for part in relative.components() {
            let Component::Normal(name) = part else {
                return Err(not_a_plain_name());
            };
            current = current.subdir(name)?;
        }
        Ok(current)
    }
}

fn not_a_plain_name() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "not a plain file name")
}

/// Exactly one name: no separator, not empty, not `.` or `..`.
fn check_plain(name: &std::ffi::OsStr) -> io::Result<()> {
    let mut parts = Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(only)), None) if only == name => Ok(()),
        _ => Err(not_a_plain_name()),
    }
}

#[cfg(test)]
mod tests;
