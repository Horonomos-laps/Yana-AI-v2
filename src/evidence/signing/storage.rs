use super::{from_hex, public_key_text, random_id_hex, to_hex, Signer, STATE_DIR_ENV};
use anyhow::{bail, Context, Result};
use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const SECRET_FILE: &str = "signing-key.hex";
const PUBLIC_FILE: &str = "signing-key.pub";

// ── state directory and key storage ────────────────────────────────────────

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

pub fn public_key_path() -> Result<PathBuf> {
    Ok(state_dir()?.join(PUBLIC_FILE))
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

/// On Unix the state directory must belong to the current user and not be writable by
/// group or others, or someone else could swap the key or the checkpoints under us.
#[cfg(unix)]
fn check_dir_owner_and_mode(dir: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(dir)
        .with_context(|| format!("cannot inspect state directory {}", dir.display()))?;
    if !meta.file_type().is_dir() {
        bail!(
            "state directory {} must be a real directory (not a link)",
            dir.display()
        );
    }
    // SAFETY: geteuid has no preconditions and cannot fail.
    if meta.uid() != unsafe { libc::geteuid() } {
        bail!("state directory {} is owned by another user", dir.display());
    }
    if meta.mode() & 0o022 != 0 {
        bail!(
            "state directory {} is writable by group or others (mode {:o}); run chmod 700 on it",
            dir.display(),
            meta.mode() & 0o777
        );
    }
    Ok(())
}

pub(crate) fn ensure_dir(dir: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder
        .create(dir)
        .with_context(|| format!("cannot create state directory {}", dir.display()))?;
    #[cfg(unix)]
    check_dir_owner_and_mode(dir)?;
    Ok(())
}

/// Loads an existing key from `dir` without creating one. Used by tests with a fixed key.
#[cfg(test)]
pub fn load_signer_from(dir: &Path) -> Result<Signer> {
    read_secret(&dir.join(SECRET_FILE))?
        .ok_or_else(|| anyhow::anyhow!("no signing key in {}", dir.display()))
}

pub(super) fn load_or_create_in(dir: &Path) -> Result<Signer> {
    let secret_path = dir.join(SECRET_FILE);
    let signer = match read_secret(&secret_path)? {
        Some(signer) => signer,
        None => create_secret(dir, &secret_path)?,
    };
    write_public_key(&dir.join(PUBLIC_FILE), &signer)?;
    Ok(signer)
}

fn read_secret(path: &Path) -> Result<Option<Signer>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("cannot inspect {}", path.display()))
        }
    };
    if !meta.file_type().is_file() {
        bail!("signing key {} must be a regular file", path.display());
    }
    #[cfg(unix)]
    {
        let mode = meta.mode() & 0o777;
        if mode & 0o077 != 0 {
            bail!(
                "signing key {} is accessible to other users (mode {mode:o}); run chmod 600 on it or replace the key",
                path.display()
            );
        }
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW);
    let text = {
        use std::io::Read;
        let mut file = options
            .open(path)
            .with_context(|| format!("cannot open signing key {}", path.display()))?;
        let mut text = String::new();
        file.read_to_string(&mut text)
            .with_context(|| format!("cannot read signing key {}", path.display()))?;
        text
    };
    let hex = text.strip_suffix('\n').unwrap_or(&text);
    // Error text deliberately omits the file's content.
    let bytes = from_hex(hex, 32)
        .with_context(|| format!("signing key {} is malformed", path.display()))?;
    let secret: [u8; 32] = bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("signing key has the wrong length"))?;
    Ok(Some(Signer::from_secret(secret)))
}

/// Atomic and race-safe: the secret is written to a private temporary file, then hard-linked
/// into place. `link` fails if the final name exists, so two processes that start at the
/// same moment end up using the same key (the loser reads the winner's).
fn create_secret(dir: &Path, final_path: &Path) -> Result<Signer> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret)
        .map_err(|error| anyhow::anyhow!("operating system random source failed: {error}"))?;
    let temp = dir.join(format!(
        ".signing-key.{}.{}.tmp",
        std::process::id(),
        random_id_hex()?
    ));
    let write = || -> Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        let mut file = options
            .open(&temp)
            .with_context(|| format!("cannot create {}", temp.display()))?;
        file.write_all(format!("{}\n", to_hex(&secret)).as_bytes())?;
        file.sync_all()?;
        Ok(())
    };
    let outcome = write().and_then(|()| match fs::hard_link(&temp, final_path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error)
            .with_context(|| format!("cannot install signing key at {}", final_path.display())),
    });
    let _ = fs::remove_file(&temp);
    if outcome? {
        Ok(Signer::from_secret(secret))
    } else {
        read_secret(final_path)?
            .ok_or_else(|| anyhow::anyhow!("signing key disappeared during creation"))
    }
}

fn write_public_key(path: &Path, signer: &Signer) -> Result<()> {
    let text = public_key_text(&signer.public_key());
    if fs::read_to_string(path)
        .map(|existing| existing == text)
        .unwrap_or(false)
    {
        return Ok(());
    }
    // A name of its own for every call: threads of one process share a pid, and a shared temp
    // file let one thread rename it away under the other.
    let temp = path.with_extension(format!("tmp.{}.{}", std::process::id(), random_id_hex()?));
    let write = || -> Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .with_context(|| format!("cannot create {}", temp.display()))?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        Ok(())
    };
    let outcome = write().and_then(|()| {
        fs::rename(&temp, path)
            .with_context(|| format!("cannot install public key {}", path.display()))
    });
    if outcome.is_err() {
        let _ = fs::remove_file(&temp);
    }
    outcome
}

#[cfg(test)]
mod tests;
