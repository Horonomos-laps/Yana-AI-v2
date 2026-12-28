//! A protected file under another name: look-alike letters, or a second link to it.

use super::protected::by_name;
use super::protected_tests::{untouched, workspace};
use super::*;

/// Some file systems (APFS) open `leases.json` for each of these names.
#[test]
fn look_alike_letters_do_not_reach_a_protected_file() {
    let (_keep, root) = workspace();
    std::fs::create_dir_all(root.join(".claude")).unwrap();
    std::fs::create_dir_all(root.join("core/config")).unwrap();
    std::fs::write(root.join(".claude/settings.json"), "{}").unwrap();
    std::fs::write(root.join("core/config/core-lock.json"), "{}").unwrap();
    for path in [
        ".yana-ai/lea\u{17F}es.json",
        ".yana-ai/web-\u{17F}earch.json",
        ".yana-ai/mcp-\u{17F}ervers.json",
        ".claude/\u{17F}ettings.json",
        ".claude/\u{17F}ettings.local.json",
        "core/con\u{FB01}g/core-lock.json",
        "core/config/core-loc\u{212A}.json",
    ] {
        for kind in [FileMutationKind::Overwrite, FileMutationKind::Create] {
            let outcome = apply_file_write(&root, path, kind, "x", None);
            assert!(outcome.is_err(), "{path:?} {kind:?}");
        }
    }
    untouched(&root);
    for (path, text) in [
        (".claude/settings.json", "{}"),
        ("core/config/core-lock.json", "{}"),
    ] {
        assert_eq!(
            std::fs::read_to_string(root.join(path)).unwrap(),
            text,
            "{path}"
        );
    }
    assert!(!root.join(".claude/settings.local.json").exists());
}

#[test]
fn names_that_fold_to_a_protected_one_are_refused_on_every_file_system() {
    for path in [
        ".yana-ai/lea\u{17F}es.json",
        ".claude/hook\u{17F}/guard.sh",
        "core/con\u{FB01}g/core-lock.json",
        "a/.G\u{49}T/config",
        ".yana-ai/file-mutation-backup\u{17F}/a.bak",
        // Not known to equal anything, but in a folder where it must not matter.
        ".yana-ai/lea\u{455}es.json",
    ] {
        assert!(by_name(Path::new(path)), "{path:?}");
    }
}

#[test]
fn ordinary_names_with_other_letters_keep_working() {
    let (_keep, root) = workspace();
    std::fs::create_dir_all(root.join("tài liệu/cấu hình")).unwrap();
    std::fs::create_dir_all(root.join(".claude/agents")).unwrap();
    for path in [
        "ghi chú.md",
        "docs/đọc trước.txt",
        "tài liệu/cấu hình/日本語.md",
        ".claude/agents/trợ lý.md",
    ] {
        apply_file_write(&root, path, FileMutationKind::Create, "x", None).unwrap();
        assert_eq!(std::fs::read_to_string(root.join(path)).unwrap(), "x");
    }
}

#[test]
fn backups_cannot_be_changed_or_planted() {
    let (_keep, root) = workspace();
    std::fs::write(root.join("a"), "old").unwrap();
    let outcome = apply_file_write(&root, "a", FileMutationKind::Overwrite, "new", None).unwrap();
    let backup = outcome.backup_path.unwrap();
    assert!(apply_file_write(&root, &backup, FileMutationKind::Overwrite, "x", None).is_err());
    let planted = ".yana-ai/file-mutation-backups/planted.bak";
    assert!(apply_file_write(&root, planted, FileMutationKind::Create, "x", None).is_err());
    assert_eq!(std::fs::read_to_string(root.join(backup)).unwrap(), "old");
}

/// Another name for the same file, which no comparison of names could notice.
#[cfg(unix)]
#[test]
fn a_protected_file_is_recognised_by_identity() {
    let (_keep, root) = workspace();
    std::fs::hard_link(
        root.join(".yana-ai/leases.json"),
        root.join("docs/plain.json"),
    )
    .unwrap();
    let outcome = apply_file_write(
        &root,
        "docs/plain.json",
        FileMutationKind::Overwrite,
        "x",
        None,
    );
    let error = outcome.unwrap_err().to_string();
    assert!(error.contains("protected configuration file"), "{error}");
    untouched(&root);
}
