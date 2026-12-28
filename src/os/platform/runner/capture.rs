use super::POLL_INTERVAL;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

pub(crate) struct Capture {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

#[derive(Debug)]
pub(crate) enum CaptureError {
    Spawn(io::Error),
    Io(io::Error),
    TimedOut,
}

pub(crate) fn capture(
    command: Command,
    deadline: Instant,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<Capture, CaptureError> {
    capture_with(
        command,
        deadline,
        stdout_limit,
        stderr_limit,
        Instant::now,
        poll,
    )
}

pub(super) fn capture_with(
    mut command: Command,
    deadline: Instant,
    stdout_limit: usize,
    stderr_limit: usize,
    now: impl Fn() -> Instant,
    wait: impl Fn(&mut [libc::pollfd], Duration) -> io::Result<()>,
) -> Result<Capture, CaptureError> {
    if now() >= deadline {
        return Err(CaptureError::TimedOut);
    }
    if !Path::new(command.get_program()).is_absolute() {
        return Err(CaptureError::Spawn(io::Error::new(
            io::ErrorKind::InvalidInput,
            "an absolute executable is required",
        )));
    }
    // SAFETY: setsid is async-signal-safe. It gives the child its own process group
    // for timeout cleanup and detaches it from the caller's controlling terminal.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(pipe_or_null(stdout_limit))
        .stderr(pipe_or_null(stderr_limit))
        .spawn()
        .map_err(CaptureError::Spawn)?;
    let result = collect(&mut child, deadline, stdout_limit, stderr_limit, now, wait);
    if result.is_err() {
        stop(&mut child).map_err(CaptureError::Io)?;
    }
    result
}

fn pipe_or_null(limit: usize) -> Stdio {
    if limit == 0 {
        Stdio::null()
    } else {
        Stdio::piped()
    }
}

fn collect(
    child: &mut Child,
    deadline: Instant,
    stdout_limit: usize,
    stderr_limit: usize,
    now: impl Fn() -> Instant,
    wait: impl Fn(&mut [libc::pollfd], Duration) -> io::Result<()>,
) -> Result<Capture, CaptureError> {
    let mut stdout = Pipe::new(child.stdout.take(), stdout_limit).map_err(CaptureError::Io)?;
    let mut stderr = Pipe::new(child.stderr.take(), stderr_limit).map_err(CaptureError::Io)?;
    loop {
        let remaining = deadline
            .checked_duration_since(now())
            .filter(|duration| !duration.is_zero())
            .ok_or(CaptureError::TimedOut)?;
        // Keep the group leader's PID reserved while descendants can still hold the pipes.
        if stdout.reader.is_none() && stderr.reader.is_none() {
            if let Some(status) = child.try_wait().map_err(CaptureError::Io)? {
                return Ok(Capture {
                    status,
                    stdout: stdout.bytes,
                    stderr: stderr.bytes,
                    stdout_truncated: stdout.truncated,
                    stderr_truncated: stderr.truncated,
                });
            }
        }
        let mut events = [stdout.event(), stderr.event()];
        wait(&mut events, remaining.min(POLL_INTERVAL)).map_err(CaptureError::Io)?;
        stdout
            .read_ready(events[0].revents)
            .map_err(CaptureError::Io)?;
        stderr
            .read_ready(events[1].revents)
            .map_err(CaptureError::Io)?;
    }
}

fn poll(events: &mut [libc::pollfd], duration: Duration) -> io::Result<()> {
    let millis = duration.as_millis().max(1) as libc::c_int;
    // SAFETY: the slice is writable for the supplied number of pollfd entries.
    let result = unsafe { libc::poll(events.as_mut_ptr(), events.len() as libc::nfds_t, millis) };
    if result == -1 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    Ok(())
}

fn stop(child: &mut Child) -> io::Result<()> {
    // SAFETY: the child established this process group before exec.
    let result = unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
    if result == -1 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ESRCH) {
            return Err(error);
        }
    }
    child.wait().map(|_| ())
}

struct Pipe<R> {
    reader: Option<R>,
    bytes: Vec<u8>,
    limit: usize,
    truncated: bool,
}

impl<R: Read + AsRawFd> Pipe<R> {
    fn new(reader: Option<R>, limit: usize) -> io::Result<Self> {
        if let Some(reader) = &reader {
            nonblocking(reader.as_raw_fd())?;
        }
        Ok(Self {
            reader,
            bytes: Vec::new(),
            limit,
            truncated: false,
        })
    }

    fn event(&self) -> libc::pollfd {
        libc::pollfd {
            fd: self.reader.as_ref().map_or(-1, AsRawFd::as_raw_fd),
            events: libc::POLLIN,
            revents: 0,
        }
    }

    fn read_ready(&mut self, events: libc::c_short) -> io::Result<()> {
        if events == 0 {
            return Ok(());
        }
        let Some(reader) = &mut self.reader else {
            return Ok(());
        };
        let mut buffer = [0; 8192];
        // Return to the deadline and the other stream after each read.
        match reader.read(&mut buffer) {
            Ok(0) => self.reader = None,
            Ok(count) => {
                let keep = count.min(self.limit - self.bytes.len());
                self.bytes.extend_from_slice(&buffer[..keep]);
                self.truncated |= keep < count;
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                ) => {}
            Err(error) => return Err(error),
        }
        Ok(())
    }
}

fn nonblocking(fd: RawFd) -> io::Result<()> {
    // SAFETY: fd belongs to the child's open output pipe.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags == -1 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
