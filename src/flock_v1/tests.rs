use super::*;
use std::os::unix::fs::MetadataExt;

fn active_root() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join(".claude/state")).unwrap();
    std::fs::write(root.path().join(PROTOCOL_FILE), PROTOCOL_VERSION).unwrap();
    root
}

#[test]
fn canonical_keys_are_lexical_and_escape_safe() {
    assert_eq!(
        canonical_identity("key:state/a/../token-budget.json", Path::new("/unused")).unwrap(),
        "key/state/token-budget.json"
    );
    assert!(canonical_identity("key:../../escape", Path::new("/unused")).is_err());
}

#[test]
fn relative_and_absolute_paths_share_identity() {
    let root = Path::new("/tmp/yana-flock-root");
    assert_eq!(
        canonical_identity("core/memory/L2_session/token-budget.json", root).unwrap(),
        canonical_identity(
            "/tmp/yana-flock-root/core/memory/L2_session/token-budget.json",
            root
        )
        .unwrap()
    );
    assert!(canonical_identity("../outside", root).is_err());
}

#[test]
fn unicode_hashes_utf8_bytes_deterministically() {
    let identity = canonical_identity("key:state/nhật-ký.json", Path::new("/unused")).unwrap();
    assert_eq!(lock_name(&identity), lock_name(&identity));
    assert_ne!(lock_name(&identity), lock_name("key/state/nhat-ky.json"));
    assert_ne!(
        lock_name(&canonical_identity("key:a/b_c", Path::new("/unused")).unwrap()),
        lock_name(&canonical_identity("key:a_b/c", Path::new("/unused")).unwrap())
    );
}

#[test]
fn lock_file_inode_is_stable() {
    let root = active_root();
    let identity = canonical_identity("key:state/stable.json", root.path()).unwrap();
    with_lock(&identity, root.path(), Duration::from_secs(1), || ()).unwrap();
    let inode_before = std::fs::metadata(lock_path(root.path(), &identity))
        .unwrap()
        .ino();
    with_lock(&identity, root.path(), Duration::from_secs(1), || ()).unwrap();
    let inode_after = std::fs::metadata(lock_path(root.path(), &identity))
        .unwrap()
        .ino();
    assert_eq!(inode_before, inode_after);
}

#[test]
fn directory_lock_path_fails_loud() {
    let root = active_root();
    let identity = canonical_identity("key:state/directory.json", root.path()).unwrap();
    std::fs::create_dir_all(lock_path(root.path(), &identity)).unwrap();
    assert!(acquire(&identity, root.path(), Duration::ZERO).is_err());
}

#[test]
fn symlinked_lock_root_fails_loud() {
    use std::os::unix::fs::symlink;

    let root = active_root();
    let outside = tempfile::tempdir().unwrap();
    symlink(outside.path(), root.path().join(".claude/state/locks")).unwrap();
    let identity = canonical_identity("key:state/symlink.json", root.path()).unwrap();
    assert!(acquire(&identity, root.path(), Duration::ZERO).is_err());
    assert!(std::fs::read_dir(outside.path()).unwrap().next().is_none());
}
