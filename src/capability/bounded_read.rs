//! Reading one file without surprises: regular files only, never more than a limit, one handle.

use super::error::CapabilityError;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::path::Path;

/// Opening a FIFO must not block, and a device has no meaningful content.
pub(super) fn open_regular(path: &Path) -> io::Result<File> {
    // Windows cannot open a directory as a file and reports that as a permission problem.
    if path.is_dir() {
        return Err(not_regular());
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(not_regular());
    }
    Ok(file)
}

fn not_regular() -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, "not a regular file")
}

/// The whole text of a file that was just opened, at most `limit` bytes even if the file grows
/// while it is read.
/// `requested` is the name used in errors.
pub(super) fn read_text(
    opened: io::Result<File>,
    requested: &str,
    limit: u64,
) -> Result<String, CapabilityError> {
    let io_error = |error: io::Error| match error.kind() {
        ErrorKind::NotFound => CapabilityError::NotFound {
            requested: requested.to_string(),
        },
        ErrorKind::InvalidInput => CapabilityError::NotAFile {
            requested: requested.to_string(),
        },
        _ => CapabilityError::Io {
            detail: format!("read '{requested}': {error}"),
        },
    };
    let file = opened.map_err(io_error)?;
    let size = file.metadata().map_err(io_error)?.len();
    let mut bytes = Vec::new();
    if size <= limit {
        file.take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
    }
    let bytes_seen = size.max(bytes.len() as u64);
    if bytes_seen > limit {
        return Err(CapabilityError::TooLarge {
            bytes: bytes_seen,
            limit,
        });
    }
    String::from_utf8(bytes).map_err(|_| CapabilityError::InvalidUtf8 {
        requested: requested.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn the_limit_is_exact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        fs::write(&path, "12345").unwrap();
        assert_eq!(read_text(open_regular(&path), "a", 5).unwrap(), "12345");
        assert_eq!(
            read_text(open_regular(&path), "a", 4),
            Err(CapabilityError::TooLarge { bytes: 5, limit: 4 })
        );
    }

    #[test]
    fn missing_binary_and_directory_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("bin"), [0xff, 0xfe]).unwrap();
        let read =
            |name: &str| read_text(open_regular(&dir.path().join(name)), name, 10).unwrap_err();
        assert!(matches!(read("nope"), CapabilityError::NotFound { .. }));
        assert!(matches!(read("bin"), CapabilityError::InvalidUtf8 { .. }));
        assert!(matches!(read(""), CapabilityError::NotAFile { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_is_refused_without_blocking() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipe");
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(matches!(
            read_text(open_regular(&path), "pipe", 10),
            Err(CapabilityError::NotAFile { .. })
        ));
    }
}
