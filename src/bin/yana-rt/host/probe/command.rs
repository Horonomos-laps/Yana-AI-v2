use std::time::Instant;

use crate::program::{run, Program};

pub(in super::super) fn probe_stdout(
    program: Program,
    args: &[&str],
    deadline: Instant,
) -> Option<String> {
    if Instant::now() >= deadline {
        return None;
    }
    let mut command = program.command()?;
    command.args(args);
    let (status, stdout) = run(command, deadline, true)?;
    status
        .success()
        .then(|| String::from_utf8_lossy(&stdout).into_owned())
}
