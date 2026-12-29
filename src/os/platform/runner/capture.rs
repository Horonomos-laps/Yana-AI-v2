use super::POLL_INTERVAL;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

mod pipes;
use pipes::Pipes;

const OUTPUT_GRACE: Duration = Duration::from_millis(100);

pub(crate) struct Capture {
    pub status: ExitStatus,
    pub interruption: Option<StopReason>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

#[derive(Debug)]
pub(crate) enum CaptureError {
    Spawn(io::Error),
    Io(io::Error),
    Stopped(StopReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopReason {
    TimedOut,
    Cancelled,
}

pub(crate) struct Limits<'a> {
    pub deadline: Instant,
    pub stdout: usize,
    pub stderr: usize,
    pub cancelled: &'a dyn Fn() -> bool,
}

impl Limits<'_> {
    fn interruption(&self, now: Instant) -> Option<StopReason> {
        if (self.cancelled)() {
            Some(StopReason::Cancelled)
        } else if now >= self.deadline {
            Some(StopReason::TimedOut)
        } else {
            None
        }
    }
}

pub(crate) fn capture(
    command: Command,
    deadline: Instant,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<Capture, CaptureError> {
    let output = capture_interruptible(
        command,
        Limits {
            deadline,
            stdout: stdout_limit,
            stderr: stderr_limit,
            cancelled: &|| false,
        },
    )?;
    match output.interruption {
        Some(reason) => Err(CaptureError::Stopped(reason)),
        None => Ok(output),
    }
}

pub(crate) fn capture_interruptible(
    command: Command,
    limits: Limits<'_>,
) -> Result<Capture, CaptureError> {
    capture_with(command, limits, Instant::now, poll)
}

pub(super) fn capture_with(
    mut command: Command,
    limits: Limits<'_>,
    now: impl Fn() -> Instant,
    wait: impl Fn(&mut [libc::pollfd], Duration) -> io::Result<()>,
) -> Result<Capture, CaptureError> {
    if let Some(reason) = limits.interruption(now()) {
        return Err(CaptureError::Stopped(reason));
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
        .stdout(pipe_or_null(limits.stdout))
        .stderr(pipe_or_null(limits.stderr))
        .spawn()
        .map_err(CaptureError::Spawn)?;
    let result = collect(&mut child, &limits, now, wait);
    let status = stop(&mut child).map_err(CaptureError::Io)?;
    let (mut pipes, reason) = result.map_err(CaptureError::Io)?;
    pipes.drain_available()?;
    Ok(pipes.capture(status, reason))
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
    limits: &Limits<'_>,
    now: impl Fn() -> Instant,
    wait: impl Fn(&mut [libc::pollfd], Duration) -> io::Result<()>,
) -> io::Result<(Pipes, Option<StopReason>)> {
    let mut pipes = Pipes::new(child, limits)?;
    let mut grace = None;
    loop {
        let time = now();
        if grace.is_none() && leader_exited(child.id())? {
            grace = Some(time + OUTPUT_GRACE);
        }
        if let Some(end) = grace {
            if time >= end || pipes.closed() {
                return Ok((pipes, None));
            }
        } else if let Some(reason) = limits.interruption(time) {
            return Ok((pipes, Some(reason)));
        }
        let remaining = grace
            .unwrap_or(limits.deadline)
            .saturating_duration_since(time);
        let mut events = pipes.events();
        wait(&mut events, remaining.min(POLL_INTERVAL))?;
        pipes.read_ready(events)?;
    }
}

fn leader_exited(pid: u32) -> io::Result<bool> {
    // SAFETY: waitid fills siginfo when the child is waitable. WNOWAIT keeps
    // the PID reserved so the group can be signalled safely before reaping.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let result = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if result == -1 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    // macOS also reports a child that is only stopped, although WEXITED alone was asked for.
    let ended = [libc::CLD_EXITED, libc::CLD_KILLED, libc::CLD_DUMPED];
    Ok(result == 0 && info.si_signo != 0 && ended.contains(&info.si_code))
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

fn stop(child: &mut Child) -> io::Result<ExitStatus> {
    // SAFETY: the child established this process group before exec.
    let result = unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
    if result == -1 {
        let error = io::Error::last_os_error();
        // macOS answers EPERM, not ESRCH, when only the exited leader is left in the group.
        let nobody_left = error.raw_os_error() == Some(libc::ESRCH)
            || (error.raw_os_error() == Some(libc::EPERM) && leader_exited(child.id())?);
        if !nobody_left {
            return Err(error);
        }
    }
    child.wait()
}
