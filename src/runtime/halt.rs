//! The stop switch of a project: while it is on, no turn starts and no tool runs.
//!
//! Two places are looked at. The lock in the project is the one the original uses, so a halt
//! set there counts here too; but whoever can change the project can remove it. The one set
//! from here is kept in the person's private directory, outside the project.

use super::authority::HaltStatus;
use super::checkpoint::sync_dir;
use super::private_file::{check_name, record_outside};
use crate::capability::config_trust;
use crate::evidence::signing;
use anyhow::{ensure, Context, Result};
use chrono::{DateTime, Utc};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

const PROJECT_LOCK: &str = ".claude/state/GIAMTHI_HALT.lock";

pub struct HaltStore {
    directory: PathBuf,
}

impl HaltStore {
    pub fn for_user() -> Result<Self> {
        Self::in_trust_store(&config_trust::store_dir()?)
    }

    /// Trusted clients may supply an alternate private trust directory.
    pub fn in_trust_store(trust: &Path) -> Result<Self> {
        ensure!(trust.is_absolute(), "trust directory must be absolute");
        Ok(Self {
            directory: trust.join("halts"),
        })
    }

    /// Anything found in either place is a halt, whatever it is or says. What cannot be looked
    /// at is `Unknown`, which stops work as well.
    pub fn status(&self, root: &Path) -> Result<HaltStatus> {
        let places = [
            root.canonicalize()
                .context("cannot resolve the project")?
                .join(PROJECT_LOCK),
            self.path(root)?,
        ];
        let mut status = HaltStatus::Clear;
        for place in places {
            match fs::symlink_metadata(place) {
                Ok(_) => return Ok(HaltStatus::Active),
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(_) => status = HaltStatus::Unknown,
            }
        }
        Ok(status)
    }

    /// `false` when it was on already; the first record is kept.
    pub fn engage(&self, root: &Path, by: &str, reason: &str, at: DateTime<Utc>) -> Result<bool> {
        check_name(by)?;
        check_name(reason).context("the reason")?;
        let path = self.path(root)?;
        signing::ensure_dir(&self.directory)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = match options.open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => return Ok(false),
            Err(error) => return Err(error).context("cannot set the halt"),
        };
        // It is on from here, also if the text cannot be written.
        writeln!(file, "by: {by}\nreason: {reason}\nat: {}", at.to_rfc3339())
            .and_then(|()| file.sync_all())
            .context("the halt is on, but who set it and why could not be saved")?;
        sync_dir(&self.directory)?;
        Ok(true)
    }

    /// Takes away both locks. Only for a caller that has made sure a person asks for it.
    /// `false` when there was none.
    pub fn release(&self, root: &Path) -> Result<bool> {
        let project = root.canonicalize().context("cannot resolve the project")?;
        let mut removed = false;
        // The private one last: if the other cannot be removed, the halt stays on.
        for place in [project.join(PROJECT_LOCK), self.path(root)?] {
            match fs::remove_file(&place) {
                Ok(()) => removed = true,
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(error).with_context(|| format!("cannot remove {}", place.display()))
                }
            }
        }
        Ok(removed)
    }

    fn path(&self, root: &Path) -> Result<PathBuf> {
        record_outside(&self.directory, root, "lock")
    }
}

#[cfg(test)]
mod tests;
