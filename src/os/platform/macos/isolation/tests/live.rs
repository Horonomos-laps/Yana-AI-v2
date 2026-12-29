use super::*;
use std::fs;
use std::process::{Command, Output};

#[test]
fn wrap_prefixes_sandbox_exec_with_the_profile_and_preserves_original_argv() {
    let plan = IsolationPlan {
        deny_network: true,
        ..IsolationPlan::default()
    };
    let wrapped = Backend
        .wrap(&plan, &["/bin/echo".into(), "hi".into(), "-n".into()])
        .unwrap();
    assert_eq!(wrapped[0], SANDBOX_EXEC_PATH);
    assert_eq!(wrapped[1], "-p");
    assert!(wrapped[2].contains("deny network"));
    assert_eq!(wrapped[3..], ["--", "/bin/echo", "hi", "-n"]);
}

#[test]
fn wrap_rejects_an_empty_argv() {
    assert!(Backend.wrap(&IsolationPlan::default(), &[]).is_err());
}

#[test]
fn availability_requires_successful_sandbox_application() {
    assert_eq!(report_probe(Some(true)), Support::Supported);
    assert_eq!(report_probe(Some(false)), Support::Unsupported);
    assert_eq!(report_probe(None), Support::Unknown);
}

#[test]
fn sandbox_enforces_write_bounds_for_paths_with_special_characters() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let allowed = root.join("space \\\"quote\"\nJapanese-日本語 =");
    let inside = allowed.join("inside");
    let outside = root.join("outside");
    fs::create_dir(&allowed).unwrap();
    let plan = IsolationPlan {
        write_allowed_paths: vec![allowed],
        deny_network: true,
        ..IsolationPlan::default()
    };
    let output = run(&plan, &root, &["/usr/bin/touch", inside.to_str().unwrap()]);
    assert_success(&output);
    assert!(inside.is_file());
    assert_denied(&run(
        &plan,
        &root,
        &["/usr/bin/touch", outside.to_str().unwrap()],
    ));
    assert!(!outside.exists());
}

#[test]
fn sandbox_enforces_read_write_entry_and_pattern_denials() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let protected = root.join("protected");
    let entry = root.join("entry");
    let private = root.join("private");
    let patterned = root.join("a .protected");
    fs::create_dir(&entry).unwrap();
    fs::create_dir(&protected).unwrap();
    fs::write(&private, b"stand-in private data").unwrap();
    let plan = IsolationPlan {
        write_allowed_paths: vec![root.clone()],
        write_denied_paths: vec![protected.clone()],
        write_denied_entries: vec![entry.clone()],
        write_denied_patterns: vec![(root.clone(), "/.*[.]protected$".into())],
        deny_hard_links: true,
        read_denied_paths: vec![private.clone()],
        deny_system_reach: true,
        deny_network: true,
    };
    assert_success(&run(&plan, &root, &["/usr/bin/true"]));
    let entry_child = entry.join("allowed");
    assert_success(&run(
        &plan,
        &root,
        &["/usr/bin/touch", entry_child.to_str().unwrap()],
    ));
    assert_denied(&run(
        &plan,
        &root,
        &["/bin/mv", entry.to_str().unwrap(), "moved"],
    ));
    let blocked_child = protected.join("blocked");
    for path in [&blocked_child, &patterned] {
        assert_denied(&run(
            &plan,
            &root,
            &["/usr/bin/touch", path.to_str().unwrap()],
        ));
        assert!(!path.exists());
    }
    let output = run(&plan, &root, &["/bin/cat", private.to_str().unwrap()]);
    assert_denied(&output);
    assert!(output.stdout.is_empty());
}

fn run(plan: &IsolationPlan, cwd: &Path, argv: &[&str]) -> Output {
    let argv: Vec<_> = argv.iter().map(|arg| (*arg).into()).collect();
    let wrapped = Backend.wrap(plan, &argv).unwrap();
    Command::new(&wrapped[0])
        .args(&wrapped[1..])
        .current_dir(cwd)
        .env_clear()
        .env("HOME", cwd)
        .output()
        .expect("launching the system sandbox")
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "sandboxed command failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_denied(output: &Output) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success()
            && stderr.contains("Operation not permitted")
            && !stderr.contains("sandbox-exec:"),
        "expected a denial in the sandboxed process, got {stderr}"
    );
}
