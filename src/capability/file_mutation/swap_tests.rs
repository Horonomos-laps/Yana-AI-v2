//! A folder is swapped for a link to somewhere outside, exactly between the check and the write.
//! The outside folder must stay as it was.

use super::*;
use crate::capability::file_patch::apply_file_patch;
use crate::capability::patch::FileEdit;
use crate::capability::swap_point::{run_at, At};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

struct Fixture {
    base: tempfile::TempDir,
    root: PathBuf,
}

/// `outside` holds what the project's folder holds, so that nothing but the swap itself can be
/// the reason for a refusal.
fn fixture() -> Fixture {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("project");
    for folder in ["project/docs", "project/.yana-ai", "outside"] {
        fs::create_dir_all(base.path().join(folder)).unwrap();
    }
    for file in ["project/docs/a.txt", "outside/a.txt"] {
        fs::write(base.path().join(file), "old").unwrap();
    }
    Fixture { base, root }
}

impl Fixture {
    /// Moves `folder` of the project away and puts a link to `outside` in its place.
    fn swap_at(&self, at: At, folder: &str) {
        let folder = self.root.join(folder);
        let outside = self.base.path().join("outside");
        run_at(at, move || {
            fs::rename(&folder, folder.with_extension("moved")).unwrap();
            symlink(outside, &folder).unwrap();
        });
    }

    fn assert_outside_untouched(&self) {
        let outside = self.base.path().join("outside");
        let names: Vec<_> = fs::read_dir(&outside)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["a.txt"]);
        assert_eq!(fs::read_to_string(outside.join("a.txt")).unwrap(), "old");
    }

    fn assert_swapped(&self, folder: &str) {
        assert!(self.root.join(folder).is_symlink(), "the hook ran");
    }
}

#[test]
fn a_new_file_does_not_follow_a_swapped_folder() {
    for at in [At::WriteChecked, At::BeforeReplace] {
        let fx = fixture();
        fx.swap_at(at, "docs");
        let result = apply_file_write(
            &fx.root,
            "docs/new.txt",
            FileMutationKind::Create,
            "x",
            None,
        );
        let error = result.unwrap_err().to_string();
        assert!(error.contains("changed while"), "{at:?}: {error}");
        fx.assert_swapped("docs");
        fx.assert_outside_untouched();
        let left = fs::read_dir(fx.root.join("docs.moved")).unwrap().count();
        assert_eq!(left, 1, "{at:?}: no temporary file is left");
    }
}

#[test]
fn an_overwrite_or_a_patch_does_not_follow_a_swapped_folder() {
    let edit = FileEdit {
        old: "old".into(),
        new: "new".into(),
        replace_all: false,
    };
    for at in [At::WriteChecked, At::BackupFolderOpen, At::BeforeReplace] {
        for patch in [false, true] {
            let fx = fixture();
            fx.swap_at(at, "docs");
            let refused = if patch {
                apply_file_patch(&fx.root, "docs/a.txt", std::slice::from_ref(&edit), None).is_err()
            } else {
                let kind = FileMutationKind::Overwrite;
                apply_file_write(&fx.root, "docs/a.txt", kind, "new", None).is_err()
            };
            assert!(refused, "{at:?}");
            fx.assert_swapped("docs");
            fx.assert_outside_untouched();
            let kept = fs::read_to_string(fx.root.join("docs.moved/a.txt")).unwrap();
            assert_eq!(kept, "old", "{at:?}");
        }
    }
}

#[test]
fn a_backup_does_not_follow_a_swapped_folder() {
    let write = |fx: &Fixture| {
        let kind = FileMutationKind::Overwrite;
        apply_file_write(&fx.root, "docs/a.txt", kind, "new", None)
    };
    let before = fixture();
    before.swap_at(At::WriteChecked, ".yana-ai");
    assert!(write(&before).is_err(), "no backup, no write");
    before.assert_swapped(".yana-ai");
    before.assert_outside_untouched();
    let text = fs::read_to_string(before.root.join("docs/a.txt")).unwrap();
    assert_eq!(text, "old");

    let opened = fixture();
    opened.swap_at(At::BackupFolderOpen, ".yana-ai/file-mutation-backups");
    write(&opened).unwrap();
    opened.assert_swapped(".yana-ai/file-mutation-backups");
    opened.assert_outside_untouched();
    let moved = opened.root.join(".yana-ai/file-mutation-backups.moved");
    assert_eq!(fs::read_dir(moved).unwrap().count(), 1, "kept inside");
}

#[test]
fn a_write_does_not_go_through_a_link_even_inside_the_project() {
    let fx = fixture();
    symlink("docs", fx.root.join("alias")).unwrap();
    let error = apply_file_write(
        &fx.root,
        "alias/new.txt",
        FileMutationKind::Create,
        "x",
        None,
    )
    .unwrap_err();
    assert!(error.to_string().contains("link"), "{error}");
    assert!(!fx.root.join("docs/new.txt").exists());
}
