//! Runs the real `yana-guard` binary the way a coding tool runs a hook:
//! a JSON payload on stdin, a block signalled by exit code 2.

use std::io::Write;
use std::process::{Command, Stdio};

const BLOCK: i32 = 2;
const ALLOW: i32 = 0;

fn run(args: &[&str], stdin: &str) -> (i32, String) {
    let dir = tempfile::tempdir().expect("temp dir");
    let mut child = Command::new(env!("CARGO_BIN_EXE_yana-guard"))
        .args(args)
        .current_dir(dir.path())
        .env("HOME", dir.path())
        .env("CLAUDE_PROJECT_DIR", dir.path())
        .env_remove("YANA_STATE_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start yana-guard");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("write payload");
    let out = child.wait_with_output().expect("wait");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn bash(command: &str) -> String {
    serde_json::json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": command}}).to_string()
}

fn write_tool(path: &str) -> String {
    serde_json::json!({"hook_event_name": "PreToolUse", "tool_name": "Write", "tool_input": {"file_path": path, "content": "x"}}).to_string()
}

#[test]
fn destructive_allows_ordinary_commands() {
    for cmd in ["ls -la", "git status", "echo hello"] {
        assert_eq!(run(&["destructive"], &bash(cmd)).0, ALLOW, "{cmd}");
    }
}

#[test]
fn destructive_blocks_the_dangerous_ones_with_a_deny_message() {
    for cmd in [
        "rm -rf /",
        "rm -rf ~/project",
        "git push --force origin main",
        "git reset --hard HEAD~3",
        "DROP TABLE users;",
    ] {
        let (code, out) = run(&["destructive"], &bash(cmd));
        assert_eq!(code, BLOCK, "{cmd}");
        assert!(
            out.contains("\"permissionDecision\""),
            "{cmd} gave no deny JSON: {out}"
        );
    }
}

#[test]
fn destructive_blocks_a_command_hidden_inside_an_interpreter() {
    let (code, _) = run(
        &["destructive"],
        &bash("python3 -c \"import os; os.system('rm -rf /')\""),
    );
    assert_eq!(code, BLOCK);
}

#[test]
fn destructive_fails_closed_on_invalid_json_and_allows_empty_input() {
    assert_eq!(run(&["destructive"], "{not json").0, BLOCK);
    assert_eq!(run(&["destructive"], "").0, ALLOW);
}

#[test]
fn self_mod_blocks_writes_to_the_safety_surface_only() {
    assert_eq!(
        run(
            &["self-mod"],
            &write_tool("core/rules/00-meta-rule-enforcer.md")
        )
        .0,
        BLOCK
    );
    assert_eq!(run(&["self-mod"], &write_tool("src/app.rs")).0, ALLOW);
}

#[test]
fn blast_radius_allows_a_small_command() {
    assert_eq!(run(&["blast-radius"], &bash("ls")).0, ALLOW);
}
