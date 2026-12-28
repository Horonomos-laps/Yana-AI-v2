//! A terminal with nobody at it: the test reads what is shown and types.

use crate::support::{serve, Answer, Place};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::ptr::null_mut;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(20);

pub struct Terminal {
    child: Child,
    keyboard: File,
    screen: Receiver<Vec<u8>>,
    /// Shown, and not yet looked at.
    shown: Vec<u8>,
}

impl Terminal {
    pub fn start(
        place: &Place,
        answers: Vec<Answer>,
        args: &[&str],
        change: impl FnOnce(&mut Command),
    ) -> Self {
        Self::run(place.command(&serve(answers).0, args), change)
    }

    /// Without the provider of the test.
    pub fn start_as_is(place: &Place, args: &[&str], change: impl FnOnce(&mut Command)) -> Self {
        Self::run(place.bare(args), change)
    }

    fn run(mut command: Command, change: impl FnOnce(&mut Command)) -> Self {
        let (master, slave) = open();
        let end = || Stdio::from(slave.try_clone().unwrap());
        command.stdin(end()).stdout(end()).stderr(end());
        change(&mut command);
        let child = command.spawn().unwrap();
        let keyboard = File::from(master);
        let mut reader = keyboard.try_clone().unwrap();
        let (sender, screen) = channel();
        std::thread::spawn(move || {
            let mut bytes = [0; 4096];
            while let Ok(read @ 1..) = reader.read(&mut bytes) {
                if sender.send(bytes[..read].to_vec()).is_err() {
                    return;
                }
            }
        });
        Self {
            child,
            keyboard,
            screen,
            shown: Vec::new(),
        }
    }

    /// Everything shown up to and with `text`.
    pub fn wait(&mut self, text: &str) -> String {
        let until = Instant::now() + PATIENCE;
        loop {
            let so_far = String::from_utf8_lossy(&self.shown).into_owned();
            if let Some(at) = so_far.find(text) {
                let end = at + text.len();
                self.shown = so_far.as_bytes()[end..].to_vec();
                return so_far[..end].to_string();
            }
            let left = until.saturating_duration_since(Instant::now());
            match self.screen.recv_timeout(left) {
                Ok(bytes) => self.shown.extend(bytes),
                Err(RecvTimeoutError::Timeout) => panic!("no {text:?} in {so_far:?}"),
                Err(RecvTimeoutError::Disconnected) => panic!("ended without {text:?}: {so_far:?}"),
            }
        }
    }

    pub fn type_line(&mut self, line: &str) {
        self.keyboard
            .write_all(format!("{line}\n").as_bytes())
            .unwrap();
    }

    pub fn ends(&mut self) -> ExitStatus {
        let until = Instant::now() + PATIENCE;
        while Instant::now() < until {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("it did not end");
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn open() -> (OwnedFd, OwnedFd) {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: both numbers are valid for writing, and the other pointers may be null.
    let made =
        unsafe { libc::openpty(&mut master, &mut slave, null_mut(), null_mut(), null_mut()) };
    assert_eq!(made, 0, "{}", std::io::Error::last_os_error());
    for end in [master, slave] {
        // Otherwise every program that another test starts now would hold this terminal open.
        // SAFETY: the descriptor was just opened.
        assert_eq!(
            unsafe { libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC) },
            0
        );
    }
    // SAFETY: both were just opened and nothing else owns them.
    unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) }
}
