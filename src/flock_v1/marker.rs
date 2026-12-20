use super::{LOCK_ROOT, MAINTENANCE_FILE, PROTOCOL_FILE, PROTOCOL_VERSION, TEST_MODE_ENV};
use anyhow::{bail, Context, Result};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const OTHER_LOCK_USERS: &[&str] = &[
    "core/lib/locking.sh",
    ".claude/lib/locking.sh",
    ".codex/lib/locking.sh",
    ".cursor/lib/locking.sh",
    MAINTENANCE_FILE,
];

#[derive(Debug)]
pub struct MissingProtocolMarker(pub PathBuf);

impl fmt::Display for MissingProtocolMarker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "locking protocol marker is missing. An older Yana install may still be running, or .claude is a link. Stop any older sessions, then write a single line containing '{PROTOCOL_VERSION}' to {}",
            self.0.display()
        )
    }
}

impl std::error::Error for MissingProtocolMarker {}

pub fn protocol_is_active(project_root: &Path) -> Result<()> {
    let maintenance = project_root.join(MAINTENANCE_FILE);
    match fs::symlink_metadata(&maintenance) {
        Ok(_) => bail!(
            "locking maintenance in progress at {}",
            maintenance.display()
        ),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| {
                format!(
                    "cannot check for locking maintenance at {}",
                    maintenance.display()
                )
            });
        }
    }
    if std::env::var(TEST_MODE_ENV).ok().as_deref() == Some("test") {
        return Ok(());
    }
    let marker = project_root.join(PROTOCOL_FILE);
    let value = match fs::read(&marker) {
        Ok(value) => value,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(error).context(MissingProtocolMarker(marker));
        }
        Err(error) => {
            return Err(error).with_context(|| {
                format!(
                    "cannot read locking protocol marker at {}",
                    marker.display()
                )
            });
        }
    };
    if !std::str::from_utf8(&value).is_ok_and(|text| text.trim() == PROTOCOL_VERSION) {
        bail!(
            "locking protocol marker at {} has other content and was left as it was (expected '{PROTOCOL_VERSION}')",
            marker.display()
        );
    }
    Ok(())
}

/// Initialize the marker only where there is no sign of an older lock user.
pub fn prepare_locking(root: &Path) -> Result<()> {
    let marker = root.join(PROTOCOL_FILE);
    // Another caller may publish the marker and start taking locks between these checks.
    if holds_locks(root) || may_exist(&marker) {
        return Ok(());
    }
    if is_link(&root.join(".claude"))
        || is_link(&root.join(".claude/state"))
        || OTHER_LOCK_USERS
            .iter()
            .any(|path| may_exist(&root.join(path)))
    {
        return Ok(());
    }
    publish_marker(&marker).with_context(|| {
        format!(
            "cannot create locking protocol marker at {}",
            marker.display()
        )
    })
}

/// Only a clear "not found" counts as absent, so unreadable paths are left alone.
fn may_exist(path: &Path) -> bool {
    !matches!(path.symlink_metadata(), Err(error) if error.kind() == ErrorKind::NotFound)
}

fn is_link(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| meta.is_symlink())
}

fn holds_locks(root: &Path) -> bool {
    match fs::read_dir(root.join(LOCK_ROOT)) {
        Ok(mut found) => found.next().is_some(),
        Err(error) => error.kind() != ErrorKind::NotFound,
    }
}

fn publish_marker(marker: &Path) -> io::Result<()> {
    let content = format!("{PROTOCOL_VERSION}\n");
    if let Some(parent) = marker.parent() {
        fs::create_dir_all(parent)?;
    }
    // Link a complete file into place without replacing any existing marker.
    let temporary = marker.with_extension(format!("tmp.{}", Uuid::new_v4().simple()));
    write_new(&temporary, content.as_bytes())?;
    let linked = fs::hard_link(&temporary, marker);
    let _ = fs::remove_file(&temporary);
    match linked {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        // Some filesystems lack hard links but still support exclusive creation.
        Err(_) => match write_new(marker, content.as_bytes()) {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error),
            _ => Ok(()),
        },
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path)?;
    let written = file.write_all(bytes);
    drop(file);
    if written.is_err() {
        let _ = fs::remove_file(path);
    }
    written
}

#[cfg(test)]
mod tests;
