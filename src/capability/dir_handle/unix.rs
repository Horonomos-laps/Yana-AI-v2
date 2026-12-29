use super::{check_plain, EntryInfo, FileId};
use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

const FOLDER: libc::c_int = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW;

#[derive(Debug)]
pub(crate) struct Dir {
    file: File,
}

impl Dir {
    /// `path` must already be free of links; a link in its last part is refused.
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(path)?;
        Ok(Self { file })
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            file: self.file.try_clone()?,
        })
    }

    pub fn subdir(&self, name: &OsStr) -> io::Result<Self> {
        Ok(Self {
            file: self.open_at(&plain(name)?, FOLDER, 0)?,
        })
    }

    /// `subdir`, made first when it does not exist.
    pub fn create_subdir(&self, name: &OsStr) -> io::Result<Self> {
        self.make_subdir(name, 0o777)
    }

    /// The same, and one that is made here is for its owner only.
    pub fn create_private_subdir(&self, name: &OsStr) -> io::Result<Self> {
        self.make_subdir(name, 0o700)
    }

    fn make_subdir(&self, name: &OsStr, mode: libc::mode_t) -> io::Result<Self> {
        let text = plain(name)?;
        // SAFETY: the descriptor is open and `text` is a valid C string for the call.
        let made = unsafe { libc::mkdirat(self.file.as_raw_fd(), text.as_ptr(), mode) };
        if made != 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error);
            }
        }
        self.subdir(name)
    }

    /// A regular file, for reading. A link is refused, and a FIFO does not block.
    pub fn open_file(&self, name: &OsStr) -> io::Result<File> {
        self.open_regular(name, libc::O_RDONLY, 0)
    }

    /// A regular file, to read it and to add to its end. Made when it does not exist, for its
    /// owner only.
    pub fn open_private_append(&self, name: &OsStr) -> io::Result<File> {
        self.open_regular(name, libc::O_RDWR | libc::O_APPEND | libc::O_CREAT, 0o600)
    }

    fn open_regular(&self, name: &OsStr, flags: libc::c_int, mode: u32) -> io::Result<File> {
        let flags = flags | libc::O_NOFOLLOW | libc::O_NONBLOCK;
        let file = self.open_at(&plain(name)?, flags, mode)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a regular file",
            ));
        }
        Ok(file)
    }

    /// A file that did not exist, for writing. The process's umask narrows `mode`.
    pub fn create_new(&self, name: &OsStr, mode: u32) -> io::Result<File> {
        let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW;
        self.open_at(&plain(name)?, flags, mode)
    }

    /// Both names are in this folder. An existing `to` is replaced.
    pub fn rename(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        let (from, to) = (plain(from)?, plain(to)?);
        let folder = self.file.as_raw_fd();
        // SAFETY: the descriptor is open and both names are valid C strings for the call.
        check(unsafe { libc::renameat(folder, from.as_ptr(), folder, to.as_ptr()) })
    }

    pub fn remove_file(&self, name: &OsStr) -> io::Result<()> {
        let name = plain(name)?;
        // SAFETY: as in `rename`.
        check(unsafe { libc::unlinkat(self.file.as_raw_fd(), name.as_ptr(), 0) })
    }

    pub fn info(&self, name: &OsStr) -> io::Result<EntryInfo> {
        let stat = self.stat(name)?;
        let kind = stat.st_mode & libc::S_IFMT;
        Ok(EntryInfo {
            is_dir: kind == libc::S_IFDIR,
            is_file: kind == libc::S_IFREG,
            len: u64::try_from(stat.st_size).unwrap_or(0),
        })
    }

    /// Whether `name` is a link. False when it does not exist.
    pub fn is_link(&self, name: &OsStr) -> bool {
        self.stat(name)
            .is_ok_and(|stat| stat.st_mode & libc::S_IFMT == libc::S_IFLNK)
    }

    /// The identity of `name` itself, not of what a link leads to. `None` when it does not exist.
    #[allow(clippy::unnecessary_cast)] // The width of these types differs between systems.
    pub fn link_id(&self, name: &OsStr) -> io::Result<Option<FileId>> {
        match self.stat(name) {
            Ok(stat) => Ok(Some((stat.st_dev as u64, stat.st_ino as u64))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// This folder's identity.
    pub fn id(&self) -> io::Result<Option<FileId>> {
        let metadata = self.file.metadata()?;
        Ok(Some((metadata.dev(), metadata.ino())))
    }

    /// The names in this folder, without `.` and `..`, in no particular order.
    pub fn names(&self) -> io::Result<Vec<OsString>> {
        // A new descriptor, because reading a folder moves the position of the one it uses.
        let stream = Stream::new(self.open_at(c".", FOLDER, 0)?)?;
        let mut names = Vec::new();
        while let Some(name) = stream.next()? {
            if name != "." && name != ".." {
                names.push(name);
            }
        }
        Ok(names)
    }

    fn stat(&self, name: &OsStr) -> io::Result<libc::stat> {
        let name = plain(name)?;
        let mut stat = MaybeUninit::<libc::stat>::zeroed();
        let folder = self.file.as_raw_fd();
        // SAFETY: the pointers are valid for the call, and `stat` may be all zeros.
        unsafe {
            let flags = libc::AT_SYMLINK_NOFOLLOW;
            check(libc::fstatat(
                folder,
                name.as_ptr(),
                stat.as_mut_ptr(),
                flags,
            ))?;
            Ok(stat.assume_init())
        }
    }

    fn open_at(&self, name: &CStr, flags: libc::c_int, mode: u32) -> io::Result<File> {
        let flags = flags | libc::O_CLOEXEC;
        let mode = mode as libc::c_uint;
        // SAFETY: the descriptor is open and `name` is a valid C string for the call.
        let fd = unsafe { libc::openat(self.file.as_raw_fd(), name.as_ptr(), flags, mode) };
        check(fd.min(0))?;
        // SAFETY: `fd` was just opened and nothing else owns it.
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}

fn plain(name: &OsStr) -> io::Result<CString> {
    check_plain(name)?;
    CString::new(name.as_bytes()).map_err(io::Error::from)
}

fn check(result: libc::c_int) -> io::Result<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// An open folder listing, closed when dropped.
struct Stream(*mut libc::DIR);

impl Stream {
    fn new(folder: File) -> io::Result<Self> {
        // SAFETY: the descriptor is open; on success the stream owns it.
        let stream = unsafe { libc::fdopendir(folder.as_raw_fd()) };
        if stream.is_null() {
            return Err(io::Error::last_os_error());
        }
        let _owned_by_stream = folder.into_raw_fd();
        Ok(Self(stream))
    }

    fn next(&self) -> io::Result<Option<OsString>> {
        clear_errno();
        // SAFETY: the stream is open, and the entry is copied before the next call.
        let entry = unsafe { libc::readdir(self.0) };
        if entry.is_null() {
            // The end and a failure look the same except for the error number.
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(0) | None => Ok(None),
                Some(_) => Err(error),
            };
        }
        // SAFETY: `d_name` is a C string inside the entry.
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
        Ok(Some(OsString::from_vec(name.to_bytes().to_vec())))
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: the stream is open and not used again.
        unsafe { libc::closedir(self.0) };
    }
}

fn clear_errno() {
    // SAFETY: both functions return this thread's error number.
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd"))]
    unsafe {
        *libc::__error() = 0;
    }
    #[cfg(target_os = "linux")]
    unsafe {
        *libc::__errno_location() = 0;
    }
}
