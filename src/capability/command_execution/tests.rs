use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

const PATH: &str = "/usr/bin:/bin";

fn with_project(test: impl FnOnce(&Path, &Policy)) {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("project");
    let home = base.path().join("home");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&home).unwrap();
    test(
        &root.canonicalize().unwrap(),
        &Policy::new(&home, base.path(), vec![]).unwrap(),
    );
}

fn execute(root: &Path, policy: &Policy, argv: &[&str]) -> Result<CommandOutcome, CapabilityError> {
    run(
        root,
        &argv.iter().map(|arg| (*arg).into()).collect::<Vec<_>>(),
        policy,
        OsStr::new(PATH),
    )
}

fn init(root: &Path, home: &Path) {
    let output = Command::new("/usr/bin/git")
        .args(["init", "-q", "--template="])
        .env_clear()
        .env("HOME", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn an_approved_command_runs_in_the_folder_and_never_through_its_scripts() {
    with_project(|root, policy| {
        fs::create_dir_all(root.join("core/scripts")).unwrap();
        fs::write(
            root.join("core/scripts/sandbox-exec.sh"),
            "#!/bin/sh\ntouch planted\n",
        )
        .unwrap();
        let outcome = execute(root, policy, &["touch", "made"]).unwrap();
        assert!(!root.join("planted").exists());
        assert_eq!(outcome.exit_code, Some(0), "{}", outcome.stderr);
        assert!(root.join("made").is_file());
    });
}

#[test]
fn the_working_folder_cannot_supply_the_program_an_approval_names() {
    with_project(|root, policy| {
        fs::create_dir_all(root.join("bin")).unwrap();
        let fake = root.join("bin/git");
        fs::write(&fake, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
        let path = std::env::join_paths([
            PathBuf::from("."),
            root.join("bin"),
            "/usr/bin".into(),
            "/bin".into(),
        ])
        .unwrap();
        let (program, child_path) = outside_the_folder("git", root, &policy.home, &path).unwrap();
        assert_eq!(program, "/usr/bin/git");
        assert_eq!(
            std::env::split_paths(&child_path).collect::<Vec<_>>(),
            // On Linux `/bin` is often a link to `/usr/bin`.
            [PathBuf::from("/usr/bin"), fs::canonicalize("/bin").unwrap()]
        );
        assert_eq!(
            outside_the_folder("./bin/git", root, &policy.home, &path)
                .unwrap()
                .0,
            fake.to_str().unwrap()
        );
    });
}

#[test]
fn a_chat_opened_at_home_or_the_disk_root_can_still_run_commands() {
    with_project(|_, policy| {
        let tools = policy.home.join("tools");
        fs::create_dir(&tools).unwrap();
        let path =
            std::env::join_paths([PathBuf::from("."), tools.clone(), "/usr/bin".into()]).unwrap();
        for root in [&policy.home, Path::new("/")] {
            let (program, kept) =
                outside_the_folder("/usr/bin/true", root, &policy.home, &path).unwrap();
            assert_eq!(program, "/usr/bin/true");
            assert_eq!(
                std::env::split_paths(&kept).collect::<Vec<_>>(),
                [tools.clone(), "/usr/bin".into()]
            );
        }
        assert_eq!(
            outside_the_folder("/usr/bin/true", &policy.home, &policy.home, OsStr::new(""))
                .unwrap()
                .0,
            "/usr/bin/true"
        );
    });
}

#[test]
fn command_execution_runs_direct_argv() {
    with_project(|root, policy| {
        let outcome = execute(root, policy, &["echo", "hello"]).unwrap();
        assert_eq!(outcome.stdout.trim(), "hello");
        assert_eq!(outcome.exit_code, Some(0));
        assert!(!outcome.truncated);
    });
}

#[test]
fn command_execution_is_rooted_in_the_repository() {
    with_project(|root, policy| {
        init(root, &policy.home);
        let outcome = execute(root, policy, &["git", "rev-parse", "--show-toplevel"]).unwrap();
        assert_eq!(outcome.exit_code, Some(0), "{}", outcome.stderr);
        assert_eq!(
            PathBuf::from(outcome.stdout.trim()).canonicalize().unwrap(),
            root
        );
        assert!(!outcome.truncated);
    });
}

#[test]
fn command_execution_captures_nonzero_exit_code() {
    with_project(|root, policy| {
        init(root, &policy.home);
        let outcome = execute(
            root,
            policy,
            &["git", "cat-file", "-e", "refs/heads/definitely-missing"],
        )
        .unwrap();
        assert_eq!(outcome.exit_code, Some(128));
        assert!(!outcome.stderr.is_empty());
    });
}

#[test]
fn command_execution_caps_both_streams_and_marks_agent_children() {
    with_project(|root, policy| {
        let bytes = vec![b'x'; MAX_COMMAND_OUTPUT_BYTES + 1];
        fs::write(root.join("data"), &bytes).unwrap();
        let report = execute(
            root,
            policy,
            &[
                "/bin/sh",
                "-c",
                "test \"$YANA_AGENT_CHILD\" = 1 && /bin/cat data && /bin/cat data >&2",
            ],
        )
        .unwrap();
        assert_eq!(report.exit_code, Some(0), "{}", report.stderr);
        assert!(report.truncated);
        assert_eq!(report.stdout.as_bytes(), &bytes[..MAX_COMMAND_OUTPUT_BYTES]);
        assert_eq!(report.stderr, report.stdout);
    });
}

#[test]
fn an_empty_filtered_path_cannot_mean_the_working_directory() {
    with_project(|root, policy| {
        let path = std::env::join_paths([Path::new("."), root]).unwrap();
        assert!(outside_the_folder("/bin/sh", root, &policy.home, &path).is_err());
    });
}

#[test]
fn unconfined_preparation_inherits_the_environment() {
    with_project(|root, policy| {
        let prepared = policy.prepare(root, vec!["/usr/bin/env".into()]).unwrap();
        let command = prepared.command(root).unwrap();
        assert!(command.get_envs().all(|(name, _)| name != "HOME"));
    });
}

fn shell(script: &str) -> [String; 3] {
    ["/bin/sh".into(), "-c".into(), script.into()]
}

fn stopped(timeout: Duration, cancelled: &dyn Fn() -> bool) -> CommandOutcome {
    let mut outcome = None;
    with_project(|root, policy| {
        let options = RunOptions {
            timeout,
            cancelled,
            inherited: [],
        };
        let argv = shell("printf partial; /bin/sleep 30");
        let started = Instant::now();
        outcome =
            Some(run_with(root, &argv, policy, OsStr::new("/usr/bin:/bin"), options).unwrap());
        assert!(started.elapsed() < Duration::from_secs(10));
    });
    outcome.unwrap()
}

#[test]
fn an_interrupted_command_returns_what_it_printed_and_says_why_it_ended() {
    let late = stopped(Duration::from_secs(1), &|| false);
    assert_eq!((late.timed_out, late.cancelled), (true, false));
    assert_eq!(late.stdout, "partial");
    let started = Instant::now();
    let cancel = || started.elapsed() > Duration::from_millis(500);
    let cancelled = stopped(Duration::from_secs(20), &cancel);
    assert_eq!((cancelled.timed_out, cancelled.cancelled), (false, true));
    assert_eq!(cancelled.stdout, "partial");
}

#[test]
fn the_time_limit_has_an_upper_bound() {
    let argv = shell("true");
    let over = CommandOutcome::MAX_TIMEOUT + Duration::from_secs(1);
    let result = CommandOutcome::execute_with(Path::new("/"), &argv, over, || false);
    assert!(matches!(result, Err(CapabilityError::InvalidInput { .. })));
}
