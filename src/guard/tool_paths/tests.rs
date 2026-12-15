use super::*;
use crate::evidence::signing;
use serde_json::json;

fn key() -> String {
    signing::state_dir()
        .unwrap()
        .join("signing-key.hex")
        .to_string_lossy()
        .into_owned()
}

#[test]
fn every_read_and_write_tool_is_checked_by_its_own_path_field() {
    let k = key();
    for (tool, field) in [
        ("Read", "file_path"),
        ("Write", "file_path"),
        ("Edit", "file_path"),
        ("MultiEdit", "file_path"),
        ("NotebookEdit", "notebook_path"),
        ("read_file", "path"),
        ("write_file", "path"),
        ("edit_file", "path"),
        ("patch_file", "path"),
        ("create_file", "path"),
    ] {
        assert!(
            touches_signing_key(tool, &json!({ field: k })),
            "{tool}.{field}"
        );
    }
}

#[test]
fn ordinary_files_are_not_flagged() {
    for tool in [
        "Read",
        "Write",
        "NotebookEdit",
        "Grep",
        "Glob",
        "mcp__fs__read_file",
    ] {
        assert!(
            !touches_signing_key(
                tool,
                &json!({ "file_path": "src/main.rs", "path": "src", "notebook_path": "a.ipynb" })
            ),
            "{tool}"
        );
    }
    assert!(!touches_signing_key(
        "Write",
        &json!({ "file_path": "docs/x.md", "content": "see signing-key.hex in the docs" })
    ));
}

#[test]
fn grep_from_a_directory_above_the_state_dir_reaches_the_key() {
    let dir = signing::state_dir().unwrap();
    let parent = dir.parent().unwrap().to_string_lossy().into_owned();
    assert!(touches_signing_key(
        "Grep",
        &json!({ "pattern": "[0-9a-f]{64}", "path": parent })
    ));
    assert!(touches_signing_key(
        "Grep",
        &json!({ "pattern": "x", "path": dir.to_string_lossy() })
    ));
    assert!(touches_signing_key(
        "Grep",
        &json!({ "pattern": "x", "path": "/" })
    ));
    assert!(!touches_signing_key(
        "Grep",
        &json!({ "pattern": "signing-key.hex", "path": "src" })
    ));
}

#[test]
fn grep_and_glob_globs_that_name_the_key_are_flagged() {
    assert!(touches_signing_key(
        "Grep",
        &json!({ "pattern": "x", "path": "src", "glob": "signing-key.*" })
    ));
    assert!(touches_signing_key(
        "Glob",
        &json!({ "pattern": "**/signing-key.hex" })
    ));
    assert!(!touches_signing_key(
        "Glob",
        &json!({ "pattern": "src/**/*.rs" })
    ));
}

#[test]
fn mcp_tools_are_checked_on_every_string_value() {
    let k = key();
    assert!(touches_signing_key(
        "mcp__filesystem__read_file",
        &json!({ "path": k })
    ));
    assert!(touches_signing_key(
        "mcp__x__copy",
        &json!({ "from": k, "to": "/tmp/x" })
    ));
    assert!(touches_signing_key(
        "mcp__x__batch",
        &json!({ "items": [{ "file": k }] })
    ));
    assert!(!touches_signing_key(
        "mcp__x__read_file",
        &json!({ "path": "src/main.rs" })
    ));
}

#[test]
fn mcp_free_text_about_the_state_dir_is_not_refused() {
    for body in [
        "Set YANA_STATE_DIR to a dir outside the checkout",
        "The default is ~/.local/state/yana-ai/ on Linux",
    ] {
        assert!(
            !touches_signing_key("mcp__github__create_pull_request", &json!({ "body": body })),
            "{body}"
        );
    }
    // A literal key file name is still refused, even inside prose.
    assert!(touches_signing_key(
        "mcp__github__add_comment",
        &json!({ "body": "please cat signing-key.hex" })
    ));
    // A shell-like string that names the state dir as a path is a path.
    assert!(touches_signing_key(
        "mcp__x__read",
        &json!({ "p": "~/.local/state/yana-ai/checkpoints/a.json" })
    ));
}

#[test]
fn grep_with_a_list_of_paths_checks_every_entry() {
    let dir = signing::state_dir().unwrap();
    let parent = dir.parent().unwrap().to_string_lossy().into_owned();
    assert!(touches_signing_key(
        "Grep",
        &json!({ "pattern": "x", "path": ["src", parent] })
    ));
    assert!(!touches_signing_key(
        "Grep",
        &json!({ "pattern": "x", "path": ["src", "docs"] })
    ));
}

#[test]
fn the_checkpoint_files_in_the_state_dir_are_covered() {
    let cp = signing::state_dir()
        .unwrap()
        .join("checkpoints")
        .join("abc.json");
    assert!(touches_signing_key(
        "Read",
        &json!({ "file_path": cp.to_string_lossy() })
    ));
    assert!(touches_signing_key(
        "Write",
        &json!({ "file_path": cp.to_string_lossy() })
    ));
}

#[test]
fn unrelated_tools_are_not_checked() {
    assert!(!touches_signing_key("Bash", &json!({ "command": key() })));
    assert!(!touches_signing_key(
        "WebFetch",
        &json!({ "url": "https://x/signing-key.hex" })
    ));
}

#[test]
fn array_valued_paths_and_home_search_roots_are_covered() {
    let k = key();
    assert!(touches_signing_key("read_file", &json!({ "path": [k] })));
    assert!(touches_signing_key("Read", &json!({ "file_path": [k] })));
    assert!(!touches_signing_key(
        "read_file",
        &json!({ "path": ["src/main.rs"] })
    ));
    assert!(is_file_tool("Grep") && is_file_tool("read_file") && !is_file_tool("mcp__x__y"));
}
