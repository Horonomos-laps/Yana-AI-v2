use super::*;

#[test]
fn a_damaged_store_is_an_error_and_is_not_overwritten() {
    let fx = Fixture::new();
    let file = fx.root.join(".yana-ai/leases.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "not json").unwrap();
    let store = fx.store();
    assert!(store.list().is_err());
    assert!(store.grant(request(AGENT, &["cargo test"], &[])).is_err());
    let used = store.try_consume_matching(AGENT, RUN, &fx.root, Some("cargo test"));
    assert!(used.is_err());
    assert!(store
        .explain_miss(AGENT, RUN, &fx.root, Some("cargo test"))
        .is_none());
    assert_eq!(fs::read(&file).unwrap(), b"not json");
}

#[cfg(unix)]
#[test]
fn a_linked_store_is_refused_and_its_target_is_untouched() {
    let fx = Fixture::new();
    let target = fx.outer.path().join("elsewhere.json");
    fs::write(&target, "[]").unwrap();
    fs::create_dir_all(fx.root.join(".yana-ai")).unwrap();
    std::os::unix::fs::symlink(&target, fx.root.join(".yana-ai/leases.json")).unwrap();
    let error = fx.store().list().unwrap_err().to_string();
    assert!(error.contains("must be a regular file"), "{error}");
    assert!(fx
        .store()
        .grant(request(AGENT, &["cargo test"], &[]))
        .is_err());
    assert_eq!(fs::read(target).unwrap(), b"[]");
}

#[test]
fn nothing_is_granted_or_used_without_the_lock_protocol() {
    let fx = Fixture::new();
    fx.grant(None);
    fs::remove_file(fx.root.join(flock_v1::PROTOCOL_FILE)).unwrap();
    let store = fx.store();
    assert!(store.grant(request(AGENT, &["cargo"], &[])).is_err());
    let used = store.try_consume_matching(AGENT, RUN, &fx.root, Some("cargo test"));
    assert!(used.is_err());
    assert_eq!(fx.leases().len(), 1);
}

#[test]
fn a_use_that_matches_nothing_writes_nothing() {
    let fx = Fixture::new();
    assert!(fx.consume(AGENT, "cargo test").is_none());
    assert!(!fx.root.join(".yana-ai").exists());
    assert!(flock_v1::lock_path(&fx.root, LOCK_KEY).is_file());
}

#[test]
fn a_persons_grants_are_kept_outside_the_project_and_apart_from_it() {
    let fx = Fixture::new();
    let trust = fx.outer.path().join("trust");
    let open = |name| LeaseStore::in_user_store(&trust, &fx.root, name).unwrap();
    let person = open("human-grants");
    assert!(!person.file().starts_with(&fx.root));
    person
        .grant_exact(PERSON, RUN, "cargo test", "human:me", 60)
        .unwrap();
    assert!(fx.leases().is_empty());
    assert!(open("app-grants").list().unwrap().is_empty());
    let used = person.try_consume_matching(PERSON, RUN, &fx.root, Some("cargo test"));
    assert!(used.unwrap().is_some());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(person.file()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn a_persons_store_inside_the_project_is_refused() {
    let fx = Fixture::new();
    for inside in [fx.root.join("trust"), PathBuf::from("trust")] {
        let store = LeaseStore::in_user_store(&inside, &fx.root, "human-grants");
        let error = store.err().unwrap().to_string();
        assert!(error.contains("must be outside the repository"), "{error}");
    }
}
