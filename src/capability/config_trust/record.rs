use super::{not_trusted, read_config, ConfigKind};
use crate::capability::lease::LeaseStore;
use crate::flock_v1;
use anyhow::{anyhow, bail, Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct Record {
    repo: String,
    entries: BTreeMap<String, String>,
}

/// Where confirmations are kept: `$YANA_TRUST_DIR`, else `$HOME/.yana-ai/trust/<profile>`.
pub fn store_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("YANA_TRUST_DIR").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| anyhow!("no home directory to keep trust records in"))?;
    let profile = std::env::var("YANA_PROFILE")
        .ok()
        .filter(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .unwrap_or_else(|| "default".into());
    Ok(PathBuf::from(home)
        .join(".yana-ai")
        .join("trust")
        .join(profile))
}

fn canonical_repo(root: &Path) -> Result<PathBuf> {
    root.canonicalize()
        .map_err(|error| anyhow!("resolve repository: {error}"))
}

fn record_path(store: &Path, root: &Path) -> Result<PathBuf> {
    let repo = canonical_repo(root)?;
    let hash = format!("{:x}", Sha256::digest(repo.to_string_lossy().as_bytes()));
    Ok(store.join(format!("{}.json", &hash[..32])))
}

fn read_record(store: &Path, root: &Path) -> Record {
    record_path(store, root)
        .ok()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn check_store_outside(store: &Path, root: &Path) -> Result<()> {
    let repo = canonical_repo(root)?;
    // A store that has not been created yet is checked by its nearest existing ancestor.
    let mut existing = store;
    while !existing.exists() {
        existing = existing
            .parent()
            .ok_or_else(|| anyhow!("trust store has no existing parent"))?;
    }
    let resolved = existing
        .canonicalize()
        .map_err(|error| anyhow!("resolve trust store: {error}"))?;
    if resolved.starts_with(repo) {
        bail!("the trust store must be outside the repository");
    }
    Ok(())
}

/// The file's bytes, if a person confirmed exactly this content in this project. One read: what was
/// checked is what the caller gets to parse.
pub fn trusted_bytes(store: &Path, root: &Path, kind: ConfigKind) -> Result<Vec<u8>> {
    let (bytes, now) = read_config(root, kind)?;
    check_store_outside(store, root)?;
    match read_record(store, root).entries.get(kind.file_name()) {
        None => Err(not_trusted(kind, "never confirmed here")),
        Some(recorded) if *recorded == now => Ok(bytes),
        Some(_) => Err(not_trusted(
            kind,
            "its content changed since it was confirmed",
        )),
    }
}

/// Records a confirmation of the content whose hash is `shown`, and fails if the file differs by now.
/// Leases for the capability are revoked first and any failure stops the confirmation. Returns
/// whether the content differs from the one recorded before.
pub fn allow_hash(store: &Path, root: &Path, kind: ConfigKind, shown: &str) -> Result<bool> {
    if read_config(root, kind)?.1 != shown {
        bail!(
            "{} changed after it was shown; nothing was recorded",
            kind.file_name()
        );
    }
    check_store_outside(store, root)?;
    let mut record = read_record(store, root);
    let changed = record.entries.get(kind.file_name()).map(String::as_str) != Some(shown);
    if changed {
        revoke_leases(root, kind)?;
    }
    record.repo = canonical_repo(root)?.to_string_lossy().into_owned();
    record.entries.insert(kind.file_name().into(), shown.into());
    write_record(store, root, &record)?;
    Ok(changed)
}

/// Forgets the confirmation, and revokes the leases that depended on it.
pub fn revoke(store: &Path, root: &Path, kind: ConfigKind) -> Result<()> {
    check_store_outside(store, root)?;
    revoke_leases(root, kind)?;
    let mut record = read_record(store, root);
    if record.entries.remove(kind.file_name()).is_some() {
        write_record(store, root, &record)?;
    }
    Ok(())
}

fn write_record(store: &Path, root: &Path, record: &Record) -> Result<()> {
    fs::create_dir_all(store).map_err(|error| anyhow!("create the trust store: {error}"))?;
    let path = record_path(store, root)?;
    let temp = path.with_extension(format!("json.tmp.{}", uuid::Uuid::new_v4()));
    let text = serde_json::to_string_pretty(record)
        .map_err(|error| anyhow!("serialize observation: {error}"))?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&temp)
        .map_err(|error| anyhow!("write the trust record: {error}"))?;
    let written = write_private(&mut file, text.as_bytes());
    drop(file);
    let result = written
        .map_err(|error| anyhow!("write the trust record: {error}"))
        .and_then(|()| {
            fs::rename(&temp, path).map_err(|error| anyhow!("store the trust record: {error}"))
        });
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn write_private(file: &mut fs::File, text: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(text)
}

fn revoke_leases(root: &Path, kind: ConfigKind) -> Result<()> {
    let store = LeaseStore::for_root(root);
    let leases = store
        .list()
        .map_err(|error| anyhow!("lease store: {error}"))?;
    let mut matching = leases
        .iter()
        .filter(|lease| !lease.revoked && lease.capability == kind.lease_capability())
        .peekable();
    if matching.peek().is_some() {
        flock_v1::prepare_locking(root).context("lease store")?;
        for lease in matching {
            store.revoke(&lease.id).context("lease store")?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
