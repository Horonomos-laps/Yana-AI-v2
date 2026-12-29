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
fn revoke_handles_an_id_in_all_three_stores() {
    let fx = Fixture::new();
    fx.write_marker();
    let mut lease = fx.lease("shared");
    for store in Store::ALL {
        fx.write(store, std::slice::from_ref(&lease));
    }
    success(
        &fx.run(&["revoke", "shared", "--json"]),
        "{\"revoked\":\"shared\"}\n",
    );
    lease["revoked"] = json!(true);
    for store in Store::ALL {
        assert_eq!(fx.read(store), [lease.clone()]);
    }
}

#[test]
fn revoke_updates_every_duplicate_and_accepts_an_already_revoked_id() {
    let fx = Fixture::new();
    fx.write_marker();
    let mut entries = [fx.lease("shared"), fx.lease("shared"), fx.lease("shared")];
    entries[0]["revoked"] = json!(true);
    entries[1]["subject"] = json!("first-active");
    entries[2]["subject"] = json!("second-active");
    fx.write(Store::Person, &entries);

    let args = ["revoke", "shared"];
    success(&fx.run(&args), "Lease #shared revoked.\n");
    for entry in &mut entries {
        entry["revoked"] = json!(true);
    }
    assert_eq!(fx.read(Store::Person), entries);
    let before = fs::read(fx.path(Store::Person)).unwrap();
    success(&fx.run(&args), "Lease #shared revoked.\n");
    assert_eq!(fs::read(fx.path(Store::Person)).unwrap(), before);
    assert!(!fx.path(Store::Project).exists());
    assert!(!fx.path(Store::App).exists());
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
fn unknown_id_with_a_damaged_store_reports_what_could_not_be_checked() {
    let fx = Fixture::new();
    fx.write_marker();
    fx.populate();
    let path = fx.path(Store::Person);
    fs::write(&path, "!").unwrap();
    let before = Store::ALL.map(|store| fs::read(fx.path(store)).unwrap());
    assert_eq!(
        failure(&fx.run(&["revoke", "unknown", "--json"])),
        format!(
            "[lease] lease 'unknown' was not found in the stores that could be read. Could not check: remembered answers (lease store is invalid JSON: {}: expected value at line 1 column 1).\n",
            path.display()
        )
    );
    assert_eq!(
        Store::ALL.map(|store| fs::read(fx.path(store)).unwrap()),
        before
    );
}

#[test]
fn damaged_person_store_reports_partial_failure_and_revoke_reaches_app_store() {
    let fx = Fixture::new();
    fx.write_marker();
    fx.populate();
    let mut lease = fx.lease("app");
    fx.write(Store::Project, std::slice::from_ref(&lease));
    let path = fx.path(Store::Person);
    fs::write(&path, "!").unwrap();
    assert_eq!(
        failure(&fx.run(&["revoke", "app"])),
        format!(
            "[lease] lease 'app' was not fully revoked. Revoked in: this folder, app grants. Could not check: remembered answers (lease store is invalid JSON: {}: expected value at line 1 column 1). Fix the file named and run the command again.\n",
            path.display()
        )
    );
    lease["revoked"] = json!(true);
    assert_eq!(fx.read(Store::Project), [lease.clone()]);
    assert_eq!(fx.read(Store::App), [lease]);
    assert_eq!(fs::read(&path).unwrap(), b"!");
}

#[cfg(unix)]
#[test]
fn revoke_reports_partial_failure_if_a_symlinked_project_store_cannot_be_checked() {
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

    assert_eq!(
        failure(&fx.run(&["revoke", "duplicate"])),
        format!(
            "[lease] lease 'duplicate' was not fully revoked. Revoked in: remembered answers. Could not check: this folder (lease store must be a regular file: {}). Fix the file named and run the command again.\n",
            project.display()
        )
    );
    assert!(fs::symlink_metadata(&project).unwrap().is_symlink());
    assert_eq!(fs::read(&target).unwrap(), before);
    lease["revoked"] = json!(true);
    assert_eq!(fx.read(Store::Person), [lease]);
}

#[test]
fn damaged_project_store_reports_partial_failure_and_revoke_reaches_app_store() {
    let fx = Fixture::new();
    fx.write_marker();
    fx.populate();
    let path = fx.path(Store::Project);
    fs::write(&path, "!").unwrap();
    assert_eq!(
        failure(&fx.run(&["revoke", "app", "--json"])),
        format!(
            "[lease] lease 'app' was not fully revoked. Revoked in: app grants. Could not check: this folder (lease store is invalid JSON: {}: expected value at line 1 column 1). Fix the file named and run the command again.\n",
            path.display()
        )
    );
    assert_eq!(fs::read(&path).unwrap(), b"!");
    let mut lease = fx.lease("app");
    lease["revoked"] = json!(true);
    assert_eq!(fx.read(Store::App), [lease]);
}

#[cfg(unix)]
#[test]
fn revoke_reports_partial_failure_if_the_project_store_is_read_only() {
    use std::os::unix::fs::PermissionsExt;

    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let fx = Fixture::new();
    fx.write_marker();
    let mut lease = fx.lease("shared");
    for store in [Store::Project, Store::App] {
        fx.write(store, std::slice::from_ref(&lease));
    }
    let path = fx.path(Store::Project);
    let before = fs::read(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
    let output = fx.run(&["revoke", "shared", "--json"]);
    let error = failure(&output);
    assert!(error.starts_with(
        "[lease] lease 'shared' was not fully revoked. Revoked in: app grants. Still active in: this folder (cannot open lease store "
    ), "{error}");
    assert!(
        error.contains(&format!(
            "{} for writing: Permission denied",
            path.display()
        )),
        "{error}"
    );
    assert!(
        error.ends_with("). Fix the file named and run the command again.\n"),
        "{error}"
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    lease["revoked"] = json!(true);
    assert_eq!(fx.read(Store::App), [lease]);
}

#[test]
fn revoke_filters_control_characters_from_the_displayed_id() {
    let fx = Fixture::new();
    fx.write_marker();
    let id = "two\nwords\u{1b}";
    assert_eq!(
        failure(&fx.run(&["revoke", id])),
        "[lease] no lease with id 'twowords'\n"
    );
    fx.write(Store::Project, &[fx.lease(id)]);
    success(&fx.run(&["revoke", id]), "Lease #twowords revoked.\n");
    let mut lease = fx.lease(id);
    lease["revoked"] = json!(true);
    assert_eq!(fx.read(Store::Project), [lease]);
}
