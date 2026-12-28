//! Places between a check and the use of what was checked. Tests change the folder there, at the
//! exact moment, instead of hoping for the right timing. Outside tests this does nothing.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum At {
    /// A path to read was resolved and found inside the project.
    ReadResolved,
    /// A write was checked and nothing is written yet.
    WriteChecked,
    /// The backup folder is open and the backup is not written yet.
    BackupFolderOpen,
    /// The new content is in its temporary file, before it replaces the old one.
    BeforeReplace,
}

#[cfg(not(test))]
pub(super) fn reached(_: At) {}

#[cfg(test)]
pub(super) use hook::{reached, run_at};

#[cfg(test)]
mod hook {
    use super::At;
    use std::cell::RefCell;

    type Action = Box<dyn FnOnce()>;

    thread_local! {
        static PLANNED: RefCell<Option<(At, Action)>> = const { RefCell::new(None) };
    }

    /// Runs `action` once, the next time this thread reaches `at`.
    pub fn run_at(at: At, action: impl FnOnce() + 'static) {
        PLANNED.with(|planned| *planned.borrow_mut() = Some((at, Box::new(action))));
    }

    pub fn reached(at: At) {
        let due = PLANNED.with(|planned| {
            let mut planned = planned.borrow_mut();
            let is_due = planned.as_ref().is_some_and(|(when, _)| *when == at);
            is_due.then(|| planned.take()).flatten()
        });
        if let Some((_, action)) = due {
            action();
        }
    }
}
