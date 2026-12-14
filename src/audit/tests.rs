use super::*;
use serde_json::json;
use std::sync::Arc;

// Reference values computed with `shasum -a 256`, the way the original audit-log.sh hashes.
const SHELL_GENESIS: &str = "a91a1d7a5a90d45e417f2449c5ae9dddd6d80acca8f1eef5e8ad01d731a543d1";
const SHELL_FIRST_HASH: &str = "7f272b5764b1d5e08b8e28cea2170fd8a558f709b5d7d9ae84fe111d4d0e387e";

fn new_entry(input: &str) -> NewEntry<'_> {
    NewEntry {
        hook: "audit-log",
        tool: "Bash",
        agent: "manual",
        input,
        decision: "allow",
    }
}

fn log_in(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join(".claude/state/audit-chain.log")
}

#[test]
fn genesis_and_entry_hash_match_the_shell_hook() {
    assert_eq!(genesis_hash(), SHELL_GENESIS);
    let e = Entry {
        ts: "2026-01-01T00:00:00Z".into(),
        hook: "audit-log".into(),
        tool: "Bash".into(),
        agent: "manual".into(),
        input: "{\"command\":\"ls\"}".into(),
        decision: "allow".into(),
        prev_hash: SHELL_GENESIS.into(),
        hash: String::new(),
        degraded: false,
    };
    assert_eq!(entry_hash(&e, SHELL_GENESIS), SHELL_FIRST_HASH);
}

#[test]
fn appended_entries_form_a_chain_that_verifies() {
    let dir = tempfile::tempdir().unwrap();
    let log = log_in(&dir);
    let first = append(&log, &new_entry("{\"command\":\"ls\"}")).unwrap();
    let second = append(&log, &new_entry("{\"command\":\"pwd\"}")).unwrap();
    assert_eq!(first.prev_hash, genesis_hash());
    assert_eq!(second.prev_hash, first.hash);
    assert_eq!(verify(&log).unwrap(), Verdict::Intact { entries: 2 });
}

#[test]
fn editing_a_line_breaks_the_chain_at_that_line() {
    let dir = tempfile::tempdir().unwrap();
    let log = log_in(&dir);
    for cmd in ["a", "b", "c"] {
        append(&log, &new_entry(cmd)).unwrap();
    }
    let edited =
        fs::read_to_string(&log)
            .unwrap()
            .replacen("\"input\":\"b\"", "\"input\":\"evil\"", 1);
    fs::write(&log, edited).unwrap();
    assert!(matches!(
        verify(&log).unwrap(),
        Verdict::Broken { line: 2, .. }
    ));
}

#[test]
fn deleting_a_line_breaks_the_chain_at_the_next_line() {
    let dir = tempfile::tempdir().unwrap();
    let log = log_in(&dir);
    for cmd in ["a", "b", "c"] {
        append(&log, &new_entry(cmd)).unwrap();
    }
    let text = fs::read_to_string(&log).unwrap();
    let kept: Vec<&str> = text
        .lines()
        .enumerate()
        .filter(|(i, _)| *i != 1)
        .map(|(_, l)| l)
        .collect();
    fs::write(&log, kept.join("\n") + "\n").unwrap();
    assert!(matches!(
        verify(&log).unwrap(),
        Verdict::Broken { line: 2, .. }
    ));
}

#[test]
fn an_empty_log_is_intact_and_a_missing_one_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let log = log_in(&dir);
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(&log, "").unwrap();
    assert_eq!(verify(&log).unwrap(), Verdict::Intact { entries: 0 });
    assert!(verify(&dir.path().join("nope.log")).is_err());
}

#[test]
fn garbage_and_non_json_lines_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let log = log_in(&dir);
    append(&log, &new_entry("a")).unwrap();
    fs::OpenOptions::new()
        .append(true)
        .open(&log)
        .unwrap()
        .write_all(b"not json\n")
        .unwrap();
    assert!(matches!(
        verify(&log).unwrap(),
        Verdict::Broken { line: 2, .. }
    ));
}

#[test]
fn secrets_are_masked_and_long_inputs_are_cut() {
    assert_eq!(
        mask_input(&json!({"file_path": "/app/.env", "content": "x"})),
        REDACTED
    );
    assert_eq!(
        mask_input(&json!({"command": "export API_KEY=abc"})),
        REDACTED
    );
    assert_eq!(
        mask_input(&json!({"command": "curl -H 'authorization: bearer zzz'"})),
        REDACTED
    );
    assert_eq!(
        mask_input(&json!({"command": "ls"})),
        "{\"command\":\"ls\"}"
    );
    let long = mask_input(&json!({"command": "a".repeat(1000)}));
    assert_eq!(long.chars().count(), INPUT_MAX_CHARS);
}

#[test]
fn a_multibyte_input_is_cut_on_a_character_boundary() {
    let long = mask_input(&json!({"command": "đ".repeat(1000)}));
    assert_eq!(long.chars().count(), INPUT_MAX_CHARS);
}

#[test]
fn parallel_appends_keep_one_unbroken_chain() {
    let dir = tempfile::tempdir().unwrap();
    let log = Arc::new(log_in(&dir));
    let workers: Vec<_> = (0..8)
        .map(|_| {
            let log = Arc::clone(&log);
            std::thread::spawn(move || {
                for i in 0..10 {
                    append(&log, &new_entry(&format!("call {i}"))).unwrap();
                }
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
    assert_eq!(verify(&log).unwrap(), Verdict::Intact { entries: 80 });
    let degraded = fs::read_to_string(&*log)
        .unwrap()
        .lines()
        .filter(|l| l.contains("\"degraded\":true"))
        .count();
    assert_eq!(
        degraded, 0,
        "no entry should have fallen back to unlocked writing"
    );
}

#[test]
fn an_old_entry_without_the_degraded_field_still_parses() {
    let line = r#"{"ts":"t","hook":"h","tool":"x","agent":"a","input":"i","decision":"allow","prev_hash":"p","hash":"h"}"#;
    let e: Entry = serde_json::from_str(line).unwrap();
    assert!(!e.degraded);
}
