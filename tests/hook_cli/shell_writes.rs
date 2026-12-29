//! Shell command lines that write a protected file, given to the real hook.

use super::*;

/// Every way of writing the live settings here got through while only the first command and a
/// `>` with spaces around it were looked at.
#[test]
fn a_protected_file_cannot_be_written_from_any_part_of_a_command_line() {
    let file = ".claude/settings.json";
    for command in [
        format!("echo x >{file}"),
        format!("echo x>>{file}"),
        format!("echo x &>{file}"),
        format!("echo x >| {file}"),
        format!("echo x | tee {file}"),
        format!("echo x | sudo tee -a {file} >/dev/null"),
        format!("true && cp a {file}"),
        format!("ls; mv a {file}"),
        format!("ls\nrm {file}"),
        format!("sed -i s/a/b/ {file}"),
        format!("sed -i '' 's/a/b/' \"{file}\""),
        format!("perl -pi -e s/a/b/ {file}"),
        format!("dd if=a of={file}"),
        format!("ln -sf a {file}"),
        format!("echo $(echo x >{file})"),
        format!("echo \"`echo x >{file}`\""),
        format!("bash -c 'echo x >{file}'"),
        format!("bash <<E\necho x >{file}\nE"),
        format!("cat <<E >{file}\nx\nE"),
        "cp /tmp/settings.json .claude/".to_string(),
        "cd .claude && echo x >settings.json".to_string(),
        "(cd .claude; rm settings.json)".to_string(),
        "true && echo x >core/rules/a.md".to_string(),
    ] {
        let (code, out) = run(&["blast-radius"], &bash(&command));
        assert_eq!(code, BLOCK, "{command:?}");
        assert!(out.contains("protected path"), "{command:?}: {out}");
    }
}

#[test]
fn a_protected_file_is_recognised_from_a_folder_inside_the_project() {
    let project = tempfile::tempdir().expect("temp dir");
    let folder = project.path().join(".claude");
    std::fs::create_dir(&folder).expect("folder");
    let mut child = Command::new(env!("CARGO_BIN_EXE_yana-guard"))
        .arg("blast-radius")
        .current_dir(&folder)
        .env("HOME", project.path())
        .env("CLAUDE_PROJECT_DIR", project.path())
        .env_remove("YANA_STATE_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start yana-guard");
    let payload = bash("echo x > settings.json");
    let mut stdin = child.stdin.take().expect("stdin");
    stdin.write_all(payload.as_bytes()).expect("write payload");
    drop(stdin);
    assert_eq!(child.wait().expect("wait").code(), Some(BLOCK));
}

#[test]
fn everyday_command_lines_are_still_allowed() {
    let project = tempfile::tempdir().expect("temp dir");
    let full = project.path().join("src");
    std::fs::create_dir(&full).expect("folder");
    for number in 0..60 {
        std::fs::write(full.join(format!("{number}.txt")), "x").expect("file");
    }
    for command in [
        "cargo test 2>&1 | tail -20",
        "cat .claude/settings.json | jq .hooks",
        "sed -n 1,20p .claude/settings.json && grep -c x core/rules/a.md",
        "cp .claude/settings.json /tmp/copy.json",
        "ls && cp a src/ && mv b src/",
        "mkdir -p out && echo x >out/a.txt",
        "cd src && sed -i s/a/b/ 1.txt",
        "git add . && git commit -m 'fix: a > b; rm c >.claude/settings.json'",
        "cat <<'E' >notes.md\necho x >.claude/settings.json\nE",
        "for f in a b; do echo $f; done >/dev/null",
    ] {
        let (code, out) = run_in(project.path(), &["blast-radius"], &bash(command));
        assert_eq!(code, ALLOW, "{command:?}: {out}");
    }
    let many = bash("ls && rm src/*");
    assert_eq!(run_in(project.path(), &["blast-radius"], &many).0, BLOCK);
}
