use super::*;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Fixture {
    _dir: tempfile::TempDir,
    project: PathBuf,
    binary: PathBuf,
}

/// A project folder plus a stand-in `yana-guard` whose path has a space and a non-ASCII letter.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let bin_dir = dir.path().join("bin dir đ");
    fs::create_dir_all(&bin_dir).unwrap();
    let binary = bin_dir.join(BINARY_NAME);
    fs::write(&binary, "#!/bin/sh\necho \"ran $1\"\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
    }
    Fixture {
        _dir: dir,
        project,
        binary,
    }
}

fn write_settings(f: &Fixture, text: &str) {
    fs::create_dir_all(f.project.join(".claude")).unwrap();
    fs::write(settings_path(&f.project), text).unwrap();
}

fn read_settings(f: &Fixture) -> Value {
    serde_json::from_str(&fs::read_to_string(settings_path(&f.project)).unwrap()).unwrap()
}

fn commands(settings: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for groups in settings["hooks"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        for group in groups.as_array().unwrap() {
            for hook in group["hooks"].as_array().unwrap() {
                out.push(hook["command"].as_str().unwrap().to_string());
            }
        }
    }
    out
}

#[test]
fn installs_the_four_default_hooks_into_a_fresh_project() {
    let f = fixture();
    install(&f.project, &f.binary, false).unwrap();
    let s = read_settings(&f);
    assert_eq!(commands(&s).len(), 4);
    assert_eq!(s["hooks"]["PreToolUse"][0]["matcher"], "Bash");
    assert_eq!(
        s["hooks"]["PostToolUse"][0]["hooks"][0]["command"],
        command_for(&f.binary, "audit-log")
    );
}

#[test]
fn a_second_install_changes_nothing() {
    let f = fixture();
    install(&f.project, &f.binary, false).unwrap();
    let first = fs::read(settings_path(&f.project)).unwrap();
    install(&f.project, &f.binary, false).unwrap();
    assert_eq!(first, fs::read(settings_path(&f.project)).unwrap());
}

#[test]
fn the_written_command_runs_through_a_shell_despite_spaces_and_accents() {
    let f = fixture();
    install(&f.project, &f.binary, false).unwrap();
    let cmd = commands(&read_settings(&f))
        .into_iter()
        .find(|c| c.ends_with("destructive"))
        .unwrap();
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(&cmd)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "ran destructive",
        "command was: {cmd}"
    );
}

#[test]
fn a_settings_file_that_cannot_be_read_is_never_overwritten() {
    for bad in [
        "{not json",
        "[1,2]",
        "{\"hooks\": []}",
        "{\"hooks\": {\"PreToolUse\": {\"x\": 1}}}",
        "{\"hooks\": {\"PreToolUse\": [{\"hooks\": [3]}]}}",
    ] {
        let f = fixture();
        write_settings(&f, bad);
        assert!(install(&f.project, &f.binary, false).is_err(), "{bad}");
        assert_eq!(fs::read_to_string(settings_path(&f.project)).unwrap(), bad);
        assert!(
            !PathBuf::from(format!(
                "{}.yana-backup",
                settings_path(&f.project).display()
            ))
            .exists(),
            "{bad}"
        );
    }
}

#[test]
fn a_blank_or_missing_file_counts_as_empty() {
    let f = fixture();
    write_settings(&f, "  \n");
    install(&f.project, &f.binary, false).unwrap();
    assert_eq!(commands(&read_settings(&f)).len(), 4);
}

#[test]
fn the_users_own_settings_and_hooks_survive_and_keep_their_order() {
    let f = fixture();
    write_settings(
        &f,
        r#"{"env":{"A":"1"},"permissions":{"allow":["Bash(ls)"]},"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"./my-check.sh"}]}]},"model":"x"}"#,
    );
    install(&f.project, &f.binary, false).unwrap();
    let s = read_settings(&f);
    let keys: Vec<&String> = s.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["env", "permissions", "hooks", "model"]);
    assert_eq!(s["permissions"]["allow"][0], "Bash(ls)");
    assert_eq!(
        s["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
        "./my-check.sh"
    );
    assert_eq!(
        s["hooks"]["PreToolUse"][0]["hooks"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn a_stale_registration_is_moved_to_the_right_matcher_and_keeps_its_timeout() {
    let f = fixture();
    write_settings(
        &f,
        r#"{"hooks":{"PreToolUse":[{"matcher":"","hooks":[{"type":"command","command":"/old/place/yana-guard destructive","timeout":7}]}]}}"#,
    );
    install(&f.project, &f.binary, false).unwrap();
    let s = read_settings(&f);
    let all: Vec<&Value> = s["hooks"]["PreToolUse"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["hooks"].as_array().unwrap())
        .collect();
    let destructive: Vec<&&Value> = all
        .iter()
        .filter(|h| h["command"].as_str().unwrap().ends_with("destructive"))
        .collect();
    assert_eq!(destructive.len(), 1);
    assert_eq!(destructive[0]["timeout"], 7);
    assert_eq!(
        destructive[0]["command"],
        command_for(&f.binary, "destructive")
    );
    assert!(
        s["hooks"]["PreToolUse"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["matcher"] != ""),
        "the empty group should be gone"
    );
}

#[test]
fn a_command_that_only_mentions_the_name_is_not_ours() {
    assert!(is_ours("\"/p q/yana-guard\" destructive", "destructive"));
    assert!(is_ours("yana-guard audit-log", "audit-log"));
    assert!(!is_ours("echo yana-guard destructive", "destructive"));
    assert!(!is_ours("\"/p/other-tool\" destructive", "destructive"));
    assert!(!is_ours("/p/yana-guard destructive --flag", "destructive"));
}

#[test]
fn state_reports_absent_current_and_stale() {
    let f = fixture();
    let spec = &DEFAULT_HOOKS[0];
    assert_eq!(
        state_of(&load(&settings_path(&f.project)).unwrap(), spec, &f.binary),
        State::Absent
    );
    install(&f.project, &f.binary, false).unwrap();
    assert_eq!(
        state_of(&read_settings(&f), spec, &f.binary),
        State::Current
    );
    assert_eq!(
        state_of(
            &read_settings(&f),
            spec,
            Path::new("/somewhere/else/yana-guard")
        ),
        State::Stale
    );
}

#[test]
fn uninstall_removes_only_the_managed_hooks_and_prunes_what_it_emptied() {
    let f = fixture();
    write_settings(
        &f,
        r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"./mine.sh"}]}]}}"#,
    );
    install(&f.project, &f.binary, false).unwrap();
    assert_eq!(uninstall(&f.project).unwrap(), 4);
    let s = read_settings(&f);
    assert_eq!(commands(&s), ["./mine.sh"]);
    assert!(
        s["hooks"].get("PostToolUse").is_none(),
        "an event we emptied is removed"
    );
    assert_eq!(uninstall(&f.project).unwrap(), 0);
}

#[test]
fn the_first_version_is_backed_up_once_and_the_mode_is_kept() {
    let f = fixture();
    let original = "{\"env\":{\"A\":\"1\"}}";
    write_settings(&f, original);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(settings_path(&f.project), fs::Permissions::from_mode(0o600)).unwrap();
    }
    install(&f.project, &f.binary, false).unwrap();
    let backup = PathBuf::from(format!(
        "{}.yana-backup",
        settings_path(&f.project).display()
    ));
    assert_eq!(fs::read_to_string(&backup).unwrap(), original);
    uninstall(&f.project).unwrap();
    assert_eq!(
        fs::read_to_string(&backup).unwrap(),
        original,
        "the backup must not be replaced"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(settings_path(&f.project))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

#[cfg(unix)]
#[test]
fn a_symlinked_settings_file_stays_a_symlink() {
    let f = fixture();
    let real = f.project.join("shared-settings.json");
    fs::write(&real, "{}").unwrap();
    fs::create_dir_all(f.project.join(".claude")).unwrap();
    std::os::unix::fs::symlink(&real, settings_path(&f.project)).unwrap();
    install(&f.project, &f.binary, false).unwrap();
    assert!(fs::symlink_metadata(settings_path(&f.project))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        commands(&serde_json::from_str(&fs::read_to_string(&real).unwrap()).unwrap()).len(),
        4
    );
}

#[test]
fn gitignore_lines_are_added_once_and_existing_lines_kept() {
    let f = fixture();
    fs::write(f.project.join(".gitignore"), "target/").unwrap();
    install(&f.project, &f.binary, false).unwrap();
    install(&f.project, &f.binary, false).unwrap();
    let text = fs::read_to_string(f.project.join(".gitignore")).unwrap();
    assert!(text.starts_with("target/\n"));
    for line in IGNORE_LINES {
        assert_eq!(text.lines().filter(|l| *l == line).count(), 1, "{line}");
    }
}

#[test]
fn a_dry_run_writes_nothing() {
    let f = fixture();
    let planned = install(&f.project, &f.binary, true).unwrap();
    assert_eq!(commands(&planned).len(), 4);
    assert!(!settings_path(&f.project).exists());
    assert!(!f.project.join(".gitignore").exists());
}

#[cfg(unix)]
#[test]
fn installs_running_at_the_same_time_do_not_duplicate_or_lose_hooks() {
    let f = fixture();
    let project = Arc::new(f.project.clone());
    let binary = Arc::new(f.binary.clone());
    let workers: Vec<_> = (0..6)
        .map(|_| {
            let (p, b) = (Arc::clone(&project), Arc::clone(&binary));
            std::thread::spawn(move || install(&p, &b, false).unwrap())
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
    assert_eq!(commands(&read_settings(&f)).len(), 4);
    let leftovers = fs::read_dir(f.project.join(".claude"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".yana-tmp"))
        .count();
    assert_eq!(leftovers, 0);
}
