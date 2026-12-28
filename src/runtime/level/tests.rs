use super::*;
use std::fs;

fn project() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    for dir in ["src", ".github/workflows", "docs"] {
        fs::create_dir_all(root.path().join(dir)).unwrap();
    }
    root
}

fn write<'a>(root: &'a Path, path: &'a str) -> CallFacts<'a> {
    CallFacts {
        capability: "file.write",
        command: None,
        path: Some(path),
        root,
        sandboxed: false,
    }
}

fn run<'a>(root: &'a Path, command: &'a str, sandboxed: bool) -> CallFacts<'a> {
    CallFacts {
        capability: "command.execute",
        command: Some(command),
        path: None,
        root,
        sandboxed,
    }
}

#[test]
fn levels_are_numbered_ordered_and_default_to_remember() {
    for number in 1..=5 {
        assert_eq!(ControlLevel::from_number(number).unwrap().number(), number);
    }
    assert!(ControlLevel::from_number(0).is_none() && ControlLevel::from_number(6).is_none());
    assert!(
        ControlLevel::Strict < ControlLevel::Remember
            && ControlLevel::SafeCommands < ControlLevel::Sandboxed
    );
    assert_eq!(ControlLevel::default(), ControlLevel::Remember);
    let json = serde_json::to_string(&ControlLevel::SafeCommands).unwrap();
    assert_eq!(json, "\"safe_commands\"");
    assert!(serde_json::from_str::<ControlLevel>("\"turbo\"").is_err());
}

#[test]
fn the_two_lowest_levels_approve_nothing() {
    let root = project();
    for level in [ControlLevel::Strict, ControlLevel::Remember] {
        assert_eq!(
            verdict(level, &write(root.path(), "src/a.rs")),
            LevelVerdict::Ask
        );
        assert_eq!(
            verdict(level, &run(root.path(), "cargo test", true)),
            LevelVerdict::Ask
        );
    }
}

#[test]
fn project_edits_approve_ordinary_files_only() {
    let root = project();
    let level = ControlLevel::ProjectEdits;
    assert_eq!(
        verdict(level, &write(root.path(), "src/a.rs")),
        LevelVerdict::Allow
    );
    assert_eq!(
        verdict(level, &write(root.path(), "docs/guide.md")),
        LevelVerdict::Allow
    );
    for sensitive in [
        ".github/workflows/ci.yml",
        "Cargo.toml",
        ".env",
        "src/../.github/x.yml",
        ".yana-ai/leases.json",
    ] {
        assert_eq!(
            verdict(level, &write(root.path(), sensitive)),
            LevelVerdict::Ask,
            "{sensitive}"
        );
    }
    for unreachable in ["../outside.rs", "nowhere/a.rs", "", "/etc/passwd"] {
        assert_eq!(
            verdict(level, &write(root.path(), unreachable)),
            LevelVerdict::Ask,
            "{unreachable:?}"
        );
    }
    let no_path = CallFacts {
        capability: "file.write",
        command: None,
        path: None,
        root: root.path(),
        sandboxed: false,
    };
    assert_eq!(verdict(level, &no_path), LevelVerdict::Ask);
    assert_eq!(
        verdict(level, &run(root.path(), "cargo test", true)),
        LevelVerdict::Ask,
        "commands start at level 4"
    );
}

#[cfg(unix)]
#[test]
fn a_symlink_into_a_sensitive_directory_is_judged_by_where_it_leads() {
    let root = project();
    std::os::unix::fs::symlink(root.path().join(".github"), root.path().join("innocent")).unwrap();
    let level = ControlLevel::Sandboxed;
    assert_eq!(
        verdict(level, &write(root.path(), "innocent/x.yml")),
        LevelVerdict::Ask
    );
}

#[test]
fn safe_commands_approve_the_short_list_and_nothing_dangerous() {
    let root = project();
    let level = ControlLevel::SafeCommands;
    for command in ["git status", "cargo test", "npm test", "ls -la"] {
        assert_eq!(
            verdict(level, &run(root.path(), command, true)),
            LevelVerdict::Allow,
            "{command}"
        );
    }
    for command in [
        "cargo run",
        "make",
        "git push",
        "rm -rf x",
        "bash -c ls",
        "npm install",
        "python3 x.py",
        "",
    ] {
        assert_eq!(
            verdict(level, &run(root.path(), command, true)),
            LevelVerdict::Ask,
            "{command:?}"
        );
    }
    assert_eq!(
        verdict(level, &write(root.path(), "src/a.rs")),
        LevelVerdict::Allow,
        "edits stay approved"
    );
}

#[test]
fn the_top_level_runs_other_commands_only_inside_a_sandbox() {
    let root = project();
    let level = ControlLevel::Sandboxed;
    assert_eq!(
        verdict(level, &run(root.path(), "cargo run", false)),
        LevelVerdict::Ask
    );
    assert_eq!(
        verdict(level, &run(root.path(), "cargo run", true)),
        LevelVerdict::Allow
    );
    for command in [
        "rm -rf x",
        "git push",
        "npm install x",
        "bash -c ls",
        "python3 x.py",
        "curl https://x",
        "sudo ls",
    ] {
        assert_eq!(
            verdict(level, &run(root.path(), command, true)),
            LevelVerdict::Ask,
            "{command} is never approved"
        );
    }
}

#[test]
fn command_levels_never_select_a_program_from_a_path() {
    let root = project();
    let level = ControlLevel::Sandboxed;
    assert_eq!(
        verdict(level, &run(root.path(), "./cargo test", true)),
        LevelVerdict::Ask
    );
}

#[test]
fn no_command_runs_on_its_own_without_isolation() {
    let root = project();
    for level in [ControlLevel::SafeCommands, ControlLevel::Sandboxed] {
        for command in ["git status", "cargo test", "ls -la", "cargo run"] {
            assert_eq!(
                verdict(level, &run(root.path(), command, false)),
                LevelVerdict::Ask,
                "{level:?} {command}"
            );
        }
    }
    assert!(why_not(&run(root.path(), "cargo test", false)).contains("isolat"));
}

#[test]
fn other_capabilities_are_asked_at_every_level() {
    let root = project();
    for capability in [
        "web.search",
        "browser.fetch",
        "mcp.call",
        "config.write",
        "lsp.query",
        "unknown.thing",
    ] {
        let facts = CallFacts {
            capability,
            command: Some("cargo test"),
            path: Some("src/a.rs"),
            root: root.path(),
            sandboxed: true,
        };
        assert_eq!(
            verdict(ControlLevel::Sandboxed, &facts),
            LevelVerdict::Ask,
            "{capability}"
        );
    }
}
