//! Per-user state directory checks, copied verbatim from Yana-AI `src/evidence/signing.rs`
//! at commit ef588ab2 (state_dir, check_override, resolve_existing_prefix). The guard only
//! needs these to recognise the signing-key location, so the rest of the signing module
//! (ed25519, hashing) is not carried over.

use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

pub const STATE_DIR_ENV: &str = "YANA_STATE_DIR";

/// Per-user directory that holds the signing key. Never inside a project checkout.
pub fn state_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os(STATE_DIR_ENV).filter(|v| !v.is_empty()) {
        return check_override(&PathBuf::from(dir));
    }
    #[cfg(test)]
    {
        // Unit tests must never create a key in the developer's real home.
        Ok(std::env::temp_dir().join(format!("yana-test-state-{}", std::process::id())))
    }
    #[cfg(not(test))]
    {
        if let Some(base) = std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(base).join("yana-ai"));
        }
        #[cfg(windows)]
        if let Some(base) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(base).join("yana-ai"));
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(home)
                .join(".local")
                .join("state")
                .join("yana-ai"));
        }
        bail!("cannot find a per-user state directory: set {STATE_DIR_ENV}")
    }
}

/// `YANA_STATE_DIR` must name a place outside any checkout: absolute, no `..`, not
/// under the current directory and with no `.git` in it or above it. A key inside the
/// project is a key the project's own tools (and the agent) can reach and commit.
/// The checks run on the path with every symlink resolved, and that resolved path is
/// what is returned and used, so a link in any ancestor cannot move the key into a checkout.
fn check_override(dir: &Path) -> Result<PathBuf> {
    if !dir.is_absolute()
        || dir
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        bail!(
            "{STATE_DIR_ENV} must be an absolute path without `..`: {}",
            dir.display()
        );
    }
    let resolved = resolve_existing_prefix(dir)?;
    let in_checkout = std::env::current_dir()
        .and_then(fs::canonicalize)
        .map_or(true, |cwd| resolved.starts_with(cwd))
        || resolved
            .ancestors()
            .any(|ancestor| ancestor.join(".git").exists());
    if in_checkout {
        bail!(
            "{STATE_DIR_ENV} must be outside any project checkout: {} (resolves to {})",
            dir.display(),
            resolved.display()
        );
    }
    Ok(resolved)
}

/// Canonicalizes the longest prefix of `path` that exists and appends the rest. The rest
/// does not exist yet, so it holds no links.
pub(crate) fn resolve_existing_prefix(path: &Path) -> Result<PathBuf> {
    let mut rest = Vec::new();
    let mut probe = path;
    loop {
        match fs::canonicalize(probe) {
            Ok(mut resolved) => {
                resolved.extend(rest.iter().rev());
                return Ok(resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let (Some(parent), Some(name)) = (probe.parent(), probe.file_name()) else {
                    bail!("cannot resolve {STATE_DIR_ENV}: {}", path.display());
                };
                rest.push(name.to_os_string());
                probe = parent;
            }
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("cannot resolve {STATE_DIR_ENV}: {}", path.display()))
            }
        }
    }
}
