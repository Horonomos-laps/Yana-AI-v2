use super::*;

#[test]
fn the_profile_budget_matches_the_macos_exec_boundary() {
    let limit = unsafe { libc::sysconf(libc::_SC_ARG_MAX) } as usize;
    let executable = "/usr/bin/true";
    let env = "YANA_TEST_VALUE";
    let arg = "profile";
    let remaining = limit
        - 2 * POINTER_BYTES
        - 4 * (1 + POINTER_BYTES)
        - executable.len()
        - arg.len()
        - env.len()
        - 1;
    let mut command = Command::new(executable);
    command
        .env_clear()
        .env(env, "x".repeat(remaining))
        .arg(arg)
        .arg("");
    check_command(&command).unwrap();
    assert!(command.status().unwrap().success());
    command.env(env, "x".repeat(remaining + 1));
    assert!(check_command(&command)
        .unwrap_err()
        .to_string()
        .contains("exec limit"));
    assert_eq!(
        command.status().unwrap_err().raw_os_error(),
        Some(libc::E2BIG)
    );
}
