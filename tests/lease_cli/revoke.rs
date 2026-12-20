use super::*;

#[test]
fn revoke_in_each_store_preserves_every_field_and_uses_the_project_lock() {
    for store in Store::ALL {
        let fx = Fixture::new();
        fx.write_marker();
        let mut old = fx.lease("old");
        old.as_object_mut().unwrap().remove("parent_lease_id");
        let mut lease = fx.lease("chosen");
        fx.write(store, &[old.clone(), lease.clone()]);
        let untouched: Vec<_> = Store::ALL
            .into_iter()
            .filter(|other| *other != store)
            .map(|other| {
                fx.write(other, &[fx.lease(other.id())]);
                (other, fs::read(fx.path(other)).unwrap())
            })
            .collect();

        success(
            &fx.run(&["revoke", "chosen", "--json"]),
            "{\"revoked\":\"chosen\"}\n",
        );
        old["parent_lease_id"] = Value::Null;
        lease["revoked"] = json!(true);
        assert_eq!(fx.read(store), [old, lease]);
        for (other, bytes) in untouched {
            assert_eq!(fs::read(fx.path(other)).unwrap(), bytes);
        }
        assert!(flock_v1::lock_path(&fx.root, "key:lease-store").is_file());
        assert!(!fx.trust.join(flock_v1::LOCK_ROOT).exists());
    }
}

#[test]
fn revoke_handles_an_id_in_any_two_stores() {
    for (first, second) in [
        (Store::Project, Store::Person),
        (Store::Project, Store::App),
        (Store::Person, Store::App),
    ] {
        let fx = Fixture::new();
        fx.write_marker();
        let mut lease = fx.lease("duplicate");
        for store in [first, second] {
            fx.write(store, std::slice::from_ref(&lease));
        }
        success(
            &fx.run(&["revoke", "duplicate"]),
            "Lease #duplicate revoked.\n",
        );
        lease["revoked"] = json!(true);
        for store in [first, second] {
            assert_eq!(fx.read(store), [lease.clone()]);
        }
    }
}

#[test]
fn unknown_id_reports_the_project_error_and_leaves_files_unchanged() {
    let fx = Fixture::new();
    fx.write_marker();
    fx.populate();
    let before = Store::ALL.map(|store| fs::read(fx.path(store)).unwrap());
    assert_eq!(
        failure(&fx.run(&["revoke", "unknown", "--json"])),
        "[lease] no lease with id 'unknown'\n"
    );
    assert_eq!(
        Store::ALL.map(|store| fs::read(fx.path(store)).unwrap()),
        before
    );
}

#[test]
fn missing_marker_leaves_all_three_files_byte_for_byte_unchanged() {
    let fx = Fixture::new();
    fx.populate();
    let before = Store::ALL.map(|store| fs::read(fx.path(store)).unwrap());
    for store in Store::ALL {
        let output = fx.run(&["revoke", store.id(), "--json"]);
        let error = failure(&output);
        assert!(error.starts_with(
            "[lease] could not acquire lease store lock: locking protocol marker is missing."
        ));
        assert!(error.contains(fx.marker().to_str().unwrap()));
        assert_eq!(
            Store::ALL.map(|store| fs::read(fx.path(store)).unwrap()),
            before
        );
        assert!(!fx.marker().exists());
        assert!(!fx.root.join(flock_v1::LOCK_ROOT).exists());
    }
}

#[test]
fn damaged_person_store_stops_revoke_before_app_store() {
    let fx = Fixture::new();
    fx.write_marker();
    fx.populate();
    let mut lease = fx.lease("app");
    fx.write(Store::Project, std::slice::from_ref(&lease));
    let path = fx.path(Store::Person);
    fs::write(&path, "!").unwrap();
    let app = fs::read(fx.path(Store::App)).unwrap();
    assert_eq!(
        failure(&fx.run(&["revoke", "app"])),
        format!(
            "[lease] lease store is invalid JSON: {}: expected value at line 1 column 1\n",
            path.display()
        )
    );
    lease["revoked"] = json!(true);
    assert_eq!(fx.read(Store::Project), [lease]);
    assert_eq!(fs::read(fx.path(Store::App)).unwrap(), app);
}

#[cfg(unix)]
#[test]
fn revoke_reports_success_after_project_failure_if_an_outside_store_revokes_the_id() {
    use std::os::unix::fs::symlink;

    let fx = Fixture::new();
    fx.write_marker();
    let mut lease = fx.lease("duplicate");
    fx.write(Store::Project, std::slice::from_ref(&lease));
    fx.write(Store::Person, std::slice::from_ref(&lease));
    let project = fx.path(Store::Project);
    let target = fx.root.join(".yana-ai/original.json");
    fs::rename(&project, &target).unwrap();
    let before = fs::read(&target).unwrap();
    symlink(&target, &project).unwrap();

    success(
        &fx.run(&["revoke", "duplicate"]),
        "Lease #duplicate revoked.\n",
    );
    assert!(fs::symlink_metadata(&project).unwrap().is_symlink());
    assert_eq!(fs::read(&target).unwrap(), before);
    lease["revoked"] = json!(true);
    assert_eq!(fx.read(Store::Person), [lease]);
}
