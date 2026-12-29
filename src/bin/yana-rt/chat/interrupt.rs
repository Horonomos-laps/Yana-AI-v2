//! Ctrl-C during a turn: the first one stops the turn and keeps the conversation, the second one
//! ends the program at once. Outside a turn Ctrl-C does what it always does.

use yana_guard::runtime::CancellationToken;

#[cfg(unix)]
pub(super) use on_unix::Interrupt;

#[cfg(unix)]
mod on_unix {
    use super::CancellationToken;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;
    use std::time::Duration;

    const LOOK_EVERY: Duration = Duration::from_millis(50);
    static PRESSED: AtomicBool = AtomicBool::new(false);

    extern "C" fn pressed(_: libc::c_int) {
        if PRESSED.swap(true, Ordering::SeqCst) {
            // SAFETY: `_exit` may be called in a signal handler.
            unsafe { libc::_exit(130) }
        }
    }

    pub(in super::super) struct Interrupt {
        token: CancellationToken,
        over: Arc<AtomicBool>,
        watcher: Option<JoinHandle<()>>,
        before: libc::sighandler_t,
    }

    impl Interrupt {
        /// One at a time.
        pub fn watch() -> Self {
            PRESSED.store(false, Ordering::SeqCst);
            let handler = pressed as extern "C" fn(libc::c_int) as libc::sighandler_t;
            // SAFETY: the handler only uses an atomic and `_exit`.
            let before = unsafe { libc::signal(libc::SIGINT, handler) };
            let token = CancellationToken::default();
            let over = Arc::new(AtomicBool::new(false));
            let (seen, ended) = (token.clone(), over.clone());
            let watcher = std::thread::spawn(move || {
                while !ended.load(Ordering::SeqCst) {
                    if PRESSED.load(Ordering::SeqCst) {
                        seen.cancel();
                        eprintln!("\n· stopping; Ctrl-C again ends the program at once");
                        return;
                    }
                    std::thread::sleep(LOOK_EVERY);
                }
            });
            Self {
                token,
                over,
                watcher: Some(watcher),
                before,
            }
        }

        pub fn token(&self) -> &CancellationToken {
            &self.token
        }
    }

    impl Drop for Interrupt {
        fn drop(&mut self) {
            if self.before != libc::SIG_ERR {
                // SAFETY: puts back what `signal` gave before.
                unsafe { libc::signal(libc::SIGINT, self.before) };
            }
            self.over.store(true, Ordering::SeqCst);
            if let Some(watcher) = self.watcher.take() {
                // It only sleeps and prints; there is nothing to do about a panic in it.
                let _ = watcher.join();
            }
        }
    }
}

/// Elsewhere Ctrl-C ends the program. The conversation is saved up to then.
#[cfg(not(unix))]
#[derive(Default)]
pub(super) struct Interrupt(CancellationToken);

#[cfg(not(unix))]
impl Interrupt {
    pub fn watch() -> Self {
        Self::default()
    }

    pub fn token(&self) -> &CancellationToken {
        &self.0
    }
}
