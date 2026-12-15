use super::*;

// ── Regression tests for the 2026-07-11 MCP tool-call coverage fix ─────
// Before this fix, cmd_destructive() only ever read `.tool_input.command`
// — an MCP tool call (tool_name like mcp__<server>__<tool>) whose
// command lived under a server-specific key (cmd, script, nested
// params.command, ...) produced an empty command string and silently
// allowed, regardless of what the call actually did.

#[test]
fn tokenize_key_splits_snake_case() {
    assert_eq!(tokenize_key("shell_command"), vec!["shell", "command"]);
}

#[test]
fn tokenize_key_splits_camel_case() {
    assert_eq!(tokenize_key("executeScript"), vec!["execute", "script"]);
    assert_eq!(tokenize_key("shellCommand"), vec!["shell", "command"]);
}

#[test]
fn tokenize_key_single_word_stays_one_token() {
    assert_eq!(tokenize_key("description"), vec!["description"]);
    assert_eq!(tokenize_key("command"), vec!["command"]);
}

#[test]
fn is_command_like_key_matches_exact_tokens_only() {
    assert!(is_command_like_key("command"));
    assert!(is_command_like_key("cmd"));
    assert!(is_command_like_key("shell_command"));
    assert!(is_command_like_key("executeScript"));
    assert!(is_command_like_key("params_script"));
}

#[test]
fn is_command_like_key_rejects_substring_false_positives() {
    // "description" contains the raw substring "script" — must NOT
    // match. This is the exact bug this design was written to avoid:
    // a ticket/notes-style MCP tool's free-text description field would
    // otherwise false-positive-trigger the destructive-command scan.
    assert!(!is_command_like_key("description"));
    assert!(!is_command_like_key("content"));
    assert!(!is_command_like_key("message"));
    assert!(!is_command_like_key("prompt"));
    assert!(!is_command_like_key("recommendation")); // contains "command" as substring, must not match on that
}

#[test]
fn collect_command_like_strings_finds_nested_value_ignores_sibling_prose() {
    let v = serde_json::json!({
        "description": "never run rm -rf in prod",
        "params": { "command": "rm -rf /tmp/x" }
    });
    let mut out = Vec::new();
    collect_command_like_strings(&v, &mut out);
    assert_eq!(out, vec!["rm -rf /tmp/x".to_string()]);
}

#[test]
fn collect_command_like_strings_finds_camel_case_key_at_top_level() {
    let v = serde_json::json!({ "shellCommand": "git push --force origin main" });
    let mut out = Vec::new();
    collect_command_like_strings(&v, &mut out);
    assert_eq!(out, vec!["git push --force origin main".to_string()]);
}

#[test]
fn collect_command_like_strings_descends_into_arrays() {
    let v = serde_json::json!({ "steps": [ { "cmd": "rm -rf /tmp/y" } ] });
    let mut out = Vec::new();
    collect_command_like_strings(&v, &mut out);
    assert_eq!(out, vec!["rm -rf /tmp/y".to_string()]);
}

#[test]
fn check_command_denies_rm_rf_regardless_of_source() {
    // check_command has no notion of "which JSON key did this come
    // from" — that filtering happens earlier, in
    // collect_command_like_strings' key matching (tested above). This
    // just confirms the extracted-and-passed-through path still denies.
    assert!(check_command("rm -rf /tmp/x").is_some());
}

// ── Regression tests for the 2026-07-11 security/code-auditor review
// findings on the initial MCP coverage change. Both were verified live
// bypasses before these fixes.

#[test]
fn tokenize_key_splits_acronym_to_word_boundary() {
    // "SQLCommand": an all-caps acronym run (S,Q,L) followed by a new
    // capitalized word ("Command") — the original rule (split only on
    // lowercase/digit -> uppercase) never inserted a boundary here,
    // producing the single blob "sqlcommand", which matches nothing.
    assert_eq!(tokenize_key("SQLCommand"), vec!["sql", "command"]);
    assert_eq!(tokenize_key("URLExecScript"), vec!["url", "exec", "script"]);
}

#[test]
fn tokenize_key_ordinary_camel_case_unaffected_by_acronym_fix() {
    assert_eq!(tokenize_key("shellCommand"), vec!["shell", "command"]);
    assert_eq!(tokenize_key("executeScript"), vec!["execute", "script"]);
}

#[test]
fn is_command_like_key_matches_acronym_prefixed_key() {
    assert!(is_command_like_key("SQLCommand"));
}

#[test]
fn collect_command_like_strings_finds_value_under_acronym_prefixed_key() {
    let v = serde_json::json!({ "SQLCommand": "DROP TABLE users;" });
    let mut out = Vec::new();
    collect_command_like_strings(&v, &mut out);
    assert_eq!(out, vec!["DROP TABLE users;".to_string()]);
}

#[test]
fn collect_command_like_strings_extracts_array_of_strings_under_plural_key() {
    // "commands" (plural) is in COMMAND_LIKE_KEYS specifically for this
    // shape — a batch/sequential-exec MCP tool. Before this fix, an
    // array value was recursed into looking for nested OBJECTS only;
    // bare string elements were silently dropped.
    let v = serde_json::json!({ "commands": ["rm -rf /tmp/x", "echo ok"] });
    let mut out = Vec::new();
    collect_command_like_strings(&v, &mut out);
    assert_eq!(
        out,
        vec!["rm -rf /tmp/x".to_string(), "echo ok".to_string()]
    );
}

#[test]
fn collect_command_like_strings_array_of_objects_still_works_after_array_fix() {
    // Regression check: the array-of-strings fix must not break the
    // pre-existing array-of-objects case.
    let v = serde_json::json!({ "steps": [ { "cmd": "rm -rf /tmp/y" } ] });
    let mut out = Vec::new();
    collect_command_like_strings(&v, &mut out);
    assert_eq!(out, vec!["rm -rf /tmp/y".to_string()]);
}

#[test]
fn collect_command_like_strings_respects_max_depth() {
    // Build a payload nested well past MAX_COLLECT_DEPTH with the
    // command-shaped value at the very bottom — it must NOT be found
    // (proves the cap actually stops recursion), and this must not
    // stack-overflow regardless.
    let mut v = serde_json::json!({ "command": "rm -rf /tmp/deep" });
    for _ in 0..(MAX_COLLECT_DEPTH + 10) {
        v = serde_json::json!({ "wrapper": v });
    }
    let mut out = Vec::new();
    collect_command_like_strings(&v, &mut out);
    assert!(
        out.is_empty(),
        "value past MAX_COLLECT_DEPTH must not be collected"
    );
}

#[test]
fn collect_command_like_strings_within_max_depth_still_found() {
    let mut v = serde_json::json!({ "command": "rm -rf /tmp/shallow" });
    for _ in 0..(MAX_COLLECT_DEPTH - 5) {
        v = serde_json::json!({ "wrapper": v });
    }
    let mut out = Vec::new();
    collect_command_like_strings(&v, &mut out);
    assert_eq!(out, vec!["rm -rf /tmp/shallow".to_string()]);
}
