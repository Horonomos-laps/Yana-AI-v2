use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

const MAX_STDOUT: usize = 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(20);

pub(crate) fn run(
    mut command: Command,
    deadline: Instant,
    capture_stdout: bool,
) -> Option<(ExitStatus, Vec<u8>)> {
    if Instant::now() >= deadline || !Path::new(command.get_program()).is_absolute() {
        return None;
    }
    let stdout = if capture_stdout {
        Stdio::piped()
    } else {
        Stdio::null()
    };
    let mut child = command
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let result = wait_for_output(&mut child, deadline);
    if result.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn wait_for_output(child: &mut Child, deadline: Instant) -> Option<(ExitStatus, Vec<u8>)> {
    let mut reader = child.stdout.take().map(read_stdout).transpose().ok()?;
    let mut stdout = Vec::new();
    loop {
        let remaining = deadline.checked_duration_since(Instant::now())?;
        if let Some(receiver) = &reader {
            match receiver.try_recv() {
                Ok(Ok(bytes)) if bytes.len() <= MAX_STDOUT => {
                    stdout = bytes;
                    reader = None;
                }
                Err(TryRecvError::Empty) => {}
                _ => return None,
            }
        }
        if let Some(status) = child.try_wait().ok()? {
            if reader.is_none() {
                return Some((status, stdout));
            }
        }
        thread::sleep(remaining.min(POLL_INTERVAL));
    }
}

fn read_stdout(stdout: ChildStdout) -> io::Result<Receiver<io::Result<Vec<u8>>>> {
    let (send, receive) = mpsc::channel();
    // A descendant can keep the pipe open after the immediate child exits.
    // Drop the receiver on timeout and let the reader finish on its own.
    thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        let result = stdout.take((MAX_STDOUT + 1) as u64).read_to_end(&mut bytes);
        let _ = send.send(result.map(|_| bytes));
    })?;
    Ok(receive)
}

#[cfg(test)]
#[test]
fn preserves_the_twenty_millisecond_poll_interval() {
    assert_eq!(POLL_INTERVAL, Duration::from_millis(20));
}

#[cfg(all(test, unix))]
#[path = "runner/tests.rs"]
mod tests;
