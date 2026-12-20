#![cfg(feature = "yana-rt")]

use std::process::Command;

const TEST_VALUE: &str = "synthetic-test-value-status-must-not-echo";

fn command() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_yana-rt"));
    cmd.env_clear();
    cmd
}

#[cfg(target_os = "linux")]
#[test]
fn status_ignores_a_planted_secret_tool() {
    let system_tools = [
        "/usr/bin/secret-tool",
        "/bin/secret-tool",
        "/run/current-system/sw/bin/secret-tool",
    ];
    if system_tools
        .iter()
        .any(|path| std::path::Path::new(path).exists())
    {
        // The command would ask the developer's real key store.
        eprintln!("skipped: this machine has a system secret-tool");
        return;
    }
    let mut executed = Vec::new();
    for path in [".", ":/nonexistent", "/usr/bin:", ""] {
        let scratch = tempfile::tempdir().unwrap();
        let mut command = command();
        planted_program::install(&mut command, scratch.path(), "secret-tool");
        let result = command
            .env("PATH", path)
            .args(["os", "credential", "status", "--json"])
            .output()
            .unwrap();
        assert!(result.status.success());
        assert!(result.stderr.is_empty());
        assert!(serde_json::from_slice::<serde_json::Value>(&result.stdout)
            .unwrap()
            .is_array());
        if scratch.path().join("ran").exists() {
            executed.push(path);
        }
    }
    assert!(
        executed.is_empty(),
        "planted secret-tool ran with PATH {executed:?}"
    );
}

#[cfg(target_os = "linux")]
#[path = "support/planted_program.rs"]
mod planted_program;

#[test]
fn status_help_lists_the_json_flag() {
    let result = command()
        .args(["os", "credential", "status", "--help"])
        .output()
        .unwrap();
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    let stdout = std::str::from_utf8(&result.stdout).unwrap();
    assert!(stdout.contains("Usage: yana-rt os credential status"));
    assert!(stdout.contains("--json"));
}

#[test]
fn unsupported_commands_and_extra_arguments_do_not_echo_input() {
    for action in ["unknown", "status"] {
        let result = command()
            .args(["os", "credential", action, TEST_VALUE])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&result.stderr).contains(TEST_VALUE));
    }
}
