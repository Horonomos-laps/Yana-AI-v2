//! `file.patch` with real temporary files.

use super::*;
use crate::capability::patch::MatchLevel;

fn edit(old: &str, new: &str) -> FileEdit {
    FileEdit {
        old: old.to_string(),
        new: new.to_string(),
        replace_all: false,
    }
}

fn workspace(content: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let outer = tempfile::tempdir().unwrap();
    let root = outer.path().join("ws");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("f.txt"), content).unwrap();
    (outer, root)
}

#[test]
fn a_patch_goes_through_the_governed_write_with_a_diff_and_a_backup() {
    let (_keep, root) = workspace("alpha\nbeta\n");
    let (diff, _) = propose_file_patch(&root, "f.txt", &[edit("beta", "BETA")]).unwrap();
    assert!(
        diff.unified_diff.contains("- beta") && diff.unified_diff.contains("+ BETA"),
        "{}",
        diff.unified_diff
    );
    assert_eq!(
        std::fs::read_to_string(root.join("f.txt")).unwrap(),
        "alpha\nbeta\n",
        "proposing writes nothing"
    );
    let (outcome, reports) =
        apply_file_patch(&root, "f.txt", &[edit("beta", "BETA")], None).unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("f.txt")).unwrap(),
        "alpha\nBETA\n"
    );
    assert_eq!(reports[0].level, MatchLevel::Exact);
    assert_eq!(
        std::fs::read_to_string(root.join(outcome.backup_path.unwrap())).unwrap(),
        "alpha\nbeta\n"
    );
}

#[test]
fn paths_outside_the_repository_and_missing_files_are_refused() {
    let (keep, root) = workspace("x\n");
    std::fs::write(keep.path().join("outside.txt"), "secret\n").unwrap();
    for path in ["../outside.txt", "nope.txt", "/etc/hosts"] {
        assert!(
            apply_file_patch(&root, path, &[edit("secret", "x")], None).is_err(),
            "{path}"
        );
    }
    assert_eq!(
        std::fs::read_to_string(keep.path().join("outside.txt")).unwrap(),
        "secret\n"
    );
}

#[cfg(unix)]
#[test]
fn a_symlink_to_a_file_outside_is_not_followed() {
    let (keep, root) = workspace("x\n");
    std::fs::write(keep.path().join("outside.txt"), "secret\n").unwrap();
    std::os::unix::fs::symlink(keep.path().join("outside.txt"), root.join("link.txt")).unwrap();
    assert!(apply_file_patch(&root, "link.txt", &[edit("secret", "x")], None).is_err());
    assert_eq!(
        std::fs::read_to_string(keep.path().join("outside.txt")).unwrap(),
        "secret\n"
    );
}

#[test]
fn a_failed_match_leaves_the_file_untouched() {
    let (_keep, root) = workspace("alpha\n");
    assert!(apply_file_patch(
        &root,
        "f.txt",
        &[edit("alpha", "A"), edit("missing", "x")],
        None
    )
    .is_err());
    assert_eq!(
        std::fs::read_to_string(root.join("f.txt")).unwrap(),
        "alpha\n",
        "all or nothing"
    );
}

#[test]
fn a_binary_file_is_refused() {
    let (_keep, root) = workspace("x");
    std::fs::write(root.join("f.bin"), [0xff, 0xfe, 0x00]).unwrap();
    assert!(matches!(
        apply_file_patch(&root, "f.bin", &[edit("x", "y")], None),
        Err(CapabilityError::InvalidUtf8 { .. })
    ));
}

#[test]
fn parse_patch_call_reads_path_edits_and_defaults_replace_all_to_false() {
    let (path, edits) = parse_patch_call(r#"{"path":"a.rs","edits":[{"old":"x","new":"y"},{"old":"p","new":"q","replace_all":true}]}"#).unwrap();
    assert_eq!(path, "a.rs");
    assert_eq!(edits.len(), 2);
    assert!(!edits[0].replace_all);
    assert!(edits[1].replace_all);
}

#[test]
fn parse_patch_call_refuses_missing_fields_unknown_fields_and_bad_json() {
    assert!(parse_patch_call(r#"{"path":"a.rs"}"#).is_err());
    assert!(parse_patch_call(r#"{"edits":[]}"#).is_err());
    assert!(
        parse_patch_call(r#"{"path":"a.rs","edits":[{"old":"x","new":"y","replace_al":true}]}"#)
            .is_err(),
        "a misspelt flag must not become a silent single replace"
    );
    assert!(parse_patch_call(r#"{"path":"a.rs","edits":[],"extra":1}"#).is_err());
    assert!(parse_patch_call("nope").is_err());
}

#[test]
fn parse_patch_call_accepts_edits_sent_as_a_json_string_only_when_it_is_a_valid_array() {
    let stringified =
        serde_json::json!({ "path": "a.rs", "edits": "[{\"old\":\"x\",\"new\":\"y\"}]" })
            .to_string();
    let (path, edits) = parse_patch_call(&stringified).unwrap();
    assert_eq!(path, "a.rs");
    assert_eq!(edits[0].old, "x");
    assert!(!edits[0].replace_all);
    // The same strict checks still apply to the unwrapped content.
    let unknown = serde_json::json!({ "path": "a.rs", "edits": "[{\"old\":\"x\",\"new\":\"y\",\"replace_al\":true}]" }).to_string();
    assert!(parse_patch_call(&unknown).is_err());
    let broken = serde_json::json!({ "path": "a.rs", "edits": "[{\"old\": 'x', \"new\": \"y\"}]" })
        .to_string();
    let error = parse_patch_call(&broken).unwrap_err().to_string();
    assert!(error.contains("not a valid array"), "{error}");
    assert!(parse_patch_call(r#"{"path":"a.rs","edits":42}"#).is_err());
}
