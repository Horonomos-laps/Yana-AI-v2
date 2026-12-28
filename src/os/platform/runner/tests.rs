use super::*;
use std::cell::Cell;

#[test]
fn returns_pipe_output_whole() {
    let bytes = vec![b'x'; 256 * 1024];
    assert_eq!(run_cat(&bytes).unwrap(), bytes);
}

#[test]
fn rejects_output_over_one_mib() {
    assert!(run_cat(&vec![b'x'; MAX_STDOUT + 1]).is_none());
}

#[test]
fn returns_on_time_if_a_grandchild_holds_stdout() {
    assert_times_out("(/bin/sh -c 'printf ready; kill -STOP $$') &");
}

#[test]
fn returns_on_time_if_the_child_sleeps() {
    assert_times_out("printf ready; kill -STOP $$");
}

fn run_cat(bytes: &[u8]) -> Option<Vec<u8>> {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), bytes).unwrap();
    let mut command = Command::new("/bin/cat");
    command.env_clear().arg(file.path());
    let (status, bytes) = run(command, Instant::now() + Duration::from_secs(2), true)?;
    assert!(status.success());
    Some(bytes)
}

fn assert_times_out(script: &str) {
    let mut command = Command::new("/bin/sh");
    command.env_clear().args(["-c", script]);
    let start = Instant::now();
    let deadline = start + Duration::from_secs(2);
    let now = Cell::new(start);
    let saw_output = Cell::new(false);
    let result = capture::capture_with(
        command,
        deadline,
        MAX_STDOUT,
        0,
        || now.get(),
        |events, _| {
            // Drive the clock after the process announces that the pipe is open.
            let ready = unsafe { libc::poll(events.as_mut_ptr(), events.len() as libc::nfds_t, 0) };
            if ready < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if events[0].revents & libc::POLLIN != 0 {
                saw_output.set(true);
                now.set(deadline);
            } else {
                now.set(Instant::now());
                std::thread::yield_now();
            }
            Ok(())
        },
    );
    assert!(saw_output.get());
    assert!(matches!(result, Err(CaptureError::TimedOut)));
}
