use super::*;
use crate::flock_v1;
use std::fs;

#[test]
fn reuses_an_exact_lease_and_keeps_session_and_always_separate() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let marker = root.join(flock_v1::PROTOCOL_FILE);
    fs::create_dir_all(marker.parent().unwrap()).unwrap();
    fs::write(marker, flock_v1::PROTOCOL_VERSION).unwrap();
    // Test-only store in a temporary workspace. Production calls only use
    // the private store selected through config_trust.
    let store = LeaseStore::for_root(root);
    let session = session_subject("first");
    let lease = grant_exact(
        &store,
        &session,
        "cargo test",
        "person",
        SESSION_GRANT_MINUTES,
    )
    .unwrap();
    let again = grant_exact(
        &store,
        &session,
        "cargo test",
        "person",
        SESSION_GRANT_MINUTES,
    )
    .unwrap();
    assert_eq!(lease.id, again.id);
    assert_eq!(
        (lease.expires_at - lease.issued_at).num_minutes(),
        SESSION_GRANT_MINUTES as i64
    );
    assert_eq!(
        consume(&store, root, "first", "cargo test").unwrap(),
        Some(lease.id)
    );
    assert_eq!(consume(&store, root, "second", "cargo test").unwrap(), None);
    assert_eq!(
        consume(&store, root, "first", "cargo test --release").unwrap(),
        None
    );

    let lease = grant_exact(
        &store,
        WORKSPACE_SUBJECT,
        "cargo fmt",
        "person",
        ALWAYS_GRANT_MINUTES,
    )
    .unwrap();
    assert_eq!(
        (lease.expires_at - lease.issued_at).num_minutes(),
        ALWAYS_GRANT_MINUTES as i64
    );
    assert_eq!(
        consume(&store, root, "second", "cargo fmt").unwrap(),
        Some(lease.id.clone())
    );
    store.revoke(&lease.id).unwrap();
    assert_eq!(consume(&store, root, "second", "cargo fmt").unwrap(), None);
}

#[test]
fn no_opaque_dangerous_or_directory_supplied_program_is_remembered() {
    for command in [
        "FiSh --version",
        "ﬁsh --version",
        "ſecurity status",
        "Kill 42",
        "git push",
        "mv a b",
        "gh pr view",
        "cargo add x",
        "tcsh --version",
        "Python3 --version",
        "rg --pre helper query",
        "./cargo test",
        "cargo \"bad",
    ] {
        assert!(rememberable_command(command).is_err(), "{command:?}");
    }
    assert!(rememberable_command("cargo test").is_ok());
    let build = ToolCall {
        id: "test".into(),
        name: "run_command".into(),
        arguments_json: serde_json::json!({"command":"CARGO test"}).to_string(),
    };
    assert!(project_code_warning(&build).is_some());
}
