//! Keeping the old content, and putting the new content in place whole.

use crate::capability::error::CapabilityError;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::Path;

/// Used by nothing else, so a clean-up rule can name it safely.
const BACKUP_DIR: &str = ".yana-ai/file-mutation-backups";
/// File systems limit a name to 255 bytes; this leaves room for the time stamp.
const MAX_BACKUP_STEM: usize = 150;

pub(super) fn changed_meanwhile(requested: &str) -> CapabilityError {
    CapabilityError::Io {
        detail: format!("'{requested}' changed while it was being written; nothing was replaced"),
    }
}

/// Saves `before` and returns where, relative to the project. Only the owner can read it: the
/// original may have been private.
pub(super) fn write_backup(
    root: &Path,
    target: &Path,
    before: &str,
) -> Result<String, CapabilityError> {
    let failed = |detail: String| CapabilityError::Io {
        detail: format!("back up before write: {detail}"),
    };
    let directory = root.join(BACKUP_DIR);
    fs::create_dir_all(&directory).map_err(|error| failed(error.to_string()))?;
    let inside = directory
        .canonicalize()
        .is_ok_and(|real| real.starts_with(root));
    if !inside {
        return Err(failed(format!("{BACKUP_DIR} leads out of the project")));
    }
    let name = backup_name(target.strip_prefix(root).unwrap_or(target));
    write_new(&directory.join(&name), before, 0o600).map_err(|error| failed(error.to_string()))?;
    Ok(format!("{BACKUP_DIR}/{name}"))
}

fn backup_name(relative: &Path) -> String {
    let stem = relative.to_string_lossy().replace(['/', '\\'], "__");
    // The end of a long path is the telling part.
    let start = stem
        .char_indices()
        .map(|(at, _)| at)
        .find(|at| stem.len() - at <= MAX_BACKUP_STEM)
        .unwrap_or(0);
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.fZ");
    format!("{}.{stamp}.bak", &stem[start..])
}

/// Replaces `target` in one step, so a crash leaves the old file or the new one. `before` is what
/// the file held when the write was checked (`None`: it did not exist); if that is no longer true
/// nothing is replaced. The file keeps its permissions.
pub(super) fn replace_file(
    target: &Path,
    before: Option<&str>,
    content: &str,
    requested: &str,
) -> Result<(), CapabilityError> {
    let failed = |error: io::Error| CapabilityError::Io {
        detail: format!("replace '{requested}': {error}"),
    };
    // Not guessable and never an existing file, so a planted link cannot redirect the write.
    let temporary = target.with_file_name(format!(".yana-mutation-{}.tmp", uuid::Uuid::new_v4()));
    let result = write_temporary(&temporary, target, before.is_some(), content)
        .map_err(failed)
        .and_then(|()| {
            if !still_holds(target, before) {
                return Err(changed_meanwhile(requested));
            }
            fs::rename(&temporary, target).map_err(failed)
        });
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Private until it is complete when it replaces a file that may be private.
fn write_temporary(
    temporary: &Path,
    target: &Path,
    replaces: bool,
    content: &str,
) -> io::Result<()> {
    if !replaces {
        return write_new(temporary, content, 0o666);
    }
    let permissions = fs::metadata(target)?.permissions();
    write_new(temporary, content, 0o600)?;
    fs::set_permissions(temporary, permissions)
}

fn still_holds(target: &Path, before: Option<&str>) -> bool {
    match (fs::symlink_metadata(target), before) {
        (Ok(metadata), Some(before)) => {
            metadata.is_file() && fs::read(target).is_ok_and(|now| now == before.as_bytes())
        }
        (Err(error), None) => error.kind() == ErrorKind::NotFound,
        _ => false,
    }
}

/// `mode` applies on Unix only, and the process's umask still narrows it.
#[cfg_attr(not(unix), allow(unused_variables))]
fn write_new(path: &Path, content: &str, mode: u32) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    let mut file = options.open(path)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_replaced_when_the_file_is_not_what_was_checked() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("a.txt");
        fs::write(&target, "someone else's edit").unwrap();
        for before in [Some("what was shown"), None] {
            let error = replace_file(&target, before, "new", "a.txt").unwrap_err();
            assert!(error.to_string().contains("changed while"), "{error}");
        }
        assert_eq!(fs::read_to_string(&target).unwrap(), "someone else's edit");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "no leftovers");
    }

    #[test]
    fn a_file_that_vanished_is_not_brought_back() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("a.txt");
        assert!(replace_file(&target, Some("old"), "new", "a.txt").is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_backup_of_a_very_long_path_still_gets_a_valid_name() {
        let long = format!("{}/é{}.txt", "d".repeat(200), "x".repeat(140));
        let name = backup_name(Path::new(&long));
        assert!(name.len() < 200 && name.contains(".txt."), "{name}");
    }
}
