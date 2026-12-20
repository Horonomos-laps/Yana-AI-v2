use std::process::Command;
use std::time::Instant;

use crate::program::run;
#[cfg(any(target_os = "linux", target_os = "windows"))]
use crate::program::Program;

use super::NativePresence;

#[cfg(any(test, target_os = "linux"))]
fn linux_lookup(mut command: Command, account: &str) -> Command {
    command.args(["lookup", "yana-ai-key", account]);
    command
}

#[cfg(any(test, target_os = "windows"))]
fn windows_lookup(mut command: Command, account: &str) -> Command {
    command.arg(format!("/list:yana-ai:{account}"));
    command
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) fn lookup(account: &str, deadline: Instant) -> NativePresence {
    if Instant::now() >= deadline {
        return NativePresence::Unknown;
    }
    #[cfg(target_os = "linux")]
    let command = Program::SecretTool
        .command()
        .map(|command| linux_lookup(command, account));
    #[cfg(target_os = "windows")]
    let command = Program::Cmdkey
        .command()
        .map(|command| windows_lookup(command, account));
    command.map_or(NativePresence::Unknown, |command| probe(command, deadline))
}

fn probe(command: Command, deadline: Instant) -> NativePresence {
    // secret-tool writes the matched value to stdout. Discard it at the OS level.
    match run(command, deadline, false) {
        Some((status, _)) if status.success() => NativePresence::Present,
        Some(_) => NativePresence::Absent,
        None => NativePresence::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{thread, time::Duration};

    const FAKE_MODE: &str = "YANA_TEST_CREDENTIAL_PROBE_MODE";

    #[test]
    fn lookup_commands_match_the_legacy_arguments() {
        let program = std::env::current_exe().unwrap();
        let linux = linux_lookup(Command::new(&program), "OPENAI_API_KEY");
        assert_eq!(linux.get_program(), program.as_os_str());
        assert!(linux
            .get_args()
            .eq(["lookup", "yana-ai-key", "OPENAI_API_KEY"]));

        let windows = windows_lookup(Command::new(&program), "OPENAI_API_KEY");
        assert_eq!(windows.get_program(), program.as_os_str());
        assert!(windows.get_args().eq(["/list:yana-ai:OPENAI_API_KEY"]));
        assert_eq!(crate::STATUS_TIMEOUT, Duration::from_millis(3800));
    }

    #[test]
    fn probe_maps_exit_status_and_start_failure() {
        let deadline = Instant::now() + crate::STATUS_TIMEOUT;
        assert!(probe(fake_command("present"), deadline) == NativePresence::Present);
        assert!(probe(fake_command("absent"), deadline) == NativePresence::Absent);

        let scratch = tempfile::tempdir().unwrap();
        let missing = Command::new(scratch.path().join("missing-probe"));
        assert!(probe(missing, deadline) == NativePresence::Unknown);
    }

    #[test]
    fn probe_reports_unknown_when_child_exceeds_deadline() {
        let deadline = Instant::now() + Duration::from_millis(40);
        assert!(probe(fake_command("slow"), deadline) == NativePresence::Unknown);
        assert!(probe(fake_command("present"), deadline) == NativePresence::Unknown);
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
