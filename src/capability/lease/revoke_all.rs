//! Revoking one id in every store, and saying exactly where that did not work.

use super::store::{lease_lock_timeout, LOCK_KEY};
use super::LeaseStore;
use crate::flock_v1::{self, MissingProtocolMarker};
use anyhow::{anyhow, bail, Error, Result};
use std::path::Path;

enum Outcome {
    NotHeld,
    Revoked,
    Failed(Error),
    Unknown(Error),
}

/// Revokes `id` in the project's store and in both of the person's own, so a project that plants
/// the same id cannot keep the person's grant alive. Returns the id in a form safe to print.
pub fn revoke_everywhere(root: &Path, id: &str) -> Result<String> {
    let lock = flock_v1::acquire(LOCK_KEY, root, lease_lock_timeout(5));
    let lock_error = lock.as_ref().err().map(lock_cause);
    let outcomes = [
        ("this folder", Ok(LeaseStore::for_root(root))),
        ("remembered answers", LeaseStore::for_human_grants(root)),
        ("app grants", LeaseStore::for_app_grants(root)),
    ]
    .map(|(name, store)| (name, revoke_store(store, id, lock_error.as_deref())));
    drop(lock);

    let display_id: String = id.chars().filter(|ch| !ch.is_control()).collect();
    report(outcomes, &display_id)?;
    Ok(display_id)
}

fn revoke_store(store: Result<LeaseStore>, id: &str, lock_error: Option<&str>) -> Outcome {
    let store = match store {
        Ok(store) => store,
        Err(error) => return Outcome::Unknown(error),
    };
    let leases = match store.list() {
        Ok(leases) => leases,
        Err(error) => return Outcome::Unknown(error),
    };
    if let Some(cause) = lock_error {
        let held: Vec<_> = leases.iter().filter(|lease| lease.id == id).collect();
        return if held.is_empty() {
            Outcome::NotHeld
        } else if held.iter().all(|lease| lease.revoked) {
            Outcome::Revoked
        } else {
            Outcome::Failed(anyhow!("lease store {}: {cause}", store.file().display()))
        };
    }
    match store.revoke_loaded(leases, id) {
        Ok(true) => Outcome::Revoked,
        Ok(false) => Outcome::NotHeld,
        Err(error) => Outcome::Failed(error),
    }
}

fn lock_cause(error: &Error) -> String {
    if let Some(marker) = error.downcast_ref::<MissingProtocolMarker>() {
        return format!(
            "file locking is not activated in this folder ({} is missing)",
            marker.0.display()
        );
    }
    format!("could not acquire lease store lock: {error:#}")
}

pub fn safe_error(error: Error) -> Error {
    // The apps replace messages containing these strings, even inside an id or a path.
    anyhow!(format!("{error:#}")
        .replace("flock-v1", "file locking")
        .replace("--personal", "\\x2d-personal"))
}

fn report(outcomes: [(&str, Outcome); 3], id: &str) -> Result<()> {
    let (mut revoked, mut failed, mut unknown) = (Vec::new(), Vec::new(), Vec::new());
    for (name, outcome) in outcomes {
        match outcome {
            Outcome::NotHeld => {}
            Outcome::Revoked => revoked.push(name),
            Outcome::Failed(cause) => failed.push(format!("{name} ({cause:#})")),
            Outcome::Unknown(cause) => unknown.push(format!("{name} ({cause:#})")),
        }
    }
    if failed.is_empty() && unknown.is_empty() {
        if revoked.is_empty() {
            bail!("no lease with id '{id}'");
        }
        return Ok(());
    }

    let (status, retry) = if !revoked.is_empty() {
        ("was not fully revoked", true)
    } else if !failed.is_empty() {
        ("was not revoked", true)
    } else {
        ("was not found in the stores that could be read", false)
    };
    let mut message = format!("lease '{id}' {status}.");
    for (label, details) in [
        ("Revoked in", revoked.join(", ")),
        ("Still active in", failed.join(", ")),
        ("Could not check", unknown.join(", ")),
    ] {
        if !details.is_empty() {
            message.push_str(&format!(" {label}: {details}."));
        }
    }
    if retry {
        message.push_str(" Fix the file named and run the command again.");
    }
    bail!(message)
}
