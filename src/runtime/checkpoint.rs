//! A private head checkpoint detects truncation of a workspace receipt log.

use crate::evidence::signing;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Head {
    pub seq: Option<u64>,
    pub hash: String,
}

pub(super) struct Checkpoint(PathBuf);

impl Checkpoint {
    pub fn for_log(state: &Path, log: &Path) -> Result<Self> {
        let log = log.to_str().context("receipt path must be UTF-8")?;
        let name = signing::sha256_hex(log.as_bytes());
        Ok(Self(state.join("checkpoints").join(format!("{name}.json"))))
    }

    pub fn read(&self) -> Result<Option<Head>> {
        match fs::read_to_string(&self.0) {
            Ok(text) => serde_json::from_str(&text)
                .map(Some)
                .with_context(|| format!("invalid receipt checkpoint {}", self.0.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error)
                .with_context(|| format!("cannot read receipt checkpoint {}", self.0.display())),
        }
    }

    pub fn write(&self, head: &Head) -> Result<()> {
        let dir = self
            .0
            .parent()
            .context("receipt checkpoint has no directory")?;
        signing::ensure_dir(dir)?;
        let temp = dir.join(format!(".checkpoint-{}.tmp", signing::random_id_hex()?));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options
            .open(&temp)
            .context("cannot create temporary receipt checkpoint")?;
        let result = (|| {
            file.write_all(&serde_json::to_vec(head)?)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, &self.0).context("cannot install receipt checkpoint")?;
            sync_dir(dir)
        })();
        if let Err(error) = result {
            if let Err(cleanup) = fs::remove_file(&temp) {
                if cleanup.kind() != std::io::ErrorKind::NotFound {
                    return Err(
                        error.context(format!("cannot remove temporary checkpoint: {cleanup}"))
                    );
                }
            }
            return Err(error);
        }
        Ok(())
    }
}

pub(super) fn check(pinned: &Head, previous: Option<&Head>, current: &Head) -> Result<()> {
    if pinned == current || previous == Some(pinned) {
        return Ok(());
    }
    bail!("receipt log no longer matches its checkpoint; it was truncated, rolled back or edited")
}

pub(super) fn sync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(dir)?
        .sync_all()
        .context("cannot sync receipt directory")?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}
