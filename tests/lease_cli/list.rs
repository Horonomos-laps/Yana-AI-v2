use super::*;

#[test]
fn empty_list_uses_the_old_text_and_json_without_locking() {
    let fx = Fixture::new();
    success(&fx.run(&["list"]), "No leases.\n");
    success(&fx.run(&["list", "--json"]), "[]\n");
    assert!(!fx.marker().exists());
    assert!(!fx.trust.exists());
}

#[test]
fn list_merges_old_format_leases_in_store_order_and_keeps_field_order() {
    let fx = Fixture::new();
    let mut expected = fx.populate();
    let mut old = fx.lease("older-project");
    old.as_object_mut().unwrap().remove("parent_lease_id");
    fx.write(Store::Project, &[expected[0].clone(), old.clone()]);
    old["parent_lease_id"] = Value::Null;
    expected.insert(1, old);

    success(
        &fx.run(&["list", "--json"]),
        &format!("{}\n", serde_json::to_string_pretty(&expected).unwrap()),
    );
    assert!(!fx.marker().exists());
}

#[test]
fn list_text_uses_the_old_layout_and_status_precedence() {
    let fx = Fixture::new();
    let (mut revoked, mut expired, mut exhausted, active) = (
        fx.lease("revoked"),
        fx.lease("expired"),
        fx.lease("exhausted"),
        fx.lease("active"),
    );
    revoked["revoked"] = json!(true);
    revoked["expires_at"] = json!("2020-01-01T00:00:00Z");
    revoked["remaining"] = json!(0);
    expired["expires_at"] = revoked["expires_at"].clone();
    expired["remaining"] = json!(0);
    exhausted["remaining"] = json!(0);
    fx.write(Store::Project, &[revoked, expired]);
    fx.write(Store::Person, &[exhausted]);
    fx.write(Store::App, &[active]);

    success(
        &fx.run(&["list"]),
        concat!(
            "#revoked  agent:test  command.execute → cargo test, cargo clippy  [revoked]\n",
            "#expired  agent:test  command.execute → cargo test, cargo clippy  [expired]\n",
            "#exhausted  agent:test  command.execute → cargo test, cargo clippy  [budget exhausted]\n",
            "#active  agent:test  command.execute → cargo test, cargo clippy  [active]\n",
        ),
    );
}

fn assert_list_warning(fx: &Fixture, store: Store, expected: Vec<Value>, message: &str) {
    let output = fx.run(&["list", "--json"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let remaining: Vec<_> = expected
        .into_iter()
        .filter(|lease| lease["id"] != store.id())
        .collect();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{}\n", serde_json::to_string_pretty(&remaining).unwrap())
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!("{}: {message}\n", store.warning())
    );
}

#[test]
fn each_damaged_store_warns_and_leaves_clean_json_for_the_other_two() {
    for store in Store::ALL {
        let fx = Fixture::new();
        let expected = fx.populate();
        let path = fx.path(store);
        fs::write(&path, "!").unwrap();
        assert_list_warning(
            &fx,
            store,
            expected,
            &format!(
                "lease store is invalid JSON: {}: expected value at line 1 column 1",
                path.display()
            ),
        );
    }
}

#[cfg(unix)]
#[test]
fn each_symlinked_store_warns_and_leaves_clean_json_for_the_other_two() {
    use std::os::unix::fs::symlink;

    for store in Store::ALL {
        let fx = Fixture::new();
        let expected = fx.populate();
        let path = fx.path(store);
        let target = fx.root.join("target.json");
        fs::rename(&path, &target).unwrap();
        symlink(&target, &path).unwrap();
        assert_list_warning(
            &fx,
            store,
            expected,
            &format!("lease store must be a regular file: {}", path.display()),
        );
    }
}

#[test]
fn outside_stores_inside_the_repo_are_refused_even_when_missing() {
    let mut fx = Fixture::new();
    fx.trust = fx.root.join("missing/trust");
    let output = fx.run(&["list", "--json"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"[]\n");
    let expected: String = [Store::Person, Store::App]
        .into_iter()
        .map(|store| {
            format!(
                "{}: the person's store must be outside the repository: {}\n",
                store.warning(),
                fx.path(store).display()
            )
        })
        .collect();
    assert_eq!(String::from_utf8_lossy(&output.stderr), expected);
    assert!(!fx.trust.exists());
}

#[cfg(unix)]
#[test]
fn outside_grant_directories_resolving_inside_the_repo_are_refused() {
    use std::os::unix::fs::symlink;

    let fx = Fixture::new();
    for store in [Store::Person, Store::App] {
        fx.write(store, &[fx.lease("inside")]);
        let original = fx.path(store);
        let directory = original.parent().unwrap();
        let inside = fx.root.join(store.id());
        fs::rename(directory, &inside).unwrap();
        symlink(&inside, directory).unwrap();
    }
    let output = fx.run(&["list", "--json"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"[]\n");
    let expected: String = [Store::Person, Store::App]
        .into_iter()
        .map(|store| {
            format!(
                "{}: the person's store must be outside the repository: {}\n",
                store.warning(),
                fx.path(store).display()
            )
        })
        .collect();
    assert_eq!(String::from_utf8_lossy(&output.stderr), expected);
    fx.write_marker();
    assert_eq!(
        failure(&fx.run(&["revoke", "inside"])),
        format!(
            "[lease] lease 'inside' was not found in the stores that could be read. Could not check: remembered answers (the person's store must be outside the repository: {}), app grants (the person's store must be outside the repository: {}).\n",
            fx.path(Store::Person).display(),
            fx.path(Store::App).display()
        )
    );
    for store in [Store::Person, Store::App] {
        assert_eq!(fx.read(store), [fx.lease("inside")]);
    }
}

#[test]
fn no_home_or_trust_dir_warns_on_list_and_reports_partial_revoke() {
    let fx = Fixture::new();
    fx.write_marker();
    let mut lease = fx.lease("project");
    fx.write(Store::Project, std::slice::from_ref(&lease));
    let run = |args: &[&str]| {
        fx.command()
            .env_remove("YANA_TRUST_DIR")
            .args(args)
            .output()
            .unwrap()
    };
    let list = run(&["list", "--json"]);
    assert_eq!(list.status.code(), Some(0), "{list:?}");
    assert_eq!(
        serde_json::from_slice::<Vec<Value>>(&list.stdout).unwrap(),
        [lease.clone()]
    );
    assert_eq!(
        String::from_utf8_lossy(&list.stderr),
        concat!(
            "[lease] could not read the answers a person remembered: cannot locate human-grants store: no home directory to keep trust records in\n",
            "[lease] could not read the grants given to the app: cannot locate app-grants store: no home directory to keep trust records in\n"
        )
    );
    assert_eq!(
        failure(&run(&["revoke", "project", "--json"])),
        "[lease] lease 'project' was not fully revoked. Revoked in: this folder. Could not check: remembered answers (cannot locate human-grants store: no home directory to keep trust records in), app grants (cannot locate app-grants store: no home directory to keep trust records in). Fix the file named and run the command again.\n"
    );
    lease["revoked"] = json!(true);
    assert_eq!(fx.read(Store::Project), [lease]);
}
