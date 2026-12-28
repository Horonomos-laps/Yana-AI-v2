use super::*;
use std::fs;

fn tmp_repo(tag: &str) -> std::path::PathBuf {
    let root =
        std::env::temp_dir().join(format!("yana-config-write-{tag}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(root.join(CONFIG_DIR)).unwrap();
    root
}

#[test]
fn accepts_bare_filename_and_scopes_it_under_core_config() {
    let root = tmp_repo("bare-name");
    let diff =
        propose_config_write(&root, "new-setting.json", FileMutationKind::Create, "{}").unwrap();
    assert_eq!(diff.path, "core/config/new-setting.json");
    fs::remove_dir_all(root).ok();
}

#[test]
fn accepts_already_prefixed_path() {
    let root = tmp_repo("prefixed");
    let diff = propose_config_write(
        &root,
        "core/config/new-setting.json",
        FileMutationKind::Create,
        "{}",
    )
    .unwrap();
    assert_eq!(diff.path, "core/config/new-setting.json");
    fs::remove_dir_all(root).ok();
}

#[test]
fn rejects_a_subpath_under_config() {
    let root = tmp_repo("subpath");
    let result = propose_config_write(
        &root,
        "core/config/nested/x.json",
        FileMutationKind::Create,
        "{}",
    );
    assert!(result.is_err());
    fs::remove_dir_all(root).ok();
}

#[test]
fn rejects_writing_core_lock_json() {
    let root = tmp_repo("lockfile");
    fs::write(root.join(CONFIG_DIR).join(LOCK_FILE_NAME), "{}").unwrap();
    for name in [
        "core-lock.json",
        "Core-Lock.JSON",
        "core/config/CORE-LOCK.json",
        "core-loc\u{212A}.json",
    ] {
        let result = propose_config_write(
            &root,
            name,
            FileMutationKind::Overwrite,
            "{\"tampered\":true}",
        );
        let error = result.unwrap_err().to_string();
        assert!(
            error.contains("cannot be written through config.write"),
            "{name}: {error}"
        );
    }
    fs::remove_dir_all(root).ok();
}

#[test]
fn rejects_a_prefix_that_only_looks_like_core_config() {
    let root = tmp_repo("lookalike");
    // "core/config-legacy/x.json" must NOT be treated as
    // "core/config/" + "-legacy/x.json" — strip_prefix only matches
    // the exact "core/config/" string, so this falls through to the
    // bare-filename branch and the whole string (containing '/') is
    // correctly rejected as a subpath.
    let result = propose_config_write(
        &root,
        "core/config-legacy/x.json",
        FileMutationKind::Create,
        "{}",
    );
    assert!(result.is_err());
    fs::remove_dir_all(root).ok();
}

#[test]
fn rejects_non_json_extension() {
    let root = tmp_repo("non-json-ext");
    let result = propose_config_write(&root, "notes.txt", FileMutationKind::Create, "hello");
    assert!(result.is_err());
    fs::remove_dir_all(root).ok();
}

#[test]
fn rejects_malformed_json_content_before_computing_a_diff() {
    let root = tmp_repo("malformed-json");
    let result = propose_config_write(
        &root,
        "budget.json",
        FileMutationKind::Create,
        "{ not valid json",
    );
    assert!(matches!(result, Err(CapabilityError::InvalidInput { .. })));
    fs::remove_dir_all(root).ok();
}

#[test]
fn apply_writes_valid_json_and_produces_evidence() {
    let root = tmp_repo("apply-ok");
    let outcome = apply_config_write(
        &root,
        "budget.json",
        FileMutationKind::Create,
        "{\"daily_limit\": 100}",
        Some("sess-1".into()),
    )
    .unwrap();
    let written = fs::read_to_string(root.join(CONFIG_DIR).join("budget.json")).unwrap();
    assert_eq!(written, "{\"daily_limit\": 100}");
    assert!(outcome.backup_path.is_none());
    fs::remove_dir_all(root).ok();
}

#[test]
fn apply_rejects_and_does_not_write_when_json_is_malformed() {
    let root = tmp_repo("apply-malformed");
    let result = apply_config_write(
        &root,
        "budget.json",
        FileMutationKind::Create,
        "{ nope",
        None,
    );
    assert!(result.is_err());
    assert!(!root.join(CONFIG_DIR).join("budget.json").exists());
    fs::remove_dir_all(root).ok();
}

#[test]
fn apply_backs_up_an_existing_config_file_before_overwriting() {
    let root = tmp_repo("apply-overwrite-backup");
    fs::write(
        root.join(CONFIG_DIR).join("rate-limits.json"),
        "{\"rpm\": 10}",
    )
    .unwrap();
    let outcome = apply_config_write(
        &root,
        "rate-limits.json",
        FileMutationKind::Overwrite,
        "{\"rpm\": 20}",
        None,
    )
    .unwrap();
    let backup_rel = outcome
        .backup_path
        .expect("overwrite must back up the original");
    assert_eq!(
        fs::read_to_string(root.join(backup_rel)).unwrap(),
        "{\"rpm\": 10}"
    );
    fs::remove_dir_all(root).ok();
}
