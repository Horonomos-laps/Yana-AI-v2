use super::*;
use std::fs;
use std::path::PathBuf;

fn tmp_repo(tag: &str) -> PathBuf {
    let root =
        std::env::temp_dir().join(format!("yana-file-mutation-{tag}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn propose_create_on_new_file_has_no_before() {
    let root = tmp_repo("propose-create");
    let diff = propose_file_write(&root, "new.txt", FileMutationKind::Create, "hello\n").unwrap();
    assert!(!diff.existed_before);
    assert!(diff.before_sha256.is_none());
    assert_eq!(diff.after_bytes, 6);
    assert!(
        !root.join("new.txt").exists(),
        "propose must not touch the filesystem"
    );
    fs::remove_dir_all(root).ok();
}

#[test]
fn propose_create_rejects_existing_target() {
    let root = tmp_repo("propose-create-conflict");
    fs::write(root.join("exists.txt"), "old").unwrap();
    let result = propose_file_write(&root, "exists.txt", FileMutationKind::Create, "new");
    assert!(result.is_err());
    fs::remove_dir_all(root).ok();
}

#[test]
fn propose_overwrite_requires_existing_target() {
    let root = tmp_repo("propose-overwrite-missing");
    let result = propose_file_write(&root, "missing.txt", FileMutationKind::Overwrite, "new");
    assert!(matches!(result, Err(CapabilityError::NotFound { .. })));
    fs::remove_dir_all(root).ok();
}

#[test]
fn propose_overwrite_computes_a_real_diff() {
    let root = tmp_repo("propose-overwrite-diff");
    fs::write(root.join("f.txt"), "line1\nline2\nline3\n").unwrap();
    let diff = propose_file_write(
        &root,
        "f.txt",
        FileMutationKind::Overwrite,
        "line1\nCHANGED\nline3\n",
    )
    .unwrap();
    assert!(diff.existed_before);
    assert!(diff.unified_diff.contains("- line2"));
    assert!(diff.unified_diff.contains("+ CHANGED"));
    assert!(diff.unified_diff.contains("  line1"));
    assert!(diff.unified_diff.contains("  line3"));
    fs::remove_dir_all(root).ok();
}

#[test]
fn apply_create_writes_the_exact_content_and_produces_evidence() {
    let root = tmp_repo("apply-create");
    let outcome = apply_file_write(
        &root,
        "a.txt",
        FileMutationKind::Create,
        "hello world\n",
        Some("sess-1".into()),
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "hello world\n"
    );
    assert!(outcome.backup_path.is_none());
    assert_eq!(outcome.evidence.byte_count, Some(12));
    assert_eq!(outcome.evidence.session_id.as_deref(), Some("sess-1"));
    fs::remove_dir_all(root).ok();
}

#[test]
fn apply_overwrite_backs_up_the_original_before_replacing_it() {
    let root = tmp_repo("apply-overwrite-backup");
    fs::write(root.join("b.txt"), "original\n").unwrap();
    let outcome = apply_file_write(
        &root,
        "b.txt",
        FileMutationKind::Overwrite,
        "replaced\n",
        None,
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(root.join("b.txt")).unwrap(),
        "replaced\n"
    );
    let backup_rel = outcome
        .backup_path
        .expect("overwrite must produce a backup");
    assert_eq!(
        fs::read_to_string(root.join(&backup_rel)).unwrap(),
        "original\n"
    );
    fs::remove_dir_all(root).ok();
}

#[test]
fn apply_rejects_content_over_the_size_cap() {
    let root = tmp_repo("apply-too-large");
    let huge = "x".repeat(MAX_MUTATION_BYTES + 1);
    let result = apply_file_write(&root, "huge.txt", FileMutationKind::Create, &huge, None);
    assert!(matches!(result, Err(CapabilityError::TooLarge { .. })));
    assert!(!root.join("huge.txt").exists());
    fs::remove_dir_all(root).ok();
}

#[test]
fn resolve_for_write_rejects_path_escape_via_parent_traversal() {
    let root = tmp_repo("escape-parent");
    let result = propose_file_write(&root, "../../etc/passwd", FileMutationKind::Create, "x");
    assert!(
        result.is_err(),
        "must reject a parent that resolves outside root"
    );
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[test]
fn resolve_for_write_refuses_to_write_through_a_symlink() {
    use std::os::unix::fs::symlink;
    let root = tmp_repo("escape-symlink");
    let outside = std::env::temp_dir().join(format!("yana-outside-{}", uuid::Uuid::new_v4()));
    fs::write(&outside, "outside content").unwrap();
    let link = root.join("link.txt");
    symlink(&outside, &link).unwrap();
    let result = propose_file_write(&root, "link.txt", FileMutationKind::Overwrite, "pwned");
    assert!(
        result.is_err(),
        "must refuse a symlink target, not follow it"
    );
    assert_eq!(
        fs::read_to_string(&outside).unwrap(),
        "outside content",
        "the symlink target must be untouched"
    );
    fs::remove_dir_all(root).ok();
    fs::remove_file(outside).ok();
}

#[test]
fn a_file_that_is_too_large_to_show_is_not_replaced() {
    let root = tmp_repo("before-too-large");
    fs::write(root.join("big"), "x".repeat(MAX_MUTATION_BYTES + 1)).unwrap();
    let result = apply_file_write(&root, "big", FileMutationKind::Overwrite, "small", None);
    assert!(matches!(result, Err(CapabilityError::TooLarge { .. })));
    fs::remove_dir_all(root).ok();
}

#[test]
fn an_edit_worked_out_from_older_content_is_refused() {
    let root = tmp_repo("stale-edit");
    fs::write(root.join("a"), "now").unwrap();
    let error = apply_edit_of(&root, "a", "earlier", "new", None).unwrap_err();
    assert!(error.to_string().contains("changed while"), "{error}");
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "now");
    fs::remove_dir_all(root).ok();
}

#[test]
fn a_directory_is_neither_created_over_nor_overwritten() {
    let root = tmp_repo("directory");
    fs::create_dir(root.join("d")).unwrap();
    for kind in [FileMutationKind::Create, FileMutationKind::Overwrite] {
        assert!(apply_file_write(&root, "d", kind, "x", None).is_err());
    }
    assert!(root.join("d").is_dir());
    fs::remove_dir_all(root).ok();
}

#[test]
fn a_write_leaves_no_temporary_file() {
    let root = tmp_repo("leftovers");
    apply_file_write(&root, "a.txt", FileMutationKind::Create, "x", None).unwrap();
    let names: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["a.txt"]);
    fs::remove_dir_all(root).ok();
}

#[test]
fn a_name_a_person_cannot_read_correctly_is_refused() {
    let root = tmp_repo("odd-names");
    for name in ["a\u{202E}txt.sh", "a\nb", "a\u{200B}.rs"] {
        assert!(
            propose_file_write(&root, name, FileMutationKind::Create, "x").is_err(),
            "{name:?}"
        );
    }
    assert!(propose_file_write(&root, "ghi chú.md", FileMutationKind::Create, "x").is_ok());
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[test]
fn an_overwrite_keeps_the_permissions_and_the_backup_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let root = tmp_repo("permissions");
    let script = root.join("run.sh");
    fs::write(&script, "old").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o750)).unwrap();
    let outcome =
        apply_file_write(&root, "run.sh", FileMutationKind::Overwrite, "new", None).unwrap();
    assert_eq!(mode(&script), 0o750);
    assert_eq!(mode(&root.join(outcome.backup_path.unwrap())), 0o600);
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[test]
fn a_backup_folder_that_leads_out_of_the_project_stops_the_write() {
    let root = tmp_repo("backup-link");
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.join(".yana-ai")).unwrap();
    fs::write(root.join("a"), "old").unwrap();
    assert!(apply_file_write(&root, "a", FileMutationKind::Overwrite, "new", None).is_err());
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "old");
    fs::remove_dir_all(root).ok();
}
