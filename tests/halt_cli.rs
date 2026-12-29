#![cfg(feature = "yana-rt")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Place {
    _base: tempfile::TempDir,
    root: PathBuf,
    trust: PathBuf,
}

fn place() -> Place {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("project");
    fs::create_dir(&root).unwrap();
    let trust = base.path().join("trust");
    Place {
        _base: base,
        root,
        trust,
    }
}

fn halt(place: &Place, args: &[&str]) -> Output {
    Command::new(Path::new(env!("CARGO_BIN_EXE_yana-rt")))
        .arg("halt")
        .args(args)
        .current_dir(&place.root)
        .env("YANA_TRUST_DIR", &place.trust)
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn a_stop_is_set_by_anyone_and_not_lifted_without_a_person() {
    let place = place();
    assert_eq!(text(&halt(&place, &["status"])), "clear");
    assert!(halt(&place, &["on", "--reason", "test"]).status.success());
    assert_eq!(text(&halt(&place, &["status"])), "stopped");
    // The tests have no terminal.
    let refused = halt(&place, &["off"]);
    assert_eq!(refused.status.code(), Some(2));
    assert_eq!(text(&halt(&place, &["status"])), "stopped");
}

#[test]
fn a_stop_needs_a_reason() {
    let place = place();
    assert_eq!(halt(&place, &["on"]).status.code(), Some(2));
    assert_eq!(
        halt(&place, &["on", "--reason", " "]).status.code(),
        Some(2)
    );
    assert_eq!(text(&halt(&place, &["status"])), "clear");
}
