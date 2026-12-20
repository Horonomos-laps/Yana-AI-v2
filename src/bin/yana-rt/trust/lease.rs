mod cli;
mod revoke;

pub(crate) use cli::LeaseAction;

use super::record;
use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use yana_guard::flock_v1;

const LOCK_KEY: &str = "key:lease-store";

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Lease {
    pub(super) id: String,
    subject: String,
    pub(super) capability: String,
    repo_root: PathBuf,
    allow: Vec<String>,
    deny: Vec<String>,
    issued_by: String,
    issued_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    invocation_budget: Option<u32>,
    remaining: Option<u32>,
    pub(super) revoked: bool,
    #[serde(default)]
    parent_lease_id: Option<String>,
}

pub(super) struct LeaseStore<'a> {
    root: &'a Path,
    file: PathBuf,
}

impl<'a> LeaseStore<'a> {
    pub(super) fn for_root(root: &'a Path) -> Self {
        Self {
            root,
            file: root.join(".yana-ai").join("leases.json"),
        }
    }

    fn for_human_grants(root: &'a Path) -> Result<Self> {
        Self::for_user_store(root, "human-grants")
    }

    fn for_app_grants(root: &'a Path) -> Result<Self> {
        Self::for_user_store(root, "app-grants")
    }

    fn for_user_store(root: &'a Path, subdirectory: &str) -> Result<Self> {
        Ok(Self {
            root,
            file: user_store_file(root, subdirectory)?,
        })
    }

    pub(super) fn list(&self) -> Result<Vec<Lease>> {
        read_leases(&self.file)
    }

    pub(super) fn revoke(&self, id: &str) -> Result<()> {
        flock_v1::with_lock(LOCK_KEY, self.root, lease_lock_timeout(10), || {
            if !self.revoke_loaded(self.list()?, id)? {
                bail!("no lease with id '{id}'");
            }
            Ok(())
        })
        .context("could not acquire lease store lock")?
    }

    fn revoke_loaded(&self, mut leases: Vec<Lease>, id: &str) -> Result<bool> {
        let mut found = false;
        let mut changed = false;
        for lease in leases.iter_mut().filter(|lease| lease.id == id) {
            found = true;
            changed |= !lease.revoked;
            lease.revoked = true;
        }
        if changed {
            // Respect a read-only store even when its parent permits atomic replacement.
            lease_file_options()
                .write(true)
                .open(&self.file)
                .with_context(|| {
                    format!(
                        "cannot open lease store {} for writing",
                        self.file.display()
                    )
                })?;
            write_leases(&self.file, &leases)?;
        }
        Ok(found)
    }
}

fn user_store_file(root: &Path, subdirectory: &str) -> Result<PathBuf> {
    let dir = root
        .join(record::store_dir().with_context(|| format!("cannot locate {subdirectory} store"))?)
        .join(subdirectory);
    let repo = root
        .canonicalize()
        .with_context(|| format!("cannot resolve repository {}", root.display()))?;
    let hash = format!("{:x}", Sha256::digest(repo.to_string_lossy().as_bytes()));
    let file = dir.join(format!("{}.json", &hash[..32]));
    // Check the nearest existing ancestor even when the store has yet to be created.
    let mut existing = dir.as_path();
    loop {
        match existing.symlink_metadata() {
            Ok(_) => break,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                existing = existing.parent().with_context(|| {
                    format!(
                        "the person's store has no existing parent directory: {}",
                        file.display()
                    )
                })?;
            }
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("cannot inspect lease store {}", file.display()));
            }
        }
    }
    let resolved = existing
        .canonicalize()
        .with_context(|| format!("cannot resolve lease store {}", file.display()))?;
    if resolved.starts_with(&repo) {
        bail!(
            "the person's store must be outside the repository: {}",
            file.display()
        );
    }
    Ok(file)
}

fn lease_lock_timeout(default_seconds: u64) -> Duration {
    let seconds = std::env::var("YANA_LEASE_LOCK_TIMEOUT_SECS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default_seconds);
    Duration::from_secs(seconds)
}

fn read_leases(path: &Path) -> Result<Vec<Lease>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("cannot inspect lease store {}", path.display()));
        }
    };
    if !metadata.is_file() {
        bail!("lease store must be a regular file: {}", path.display());
    }
    let read_error = || format!("cannot read lease store {}", path.display());
    let mut file = match lease_file_options().read(true).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).with_context(read_error),
    };
    if !file.metadata().with_context(read_error)?.is_file() {
        bail!("lease store must be a regular file: {}", path.display());
    }
    let mut raw = String::new();
    file.read_to_string(&mut raw).with_context(read_error)?;
    serde_json::from_str(&raw)
        .with_context(|| format!("lease store is invalid JSON: {}", path.display()))
}

fn lease_file_options() -> OpenOptions {
    #[allow(unused_mut)]
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options
}

fn write_leases(path: &Path, leases: &[Lease]) -> Result<()> {
    let temporary = path.with_extension(format!("json.tmp.{}", uuid::Uuid::new_v4()));
    let bytes = serde_json::to_vec_pretty(leases)
        .with_context(|| format!("cannot serialize lease store {}", path.display()))?;
    let write_error = || format!("cannot write temporary lease store {}", temporary.display());
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .with_context(write_error)?;
    let written = file.write_all(&bytes);
    drop(file);
    let result = written.with_context(write_error).and_then(|()| {
        fs::rename(&temporary, path)
            .with_context(|| format!("cannot replace lease store {}", path.display()))
    });
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}
