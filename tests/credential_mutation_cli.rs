#![cfg(feature = "yana-rt")]

use std::process::{Command, Output, Stdio};

const TEST_VALUE: &str = "synthetic-test-value-must-not-echo";

fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_yana-rt"));
    command
        .env_clear()
        .args(["os", "credential"])
        .stdin(Stdio::null());
    command
}

fn stderr(output: &Output) -> &str {
    assert!(output.stdout.is_empty());
    let stderr = std::str::from_utf8(&output.stderr).unwrap();
    assert!(!stderr.contains(TEST_VALUE));
    stderr
}

#[test]
fn help_shows_the_provider_and_set_flag() {
    for action in ["set", "remove"] {
        let output = command().args([action, "--help"]).output().unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let help = std::str::from_utf8(&output.stdout).unwrap();
        assert!(help.contains(&format!("Usage: yana-rt os credential {action}")));
        assert!(help.contains("<PROVIDER>"));
        assert_eq!(help.contains("--if-absent"), action == "set");
    }
}

#[test]
fn missing_providers_and_unexpected_flags_exit_two_without_echoing() {
    for action in ["set", "remove"] {
        let flag = format!("--{TEST_VALUE}");
        for args in [vec![action], vec![action, &flag]] {
            let output = command().args(args).output().unwrap();
            assert_eq!(output.status.code(), Some(2));
            assert!(stderr(&output).contains("Usage:"));
        }
    }
}

#[test]
fn extra_arguments_and_unknown_providers_exit_two_without_echoing() {
    for action in ["set", "remove"] {
        let extra_message =
            "[os] only the provider ID goes on the command line; a key is read from a pipe\n";
        let flag = format!("--{TEST_VALUE}");
        let cases = [
            (
                vec![action, TEST_VALUE],
                "[os] unknown provider; `yana-rt os credential status` lists the provider IDs\n",
            ),
            (vec![action, "openai", TEST_VALUE], extra_message),
            (vec![action, "openai", "-abc"], extra_message),
            (vec![action, "openai", &flag], extra_message),
        ];
        for (args, message) in cases {
            let output = command().args(args).output().unwrap();
            assert_eq!(output.status.code(), Some(2));
            assert_eq!(stderr(&output), message);
        }
    }
}

#[test]
fn even_an_empty_agent_marker_refuses_both_commands() {
    for args in [
        &["set", TEST_VALUE][..],
        &["set", "--if-absent", TEST_VALUE],
        &["set", TEST_VALUE, "--if-absent"],
        &["remove", TEST_VALUE],
    ] {
        let output = command()
            .env("YANA_AGENT_CHILD", "")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(stderr(&output).starts_with("[os] this was started by an agent's command"));
    }
}

#[cfg(unix)]
#[test]
fn set_refuses_terminal_input_before_other_checks() {
    use std::fs::File;
    use std::os::fd::FromRawFd;
    use std::ptr::null_mut;

    let (mut master, mut terminal) = (-1, -1);
    // A private pseudoterminal exercises is_terminal without the user's stdin.
    let status = unsafe {
        libc::openpty(
            &mut master,
            &mut terminal,
            null_mut(),
            null_mut(),
            null_mut(),
        )
    };
    assert_eq!(status, 0, "{}", std::io::Error::last_os_error());
    // On success openpty gives us ownership of two fresh descriptors.
    let _master = unsafe { File::from_raw_fd(master) };
    let terminal = unsafe { File::from_raw_fd(terminal) };
    let output = command()
        .env("YANA_AGENT_CHILD", "1")
        .args(["set", TEST_VALUE])
        .stdin(terminal)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    // Where keys cannot be stored, that is said first: piping the key would not help.
    let expected = if cfg!(target_os = "macos") {
        "[os] pipe the key into this command"
    } else {
        "[os] storing keys is only available on macOS"
    };
    assert!(stderr(&output).starts_with(expected));
}
