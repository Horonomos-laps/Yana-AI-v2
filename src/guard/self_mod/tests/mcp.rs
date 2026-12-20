use super::*;

fn mcp(tool: &str, input: serde_json::Value) -> i32 {
    run(&serde_json::json!({ "tool_name": tool, "tool_input": input }).to_string())
}

#[test]
fn an_mcp_path_with_a_space_in_the_project_root_is_still_checked() {
    let _env = super::super::super::blast_paths::env_test_guard();
    std::env::set_var("YANA_REPO_ROOT", "/Users/John Smith/proj");
    let spaced = mcp(
        "mcp__filesystem__write_file",
        serde_json::json!({ "path": "/Users/John Smith/proj/.claude/settings.json" }),
    );
    let fine = mcp(
        "mcp__filesystem__write_file",
        serde_json::json!({ "path": "/Users/John Smith/proj/src/main.rs" }),
    );
    std::env::remove_var("YANA_REPO_ROOT");
    assert_eq!(spaced, 2);
    assert_eq!(fine, 0);
}

#[test]
fn a_very_long_dotdot_path_and_a_file_uri_are_still_checked() {
    let _env = super::super::super::blast_paths::env_test_guard();
    let long = format!("{}.claude/settings.json", "a/../".repeat(300));
    assert_eq!(
        mcp(
            "mcp__filesystem__write_file",
            serde_json::json!({ "path": long })
        ),
        2
    );
    std::env::set_var("YANA_REPO_ROOT", "/work/repo");
    let uri = mcp(
        "mcp__filesystem__write_file",
        serde_json::json!({ "uri": "file:///work/repo/.claude/settings.json" }),
    );
    let back = mcp(
        "mcp__filesystem__write_file",
        serde_json::json!({ "path": "\\work\\repo\\.claude\\settings.local.json" }),
    );
    std::env::remove_var("YANA_REPO_ROOT");
    assert_eq!(uri, 2);
    assert_eq!(back, 2, "backslash separators are read as slashes");
}

#[test]
fn mcp_tools_without_a_write_word_in_the_name_are_still_checked() {
    for tool in [
        "mcp__fs__mv",
        "mcp__fs__rm",
        "mcp__fs__touch",
        "mcp__fs__chmod",
        "mcp__fs__set_contents",
        "mcp__x__modify",
    ] {
        assert_eq!(
            mcp(tool, serde_json::json!({ "path": ".claude/settings.json" })),
            2,
            "{tool}"
        );
    }
    assert_eq!(
        mcp(
            "mcp__fs__get_file_info",
            serde_json::json!({ "path": ".claude/settings.json" })
        ),
        0,
        "read-only names stay allowed"
    );
}

#[test]
fn a_relative_target_is_also_read_against_the_hook_cwd() {
    let cwd = std::env::current_dir().unwrap();
    let forms = spellings("hooks/guard-self-mod.sh");
    assert!(
        forms
            .iter()
            .any(|s| *s == cwd.join("hooks/guard-self-mod.sh").to_string_lossy()),
        "{forms:?}"
    );
    let _env = super::super::super::blast_paths::env_test_guard();
    let parent = cwd.parent().unwrap();
    std::env::set_var("YANA_REPO_ROOT", parent);
    let name = cwd.file_name().unwrap().to_string_lossy().into_owned();
    let hit = spellings("hooks/x.sh")
        .iter()
        .find_map(|t| protected_hit(t, &[format!("{name}/hooks")]));
    std::env::remove_var("YANA_REPO_ROOT");
    assert!(
        hit.is_some(),
        "a relative path under the cwd lands in the protected directory"
    );
    assert_eq!(spellings("/abs/x").len(), 1);
}

#[test]
fn bypasses_found_in_review_are_closed_end_to_end() {
    let _env = super::super::super::blast_paths::env_test_guard();
    std::env::set_var("YANA_REPO_ROOT", "/work/repo");
    let long = format!("{}.claude/settings.json", "a/../".repeat(7000));
    let cases: Vec<(&str, serde_json::Value)> = vec![
        (
            "mcp__filesystem__write_file",
            serde_json::json!({ "path": long }),
        ),
        (
            "mcp__filesystem__write_file",
            serde_json::json!({ "uri": "file://localhost/work/repo/.claude/settings.json" }),
        ),
        (
            "mcp__filesystem__write_file",
            serde_json::json!({ "uri": "FILE:///work/repo/.claude/settings.json" }),
        ),
        (
            "mcp__filesystem__write_file",
            serde_json::json!({ "uri": "file:/work/repo/.claude/settings.json" }),
        ),
        (
            "mcp__filesystem__write_file",
            serde_json::json!({ "uri": "file:///work/repo/.claude/settings.json?x=1" }),
        ),
        (
            "mcp__filesystem__write_file",
            serde_json::json!({ "path": "/work/repo/.claude/settings%2Ejson" }),
        ),
        (
            "mcp__filesystem__write_file",
            serde_json::json!({ "path": "/work/repo/.claude/settings.json." }),
        ),
        (
            "mcp__x__write_files",
            serde_json::json!({ "files": { ".claude/settings.json": "{}" } }),
        ),
        (
            "mcp__x__write_files",
            serde_json::json!({ "edits": "[{\"path\": \".claude/settings.json\"}]" }),
        ),
        (
            "mcp__x__apply_patch",
            serde_json::json!({ "patch": "*** Begin Patch\n*** Update File: .claude/settings.json\n*** End Patch" }),
        ),
        (
            "mcp__x__run_command",
            serde_json::json!({ "command": "echo '{}' > .claude/settings.json" }),
        ),
        (
            "mcp__x__bash",
            serde_json::json!({ "cmd": "rm -rf core/rules" }),
        ),
        (
            "mcp__fs__rm_target",
            serde_json::json!({ "path": ".claude/settings.json" }),
        ),
        (
            "mcp__headless__run_command",
            serde_json::json!({ "path": ".claude/settings.json" }),
        ),
        (
            "mcp__file-viewer__mv",
            serde_json::json!({ "path": ".claude/settings.json" }),
        ),
    ];
    let denied: Vec<i32> = cases.iter().map(|(t, i)| mcp(t, i.clone())).collect();
    // Calls that must stay allowed.
    let allowed = [
        (
            "mcp__github__create_pull_request",
            serde_json::json!({ "title": "src/guard/self_mod.rs: handle X", "body": "core/rules/00-meta.md needs an update", "head": "fix" }),
        ),
        (
            "mcp__slack__post_message",
            serde_json::json!({ "channel": "gates", "text": "see .gitignore" }),
        ),
        (
            "mcp__gmail__send",
            serde_json::json!({ "body": "core/hooks/x.sh is fixed" }),
        ),
        (
            "mcp__fs__read_file",
            serde_json::json!({ "path": ".claude/settings.json" }),
        ),
        (
            "mcp__x__run_command",
            serde_json::json!({ "command": "cargo test" }),
        ),
    ];
    let ok: Vec<i32> = allowed.iter().map(|(t, i)| mcp(t, i.clone())).collect();
    std::env::remove_var("YANA_REPO_ROOT");
    assert!(denied.iter().all(|rc| *rc == 2), "{denied:?}");
    assert!(ok.iter().all(|rc| *rc == 0), "{ok:?}");
}

#[test]
fn the_signing_key_is_found_through_mcp_encodings_and_keys() {
    for input in [
        serde_json::json!({ "path": "x/signing-key%2Ehex" }),
        serde_json::json!({ "path": "file:///x/signing%2Dkey.hex" }),
        serde_json::json!({ "x/signing-key.hex": 1 }),
        serde_json::json!({ "args": "[\"x/signing-key.hex\"]" }),
        serde_json::json!({ "path": "x/signing-key.hex " }),
    ] {
        assert_eq!(mcp("mcp__fs__read_file", input.clone()), 2, "{input}");
    }
    assert_eq!(
        mcp(
            "MCP__fs__read_file",
            serde_json::json!({ "path": "x/signing-key.hex" })
        ),
        2
    );
    assert_eq!(
        mcp(
            "mcp__fs__read_file",
            serde_json::json!({ "path": "x/notes.hex" })
        ),
        0
    );
}

#[test]
fn a_path_with_padding_is_still_checked_and_a_huge_call_is_refused() {
    let _env = super::super::super::blast_paths::env_test_guard();
    std::env::set_var("YANA_REPO_ROOT", "/work/repo");
    let padded = mcp(
        "mcp__fs__write_file",
        serde_json::json!({ "path": ".claude/settings.json\n" }),
    );
    let header = mcp(
        "mcp__x__apply_patch",
        serde_json::json!({ "patch": "*** Update File: .claude/settings.json" }),
    );
    let shell = mcp(
        "mcp__desktop-commander__start_process",
        serde_json::json!({ "command": "echo x > .claude/settings.json" }),
    );
    let many: Vec<String> = (0..20_001).map(|i| format!("a/{i}.rs")).collect();
    let huge = mcp("mcp__fs__write_files", serde_json::json!({ "files": many }));
    std::env::remove_var("YANA_REPO_ROOT");
    assert_eq!((padded, header, shell, huge), (2, 2, 2, 2));
}

#[test]
fn a_relative_path_with_whitespace_in_its_name_is_not_checked() {
    // Documented limit (docs/RECEIPT-SIGNING.md): a string with whitespace is prose.
    // This test pins the behaviour so a change to it is a decision, not an accident.
    assert_eq!(
        mcp(
            "mcp__fs__write_file",
            serde_json::json!({ "path": "core/rules/my rule.md" })
        ),
        0
    );
}
