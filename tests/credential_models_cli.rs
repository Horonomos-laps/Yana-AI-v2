#![cfg(feature = "yana-rt")]

use std::process::{Command, Output, Stdio};

const TEST_VALUE: &str = "synthetic-test-value-models-must-not-echo";
const EXTRA: &str =
    "[os] only the provider ID goes on the command line; a key is read from a pipe\n";
const UNKNOWN: &str =
    "[os] unknown provider; `yana-rt os credential status` lists the provider IDs\n";

fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_yana-rt"));
    command
        .env_clear()
        .args(["os", "credential", "models"])
        .stdin(Stdio::null());
    command
}

fn refusal(output: &Output) -> &str {
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = std::str::from_utf8(&output.stderr).unwrap();
    assert!(!stderr.contains(TEST_VALUE));
    stderr
}

#[test]
fn help_lists_the_provider_argument() {
    let output = command().arg("--help").output().unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let help = std::str::from_utf8(&output.stdout).unwrap();
    assert!(help.contains("Usage: yana-rt os credential models <PROVIDER>"));
}

#[test]
fn bad_arguments_are_refused_without_echoing_the_input() {
    let flag = format!("--{TEST_VALUE}");
    for args in [&[][..], &[flag.as_str()]] {
        let output = command().args(args).output().unwrap();
        assert!(refusal(&output).contains("yana-rt os credential models <provider>"));
    }
    for extra in [TEST_VALUE, &flag] {
        let output = command().args(["openai", extra]).output().unwrap();
        assert_eq!(refusal(&output), EXTRA);
    }
    let output = command().arg(TEST_VALUE).output().unwrap();
    assert_eq!(refusal(&output), UNKNOWN);
}

#[test]
fn extra_arguments_opt_out_and_agent_checks_keep_their_order() {
    let output = command()
        .env("YANA_NO_KEY_STORE", "")
        .env("YANA_AGENT_CHILD", "")
        .args(["openai", TEST_VALUE])
        .output()
        .unwrap();
    assert_eq!(refusal(&output), EXTRA);

    let output = command()
        .env("YANA_NO_KEY_STORE", "")
        .env("YANA_AGENT_CHILD", "")
        .arg(TEST_VALUE)
        .output()
        .unwrap();
    assert_eq!(
        refusal(&output),
        "[os] YANA_NO_KEY_STORE is set, so stored keys are not used\n"
    );

    let output = command()
        .env("YANA_AGENT_CHILD", "")
        .arg(TEST_VALUE)
        .output()
        .unwrap();
    assert_eq!(
        refusal(&output),
        "[os] this was started by an agent's command; a person manages keys in a Yana app or their own terminal\n"
    );
}
