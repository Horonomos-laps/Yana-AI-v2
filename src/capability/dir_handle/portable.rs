//! The same operations by path. A folder replaced by a link after a check here is NOT noticed.

use super::{check_plain, EntryInfo, FileId};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(crate) struct Dir {
    path: PathBuf,
}

impl Dir {
    pub fn open(path: &Path) -> io::Result<Self> {
        // For a link, `is_dir` is false here.
        if !fs::symlink_metadata(path)?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "not a folder, or a link",
            ));
        }
        Ok(Self {
            path: path.to_path_buf(),
        })
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Self::open(&self.path)
    }

    pub fn subdir(&self, name: &OsStr) -> io::Result<Self> {
        Self::open(&self.at(name)?)
    }

    pub fn create_subdir(&self, name: &OsStr) -> io::Result<Self> {
        match fs::create_dir(self.at(name)?) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
            _ => self.subdir(name),
        }
    }

    /// Not more private than any other folder here.
    pub fn create_private_subdir(&self, name: &OsStr) -> io::Result<Self> {
        self.create_subdir(name)
    }

    /// Not more private than any other file here.
    pub fn open_private_append(&self, name: &OsStr) -> io::Result<File> {
        let path = self.at(name)?;
        let mut options = OpenOptions::new();
        options.read(true).append(true);
        match fs::symlink_metadata(&path) {
            Ok(found) if found.is_file() => options.open(path),
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a regular file",
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                options.create_new(true).open(path)
            }
            Err(error) => Err(error),
        }
    }

    pub fn open_file(&self, name: &OsStr) -> io::Result<File> {
        let path = self.at(name)?;
        if !fs::symlink_metadata(&path)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a regular file",
            ));
        }
        File::open(path)
    }

    /// `_mode` has no meaning here.
    pub fn create_new(&self, name: &OsStr, _mode: u32) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.at(name)?)
    }

    pub fn rename(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        fs::rename(self.at(from)?, self.at(to)?)
    }

    pub fn remove_file(&self, name: &OsStr) -> io::Result<()> {
        fs::remove_file(self.at(name)?)
    }

    pub fn info(&self, name: &OsStr) -> io::Result<EntryInfo> {
        let metadata = fs::symlink_metadata(self.at(name)?)?;
        Ok(EntryInfo {
            is_dir: metadata.is_dir(),
            is_file: metadata.is_file(),
            len: metadata.len(),
        })
    }

    pub fn is_link(&self, name: &OsStr) -> bool {
        self.at(name).is_ok_and(|path| path.is_symlink())
    }

    /// Not available, like `id`.
    pub fn link_id(&self, _name: &OsStr) -> io::Result<Option<FileId>> {
        Ok(None)
    }

    /// Not available: callers then have only names to compare.
    pub fn id(&self) -> io::Result<Option<FileId>> {
        Ok(None)
    }

    pub fn names(&self) -> io::Result<Vec<OsString>> {
        fs::read_dir(&self.path)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect()
    }

    fn at(&self, name: &OsStr) -> io::Result<PathBuf> {
        check_plain(name)?;
        Ok(self.path.join(name))
    }
}
