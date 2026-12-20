//! Behavior tests for `map show`, the agent blast-radius report. A false LOW is
//! the dangerous failure here, so classification is pinned for each source
//! (Claude settings, MCP config, workflow permissions) and the roll-up.

mod workflows;

use super::*;
use std::fs;
use tempfile::{tempdir, TempDir};

fn dir() -> (TempDir, String) {
    let d = tempdir().unwrap();
    let t = d.path().to_str().unwrap().to_string();
    (d, t)
}

fn write(d: &TempDir, rel: &str, body: &str) {
    let p = d.path().join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, body).unwrap();
}

fn settings(d: &TempDir, body: serde_json::Value) {
    write(d, ".claude/settings.json", &body.to_string());
}

fn mcp(d: &TempDir, servers: serde_json::Value) -> Vec<McpServer> {
    write(
        d,
        ".mcp.json",
        &serde_json::json!({"mcpServers": servers}).to_string(),
    );
    scan_mcp(d.path().to_str().unwrap())
}

fn wf(d: &TempDir, name: &str, body: &str) {
    write(d, &format!(".github/workflows/{name}"), body);
}

// ── Claude settings ──────────────────────────────────────────────────────────

#[test]
fn missing_or_invalid_settings_are_reported_as_not_found() {
    let (d, t) = dir();
    assert!(!scan_claude_settings(&t).found);
    write(&d, ".claude/settings.json", "{nope");
    assert!(!scan_claude_settings(&t).found);
}

#[test]
fn a_settings_file_with_only_deny_rules_does_not_crash_the_scan() {
    let (d, t) = dir();
    settings(
        &d,
        serde_json::json!({"permissions": {"deny": ["Bash(rm -rf*)"]}}),
    );
    let ca = scan_claude_settings(&t);
    assert!(ca.found && !ca.dangerous);
    assert!(ca.shell.level.is_empty());
}

#[test]
fn allowed_tools_set_shell_read_and_write_levels() {
    let (d, t) = dir();
    settings(
        &d,
        serde_json::json!({"allowedTools": ["Bash", "Read", "Edit"]}),
    );
    let ca = scan_claude_settings(&t);
    assert_eq!(
        (
            ca.shell.level.as_str(),
            ca.file_read.level.as_str(),
            ca.file_write.level.as_str()
        ),
        ("HIGH", "MEDIUM", "HIGH")
    );
    assert!(ca.dangerous);
}

#[test]
fn permission_patterns_set_shell_git_and_network_access() {
    let (d, t) = dir();
    settings(
        &d,
        serde_json::json!({"permissions": {"allow": ["Bash(ls)", "Bash(git push*)", "WebFetch"]}}),
    );
    let ca = scan_claude_settings(&t);
    assert_eq!(ca.shell.level, "HIGH");
    assert!(ca.shell.detail.starts_with("2 Bash"), "{}", ca.shell.detail);
    assert_eq!(
        (ca.git.level.as_str(), ca.network.level.as_str()),
        ("HIGH", "MEDIUM")
    );
    assert!(ca.dangerous);
}

#[test]
fn read_only_and_search_permissions_are_not_dangerous() {
    let (d, t) = dir();
    settings(
        &d,
        serde_json::json!({"allowedTools": ["Read"], "permissions": {"allow": ["WebSearch"]}}),
    );
    let ca = scan_claude_settings(&t);
    assert!(!ca.dangerous);
    assert_eq!(ca.network.level, "MEDIUM");
}

// ── MCP servers ──────────────────────────────────────────────────────────────

#[test]
fn no_mcp_config_means_no_servers_and_both_locations_and_keys_are_read() {
    let (d, t) = dir();
    assert!(scan_mcp(&t).is_empty());
    write(
        &d,
        ".claude/mcp.json",
        r#"{"servers":{"docs":{"command":"x"}}}"#,
    );
    assert_eq!(scan_mcp(&t)[0].name, "docs");
}

#[test]
fn an_unparseable_first_config_falls_through_to_the_next_location() {
    let (d, t) = dir();
    write(&d, ".mcp.json", "{oops");
    write(
        &d,
        ".claude/mcp.json",
        r#"{"mcpServers":{"docs":{"command":"x"}}}"#,
    );
    assert_eq!(scan_mcp(&t).len(), 1);
}

#[test]
fn transport_is_explicit_then_stdio_for_a_command_then_unknown() {
    let (d, _) = dir();
    let s = mcp(
        &d,
        serde_json::json!({
            "a": {"transport": "sse", "url": "u"}, "b": {"command": "x"}, "c": {}
        }),
    );
    let t = |n: &str| s.iter().find(|m| m.name == n).unwrap().transport.clone();
    assert_eq!(
        (t("a").as_str(), t("b").as_str(), t("c").as_str()),
        ("sse", "stdio", "unknown")
    );
}

#[test]
fn capabilities_and_risk_follow_the_server_name() {
    let (d, _) = dir();
    let s = mcp(
        &d,
        serde_json::json!({
            "filesystem": {}, "github": {}, "postgres": {}, "playwright": {}, "brave-search": {}, "docs": {}
        }),
    );
    let by = |n: &str| s.iter().find(|m| m.name == n).unwrap();
    assert_eq!(by("filesystem").risk, "HIGH");
    assert!(by("github").capabilities.contains(&"git-write".to_string()));
    assert!(by("postgres")
        .capabilities
        .contains(&"db-write".to_string()));
    assert_eq!(
        (
            by("playwright").capabilities.as_slice(),
            by("playwright").risk.as_str()
        ),
        (&["browser-exec".to_string()][..], "HIGH")
    );
    assert_eq!(by("brave-search").risk, "MEDIUM");
    assert_eq!(
        (by("docs").capabilities.as_slice(), by("docs").risk.as_str()),
        (&["unknown".to_string()][..], "LOW")
    );
}

#[test]
fn a_read_only_argument_drops_write_capabilities_and_a_write_argument_adds_one() {
    let (d, _) = dir();
    let s = mcp(
        &d,
        serde_json::json!({
            "files-ro": {"args": ["--read-only"]}, "docs": {"args": ["--allow-write"]}
        }),
    );
    let by = |n: &str| s.iter().find(|m| m.name == n).unwrap();
    assert_eq!(by("files-ro").risk, "MEDIUM");
    assert!(!by("files-ro")
        .capabilities
        .iter()
        .any(|c| c.contains("write")));
    assert_eq!(by("docs").risk, "HIGH");
}

// ── roll-up and output ───────────────────────────────────────────────────────

fn server(risk: &str) -> McpServer {
    McpServer {
        name: "s".into(),
        transport: "stdio".into(),
        capabilities: vec![],
        risk: risk.into(),
    }
}

fn workflow(risk: &str) -> WfPermissions {
    WfPermissions {
        file: "w.yml".into(),
        write_perms: vec![],
        has_secrets: false,
        risk: risk.into(),
    }
}

#[test]
fn overall_risk_takes_the_highest_source_and_dangerous_settings_force_high() {
    let calm = ClaudeAccess::default();
    assert_eq!(overall_risk(&calm, &[], &[]), "LOW");
    assert_eq!(overall_risk(&calm, &[server("MEDIUM")], &[]), "MEDIUM");
    assert_eq!(overall_risk(&calm, &[], &[workflow("MEDIUM")]), "MEDIUM");
    assert_eq!(overall_risk(&calm, &[server("HIGH")], &[]), "HIGH");
    assert_eq!(overall_risk(&calm, &[], &[workflow("HIGH")]), "HIGH");
    let dangerous = ClaudeAccess {
        dangerous: true,
        ..Default::default()
    };
    assert_eq!(overall_risk(&dangerous, &[], &[]), "HIGH");
}

#[test]
fn the_report_renders_in_both_formats_for_a_tree_with_every_source() {
    let (d, t) = dir();
    settings(
        &d,
        serde_json::json!({"permissions": {"deny": ["x"], "allow": ["Bash(ls)"]}}),
    );
    write(
        &d,
        ".mcp.json",
        r#"{"mcpServers":{"filesystem":{"command":"x"}}}"#,
    );
    wf(
        &d,
        "w.yml",
        "permissions:\n  contents: write\nenv:\n  T: ${{ secrets.T }}\n",
    );
    assert!(cmd_map(&t, false).is_ok());
    assert!(cmd_map(&t, true).is_ok());
    let (empty, te) = dir();
    let _keep = &empty;
    assert!(cmd_map(&te, false).is_ok());
}
