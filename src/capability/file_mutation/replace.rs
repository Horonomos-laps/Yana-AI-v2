//! Keeping the old content, and putting the new content in place whole. Every step is relative
//! to a folder that was opened when the write was checked.

use super::target::Target;
use super::MAX_MUTATION_BYTES;
use crate::capability::bounded_read::read_text;
use crate::capability::dir_handle::Dir;
use crate::capability::error::CapabilityError;
use crate::capability::swap_point::{reached, At};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

/// Used by nothing else, so a clean-up rule can name it safely. No agent write may reach it.
pub(super) const BACKUP_DIR: &str = ".yana-ai/file-mutation-backups";
/// File systems limit a name to 255 bytes; this leaves room for the time stamp.
const MAX_BACKUP_STEM: usize = 150;

pub(super) fn changed_meanwhile(requested: &str) -> CapabilityError {
    CapabilityError::Io {
        detail: format!("'{requested}' changed while it was being written; nothing was replaced"),
    }
}

/// Saves `before` and returns where, relative to the project. Only the owner can read it: the
/// original may have been private.
pub(super) fn write_backup(target: &Target, before: &str) -> Result<String, CapabilityError> {
    let failed = |error: io::Error| CapabilityError::Io {
        detail: format!("back up before write, in {BACKUP_DIR}: {error}"),
    };
    let folder = open_backup_folder(&target.root).map_err(failed)?;
    reached(At::BackupFolderOpen);
    let name = backup_name(&target.relative);
    folder
        .create_new(OsStr::new(&name), 0o600)
        .and_then(|file| write_all(file, before))
        .map_err(failed)?;
    Ok(format!("{BACKUP_DIR}/{name}"))
}

fn open_backup_folder(root: &Dir) -> io::Result<Dir> {
    let mut folder = root.try_clone()?;
    for name in BACKUP_DIR.split('/') {
        folder = folder.create_subdir(OsStr::new(name))?;
    }
    Ok(folder)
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

/// Replaces the file in one step, so a crash leaves the old one or the new one. `before` is what
/// it held when the write was checked (`None`: it did not exist); if that is no longer true, or
/// the folder is no longer where it was, nothing is replaced. The file keeps its permissions.
pub(super) fn replace_file(
    target: &Target,
    before: Option<&str>,
    content: &str,
    requested: &str,
) -> Result<(), CapabilityError> {
    let failed = |error: io::Error| CapabilityError::Io {
        detail: format!("replace '{requested}': {error}"),
    };
    // Not guessable and never an existing file, so a planted link cannot redirect the write.
    let temporary = format!(".yana-mutation-{}.tmp", uuid::Uuid::new_v4());
    let temporary = OsStr::new(&temporary);
    let result = write_temporary(target, temporary, before.is_some(), content)
        .map_err(failed)
        .and_then(|()| {
            reached(At::BeforeReplace);
            if !target.is_in_place() || !still_holds(target, before) {
                return Err(changed_meanwhile(requested));
            }
            target
                .folder
                .rename(temporary, &target.name)
                .map_err(failed)
        });
    if result.is_err() {
        // Fails when the temporary file was never made; the error to report is the first one.
        let _ = target.folder.remove_file(temporary);
    }
    result
}

/// Private until it is complete when it replaces a file that may be private.
fn write_temporary(
    target: &Target,
    temporary: &OsStr,
    replaces: bool,
    content: &str,
) -> io::Result<()> {
    if !replaces {
        return write_all(target.folder.create_new(temporary, 0o666)?, content);
    }
    let permissions = target
        .folder
        .open_file(&target.name)?
        .metadata()?
        .permissions();
    let file = target.folder.create_new(temporary, 0o600)?;
    file.set_permissions(permissions)?;
    write_all(file, content)
}

fn still_holds(target: &Target, before: Option<&str>) -> bool {
    let now = read_text(
        target.folder.open_file(&target.name),
        "",
        MAX_MUTATION_BYTES as u64,
    );
    match (now, before) {
        (Ok(now), Some(before)) => now == before,
        (Err(CapabilityError::NotFound { .. }), None) => true,
        _ => false,
    }
}

fn write_all(mut file: File, content: &str) -> io::Result<()> {
    file.write_all(content.as_bytes())?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::super::target::resolve_for_write;
    use super::*;
    use std::fs;

    #[test]
    fn nothing_is_replaced_when_the_file_is_not_what_was_checked() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "someone else's edit").unwrap();
        let target = resolve_for_write(dir.path(), "a.txt").unwrap();
        for before in [Some("what was shown"), None] {
            let error = replace_file(&target, before, "new", "a.txt").unwrap_err();
            assert!(error.to_string().contains("changed while"), "{error}");
        }
        let now = fs::read_to_string(dir.path().join("a.txt")).unwrap();
        assert_eq!(now, "someone else's edit");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "no leftovers");
    }

    #[test]
    fn a_file_that_vanished_is_not_brought_back() {
        let dir = tempfile::tempdir().unwrap();
        let target = resolve_for_write(dir.path(), "a.txt").unwrap();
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
