use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};

pub(crate) fn path(home: &Path) -> PathBuf {
    home.join(".yana").join("credentials-removed.json")
}

pub(crate) fn from_env() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| path(Path::new(&home)))
}

/// An unreadable or damaged record reads as empty.
pub(crate) fn read(file: &Path) -> BTreeSet<String> {
    std::fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// The record holds account names only. A rename publishes the replacement.
pub(crate) fn note(file: Option<&Path>, account: &str, removed: bool) -> Result<()> {
    let file = file.ok_or_else(|| anyhow!("HOME is not set"))?;
    let mut accounts = read(file);
    let changed = if removed {
        accounts.insert(account.to_string())
    } else {
        accounts.remove(account)
    };
    if !changed {
        return Ok(());
    }
    let parent = file
        .parent()
        .ok_or_else(|| anyhow!("the removal record has no directory"))?;
    std::fs::create_dir_all(parent)?;
    let staged = file.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&staged, serde_json::to_vec(&accounts)?)?;
    std::fs::rename(&staged, file)?;
    Ok(())
}
