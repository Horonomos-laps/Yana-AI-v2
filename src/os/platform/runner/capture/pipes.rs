use super::{Capture, CaptureError, Limits, StopReason, POLL_INTERVAL};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, RawFd};
use std::process::{Child, ChildStderr, ChildStdout, ExitStatus};
use std::time::Instant;

pub(super) struct Pipes {
    stdout: Pipe<ChildStdout>,
    stderr: Pipe<ChildStderr>,
}

impl Pipes {
    pub(super) fn new(child: &mut Child, limits: &Limits<'_>) -> io::Result<Self> {
        Ok(Self {
            stdout: Pipe::new(child.stdout.take(), limits.stdout)?,
            stderr: Pipe::new(child.stderr.take(), limits.stderr)?,
        })
    }

    pub(super) fn closed(&self) -> bool {
        self.stdout.reader.is_none() && self.stderr.reader.is_none()
    }

    pub(super) fn events(&self) -> [libc::pollfd; 2] {
        [self.stdout.event(), self.stderr.event()]
    }

    pub(super) fn read_ready(&mut self, events: [libc::pollfd; 2]) -> io::Result<()> {
        if events[0].revents != 0 {
            self.stdout.read()?;
        }
        if events[1].revents != 0 {
            self.stderr.read()?;
        }
        Ok(())
    }

    pub(super) fn drain_available(&mut self) -> Result<(), CaptureError> {
        // Drain the kernel buffers after signalling the group. Bound this even
        // if a process that left the group still holds an output descriptor.
        let deadline = Instant::now() + POLL_INTERVAL;
        while Instant::now() < deadline {
            let stdout = self.stdout.read().map_err(CaptureError::Io)?;
            let stderr = self.stderr.read().map_err(CaptureError::Io)?;
            if !stdout && !stderr {
                break;
            }
        }
        Ok(())
    }

    pub(super) fn capture(self, status: ExitStatus, interruption: Option<StopReason>) -> Capture {
        Capture {
            status,
            interruption,
            stdout: self.stdout.bytes,
            stderr: self.stderr.bytes,
            stdout_truncated: self.stdout.truncated,
            stderr_truncated: self.stderr.truncated,
        }
    }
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

    fn read(&mut self) -> io::Result<bool> {
        let Some(reader) = &mut self.reader else {
            return Ok(false);
        };
        let mut buffer = [0; 8192];
        match reader.read(&mut buffer) {
            Ok(0) => self.reader = None,
            Ok(count) => {
                let keep = count.min(self.limit - self.bytes.len());
                self.bytes.extend_from_slice(&buffer[..keep]);
                self.truncated |= keep < count;
                return Ok(true);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Ok(true),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
        Ok(false)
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
