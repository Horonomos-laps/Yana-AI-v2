#![cfg(feature = "yana-rt")]

use std::process::Command;

const TEST_VALUE: &str = "synthetic-test-value-status-must-not-echo";

// Only exercise CLI paths that exit during parsing. Status output is tested
// separately with an injected presence lookup.
fn command() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_yana-rt"));
    cmd.env_clear();
    cmd
}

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
    for action in ["set", "remove", "models", "status"] {
        let result = command()
            .args(["os", "credential", action, TEST_VALUE])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&result.stderr).contains(TEST_VALUE));
    }
}
