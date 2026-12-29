use super::*;

fn fixture() -> (tempfile::TempDir, HaltStore, PathBuf) {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("project");
    fs::create_dir(&root).unwrap();
    let store = HaltStore::in_trust_store(&base.path().join("trust")).unwrap();
    (base, store, root)
}

#[test]
fn it_is_on_until_it_is_taken_away_and_the_first_reason_is_kept() {
    let (base, store, root) = fixture();
    assert_eq!(store.status(&root).unwrap(), HaltStatus::Clear);
    assert!(store.engage(&root, "tam", "first", Utc::now()).unwrap());
    assert!(!store.engage(&root, "tam", "second", Utc::now()).unwrap());
    assert_eq!(store.status(&root).unwrap(), HaltStatus::Active);
    let text = fs::read_to_string(store.path(&root).unwrap()).unwrap();
    assert!(text.contains("reason: first") && !text.contains("second"));

    let other = base.path().join("other");
    fs::create_dir(&other).unwrap();
    assert_eq!(store.status(&other).unwrap(), HaltStatus::Clear);

    assert!(store.release(&root).unwrap());
    assert!(!store.release(&root).unwrap());
    assert_eq!(store.status(&root).unwrap(), HaltStatus::Clear);
}

#[test]
fn a_halt_of_the_original_counts_and_removing_it_does_not_lift_ours() {
    let (_base, store, root) = fixture();
    let lock = root.join(PROJECT_LOCK);
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    fs::write(&lock, "").unwrap();
    assert_eq!(store.status(&root).unwrap(), HaltStatus::Active);
    store.engage(&root, "tam", "why", Utc::now()).unwrap();
    fs::remove_file(&lock).unwrap();
    assert_eq!(store.status(&root).unwrap(), HaltStatus::Active);
}

#[test]
fn a_release_that_fails_leaves_it_on() {
    let (_base, store, root) = fixture();
    store.engage(&root, "tam", "why", Utc::now()).unwrap();
    // A folder in place of the lock cannot be removed as a file.
    fs::create_dir_all(root.join(PROJECT_LOCK)).unwrap();
    assert!(store.release(&root).is_err());
    assert!(store.path(&root).unwrap().exists());
    assert_eq!(store.status(&root).unwrap(), HaltStatus::Active);
}

#[test]
fn what_cannot_be_looked_at_is_not_taken_for_clear() {
    let (base, store, root) = fixture();
    // `.claude` is a file, so nothing can be said about what would be in it.
    fs::write(root.join(".claude"), "").unwrap();
    assert_ne!(store.status(&root).ok(), Some(HaltStatus::Clear));
    assert!(store.status(&base.path().join("missing")).is_err());
}

#[test]
fn the_record_stays_outside_the_project_and_holds_one_plain_line_each() {
    let (_base, store, root) = fixture();
    let inside = HaltStore::in_trust_store(&root.join("trust")).unwrap();
    assert!(inside.engage(&root, "tam", "why", Utc::now()).is_err());
    assert!(inside.status(&root).is_err());
    for (by, reason) in [("", "why"), ("tam", " "), ("tam", "a\nat: never")] {
        assert!(store.engage(&root, by, reason, Utc::now()).is_err());
    }
    assert_eq!(store.status(&root).unwrap(), HaltStatus::Clear);
}
