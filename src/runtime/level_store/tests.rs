use super::*;

#[test]
fn round_trips_per_workspace_and_refuses_unreadable_records() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repo");
    let other = temp.path().join("other");
    fs::create_dir(&repo).unwrap();
    fs::create_dir(&other).unwrap();
    let store = LevelStore::in_trust_store(&temp.path().join("trust")).unwrap();
    assert!(store.read(&repo).unwrap().is_none());
    let timestamp = DateTime::UNIX_EPOCH;
    for level in [ControlLevel::Sandboxed, ControlLevel::Strict] {
        store.write(&repo, level, "person", timestamp).unwrap();
        let loaded = store.read(&repo).unwrap().unwrap();
        assert_eq!(loaded.level, level);
        assert_eq!(loaded.set_at, timestamp);
    }
    assert!(store.read(&other).unwrap().is_none());
    let path = store.path(&repo).unwrap();
    for bad in [
        String::new(),
        "{}".into(),
        "x".repeat(MAX_RECORD_BYTES as usize + 1),
    ] {
        fs::write(&path, bad).unwrap();
        assert!(store.read(&repo).is_err());
    }
    assert!(store
        .write(&repo, ControlLevel::Strict, "not\nallowed", timestamp)
        .is_err());
}

#[cfg(unix)]
#[test]
fn refuses_a_store_inside_the_workspace_and_a_symlinked_record() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir(&repo).unwrap();
    let unsafe_store = LevelStore::in_trust_store(&repo.join("trust")).unwrap();
    assert!(unsafe_store
        .write(
            &repo,
            ControlLevel::Sandboxed,
            "person",
            DateTime::UNIX_EPOCH
        )
        .is_err());
    let store = LevelStore::in_trust_store(&temp.path().join("trust")).unwrap();
    store
        .write(
            &repo,
            ControlLevel::Sandboxed,
            "person",
            DateTime::UNIX_EPOCH,
        )
        .unwrap();
    let path = store.path(&repo).unwrap();
    let elsewhere = repo.join("link-target");
    fs::rename(&path, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &path).unwrap();
    assert!(store.read(&repo).is_err());
}
