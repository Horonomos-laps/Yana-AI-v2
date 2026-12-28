#![cfg(all(feature = "yana-rt", unix))]

use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use yana_guard::evidence::signing::{key_id, public_key_text, Canonical};

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    state: PathBuf,
    key: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let fixture = Self {
            _temp: temp,
            root: base.join("repo"),
            state: base.join("state"),
            key: base.join("key.pub"),
        };
        fs::create_dir_all(fixture.root.join(".yana-ai")).unwrap();
        fs::create_dir(&fixture.state).unwrap();
        fs::set_permissions(&fixture.state, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(&fixture.key, public_key_text(&signer().verifying_key())).unwrap();
        fixture
    }

    fn run(&self, args: &[&str]) -> (i32, String, String) {
        let Output {
            status,
            stdout,
            stderr,
        } = Command::new(env!("CARGO_BIN_EXE_yana-rt"))
            .env_clear()
            .env("YANA_STATE_DIR", &self.state)
            .current_dir(&self.root)
            .arg("authority")
            .args(args)
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (status.code().unwrap(), text(stdout), text(stderr))
    }

    fn write(&self, text: &str) {
        fs::write(self.root.join(".yana-ai/authority-receipts.jsonl"), text).unwrap();
    }
}

/// A key for these tests only.
fn signer() -> SigningKey {
    SigningKey::from_bytes(&[42; 32])
}

fn decision() -> Value {
    json!({
        "decision_id": "d1", "turn_id": "t1", "subject": "human", "capability": "repo.read",
        "workspace": "/w", "decision": "Allow", "authority": "yana_control_plane",
        "reason": "allowed", "lease_id": null, "policy_snapshot": null,
        "timestamp": "2026-01-01T00:00:00Z",
    })
}

/// Signed here by the written format, not by the code under test.
fn signed() -> Value {
    use ed25519_dalek::Signer;
    let id = key_id(&signer().verifying_key());
    let first = "0".repeat(64);
    let message = Canonical::new("YANA-AUTHORITY-DECISION v2")
        .text("decision_id", "d1")
        .text("turn_id", "t1")
        .text("subject", "human")
        .text("capability", "repo.read")
        .text("workspace", "/w")
        .text("decision", "Allow")
        .text("authority", "yana_control_plane")
        .text("reason", "allowed")
        .optional("lease_id", None)
        .optional("policy_snapshot", None)
        .text("timestamp", "2026-01-01T00:00:00.000000000Z")
        .optional("seq", Some("0"))
        .optional("prev_hash", Some(&first))
        .optional("key_id", Some(&id))
        .finish();
    let signature = signer().sign(&message).to_bytes();
    let hex: String = signature.iter().map(|byte| format!("{byte:02x}")).collect();
    let mut record = decision();
    record["seq"] = 0.into();
    record["prev_hash"] = first.into();
    record["key_id"] = id.into();
    record["sig"] = hex.into();
    record
}

#[test]
fn a_project_without_records_is_verified_and_stays_untouched() {
    let f = Fixture::new();
    fs::remove_dir(f.root.join(".yana-ai")).unwrap();
    for args in [&["verify", "--strict"][..], &["receipts"], &["executions"]] {
        let (code, _, stderr) = f.run(args);
        assert_eq!((code, stderr.as_str()), (0, ""), "{args:?}");
    }
    assert_eq!(f.run(&["receipts", "--json"]).1.trim(), "[]");
    assert_eq!(fs::read_dir(&f.root).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&f.state).unwrap().count(), 0);
}

#[test]
fn a_signed_record_needs_a_trusted_key_and_strict_also_its_saved_head() {
    let f = Fixture::new();
    f.write(&format!("{}\n", signed()));
    let key = f.key.to_str().unwrap();
    let (code, stdout, _) = f.run(&["verify", "--public-key", key]);
    assert_eq!(code, 0, "{stdout}");
    assert!(stdout.starts_with("VERIFIED\ndecisions: 1 signed"));
    assert!(stdout.contains("a cut-off end would go unnoticed"));
    let (code, stdout, _) = f.run(&["verify", "--public-key", key, "--strict", "--json"]);
    let report: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!((code, &report["verified"]), (2, &json!(false)));
    let (code, stdout, _) = f.run(&["verify"]);
    assert_eq!(code, 2);
    assert!(stdout.starts_with("NOT VERIFIED") && stdout.contains("untrusted receipt key"));

    let mut forged = signed();
    forged["subject"] = "agent".into();
    f.write(&format!("{forged}\n"));
    let (code, stdout, _) = f.run(&["verify", "--public-key", key]);
    assert_eq!(code, 2);
    assert!(stdout.contains("invalid receipt signature"), "{stdout}");
}

#[test]
fn listing_shows_unsigned_records_but_says_that_they_are_not_verified() {
    let f = Fixture::new();
    let mut hostile = decision();
    hostile["decision_id"] = "d2".into();
    hostile["reason"] = "ok\u{1b}[2J\n[2026] ALLOW \u{202e}x".into();
    f.write(&format!("{}\n{hostile}\n", decision()));
    let (code, stdout, stderr) = f.run(&["receipts"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("2 unsigned record(s)"), "{stderr}");
    assert!(stdout.contains("reason: ok?[2J?[2026] ALLOW ?x\n"));
    let (_, stdout, _) = f.run(&["receipts", "--last", "1", "--json"]);
    let shown: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(shown.as_array().unwrap().len(), 1);
    assert_eq!(shown[0], hostile);
}

#[test]
fn what_cannot_be_checked_is_an_error_and_not_a_result() {
    let f = Fixture::new();
    let (code, stdout, stderr) = f.run(&["verify", "--public-key", "missing.pub"]);
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert!(stderr.starts_with("[authority] cannot read public key"));
    std::os::unix::fs::symlink(&f.key, f.root.join(".yana-ai/authority-receipts.jsonl")).unwrap();
    assert_eq!(f.run(&["verify"]).0, 1);
}
