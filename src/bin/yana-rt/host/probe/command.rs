use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(4);

struct Output {
    stdout: String,
    success: bool,
}

fn run(program: &str, args: &[&str]) -> Result<Output> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("starting {program}"))?;
    let deadline = Instant::now() + COMMAND_TIMEOUT;
    loop {
        // Keep the legacy ordering: drain pipes only after the child exits.
        if child.try_wait()?.is_some() {
            let output = child.wait_with_output()?;
            return Ok(Output {
                stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                success: output.status.success(),
            });
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("{program} timed out after {}s", COMMAND_TIMEOUT.as_secs());
        }
        thread::sleep(Duration::from_millis(20));
    }
}

pub(in super::super) fn probe_stdout(program: &str, args: &[&str]) -> Option<String> {
    let output = run(program, args).ok()?;
    output.success.then_some(output.stdout)
}
