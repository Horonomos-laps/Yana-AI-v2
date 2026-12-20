#![cfg(feature = "yana-rt")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::json;
use sha2::{Digest, Sha256};

const WEB_UNTRUSTED: &str = "web-search   NOT trusted: web-search.json is not trusted (never confirmed here); a person must review it and run `yana-rt trust allow web-search` in a terminal";
const MCP_TRUSTED: &str = "mcp-servers  trusted";
const LSP_MISSING: &str = "lsp-servers  not present";
const MCP: &str = r#"{"servers":[]}"#;

struct Fixture {
    outer: tempfile::TempDir,
    root: PathBuf,
    store: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("repo");
        let store = outer.path().join("trust");
        fs::create_dir_all(root.join(".yana-ai")).unwrap();
        fs::write(root.join(".yana-ai/web-search.json"), "{}").unwrap();
        fs::write(root.join(".yana-ai/mcp-servers.json"), MCP).unwrap();
        Self { outer, root, store }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_yana-rt"));
        command
            .env_clear()
            .env("YANA_TRUST_DIR", &self.store)
            .current_dir(&self.root)
            .arg("trust")
            .stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn write_old_record(&self, store: &Path) -> PathBuf {
        let repo = self.root.canonicalize().unwrap();
        let name: String = Sha256::digest(repo.to_string_lossy().as_bytes())
            .iter()
            .take(16)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let record = json!({
            "repo": repo,
            "entries": { "mcp-servers.json": format!("{:x}", Sha256::digest(MCP)) }
        });
        fs::create_dir_all(store).unwrap();
        let path = store.join(format!("{name}.json"));
        fs::write(&path, serde_json::to_vec_pretty(&record).unwrap()).unwrap();
        path
    }
}

fn stdout(output: &Output) -> &str {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    std::str::from_utf8(&output.stdout).unwrap()
}

fn stderr(output: &Output) -> &str {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    std::str::from_utf8(&output.stderr).unwrap()
}

#[test]
fn status_uses_the_old_columns_and_reads_the_old_record_format() {
    let fx = Fixture::new();
    let record = fx.write_old_record(&fx.store);
    let output = fx.run(&["status"]);
    assert_eq!(
        stdout(&output),
        format!("{WEB_UNTRUSTED}\n{MCP_TRUSTED}\n{LSP_MISSING}\n")
    );
    let output = fx.run(&["revoke", "mcp-servers"]);
    assert_eq!(
        stdout(&output),
        "Trust for mcp-servers.json revoked (and its leases).\n"
    );
    let stored: serde_json::Value = serde_json::from_slice(&fs::read(record).unwrap()).unwrap();
    assert_eq!(
        stored,
        json!({ "repo": fx.root.canonicalize().unwrap(), "entries": {} })
    );
    let output = fx.run(&["status"]);
    assert!(stdout(&output)
        .lines()
        .nth(1)
        .unwrap()
        .starts_with("mcp-servers  NOT trusted:"));
}

#[test]
fn status_uses_an_isolated_home_with_profile_validation_and_a_store_override() {
    let fx = Fixture::new();
    let home = fx.outer.path().join("home");
    let trust = home.join(".yana-ai/trust");
    fx.write_old_record(&trust.join("dev_1-test"));
    fx.write_old_record(&trust.join("default"));
    let status = |profile: Option<&str>, override_dir: bool| {
        let mut command = fx.command();
        command.env("HOME", &home).env_remove("YANA_TRUST_DIR");
        if let Some(profile) = profile {
            command.env("YANA_PROFILE", profile);
        }
        if override_dir {
            command.env("YANA_TRUST_DIR", &fx.store);
        }
        command.arg("status").output().unwrap()
    };
    for profile in [None, Some(""), Some("../invalid"), Some("dev_1-test")] {
        assert_eq!(
            stdout(&status(profile, false)).lines().nth(1),
            Some(MCP_TRUSTED)
        );
    }
    for output in [status(Some("unknown"), false), status(None, true)] {
        assert!(stdout(&output)
            .lines()
            .nth(1)
            .unwrap()
            .starts_with("mcp-servers  NOT trusted:"));
    }
}

#[test]
fn show_sanitizes_review_text_and_missing_configuration_exits_two() {
    let fx = Fixture::new();
    let content = "{}\u{202e}\u{1b}";
    fs::write(fx.root.join(".yana-ai/mcp-servers.json"), content).unwrap();
    let output = fx.run(&["show", "mcp-servers"]);
    assert_eq!(
        stdout(&output),
        format!(
            "{}:\n{{}}??\n\nsha256 {:x}\n",
            fx.root
                .canonicalize()
                .unwrap()
                .join(".yana-ai/mcp-servers.json")
                .display(),
            Sha256::digest(content)
        )
    );
    assert_eq!(
        stderr(&fx.run(&["show", "lsp-servers"])),
        "[trust] language servers is not configured: there is no .yana-ai/lsp-servers.json in this repository\n"
    );
}

#[test]
fn parse_errors_exit_two_with_usage_and_without_echoing_input() {
    let fx = Fixture::new();
    let unknown = "synthetic-test-value-must-not-echo";
    for args in [
        &[unknown][..],
        &["status", unknown],
        &["show"],
        &["revoke", "--synthetic-test-value-must-not-echo"],
    ] {
        let output = fx.run(args);
        let error = stderr(&output);
        assert!(
            error.contains("Usage:") && error.contains("yana-rt trust") && !error.contains(unknown)
        );
    }
    for action in ["allow", "show", "revoke"] {
        assert_eq!(
            stderr(&fx.run(&[action, unknown])),
            "[trust] unknown configuration; use web-search, mcp-servers or lsp-servers\n"
        );
    }
    let help = fx.run(&["--help"]);
    for action in ["allow", "show", "revoke", "status"] {
        assert!(stdout(&help).contains(action));
    }
}

#[test]
fn allow_checks_marker_then_label_then_store_then_terminal() {
    let fx = Fixture::new();
    fs::write(fx.root.join(".yana-ai/web-search.json"), " ".repeat(8193)).unwrap();
    let marked = fx
        .command()
        .env_remove("YANA_TRUST_DIR")
        .env("YANA_AGENT_CHILD", "")
        .args(["allow", "bad-label"])
        .output()
        .unwrap();
    assert!(stderr(&marked).starts_with("[trust] this was started by an agent's command"));
    let without_store = |kind| {
        fx.command()
            .env_remove("YANA_TRUST_DIR")
            .args(["allow", kind])
            .output()
            .unwrap()
    };
    assert!(stderr(&without_store("bad-label")).starts_with("[trust] unknown configuration"));
    assert_eq!(
        stderr(&without_store("web-search")),
        "[trust] no home directory to keep trust records in\n"
    );
    let status = fx
        .command()
        .env_remove("YANA_TRUST_DIR")
        .arg("status")
        .output()
        .unwrap();
    assert_eq!(stdout(&status).lines().count(), 3);
    assert!(stdout(&status)
        .lines()
        .all(|line| line.contains("no trust store available")));
    assert!(stderr(&fx.run(&["allow", "web-search"]))
        .starts_with("[trust] confirming a configuration must be done by a person in a terminal"));
    assert!(!fx.store.exists());
}

#[cfg(unix)]
mod terminal {
    use super::*;
    use std::fs::File;
    use std::io::Write;
    use std::os::fd::FromRawFd;
    use std::ptr::null_mut;

    fn pty() -> (File, File) {
        let (mut master, mut terminal) = (-1, -1);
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
        // openpty returned two owned descriptors.
        unsafe { (File::from_raw_fd(master), File::from_raw_fd(terminal)) }
    }

    fn allow(fx: &Fixture, answer: &[u8], stdin_tty: bool, stdout_tty: bool) -> Output {
        let (mut master, terminal) = pty();
        master.write_all(answer).unwrap();
        let mut command = fx.command();
        command.args(["allow", "web-search"]);
        if stdin_tty {
            command.stdin(terminal.try_clone().unwrap());
        }
        if stdout_tty {
            command.stdout(terminal);
        }
        command.output().unwrap()
    }

    #[test]
    fn allow_needs_both_terminals_and_a_yes_and_refuses_oversized_review_first() {
        let fx = Fixture::new();
        for (stdin, stdout) in [(true, false), (false, true)] {
            let output = allow(&fx, b"yes\n", stdin, stdout);
            assert!(stderr(&output).starts_with(
                "[trust] confirming a configuration must be done by a person in a terminal"
            ));
        }
        let config = fx.root.join(".yana-ai/web-search.json");
        fs::write(&config, " ".repeat(8193)).unwrap();
        let oversized = allow(&fx, b"no\n", true, true);
        assert_eq!(
            stderr(&oversized),
            "[trust] web-search.json is larger than 8192 bytes; it is too long to review here\n"
        );
        fs::write(config, "{}").unwrap();
        let denied = allow(&fx, b"no\n", true, true);
        assert_eq!(
            stderr(&denied),
            "[trust] not confirmed; nothing was recorded\n"
        );
        assert!(!fx.store.exists());
        let confirmed = allow(&fx, b"yes\n", true, true);
        assert_eq!(stdout(&confirmed), "");
        let status = fx.run(&["status"]);
        assert_eq!(stdout(&status).lines().next(), Some("web-search   trusted"));
    }
}
