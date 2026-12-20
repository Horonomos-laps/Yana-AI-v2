use super::*;
use std::time::{Duration, Instant};

#[test]
fn missing_marker_leaves_all_three_files_byte_for_byte_unchanged() {
    let fx = Fixture::new();
    fx.populate();
    let before = Store::ALL.map(|store| fs::read(fx.path(store)).unwrap());
    for (store, name) in
        Store::ALL
            .into_iter()
            .zip(["this folder", "remembered answers", "app grants"])
    {
        let output = fx.run(&["revoke", store.id(), "--json"]);
        assert_eq!(
            failure(&output),
            format!(
                "[lease] lease '{}' was not revoked. Still active in: {name} (lease store {}: file locking is not activated in this folder ({} is missing)). Fix the file named and run the command again.\n",
                store.id(),
                fx.path(store).display(),
                fx.marker().display()
            )
        );
        assert_eq!(
            Store::ALL.map(|store| fs::read(fx.path(store)).unwrap()),
            before
        );
        assert!(!fx.marker().exists());
        assert!(!fx.root.join(flock_v1::LOCK_ROOT).exists());
    }
}

#[test]
fn an_occupied_project_lock_times_out_before_the_app_and_leaves_all_stores_unchanged() {
    let fx = Fixture::new();
    fx.write_marker();
    for store in Store::ALL {
        fx.write(store, &[fx.lease("shared")]);
    }
    let before = Store::ALL.map(|store| fs::read(fx.path(store)).unwrap());
    let _lock = flock_v1::acquire("key:lease-store", &fx.root, Duration::ZERO).unwrap();
    let start = Instant::now();
    let output = fx.run(&["revoke", "shared", "--json"]);
    let elapsed = start.elapsed();
    assert!(
        (Duration::from_secs(5)..Duration::from_secs(10)).contains(&elapsed),
        "{elapsed:?}"
    );
    let error = failure(&output);
    assert!(
        error.starts_with("[lease] lease 'shared' was not revoked. Still active in: this folder ("),
        "{error}"
    );
    for store in Store::ALL {
        assert!(error.contains(fx.path(store).to_str().unwrap()), "{error}");
    }
    assert_eq!(
        error
            .matches("timed out acquiring 'key:lease-store' after 5s")
            .count(),
        3,
        "{error}"
    );
    assert!(
        error.contains("remembered answers (") && error.contains("app grants ("),
        "{error}"
    );
    assert!(
        !error.contains("Could not check") && !error.contains("Revoked in"),
        "{error}"
    );
    assert_eq!(
        Store::ALL.map(|store| fs::read(fx.path(store)).unwrap()),
        before
    );
}

#[test]
fn an_overridden_lock_timeout_distinguishes_unreadable_stores_from_missing_ids() {
    let fx = Fixture::new();
    fx.write_marker();
    fx.populate();
    let path = fx.path(Store::App);
    fs::write(&path, "!").unwrap();
    let before = Store::ALL.map(|store| fs::read(fx.path(store)).unwrap());
    let _lock = flock_v1::acquire("key:lease-store", &fx.root, Duration::ZERO).unwrap();
    let output = fx
        .command()
        .env("YANA_LEASE_LOCK_TIMEOUT_SECS", "0")
        .args(["revoke", "project"])
        .output()
        .unwrap();
    assert_eq!(
        failure(&output),
        format!(
            "[lease] lease 'project' was not revoked. Still active in: this folder (lease store {}: could not acquire lease store lock: file locking timed out acquiring 'key:lease-store' after 0ns). Could not check: app grants (lease store is invalid JSON: {}: expected value at line 1 column 1). Fix the file named and run the command again.\n",
            fx.path(Store::Project).display(),
            path.display()
        )
    );
    assert_eq!(
        Store::ALL.map(|store| fs::read(fx.path(store)).unwrap()),
        before
    );
}

#[test]
fn without_the_lock_an_already_revoked_entry_is_not_called_active() {
    let fx = Fixture::new();
    let mut revoked = fx.lease("shared");
    revoked["revoked"] = json!(true);
    fx.write(Store::App, std::slice::from_ref(&revoked));
    success(&fx.run(&["revoke", "shared"]), "Lease #shared revoked.\n");

    fx.write(Store::Project, &[fx.lease("shared")]);
    let output = fx.run(&["revoke", "shared"]);
    let error = failure(&output);
    assert!(error.contains("Revoked in: app grants."), "{error}");
    assert!(error.contains("Still active in: this folder ("), "{error}");
    assert_eq!(fx.read(Store::App), [revoked]);
    assert_eq!(fx.read(Store::Project), [fx.lease("shared")]);
}

#[test]
fn marker_errors_and_ids_do_not_trigger_the_apps_generic_error() {
    let fx = Fixture::new();
    fx.write_marker();
    fs::write(fx.marker(), "older protocol").unwrap();
    let id = "lease--personal-flock-v1";
    fx.write(Store::Project, &[fx.lease(id)]);
    let output = fx.run(&["revoke", id]);
    let error = failure(&output);
    assert!(error.contains("locking protocol marker at"), "{error}");
    assert!(error.contains("has other content"), "{error}");
    assert_eq!(fx.read(Store::Project), [fx.lease(id)]);
}
