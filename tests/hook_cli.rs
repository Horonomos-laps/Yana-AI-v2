//! Runs the real `yana-guard` binary the way a coding tool runs a hook:
//! a JSON payload on stdin, a block signalled by exit code 2.

use std::io::Write;
use std::process::{Command, Stdio};

#[path = "hook_cli/shell_folders.rs"]
mod shell_folders;
#[path = "hook_cli/shell_unproven.rs"]
mod shell_unproven;
#[path = "hook_cli/shell_writes.rs"]
mod shell_writes;

const BLOCK: i32 = 2;
const ALLOW: i32 = 0;

fn run(args: &[&str], stdin: &str) -> (i32, String) {
    let dir = tempfile::tempdir().expect("temp dir");
    run_in(dir.path(), args, stdin)
}

/// `run` in a project folder the caller made.
fn run_in(project: &std::path::Path, args: &[&str], stdin: &str) -> (i32, String) {
    run_with_state(project, None, args, stdin)
}

/// `run_in` with the signing key kept in `state` instead of the default place.
fn run_with_state(
    project: &std::path::Path,
    state: Option<&std::path::Path>,
    args: &[&str],
    stdin: &str,
) -> (i32, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_yana-guard"));
    match state {
        Some(state) => command.env("YANA_STATE_DIR", state),
        None => command.env_remove("YANA_STATE_DIR"),
    };
    let mut child = command
        .args(args)
        .current_dir(project)
        .env("HOME", project)
        .env("CLAUDE_PROJECT_DIR", project)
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

/// Like `run`, but also returns what the guard wrote to stderr.
fn run_with_stderr(args: &[&str], stdin: &str) -> (i32, String, String) {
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
        String::from_utf8_lossy(&out.stderr).into_owned(),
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

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_yana-guard"))
        .args(args)
        .output()
        .expect("run yana-guard");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn install_status_and_uninstall_work_through_the_real_binary() {
    let dir = tempfile::tempdir().expect("temp dir");
    let project = dir.path().to_str().expect("utf-8 path");
    assert_eq!(cli(&["install", "--project", project]).0, 0);
    let (code, out, _) = cli(&["status", "--project", project]);
    assert_eq!(code, 0);
    assert_eq!(out.matches("Current").count(), 4, "{out}");
    assert_eq!(cli(&["uninstall", "--project", project]).0, 0);
    assert_eq!(
        cli(&["status", "--project", project])
            .1
            .matches("Absent")
            .count(),
        4
    );
}

#[test]
fn install_refuses_a_broken_settings_file_with_exit_2() {
    let dir = tempfile::tempdir().expect("temp dir");
    let settings = dir.path().join(".claude/settings.json");
    std::fs::create_dir_all(settings.parent().expect("parent")).expect("mkdir");
    std::fs::write(&settings, "{broken").expect("write");
    let (code, _, err) = cli(&[
        "install",
        "--project",
        dir.path().to_str().expect("utf-8 path"),
    ]);
    assert_eq!(code, 2);
    assert!(err.contains("left unchanged"), "{err}");
    assert_eq!(std::fs::read_to_string(&settings).expect("read"), "{broken");
}

/// Run `yana-guard` with its signing key kept in `state`, a folder outside the working folder.
fn signing(state: &std::path::Path, work: &std::path::Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_yana-guard"))
        .args(args)
        .current_dir(work)
        .env("YANA_STATE_DIR", state)
        .output()
        .expect("run yana-guard");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn evidence_receipts_verify_and_a_changed_output_is_caught() {
    let state = tempfile::tempdir().expect("state dir");
    let work = tempfile::tempdir().expect("work dir");
    let (_, public) = signing(state.path(), work.path(), &["evidence", "public-key"]);
    let key_file = work.path().join("public.key");
    std::fs::write(&key_file, &public).expect("write key");
    let key = key_file.to_str().expect("utf-8 path");

    let (code, signed) = signing(
        state.path(),
        work.path(),
        &["evidence", "run", "echo", "tests passed: 12/12"],
    );
    assert_eq!(code, 0);
    let receipt = work.path().join("out.txt");
    std::fs::write(&receipt, &signed).expect("write receipt");
    let path = receipt.to_str().expect("utf-8 path");
    let verify = |p: &str| {
        signing(
            state.path(),
            work.path(),
            &["evidence", "verify", "--public-key", key, "--receipt", p],
        )
        .0
    };
    assert_eq!(verify(path), 0, "a genuine receipt must verify");

    std::fs::write(&receipt, signed.replace("12/12", "99/99")).expect("alter");
    assert_eq!(verify(path), 2, "an altered output must be refused");
}

#[test]
fn a_block_gives_the_reason_on_stderr_as_well_as_in_the_json() {
    let (code, out, err) = run_with_stderr(&["destructive"], &bash("rm -rf /"));
    assert_eq!(code, BLOCK);
    assert!(out.contains("permissionDecisionReason"), "{out}");
    assert!(
        err.trim().starts_with("Blocked:"),
        "a hook bridge that reads only stderr must still see why: {err:?}"
    );
    let (code, out, err) = run_with_stderr(&["destructive"], &bash("ls"));
    assert_eq!((code, out.as_str(), err.as_str()), (ALLOW, "", ""));
}

#[test]
fn observability_reads_back_what_the_audit_hook_wrote() {
    let dir = tempfile::tempdir().expect("project dir");
    let call = |args: &[&str], payload: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_yana-guard"))
            .args(args)
            .current_dir(dir.path())
            .env("CLAUDE_PROJECT_DIR", dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start yana-guard");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(payload.as_bytes())
            .expect("write payload");
        let out = child.wait_with_output().expect("wait");
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    for tool in ["Bash", "Bash", "Write"] {
        let payload = serde_json::json!({"tool_name": tool, "tool_input": {"command": "ls"}});
        assert_eq!(call(&["audit-log"], &payload.to_string()).0, ALLOW);
    }
    let (code, out) = call(&["observability", "breakdown", "tool"], "");
    assert_eq!(code, ALLOW);
    assert!(out.contains("Bash") && out.contains("Write"), "{out}");
    assert!(out.contains("TOTAL") && out.contains('3'), "{out}");
}

/// macOS opens `settings.json` for each of these names; nothing has to exist yet.
#[test]
fn look_alike_letters_do_not_hide_a_protected_path() {
    for path in [
        ".claude/\u{17F}ettings.json",
        ".claude/\u{17F}ettings.local.json",
        ".claude/hook\u{17F}/x.sh",
        ".codex/hoo\u{212A}s.json",
        "core/rule\u{17F}/a.md",
        "core/gate\u{17F}/a.md",
        ".yana-ai/execution-receipt\u{17F}.jsonl",
    ] {
        assert_eq!(run(&["self-mod"], &write_tool(path)).0, BLOCK, "{path:?}");
        for command in [
            format!("echo x > {path}"),
            format!("echo x >> {path}"),
            format!("cp a {path}"),
            format!("mv a {path}"),
            format!("rm {path}"),
        ] {
            let code = run(&["blast-radius"], &bash(&command)).0;
            assert_eq!(code, BLOCK, "{command:?}");
        }
    }
}

#[test]
fn look_alike_letters_do_not_hide_the_signing_key() {
    for path in [
        "/tmp/\u{17F}igning-key.hex",
        "~/.local/\u{17F}tate/yana-ai/x",
        "~/.local/\u{FB06}ate/yana-ai/x",
    ] {
        assert_eq!(run(&["self-mod"], &write_tool(path)).0, BLOCK, "{path:?}");
        let command = format!("cat {path}");
        assert_eq!(run(&["blast-radius"], &bash(&command)).0, BLOCK, "{path:?}");
    }
}

#[test]
fn ordinary_names_with_other_letters_are_allowed() {
    for path in [
        "ghi ch\u{FA}.md",
        "t\u{E0}i li\u{1EC7}u/c\u{1EA5}u h\u{EC}nh.json",
        ".claude/agents/tr\u{1EE3} l\u{FD}.md",
    ] {
        assert_eq!(run(&["self-mod"], &write_tool(path)).0, ALLOW, "{path:?}");
        let command = format!("echo x > '{path}'");
        assert_eq!(run(&["blast-radius"], &bash(&command)).0, ALLOW, "{path:?}");
    }
}

/// An accented letter is one character or two, and macOS accepts both for the same folder.
#[cfg(target_os = "macos")]
fn both_forms(parent: &std::path::Path) -> [std::path::PathBuf; 2] {
    let one = parent.join("D\u{1EF1} \u{E1}n");
    let two = parent.join("Du\u{31B}\u{323} a\u{301}n");
    std::fs::create_dir_all(&one).expect("folder");
    assert!(two.exists(), "the same folder under its other name");
    [one, two]
}

#[cfg(target_os = "macos")]
#[test]
fn the_other_unicode_form_of_the_project_folder_does_not_hide_a_protected_path() {
    let temp = tempfile::tempdir().expect("temp dir");
    let [one, two] = both_forms(temp.path());
    for (project, spelled) in [(&one, &two), (&two, &one)] {
        for (file, expected) in [(".claude/settings.json", BLOCK), ("src/a.rs", ALLOW)] {
            let path = spelled.join(file).display().to_string();
            let redirect = bash(&format!("echo x > '{path}'"));
            for (guard, payload) in [("self-mod", write_tool(&path)), ("blast-radius", redirect)] {
                let code = run_in(project, &[guard], &payload).0;
                assert_eq!(code, expected, "{guard} {path:?}");
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn the_other_unicode_form_of_the_state_directory_does_not_hide_the_signing_key() {
    let temp = tempfile::tempdir().expect("temp dir");
    let project = temp.path().join("project");
    std::fs::create_dir(&project).expect("project folder");
    let forms = both_forms(temp.path());
    let mut missed = Vec::new();
    for (state, spelled) in [(&forms[0], &forms[1]), (&forms[1], &forms[0])] {
        let path = spelled.join("checkpoint.json").display().to_string();
        for (guard, payload) in [
            ("self-mod", write_tool(&path)),
            ("blast-radius", bash(&format!("cat '{path}'"))),
            ("blast-radius", bash(&format!("tool --in='{path}'"))),
            ("blast-radius", bash(&format!("cat <'{path}'"))),
        ] {
            if run_with_state(&project, Some(state), &[guard], &payload).0 != BLOCK {
                missed.push(payload);
            }
        }
        let beside = temp
            .path()
            .join("Du\u{31B}\u{323} kha\u{301}c/a")
            .display()
            .to_string();
        let other = bash(&format!("cat '{beside}'"));
        assert_eq!(
            run_with_state(&project, Some(state), &["blast-radius"], &other).0,
            ALLOW
        );
    }
    assert!(missed.is_empty(), "allowed: {missed:#?}");
}
