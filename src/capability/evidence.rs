//! Descriptive metadata attached to a tool result: what a capability call really touched.
//!
//! Named `ToolEvidence` because `crate::evidence` owns the stronger guarantee (signed receipts).
//! This is not a signature. Every field is a freshly observed value or `None`, never a
//! placeholder for something that was not collected.

use super::error::CapabilityError;
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::path::Path;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ToolEvidence {
    pub canonical_path: Option<String>,
    pub byte_count: Option<u64>,
    pub sha256: Option<String>,
    /// RFC 3339 UTC timestamp, when the filesystem provides one.
    pub modified_at: Option<String>,
    pub session_id: Option<String>,
    /// Generated fresh for this call, never reused.
    pub request_id: String,
}

impl ToolEvidence {
    /// For capabilities with no single backing file (git status, host summary).
    pub fn without_file(session_id: Option<String>) -> Self {
        Self {
            canonical_path: None,
            byte_count: None,
            sha256: None,
            modified_at: None,
            session_id,
            request_id: uuid::Uuid::new_v4().to_string(),
        }
    }

    /// Path, size, hash and modification time of one regular file, all taken from the same open
    /// file. An error if any of the first three cannot be observed.
    pub fn for_file(path: &Path, session_id: Option<String>) -> Result<Self, CapabilityError> {
        let canonical = path
            .canonicalize()
            .map_err(|error| io_error("canonicalize", path, error))?;
        let mut file =
            open_regular(&canonical).map_err(|error| io_error("open", &canonical, error))?;
        let (byte_count, sha256) =
            hash(&mut file).map_err(|error| io_error("read", &canonical, error))?;
        let modified = file.metadata().and_then(|metadata| metadata.modified());
        Ok(Self {
            canonical_path: Some(canonical.to_string_lossy().into_owned()),
            byte_count: Some(byte_count),
            sha256: Some(sha256),
            modified_at: modified.ok().and_then(rfc3339_seconds),
            ..Self::without_file(session_id)
        })
    }
}

fn io_error(action: &str, path: &Path, error: io::Error) -> CapabilityError {
    CapabilityError::Io {
        detail: format!("evidence: {action} {}: {error}", path.display()),
    }
}

/// Opening a FIFO must not block, and a device has no meaningful content to hash.
fn open_regular(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    Ok(file)
}

fn hash(file: &mut File) -> io::Result<(u64, String)> {
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 16 * 1024];
    let mut total = 0u64;
    loop {
        let count = match file.read(&mut buffer) {
            Ok(0) => return Ok((total, format!("{:x}", hasher.finalize()))),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hasher.update(&buffer[..count]);
        total += count as u64;
    }
}

fn rfc3339_seconds(time: SystemTime) -> Option<String> {
    let since_epoch = time.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    let seconds = i64::try_from(since_epoch.as_secs()).ok()?;
    chrono::DateTime::from_timestamp(seconds, 0).map(|time| time.to_rfc3339())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_file_gets_its_real_hash_size_and_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "hello").unwrap();
        let evidence = ToolEvidence::for_file(&file, Some("sess-1".into())).unwrap();
        assert_eq!(evidence.byte_count, Some(5));
        assert_eq!(
            evidence.sha256.as_deref(),
            Some("2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824")
        );
        assert_eq!(evidence.session_id.as_deref(), Some("sess-1"));
        assert!(evidence.canonical_path.unwrap().ends_with("a.txt"));
        assert!(evidence.modified_at.unwrap().ends_with("+00:00"));
        assert!(!evidence.request_id.is_empty());
    }

    #[test]
    fn a_file_larger_than_one_read_is_hashed_whole() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("big");
        let bytes = vec![7u8; 100_000];
        fs::write(&file, &bytes).unwrap();
        let evidence = ToolEvidence::for_file(&file, None).unwrap();
        assert_eq!(evidence.byte_count, Some(100_000));
        assert_eq!(
            evidence.sha256,
            Some(format!("{:x}", Sha256::digest(&bytes)))
        );
    }

    #[test]
    fn without_a_file_the_file_fields_stay_empty() {
        let evidence = ToolEvidence::without_file(None);
        assert!(evidence.canonical_path.is_none() && evidence.byte_count.is_none());
        assert!(evidence.sha256.is_none() && evidence.modified_at.is_none());
        assert!(!evidence.request_id.is_empty());
    }

    #[test]
    fn a_missing_file_or_a_directory_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(ToolEvidence::for_file(&dir.path().join("nope"), None).is_err());
        assert!(ToolEvidence::for_file(dir.path(), None).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_is_refused_without_blocking() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipe");
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(ToolEvidence::for_file(&path, None).is_err());
    }

    #[test]
    fn two_calls_get_distinct_request_ids() {
        let ids = [(), ()].map(|()| ToolEvidence::without_file(None).request_id);
        assert_ne!(ids[0], ids[1]);
    }
}
