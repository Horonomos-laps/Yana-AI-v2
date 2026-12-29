#![cfg(feature = "yana-rt")]

use std::fs;
use std::path::PathBuf;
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

fn level(place: &Place, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_yana-rt"))
        .arg("level")
        .args(args)
        .current_dir(&place.root)
        .env("YANA_TRUST_DIR", &place.trust)
        .output()
        .unwrap()
}

fn report(place: &Place) -> serde_json::Value {
    let output = level(place, &["get", "--json"]);
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn anyone_can_make_it_stricter_and_only_a_person_can_raise_it() {
    let place = place();
    let first = report(&place);
    assert_eq!(
        (&first["level"], &first["enforced"]),
        (&2.into(), &true.into())
    );
    // The tests have no terminal.
    assert_eq!(level(&place, &["set", "3"]).status.code(), Some(2));
    assert_eq!(report(&place)["level"], 2);
    assert!(level(&place, &["set", "1"]).status.success());
    assert_eq!(report(&place)["level"], 1);
    assert_eq!(level(&place, &["set", "2"]).status.code(), Some(2));
    assert_eq!(report(&place)["level"], 1);
}

#[test]
fn there_are_five_levels() {
    let place = place();
    for number in ["0", "6", "256", "-1", "x"] {
        assert_eq!(level(&place, &["set", number]).status.code(), Some(2));
    }
    assert!(!place.trust.exists());
}

#[test]
fn a_damaged_record_means_the_strictest_level_and_is_reported() {
    let place = place();
    assert!(level(&place, &["set", "2"]).status.success());
    let folder = fs::read_dir(place.trust.join("levels")).unwrap();
    for file in folder {
        fs::write(file.unwrap().path(), "{").unwrap();
    }
    let damaged = report(&place);
    assert_eq!(damaged["level"], 1);
    assert!(damaged["problem"].is_string());
    assert_eq!(level(&place, &["set", "2"]).status.code(), Some(2));
}
