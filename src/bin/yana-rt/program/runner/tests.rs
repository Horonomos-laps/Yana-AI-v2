use super::*;

const FAST_TIMEOUT: Duration = Duration::from_millis(250);

#[test]
fn returns_pipe_output_whole() {
    let bytes = vec![b'x'; 256 * 1024];
    assert_eq!(run_cat(&bytes).unwrap(), bytes);
}

#[test]
fn rejects_output_over_one_mib() {
    let start = Instant::now();
    assert!(run_cat(&vec![b'x'; MAX_STDOUT + 1]).is_none());
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn returns_on_time_if_a_grandchild_holds_stdout() {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "printf started; /bin/sleep 3 &"]);
    assert_times_out(command);
}

#[test]
fn returns_on_time_if_the_child_sleeps() {
    let mut command = Command::new("/bin/sleep");
    command.arg("3");
    assert_times_out(command);
}

fn run_cat(bytes: &[u8]) -> Option<Vec<u8>> {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), bytes).unwrap();
    let mut command = Command::new("/bin/cat");
    command.arg(file.path());
    let (status, bytes) = run(command, Instant::now() + Duration::from_secs(2), true)?;
    assert!(status.success());
    Some(bytes)
}

fn assert_times_out(command: Command) {
    let start = Instant::now();
    assert!(run(command, start + FAST_TIMEOUT, true).is_none());
    assert!((FAST_TIMEOUT..Duration::from_secs(2)).contains(&start.elapsed()));
}
