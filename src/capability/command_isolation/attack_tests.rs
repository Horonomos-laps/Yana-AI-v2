//! Live containment regressions from the original implementation.

use super::tests::live::{fixture, run};
use super::*;
use std::fs;
use std::os::unix::fs::symlink;

mod tools;

#[test]
fn nothing_protected_can_be_built_or_edited_in_the_temporary_directory() {
    let fx = fixture();
    let scratch = fx.temporary.display();
    fs::create_dir_all(fx.root.join("pkg/.claude")).unwrap();
    fs::write(fx.root.join("pkg/.claude/settings.json"), "original").unwrap();
    assert!(!run(&fx, &format!("mkdir -p '{scratch}/sub/.git'")));
    assert!(!run(&fx, &format!("mkdir -p '{scratch}/d/.claude'")));
    assert!(!run(
        &fx,
        &format!("mkdir -p '{scratch}/d' && echo x > '{scratch}/d/.mcp.json'")
    ));
    let moved =
        format!("mv pkg '{scratch}/p' && echo changed > '{scratch}/p/.claude/settings.json'");
    assert!(!run(&fx, &moved));
    assert_eq!(
        fs::read_to_string(fx.root.join("pkg/.claude/settings.json")).unwrap(),
        "original"
    );
}

#[test]
fn a_link_target_cannot_be_reached_by_moving_a_folder_above_it() {
    let fx = fixture();
    fs::create_dir_all(fx.root.join("a/b/cfg")).unwrap();
    symlink("a/b/cfg", fx.root.join(".claude")).unwrap();
    assert!(!run(&fx, "mv a/b elsewhere"));
    assert!(!run(&fx, "mv a elsewhere"));
    assert!(!run(&fx, "echo x > a/b/cfg/settings.json"));
}

#[test]
fn nested_and_dangling_protected_links_do_not_open_their_targets() {
    let fx = fixture();
    fs::create_dir(fx.root.join("pkg")).unwrap();
    fs::create_dir(fx.root.join("shared")).unwrap();
    symlink("../shared", fx.root.join("pkg/.claude")).unwrap();
    symlink("missing/here", fx.root.join(".codex")).unwrap();
    assert!(!run(&fx, "echo x > shared/settings.json"));
    assert!(!run(&fx, "mkdir -p missing/here"));
}

#[test]
fn a_linked_git_directory_keeps_its_settings_read_only() {
    let fx = fixture();
    fs::remove_dir_all(fx.root.join(".git")).unwrap();
    fs::create_dir_all(fx.root.join("store/hooks")).unwrap();
    symlink("store", fx.root.join(".git")).unwrap();
    for entry in ["commondir", "config", "hooks/pre-commit"] {
        assert!(!run(&fx, &format!("echo x > store/{entry}")), "{entry}");
    }
    assert!(!run(&fx, "mv store elsewhere"));
    assert!(run(&fx, "echo x > store/index"));
}

#[test]
fn the_closest_confined_folder_sets_the_limits() {
    let fx = fixture();
    let sub = fx.root.join("sub");
    fs::create_dir(&sub).unwrap();
    for path in [&fx.root, &sub] {
        fx.policy()
            .set_enabled(path, true, "human:test", &platform::isolation_backend())
            .unwrap();
    }
    let outcome = fx.execute(&sub, &["touch", "../sibling"]).unwrap();
    assert_ne!(outcome.exit_code, Some(0));
    assert!(!fx.root.join("sibling").exists());
}
