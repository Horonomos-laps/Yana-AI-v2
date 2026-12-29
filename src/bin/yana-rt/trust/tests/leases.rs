use super::*;
use serde_json::{json, Value};
use yana_guard::flock_v1;

fn lease_path(fx: &Fixture) -> PathBuf {
    fx.root.join(".yana-ai/leases.json")
}

fn marker(fx: &Fixture) {
    let path = fx.root.join(flock_v1::PROTOCOL_FILE);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, flock_v1::PROTOCOL_VERSION).unwrap();
}

fn lease(fx: &Fixture, id: &str, capability: &str) -> Value {
    json!({
        "id": id,
        "subject": "agent:t",
        "capability": capability,
        "repo_root": fx.root,
        "allow": ["gh", "cargo check"],
        "deny": ["gh repo delete"],
        "issued_by": "human",
        "issued_at": "2025-01-01T00:00:00Z",
        "expires_at": "2025-01-01T00:30:00Z",
        "invocation_budget": 8,
        "remaining": 7,
        "revoked": false,
        "parent_lease_id": "parent",
    })
}

fn write_leases(fx: &Fixture, leases: &[Value]) {
    fs::write(lease_path(fx), serde_json::to_vec_pretty(leases).unwrap()).unwrap();
}

fn active(fx: &Fixture, capability: &str) -> usize {
    LeaseStore::for_root(&fx.root)
        .list()
        .unwrap()
        .iter()
        .filter(|lease| !lease.revoked && lease.capability == capability)
        .count()
}

#[test]
fn changed_content_revokes_only_the_dependent_leases() {
    let fx = Fixture::new();
    marker(&fx);
    fx.allow(MCP).unwrap();
    write_leases(
        &fx,
        &[
            lease(&fx, "mcp-a", "mcp.call"),
            lease(&fx, "mcp-b", "mcp.call"),
            lease(&fx, "web", "web.search"),
            lease(&fx, "command", "command.execute"),
        ],
    );
    assert_eq!(active(&fx, "mcp.call"), 2);
    assert!(!fx.allow(MCP).unwrap());
    assert_eq!(active(&fx, "mcp.call"), 2);
    fx.rewrite(MCP, r#"{"servers":[{"name":"x","command":"y"}]}"#);
    assert!(fx.allow(MCP).unwrap());
    assert_eq!(active(&fx, "mcp.call"), 0);
    assert_eq!(active(&fx, "web.search"), 1);
    assert_eq!(active(&fx, "command.execute"), 1);
    assert!(flock_v1::lock_path(&fx.root, "key:lease-store").is_file());
}

#[test]
fn first_confirmation_revokes_leases_granted_before_any_confirmation() {
    let fx = Fixture::new();
    marker(&fx);
    write_leases(&fx, &[lease(&fx, "web", "web.search")]);
    fx.allow(WEB).unwrap();
    assert_eq!(active(&fx, "web.search"), 0);
}

#[test]
fn revoking_trust_forgets_it_and_the_leases() {
    let fx = Fixture::new();
    marker(&fx);
    fx.allow(WEB).unwrap();
    write_leases(&fx, &[lease(&fx, "web", "web.search")]);
    revoke(&fx.store, &fx.root, WEB).unwrap();
    assert!(fx.trusted(WEB).is_err());
    assert_eq!(active(&fx, "web.search"), 0);
}

#[test]
fn revoking_trust_updates_every_lease_with_the_matching_id() {
    let fx = Fixture::new();
    marker(&fx);
    fx.allow(WEB).unwrap();
    let mut revoked = lease(&fx, "duplicate", "web.search");
    revoked["revoked"] = json!(true);
    write_leases(
        &fx,
        &[
            revoked,
            lease(&fx, "duplicate", "web.search"),
            lease(&fx, "duplicate", "web.search"),
            lease(&fx, "unrelated", "mcp.call"),
        ],
    );
    revoke(&fx.store, &fx.root, WEB).unwrap();
    assert_eq!(active(&fx, "web.search"), 0);
    assert_eq!(active(&fx, "mcp.call"), 1);
}

#[test]
fn old_lease_json_round_trips_every_field() {
    let fx = Fixture::new();
    marker(&fx);
    let mut parent = lease(&fx, "parent", "web.search");
    parent.as_object_mut().unwrap().remove("parent_lease_id");
    let child = lease(&fx, "child", "web.search");
    write_leases(&fx, &[parent.clone(), child.clone()]);
    fx.allow(WEB).unwrap();
    let stored: Vec<Value> = serde_json::from_slice(&fs::read(lease_path(&fx)).unwrap()).unwrap();
    parent["parent_lease_id"] = Value::Null;
    let expected = [parent, child].map(|mut item| {
        item["revoked"] = json!(true);
        item
    });
    assert_eq!(stored, expected);
}

fn assert_lease_failure(fx: &Fixture, expected: &str) {
    let before = fs::read(fx.record_path()).unwrap();
    fx.rewrite(WEB, "{}");
    let error = fx.allow(WEB).unwrap_err();
    assert!(error.to_string().starts_with(expected), "{error:#}");
    assert_eq!(fs::read(fx.record_path()).unwrap(), before);
    let error = revoke(&fx.store, &fx.root, WEB).unwrap_err();
    assert!(error.to_string().starts_with(expected), "{error:#}");
    assert_eq!(fs::read(fx.record_path()).unwrap(), before);
}

#[test]
fn corrupt_leases_leave_the_existing_record_unchanged() {
    let fx = Fixture::new();
    marker(&fx);
    fx.allow(WEB).unwrap();
    fs::write(lease_path(&fx), "not json").unwrap();
    assert_lease_failure(&fx, "lease store: lease store is invalid JSON");
}

#[cfg(unix)]
#[test]
fn symlinked_leases_leave_the_existing_record_unchanged() {
    use std::os::unix::fs::symlink;

    let fx = Fixture::new();
    marker(&fx);
    fx.allow(WEB).unwrap();
    let target = fx.outer.path().join("leases.json");
    fs::write(&target, "[]").unwrap();
    symlink(&target, lease_path(&fx)).unwrap();
    let expected = "lease store: lease store must be a regular file";
    assert_lease_failure(&fx, expected);
    fs::remove_file(target).unwrap();
    assert_lease_failure(&fx, expected);
}

#[test]
fn a_non_regular_lease_store_leaves_the_existing_record_unchanged() {
    let fx = Fixture::new();
    fx.allow(WEB).unwrap();
    fs::create_dir(lease_path(&fx)).unwrap();
    assert_lease_failure(&fx, "lease store: lease store must be a regular file");
}

#[test]
fn a_missing_protocol_marker_blocks_revocation_only_if_a_lease_needs_it() {
    let fx = Fixture::new();
    let marker = fx.root.join(flock_v1::PROTOCOL_FILE);
    assert!(fx.allow(WEB).unwrap(), "no lease file");
    assert!(!marker.exists());
    write_leases(&fx, &[]);
    revoke(&fx.store, &fx.root, WEB).unwrap();
    assert!(!marker.exists());
    write_leases(&fx, &[lease(&fx, "mcp", "mcp.call")]);
    assert!(fx.allow(WEB).unwrap(), "no matching lease");
    assert!(!marker.exists());
    write_leases(&fx, &[lease(&fx, "web", "web.search")]);
    assert!(!fx.allow(WEB).unwrap(), "unchanged hash");
    assert!(!marker.exists());

    let old_library = fx.root.join(".claude/lib/locking.sh");
    fs::create_dir_all(old_library.parent().unwrap()).unwrap();
    fs::write(old_library, "# older locking library\n").unwrap();
    let record = fx.record_path();
    let leases = lease_path(&fx);
    let before = [fs::read(&record).unwrap(), fs::read(&leases).unwrap()];
    let expected = format!(
        "lease store: could not acquire lease store lock: locking protocol marker is missing. An older Yana install may still be running, or .claude is a link. Stop any older sessions, then write a single line containing 'flock-v1' to {}",
        marker.display()
    );
    fx.rewrite(WEB, "{}");
    let assert_failure = |result: Result<()>| {
        let error = result.unwrap_err();
        assert!(format!("{error:#}").starts_with(&expected), "{error:#}");
        assert_eq!(fs::read(&record).unwrap(), before[0]);
        assert_eq!(fs::read(&leases).unwrap(), before[1]);
    };
    assert_failure(fx.allow(WEB).map(|_| ()));
    assert_failure(revoke(&fx.store, &fx.root, WEB));
    assert_eq!(active(&fx, "web.search"), 1);
    assert!(!marker.exists());
}

#[test]
fn only_already_revoked_or_unrelated_leases_create_no_marker() {
    let fx = Fixture::new();
    let mut revoked = lease(&fx, "old-web", "web.search");
    revoked["revoked"] = json!(true);
    write_leases(&fx, &[revoked, lease(&fx, "mcp", "mcp.call")]);
    let before = fs::read(lease_path(&fx)).unwrap();
    assert!(fx.allow(WEB).unwrap());
    revoke(&fx.store, &fx.root, WEB).unwrap();
    assert!(!fx.root.join(flock_v1::PROTOCOL_FILE).exists());
    assert_eq!(fs::read(lease_path(&fx)).unwrap(), before);
}

#[test]
fn allowing_in_a_clean_project_creates_the_marker_and_revokes_matching_leases() {
    let fx = Fixture::new();
    write_leases(&fx, &[lease(&fx, "web", "web.search")]);
    assert!(fx.allow(WEB).unwrap());
    assert!(fx.trusted(WEB).is_ok());
    assert_eq!(active(&fx, "web.search"), 0);
    assert_eq!(
        fs::read(fx.root.join(flock_v1::PROTOCOL_FILE)).unwrap(),
        b"flock-v1\n"
    );
}

#[test]
fn revoking_in_a_clean_project_creates_the_marker_and_revokes_matching_leases() {
    let fx = Fixture::new();
    assert!(fx.allow(WEB).unwrap());
    write_leases(&fx, &[lease(&fx, "web", "web.search")]);
    revoke(&fx.store, &fx.root, WEB).unwrap();
    assert!(fx.trusted(WEB).is_err());
    assert_eq!(active(&fx, "web.search"), 0);
    assert_eq!(
        fs::read(fx.root.join(flock_v1::PROTOCOL_FILE)).unwrap(),
        b"flock-v1\n"
    );
}
