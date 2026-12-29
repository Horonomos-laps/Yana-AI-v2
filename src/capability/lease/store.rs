//! The JSON files leases are kept in: `.yana-ai/leases.json` in the project, and two stores of the
//! person's own, outside it.

use super::Lease;
use crate::capability::config_trust;
use crate::flock_v1;
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) const LOCK_KEY: &str = "key:lease-store";

pub struct LeaseStore {
    root: PathBuf,
    file: PathBuf,
}

impl LeaseStore {
    pub fn for_root(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            file: root.join(".yana-ai").join("leases.json"),
        }
    }

    /// The store for answers a person gave ("for this session", "always"). Outside the project on
    /// purpose: any command a person approves can rewrite `leases.json`, and a forged grant there
    /// would cover every later turn of the person.
    pub fn for_human_grants(root: &Path) -> Result<Self> {
        Self::for_user_store(root, "human-grants")
    }

    /// The store for what a person grants their own app. Outside the project for the same reason.
    pub fn for_app_grants(root: &Path) -> Result<Self> {
        Self::for_user_store(root, "app-grants")
    }

    fn for_user_store(root: &Path, subdirectory: &str) -> Result<Self> {
        let trust = config_trust::store_dir()
            .with_context(|| format!("cannot locate {subdirectory} store"))?;
        Self::in_user_store(&trust, root, subdirectory)
    }

    pub(super) fn in_user_store(trust: &Path, root: &Path, subdirectory: &str) -> Result<Self> {
        Ok(Self {
            root: root.to_path_buf(),
            file: user_store_file(trust, root, subdirectory)?,
        })
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    pub(super) fn file(&self) -> &Path {
        &self.file
    }

    /// Read-only, so no lock: the file is always replaced whole.
    pub fn list(&self) -> Result<Vec<Lease>> {
        read_leases(&self.file)
    }

    /// Revokes every lease with this id in this store.
    pub fn revoke(&self, id: &str) -> Result<()> {
        self.with_locked(|| {
            if !self.revoke_loaded(self.list()?, id)? {
                bail!("no lease with id '{id}'");
            }
            Ok(())
        })
    }

    /// One locked read, decide, write cycle. `action` returns its result and whether it changed
    /// the leases; an error writes nothing.
    pub(super) fn update<T>(
        &self,
        action: impl FnOnce(&mut Vec<Lease>) -> Result<(T, bool)>,
    ) -> Result<T> {
        self.with_locked(|| {
            let mut leases = self.list()?;
            let (result, changed) = action(&mut leases)?;
            if changed {
                self.replace(&leases)?;
            }
            Ok(result)
        })
    }

    fn with_locked<T>(&self, action: impl FnOnce() -> Result<T>) -> Result<T> {
        flock_v1::with_lock(LOCK_KEY, &self.root, lease_lock_timeout(10), action)
            .context("could not acquire lease store lock")?
    }

    /// The caller holds the lock.
    pub(super) fn revoke_loaded(&self, mut leases: Vec<Lease>, id: &str) -> Result<bool> {
        let mut found = false;
        let mut changed = false;
        for lease in leases.iter_mut().filter(|lease| lease.id == id) {
            found = true;
            changed |= !lease.revoked;
            lease.revoked = true;
        }
        if changed {
            self.replace(&leases)?;
        }
        Ok(found)
    }

    fn replace(&self, leases: &[Lease]) -> Result<()> {
        // Respect a read-only store even when its parent permits atomic replacement.
        match lease_file_options().write(true).open(&self.file) {
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let parent = self.file.parent().context("lease store has no parent")?;
                fs::create_dir_all(parent).with_context(|| {
                    format!("cannot create lease store directory {}", parent.display())
                })?;
            }
            Err(error) => {
                return Err(error).with_context(|| {
                    format!(
                        "cannot open lease store {} for writing",
                        self.file.display()
                    )
                });
            }
        }
        write_leases(&self.file, leases)
    }
}

/// The file for this project in one of the person's own stores, refusing any place inside the
/// project: a file there could be rewritten by a command the person approved.
fn user_store_file(trust: &Path, root: &Path, subdirectory: &str) -> Result<PathBuf> {
    let dir = root.join(trust).join(subdirectory);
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

pub(super) fn lease_lock_timeout(default_seconds: u64) -> Duration {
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
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary).with_context(write_error)?;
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
