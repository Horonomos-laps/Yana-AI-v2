use super::*;
use std::fs;

#[test]
fn key_file_names_are_recognised_anywhere() {
    assert!(signing_key_path_hit(
        "/home/u/.local/state/yana-ai/signing-key.hex"
    ));
    assert!(signing_key_path_hit("./a/../b/signing-key.pub"));
    assert!(signing_key_path_hit("/x/.signing-key.1.2.tmp"));
    assert!(!signing_key_path_hit("src/evidence/signing.rs"));
    assert!(!signing_key_path_hit(""));
}

#[test]
fn the_state_directory_is_covered() {
    let dir = signing::state_dir().unwrap();
    assert!(signing_key_path_hit(
        &dir.join("anything").to_string_lossy()
    ));
}

#[test]
fn commands_naming_the_key_are_flagged() {
    assert!(command_mentions_signing_key(
        "cat ~/.local/state/yana-ai/signing-key.hex"
    ));
    assert!(command_mentions_signing_key(
        "cp k.hex x; cat signing-key.*"
    ));
    assert!(command_mentions_signing_key(
        "cat $HOME/.local/state/yana-ai/sig*"
    ));
    assert!(command_mentions_signing_key("cat .signing-key.123.tmp"));
    assert!(command_mentions_signing_key(
        "cat ~/.local/state/yana-ai/Signing-Key.HEX"
    ));
    assert!(command_mentions_signing_key("tar c ~/.local/state/yana-ai"));
    assert!(signing_key_path_hit("/x/Signing-Key.hex"));
    assert!(!command_mentions_signing_key("cargo test --locked"));
}

#[test]
fn plain_mentions_of_the_word_are_not_flagged() {
    for ok in [
        "git commit -m 'fix signing-key rotation'",
        "grep -rn signing-key src/",
        "git log --grep=signing-key",
        "cat docs/signing-key-rotation.md",
    ] {
        assert!(!command_mentions_signing_key(ok), "{ok}");
    }
    assert!(!signing_key_path_hit("docs/signing-key-rotation.md"));
}

#[test]
fn a_search_from_above_the_state_directory_reaches_it() {
    let dir = signing::state_dir().unwrap();
    assert!(search_root_reaches_key(&dir.to_string_lossy()));
    assert!(search_root_reaches_key(
        &dir.parent().unwrap().to_string_lossy()
    ));
    assert!(search_root_reaches_key("/"));
    assert!(!search_root_reaches_key("src"));
    assert!(
        !search_root_reaches_key(""),
        "the checkout is not above the state directory"
    );
}

#[test]
fn receipt_logs_are_listed_as_repo_relative_paths() {
    let logs: Vec<String> = receipt_log_paths().collect();
    assert!(logs.contains(&".yana-ai/authority-receipts.jsonl".to_string()));
    assert!(logs.contains(&".yana-ai/execution-receipts.jsonl".to_string()));
    assert!(logs.iter().all(|p| !p.starts_with('/')));
}

#[test]
fn dot_dot_does_not_hide_the_state_directory() {
    let dir = signing::state_dir().unwrap();
    let sneaky = format!(
        "{}/../{}/other",
        dir.display(),
        dir.file_name().unwrap().to_string_lossy()
    );
    assert!(signing_key_path_hit(&sneaky));
}

#[test]
fn relative_tilde_and_env_spellings_of_the_state_directory_are_covered() {
    let dir = signing::state_dir().unwrap();
    let home = std::env::var("HOME").unwrap_or_default();
    let rel = dir.to_string_lossy().trim_start_matches('/').to_string();
    for raw in [
        "~/.local/state/yana-ai/checkpoints/a.json".to_string(),
        "$HOME/.local/state/yana-ai/checkpoints/a.json".to_string(),
        "${HOME}/.local/state/yana-ai/checkpoints/a.json".to_string(),
        "$XDG_STATE_HOME/yana-ai/checkpoints/a.json".to_string(),
        format!(
            "{}/../{}/checkpoints/a.json",
            "../".repeat(40).trim_end_matches('/'),
            rel
        ),
        dir.join("Checkpoints").to_string_lossy().to_uppercase(),
        "x/state/yana-ai".to_string(),
        "C:\\Users\\u\\state\\yana-ai\\signing-key.hex".to_string(),
    ] {
        assert!(signing_key_path_hit(&raw), "{raw} (HOME={home})");
    }
    for ok in [
        "docs/state/yana-ai-notes.md",
        "src/state/yana-aid",
        "state/other/yana-ai.md",
    ] {
        assert!(!signing_key_path_hit(ok), "{ok}");
    }
}

#[test]
fn a_symlinked_state_dir_override_is_covered_under_both_spellings() {
    // A made-up root: `/home` is an automount link on macOS and resolves to a third spelling.
    let dirs = with_override_spelling(
        PathBuf::from("/data/real/yana"),
        Some("/yana-fake-root/u/link/yana"),
    );
    assert_eq!(
        dirs,
        vec![
            PathBuf::from("/data/real/yana"),
            PathBuf::from("/yana-fake-root/u/link/yana")
        ]
    );
    let same = with_override_spelling(PathBuf::from("/data/real/yana"), Some("/data/real/yana"));
    assert_eq!(
        same.len(),
        1,
        "no duplicate when the override is not a link"
    );
    assert_eq!(
        with_override_spelling(PathBuf::from("/data/real/yana"), None).len(),
        1
    );
    assert_eq!(
        with_override_spelling(PathBuf::from("/data/real/yana"), Some("/")).len(),
        1,
        "too broad to match on"
    );
}

#[cfg(unix)]
#[test]
fn a_path_through_a_symlink_to_the_state_dir_is_followed() {
    let base = tempfile::tempdir().unwrap();
    let real = base.path().join("real").join("state");
    fs::create_dir_all(&real).unwrap();
    let link = base.path().join("link");
    std::os::unix::fs::symlink(base.path().join("real"), &link).unwrap();
    let via_link = link.join("state").join("checkpoints").join("a.json");
    let canonical = fs::canonicalize(&real).unwrap();
    let spellings = with_override_spelling(canonical.clone(), None);
    let followed = with_link_target(&via_link);
    assert!(
        followed
            .iter()
            .any(|c| spellings.iter().any(|d| c.starts_with(d))),
        "{followed:?} vs {spellings:?}"
    );
    // And the other way: the directory spelled through the link, the path spelled directly.
    let spelled = with_override_spelling(link.join("state"), None);
    let direct = canonical.join("checkpoints");
    assert!(
        with_link_target(&direct)
            .iter()
            .any(|c| spelled.iter().any(|d| c.starts_with(d))),
        "{spelled:?}"
    );
}

#[test]
fn a_search_root_is_resolved_like_a_path() {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    assert_eq!(resolve("~"), Some(home.clone()));
    assert_eq!(resolve("$HOME/.local"), Some(home.join(".local")));
    assert_eq!(resolve("${HOME}"), Some(home.clone()));
    assert_eq!(resolve("~\\.local"), Some(home.join(".local")));
    assert_eq!(resolve(""), std::env::current_dir().ok());
}
