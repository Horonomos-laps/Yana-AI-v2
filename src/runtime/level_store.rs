//! The person's control level lives outside the workspace.

use super::checkpoint::sync_dir;
use super::level::ControlLevel;
use super::private_file::{self, check_name, record_outside};
use crate::capability::config_trust;
use crate::evidence::signing;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

const MAX_RECORD_BYTES: u64 = 4096;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelRecord {
    pub level: ControlLevel,
    pub set_by: String,
    pub set_at: DateTime<Utc>,
}

pub struct LevelStore {
    directory: PathBuf,
}

impl LevelStore {
    pub fn for_user() -> Result<Self> {
        Self::in_trust_store(&config_trust::store_dir()?)
    }

    /// Trusted clients may supply an alternate private trust directory.
    pub fn in_trust_store(trust: &Path) -> Result<Self> {
        anyhow::ensure!(trust.is_absolute(), "trust directory must be absolute");
        Ok(Self {
            directory: trust.join("levels"),
        })
    }

    fn path(&self, root: &Path) -> Result<PathBuf> {
        record_outside(&self.directory, root, "json")
    }

    pub fn read(&self, root: &Path) -> Result<Option<LevelRecord>> {
        let path = self.path(root)?;
        let Some(bytes) = private_file::read(&path, MAX_RECORD_BYTES)? else {
            return Ok(None);
        };
        let record: LevelRecord =
            serde_json::from_slice(&bytes).context("invalid control level record")?;
        check_name(&record.set_by)?;
        Ok(Some(record))
    }

    pub fn write(
        &self,
        root: &Path,
        level: ControlLevel,
        set_by: &str,
        set_at: DateTime<Utc>,
    ) -> Result<()> {
        let set_by = set_by.trim();
        check_name(set_by)?;
        let path = self.path(root)?;
        let dir = path
            .parent()
            .context("control level record has no directory")?;
        signing::ensure_dir(dir)?;
        let contents = serde_json::to_vec(&LevelRecord {
            level,
            set_by: set_by.into(),
            set_at,
        })?;
        anyhow::ensure!(
            contents.len() as u64 <= MAX_RECORD_BYTES,
            "control level record is too large"
        );
        let temp = dir.join(format!(".level-{}.tmp", signing::random_id_hex()?));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        let written = (|| {
            file.write_all(&contents)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, &path)?;
            sync_dir(dir)
        })();
        if written.is_err() {
            if let Err(error) = fs::remove_file(&temp) {
                if error.kind() != ErrorKind::NotFound {
                    return written
                        .context(format!("cannot remove temporary level record: {error}"));
                }
            }
        }
        written.context("cannot save control level record")
    }
}

#[cfg(test)]
mod tests;
