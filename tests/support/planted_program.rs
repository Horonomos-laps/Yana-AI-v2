use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

pub fn install(command: &mut Command, directory: &Path, name: &str) {
    let program = directory.join(name);
    fs::write(&program, "#!/bin/sh\n: > \"$YANA_TEST_PLANTED_MARKER\"\n").unwrap();
    fs::set_permissions(program, fs::Permissions::from_mode(0o755)).unwrap();
    command
        .current_dir(directory)
        .env("YANA_TEST_PLANTED_MARKER", directory.join("ran"));
}
