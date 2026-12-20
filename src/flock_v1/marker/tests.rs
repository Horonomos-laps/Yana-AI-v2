use super::*;
use std::sync::Barrier;

#[test]
fn a_project_without_an_install_gets_a_marker() {
    let root = tempfile::tempdir().unwrap();
    let marker = root.path().join(PROTOCOL_FILE);
    for _ in 0..2 {
        prepare_locking(root.path()).unwrap();
        assert_eq!(fs::read(&marker).unwrap(), b"flock-v1\n");
        protocol_is_active(root.path()).unwrap();
    }
}

#[test]
fn a_project_that_may_use_other_locks_is_left_alone() {
    for existing in [
        "core/lib/locking.sh",
        ".claude/lib/locking.sh",
        ".codex/lib/locking.sh",
        ".cursor/lib/locking.sh",
        ".claude/state/locks/old.lock",
        ".claude/state/locking-maintenance",
    ] {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join(existing)).unwrap();
        prepare_locking(root.path()).unwrap();
        assert!(!root.path().join(PROTOCOL_FILE).exists(), "{existing}");
    }
}

#[test]
fn a_project_with_its_own_hooks_and_an_empty_lock_directory_gets_a_marker() {
    let root = tempfile::tempdir().unwrap();
    for dir in [".claude/hooks", ".codex/hooks", "core/hooks", LOCK_ROOT] {
        fs::create_dir_all(root.path().join(dir)).unwrap();
    }
    prepare_locking(root.path()).unwrap();
    assert!(root.path().join(PROTOCOL_FILE).is_file());
}

#[test]
fn an_existing_marker_is_never_rewritten() {
    let root = tempfile::tempdir().unwrap();
    let marker = root.path().join(PROTOCOL_FILE);
    fs::create_dir_all(marker.parent().unwrap()).unwrap();
    for contents in [b"mkdir-v1\n".as_slice(), b"", b"\xff\r\n"] {
        fs::write(&marker, contents).unwrap();
        prepare_locking(root.path()).unwrap();
        let error = protocol_is_active(root.path()).unwrap_err().to_string();
        assert!(error.contains(&marker.display().to_string()), "{error}");
        assert!(
            error.contains("has other content and was left as it was"),
            "{error}"
        );
        assert_eq!(fs::read(&marker).unwrap(), contents);
    }
}

#[test]
fn concurrent_callers_all_see_a_whole_marker() {
    let root = tempfile::tempdir().unwrap();
    let barrier = Barrier::new(16);
    std::thread::scope(|scope| {
        for _ in 0..16 {
            scope.spawn(|| {
                barrier.wait();
                prepare_locking(root.path()).unwrap();
                assert_eq!(
                    fs::read(root.path().join(PROTOCOL_FILE)).unwrap(),
                    b"flock-v1\n"
                );
                protocol_is_active(root.path()).unwrap();
            });
        }
    });
    assert_eq!(
        fs::read_dir(root.path().join(".claude/state"))
            .unwrap()
            .count(),
        1
    );
}

#[cfg(unix)]
#[test]
fn symlinked_marker_parents_are_left_alone() {
    use std::os::unix::fs::symlink;

    for relative in [".claude", ".claude/state"] {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let link = root.path().join(relative);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(outside.path(), &link).unwrap();
        prepare_locking(root.path()).unwrap();
        assert!(!root.path().join(PROTOCOL_FILE).exists(), "{relative}");
        assert!(
            fs::read_dir(outside.path()).unwrap().next().is_none(),
            "{relative}"
        );
    }
}

#[cfg(unix)]
#[test]
fn an_unreadable_lock_directory_prevents_marker_creation() {
    use std::os::unix::fs::PermissionsExt;

    if unsafe { libc::geteuid() } == 0 {
        return; // Root can read a directory with mode 000.
    }
    let root = tempfile::tempdir().unwrap();
    let locks = root.path().join(LOCK_ROOT);
    fs::create_dir_all(&locks).unwrap();
    let permissions = fs::metadata(&locks).unwrap().permissions();
    fs::set_permissions(&locks, fs::Permissions::from_mode(0o000)).unwrap();
    let unreadable = fs::read_dir(&locks);
    let prepared = prepare_locking(root.path());
    fs::set_permissions(&locks, permissions).unwrap();
    assert_eq!(unreadable.unwrap_err().kind(), ErrorKind::PermissionDenied);
    prepared.unwrap();
    assert!(!root.path().join(PROTOCOL_FILE).exists());
}

#[test]
fn maintenance_takes_precedence_over_a_missing_marker() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(MAINTENANCE_FILE);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"maintenance").unwrap();
    prepare_locking(root.path()).unwrap();
    assert_eq!(
        protocol_is_active(root.path()).unwrap_err().to_string(),
        format!("locking maintenance in progress at {}", path.display())
    );
    assert!(!root.path().join(PROTOCOL_FILE).exists());
}
