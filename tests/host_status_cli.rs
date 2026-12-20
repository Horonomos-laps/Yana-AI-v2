#![cfg(feature = "yana-rt")]

use std::process::Command;

use serde_json::Value;

fn command() -> Command {
    Command::new(env!("CARGO_BIN_EXE_yana-rt"))
}

fn json_status(cmd: &mut Command) -> Value {
    let output = cmd
        .args(["os", "host", "status", "--json"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(stderr.is_empty(), "{stderr}");
    let profile: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(profile["schema_version"], 1);
    assert_eq!(profile["os"], std::env::consts::OS);
    assert_eq!(profile["arch"], std::env::consts::ARCH);
    assert!(profile["cpu"]["logical_cores"].as_u64().unwrap() > 0);
    assert!(profile["accelerators"].is_array());
    assert_eq!(profile["capabilities"]["accelerator_telemetry"], "unknown");
    profile
}

#[test]
fn status_exits_zero_with_parseable_json() {
    json_status(&mut command());
}

#[cfg(unix)]
#[test]
fn status_ignores_a_planted_nvidia_smi() {
    let mut executed = Vec::new();
    for path in [".", ":/nonexistent", "/usr/bin:", ""] {
        let scratch = tempfile::tempdir().unwrap();
        let mut command = command();
        planted_program::install(&mut command, scratch.path(), "nvidia-smi");
        json_status(command.env("PATH", path));
        if scratch.path().join("ran").exists() {
            executed.push(path);
        }
    }
    assert!(
        executed.is_empty(),
        "planted nvidia-smi ran with PATH {executed:?}"
    );
}

#[cfg(unix)]
#[path = "support/planted_program.rs"]
mod planted_program;

#[test]
fn status_exits_zero_with_parseable_json_on_empty_path() {
    let profile = json_status(command().env("PATH", ""));
    #[cfg(target_os = "macos")]
    {
        let number = |text: &str| serde_json::json!(text.parse::<u64>().ok());
        assert_eq!(
            profile["cpu"]["physical_cores"],
            sysctl("hw.physicalcpu", number)
        );
        assert_eq!(
            profile["cpu"]["vendor"],
            sysctl("machdep.cpu.brand_string", |text| {
                serde_json::json!((!text.is_empty()).then_some(text))
            })
        );
        assert_eq!(
            profile["memory"]["total_bytes"],
            sysctl("hw.memsize", number)
        );
        assert_eq!(
            profile["accelerators"],
            json_status(&mut command())["accelerators"]
        );
    }
    assert!(profile["memory"]
        .as_object()
        .unwrap()
        .contains_key("total_bytes"));
}

#[cfg(target_os = "macos")]
fn sysctl(key: &str, parse: impl FnOnce(&str) -> Value) -> Value {
    let output = Command::new("/usr/sbin/sysctl")
        .args(["-n", key])
        .env_remove("PATH")
        .current_dir("/")
        .output()
        .unwrap();
    if output.status.success() {
        parse(String::from_utf8_lossy(&output.stdout).trim())
    } else {
        Value::Null
    }
}

#[test]
fn help_lists_status_usage_and_json_flag() {
    let output = command()
        .args(["os", "host", "status", "--help"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Usage: yana-rt os host status"));
    assert!(stdout.contains("--json"));
}

#[test]
fn parse_errors_show_usage_without_echoing_unknown_arguments() {
    let unexpected = "--synthetic-argument-must-not-echo";
    let output = command()
        .args(["os", "host", "status", unexpected])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("yana-rt os host status [--json]"));
    assert!(!stderr.contains(unexpected));
}

#[cfg(unix)]
#[test]
fn output_failure_reports_os_error_and_exits_two() {
    use std::os::{fd::OwnedFd, unix::net::UnixStream};
    use std::process::Stdio;

    let (stdout, reader) = UnixStream::pair().unwrap();
    drop(reader);
    let output = command()
        .env("PATH", "")
        .args(["os", "host", "status", "--json"])
        .stdout(Stdio::from(OwnedFd::from(stdout)))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .starts_with("[os] "));
}
