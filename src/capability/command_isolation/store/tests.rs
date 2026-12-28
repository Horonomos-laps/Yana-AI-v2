use super::*;

#[test]
fn a_record_that_cannot_be_understood_means_unknown() {
    let base = tempfile::tempdir().unwrap();
    let store = Store::new(base.path()).unwrap();
    let root = base.path().join("project");
    fs::create_dir(&root).unwrap();
    let directory = store.directory(true).unwrap().unwrap();
    let path = directory.join(legacy_name(&root.canonicalize().unwrap()));
    for bad in ["", "not json", "{\"enabled\":false}", &"x".repeat(65_536)] {
        fs::write(&path, bad).unwrap();
        assert!(store.covering(&root).is_err());
    }
}

#[test]
fn a_disabled_child_record_cannot_turn_off_its_ancestor() {
    let base = tempfile::tempdir().unwrap();
    let store = Store::new(base.path()).unwrap();
    let root = base.path().canonicalize().unwrap().join("project");
    let child = root.join("child");
    fs::create_dir_all(&child).unwrap();
    store.write(&root, true, "test").unwrap();
    store.write(&child, false, "test").unwrap();
    assert_eq!(store.covering(&child).unwrap(), Some(root));
}

#[cfg(unix)]
#[test]
fn redirecting_the_record_or_the_store_is_refused() {
    use std::os::unix::fs::symlink;
    let base = tempfile::tempdir().unwrap();
    let store = Store::new(base.path()).unwrap();
    let root = base.path().join("project");
    fs::create_dir(&root).unwrap();
    let directory = store.directory(true).unwrap().unwrap();
    let record = directory.join(&record_names(&root).unwrap()[0]);
    symlink(base.path().join("missing"), &record).unwrap();
    assert!(store.covering(&root).is_err());

    let another = tempfile::tempdir().unwrap();
    let redirected = Store::new(another.path()).unwrap();
    symlink(
        base.path().join(".yana-ai"),
        another.path().join(".yana-ai"),
    )
    .unwrap();
    assert!(redirected.covering(&root).is_err());
}

#[cfg(unix)]
#[test]
fn identity_record_survives_another_spelling_of_its_directory() {
    let base = tempfile::tempdir().unwrap();
    let store = Store::new(base.path()).unwrap();
    let root = base.path().join("project");
    let alternate = base.path().join("renamed");
    fs::create_dir(&root).unwrap();
    store.write(&root, true, "test").unwrap();
    fs::rename(&root, &alternate).unwrap();
    assert_eq!(store.covering(&alternate).unwrap(), Some(alternate));
}

#[cfg(unix)]
#[test]
fn a_disabled_record_for_another_folder_cannot_override_a_legacy_enable() {
    let base = tempfile::tempdir().unwrap();
    let store = Store::new(base.path()).unwrap();
    let original = base.path().canonicalize().unwrap().join("original");
    let other = original.with_file_name("other");
    fs::create_dir(&original).unwrap();
    fs::create_dir(&other).unwrap();
    store.write(&original, false, "test").unwrap();
    let directory = store.directory(true).unwrap().unwrap();
    // Simulate an inode identity being reused without depending on filesystem allocation.
    fs::copy(
        directory.join(&record_names(&original).unwrap()[0]),
        directory.join(&record_names(&other).unwrap()[0]),
    )
    .unwrap();
    fs::write(
        directory.join(legacy_name(&other)),
        "{\"enabled\":true,\"set_by\":\"test\"}",
    )
    .unwrap();
    assert_eq!(store.covering(&other).unwrap(), Some(other));
}
