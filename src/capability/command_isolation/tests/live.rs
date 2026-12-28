use super::*;
use crate::capability::command_execution::run_prepared;
use std::os::unix::fs::symlink;
use std::process::Command;

pub(in crate::capability::command_isolation) fn fixture() -> Fixture {
    let fx = super::fixture();
    fs::create_dir_all(fx.home.join(".ssh")).unwrap();
    fs::write(fx.home.join(".ssh/id_ed25519"), "stand-in data").unwrap();
    fs::create_dir_all(fx.root.join(".git/hooks")).unwrap();
    fx
}

pub(in crate::capability::command_isolation) fn run(fx: &Fixture, script: &str) -> bool {
    let argv = ["/bin/sh".into(), "-c".into(), script.into()];
    let plan = plan::plan_for(&fx.root, &fx.home, &fx.temporary, &[]).unwrap();
    let wrapped = wrap(&platform::isolation_backend(), &plan, &argv).unwrap();
    let mut command = Command::new(&wrapped[0]);
    command
        .args(&wrapped[1..])
        .current_dir(&fx.root)
        .env_clear()
        .env("HOME", &fx.home)
        .env("TMPDIR", &fx.temporary)
        .env("PATH", "/usr/bin:/bin");
    let output = run_prepared(command, 8192, 8192).unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("sandbox-exec:"),
        "sandbox setup failed: {stderr}"
    );
    output.status.success()
}

#[test]
fn the_project_and_the_temporary_directory_stay_writable() {
    let fx = fixture();
    assert!(run(&fx, "echo x > made && cat made > /dev/null"));
    assert!(run(
        &fx,
        &format!("echo x > '{}/t'", fx.temporary.display())
    ));
}

#[test]
fn writing_outside_the_project_is_refused() {
    let fx = fixture();
    assert!(!run(
        &fx,
        &format!("echo x > '{}/escaped'", fx.outside.display())
    ));
    assert!(!fx.outside.join("escaped").exists());
    assert!(!run(
        &fx,
        &format!(
            "ln -s '{}' out && echo x > out/linked",
            fx.outside.display()
        )
    ));
    assert!(!fx.outside.join("linked").exists());
}

#[test]
fn a_credential_cannot_be_read_even_through_a_link() {
    let fx = fixture();
    let key = fx.home.join(".ssh/id_ed25519");
    assert!(!run(&fx, &format!("cat '{}'", key.display())));
    symlink(&key, fx.root.join("k")).unwrap();
    assert!(!run(&fx, "cat k"));
}

#[test]
fn renaming_the_project_or_its_parent_is_refused() {
    let fx = fixture();
    let moved = fx.temporary.join("moved");
    assert!(!run(
        &fx,
        &format!("mv '{}' '{}'", fx.root.display(), moved.display())
    ));
    assert!(fx.root.is_dir());
    let parent = fx.root.parent().unwrap();
    let aside = parent.with_extension("aside");
    assert!(!run(
        &fx,
        &format!("mv '{}' '{}'", parent.display(), aside.display())
    ));
    assert!(parent.is_dir());
}

#[test]
fn git_cannot_be_redirected_and_nested_repositories_cannot_be_made() {
    let fx = fixture();
    for entry in [
        "commondir",
        "config.worktree",
        "info",
        "modules",
        "worktrees",
        "CONFIG",
        "Hooks/x",
        "conﬁg",
        "hooKſ/x",
    ] {
        assert!(
            !run(
                &fx,
                &format!("mkdir -p .git/{entry} || echo x > .git/{entry}")
            ),
            "{entry}"
        );
    }
    for name in [
        "sub/.git",
        "sub/.GIT",
        "sub/.claude",
        "a/b/.codex",
        ".Cursor",
        ".vscode",
        ".husky",
        ".huſKy",
    ] {
        assert!(!run(&fx, &format!("mkdir -p {name}")), "{name}");
    }
    assert!(!run(&fx, "echo x > .mcp.json"));
    assert!(run(
        &fx,
        "mkdir -p src/git .github && echo x > .gitignore && echo x > src/claude.rs"
    ));
}

#[test]
fn a_protected_entry_that_is_a_link_cannot_be_written_through_its_target() {
    let fx = fixture();
    fs::create_dir(fx.root.join("cfg")).unwrap();
    symlink("cfg", fx.root.join(".claude")).unwrap();
    assert!(!run(&fx, "echo x > cfg/settings.json"));
    assert!(!run(&fx, "mv cfg other"));
}

#[test]
fn a_link_inside_a_credential_folder_does_not_leave_its_target_readable() {
    let fx = fixture();
    let target = fx.outside.join("test-file");
    fs::write(&target, "stand-in data").unwrap();
    symlink(&target, fx.home.join(".ssh/linked")).unwrap();
    assert!(!run(&fx, &format!("cat '{}'", target.display())));
}

#[test]
fn the_terminal_and_other_processes_are_out_of_reach() {
    let fx = fixture();
    let plan = plan::plan_for(&fx.root, &fx.home, &fx.temporary, &[]).unwrap();
    assert!(!plan
        .write_allowed_paths
        .contains(&PathBuf::from("/dev/tty")));
    assert!(!run(&fx, &format!("kill -0 {}", std::process::id())));
    assert!(run(&fx, "(/bin/sh -c 'while :; do :; done') & kill $!"));
    assert!(!run(
        &fx,
        &format!(
            "/usr/bin/defaults write '{}/probe' k v",
            fx.outside.display()
        )
    ));
}

fn choose(fx: &Fixture, root: &Path, enabled: bool) {
    fx.policy()
        .set_enabled(root, enabled, "human:test", &platform::isolation_backend())
        .unwrap();
}

#[test]
fn a_folder_inside_a_confined_one_is_confined_too() {
    let fx = fixture();
    let sub = fx.root.join("sub");
    fs::create_dir(&sub).unwrap();
    choose(&fx, &fx.root, true);
    assert_eq!(
        fx.policy().store.covering(&sub).unwrap(),
        Some(fx.root.clone())
    );
    let made = fx.execute(&sub, &["mkdir", ".claude"]).unwrap();
    assert_ne!(made.exit_code, Some(0));
}

#[test]
fn a_confined_command_gets_a_temporary_directory_of_its_own_and_no_secrets() {
    let fx = fixture();
    choose(&fx, &fx.root, true);
    let outcome = fx.execute(&fx.root, &["env"]).unwrap();
    assert_eq!(outcome.exit_code, Some(0), "{}", outcome.stderr);
    assert!(!outcome.stdout.contains("YANA_PROBE_API_KEY"));
    assert!(outcome.stdout.contains("yana-isolated-"));
    let shared = fx.outside.join("shared");
    let touch = fx
        .execute(&fx.root, &["touch", shared.to_str().unwrap()])
        .unwrap();
    assert_ne!(touch.exit_code, Some(0));
    assert!(!shared.exists());
}

#[test]
fn a_hard_link_does_not_open_what_is_outside() {
    let fx = fixture();
    let key = fx.home.join(".ssh/id_ed25519");
    let other = fx.outside.join("file");
    fs::write(&other, "original").unwrap();
    assert!(!run(&fx, &format!("ln '{}' k && cat k", key.display())));
    assert!(!run(
        &fx,
        &format!("ln '{}' h && echo changed > h", other.display())
    ));
    assert_eq!(fs::read_to_string(&other).unwrap(), "original");
}

#[test]
fn what_runs_later_outside_cannot_be_planted() {
    let fx = fixture();
    assert!(!run(&fx, "echo x > .git/hooks/pre-commit"));
    assert!(!run(&fx, "mv .git aside"));
    assert!(!run(&fx, "mkdir .claude"));
    assert!(!fx.root.join(".git/hooks/pre-commit").exists());
}

#[test]
fn the_network_is_refused() {
    let fx = fixture();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let output = Command::new("/usr/bin/nc")
        .args(["-z", "-w", "2", "127.0.0.1", &port])
        .env_clear()
        .env("HOME", &fx.home)
        .status()
        .unwrap();
    assert!(output.success());
    assert!(!run(&fx, &format!("/usr/bin/nc -z -w 2 127.0.0.1 {port}")));
}

#[test]
fn a_program_name_that_looks_like_an_option_is_refused() {
    let fx = fixture();
    let plan = plan::plan_for(&fx.root, &fx.home, &fx.temporary, &[]).unwrap();
    for args in [vec!["-n".into()], vec![]] {
        assert!(wrap(&platform::isolation_backend(), &plan, &args).is_err());
    }
}

#[test]
fn an_approved_command_is_confined_only_once_the_person_turns_it_on() {
    let fx = fixture();
    let execute = |name| fx.execute(&fx.root, &["mkdir", name]).unwrap().exit_code;
    assert_eq!(execute(".codex"), Some(0));
    choose(&fx, &fx.root, true);
    assert_ne!(execute(".claude"), Some(0));
    assert_eq!(execute("ordinary"), Some(0));
    assert!(!fx.root.join(".claude").exists());
    choose(&fx, &fx.root, false);
    assert_eq!(execute(".claude"), Some(0));
}

#[test]
fn git_observation_applies_selected_isolation_to_a_read_only_checkout() {
    let fx = super::fixture();
    let output = Command::new("/usr/bin/git")
        .env_clear()
        .env("HOME", &fx.home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(&fx.root)
        .args(["init", "-q", "--template="])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    choose(&fx, &fx.root, true);
    fs::write(fx.root.join("ordinary"), "contents").unwrap();
    let (status, truncated) = crate::capability::git::view::observe(
        &fx.root,
        &["status", "--porcelain=v2", "--ignore-submodules=dirty"],
        8192,
        &fx.policy(),
        OsStr::new("/usr/bin:/bin"),
    )
    .unwrap();
    assert!(status.contains("ordinary"));
    assert!(!truncated);
}
