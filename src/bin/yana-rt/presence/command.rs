use std::io;
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::NativePresence;

pub(super) const TIMEOUT: Duration = Duration::from_secs(4);
const POLL_INTERVAL: Duration = Duration::from_millis(20);

#[cfg(any(test, target_os = "linux"))]
pub(super) fn linux_lookup(account: &str) -> Command {
    let mut command = Command::new("secret-tool");
    command.args(["lookup", "yana-ai-key", account]);
    command
}

#[cfg(any(test, target_os = "windows"))]
pub(super) fn windows_lookup(account: &str) -> Command {
    let mut command = Command::new("cmdkey");
    command.arg(format!("/list:yana-ai:{account}"));
    command
}

pub(super) fn probe(command: Command, timeout: Duration) -> NativePresence {
    match run_lookup(command, timeout) {
        Ok(status) if status.success() => NativePresence::Present,
        Ok(_) => NativePresence::Absent,
        Err(_) => NativePresence::Unknown,
    }
}

fn run_lookup(mut command: Command, timeout: Duration) -> io::Result<ExitStatus> {
    let mut child = command
        .stdin(Stdio::null())
        // secret-tool writes the matched value to stdout. Discard both streams
        // at the OS level so no output enters yana-rt.
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(POLL_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE_MODE: &str = "YANA_TEST_CREDENTIAL_PROBE_MODE";

    #[test]
    fn lookup_commands_match_the_legacy_arguments() {
        let linux = linux_lookup("OPENAI_API_KEY");
        assert_eq!(linux.get_program(), "secret-tool");
        assert!(linux
            .get_args()
            .eq(["lookup", "yana-ai-key", "OPENAI_API_KEY"]));

        let windows = windows_lookup("OPENAI_API_KEY");
        assert_eq!(windows.get_program(), "cmdkey");
        assert!(windows.get_args().eq(["/list:yana-ai:OPENAI_API_KEY"]));
        assert_eq!(TIMEOUT, Duration::from_secs(4));
        assert_eq!(POLL_INTERVAL, Duration::from_millis(20));
    }

    #[test]
    fn probe_maps_exit_status_and_start_failure() {
        assert!(probe(fake_command("present"), TIMEOUT) == NativePresence::Present);
        assert!(probe(fake_command("absent"), TIMEOUT) == NativePresence::Absent);

        let scratch = tempfile::tempdir().unwrap();
        let missing = Command::new(scratch.path().join("missing-probe"));
        assert!(probe(missing, TIMEOUT) == NativePresence::Unknown);
    }

    #[test]
    fn probe_reports_unknown_when_child_exceeds_deadline() {
        let timeout = Duration::from_millis(40);
        assert!(probe(fake_command("slow"), timeout) == NativePresence::Unknown);
    }

    fn fake_command(mode: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "presence::command::tests::fake_probe_process"])
            .env(FAKE_MODE, mode);
        command
    }

    #[test]
    fn fake_probe_process() {
        match std::env::var(FAKE_MODE).as_deref() {
            Ok("present") => std::process::exit(0),
            Ok("absent") => std::process::exit(1),
            Ok("slow") => thread::sleep(Duration::from_secs(30)),
            _ => {}
        }
    }
}
