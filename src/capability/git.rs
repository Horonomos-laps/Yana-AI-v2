//! Git status and diffs with a private, configuration-free Git directory.

use super::{envelope::encode, repo::resolve_existing, CapabilityError};
use std::path::Path;

#[cfg(unix)]
mod location;
#[cfg(all(test, unix))]
mod tests;
#[cfg(unix)]
pub(super) mod view;

const MAX_DIFF_BYTES: usize = 64 * 1024;
const MAX_STATUS_BYTES: usize = 1024 * 1024;

pub fn git_status(root: &Path) -> Result<String, CapabilityError> {
    let args = [
        "status",
        "--porcelain=v2",
        "--branch",
        "--ignore-submodules=dirty",
    ];
    let (output, truncated) = observe(root, &args, MAX_STATUS_BYTES)?;
    encode(
        "git.status",
        serde_json::json!({"output": output}),
        truncated,
    )
}

pub fn git_diff(root: &Path, staged: bool) -> Result<String, CapabilityError> {
    diff(root, staged, None, observe)
}

pub fn git_diff_path(root: &Path, staged: bool, path: &str) -> Result<String, CapabilityError> {
    diff(root, staged, Some(path), observe)
}

fn diff(
    root: &Path,
    staged: bool,
    path: Option<&str>,
    observe: impl FnOnce(&Path, &[&str], usize) -> Result<(String, bool), CapabilityError>,
) -> Result<String, CapabilityError> {
    let mut args = vec![
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--submodule=short",
    ];
    if staged {
        args.extend(["--cached", "--ignore-submodules=none"]);
    } else {
        args.push("--ignore-submodules=dirty");
    }
    if let Some(path) = path {
        resolve_existing(root, path)?;
        args.extend(["--", path]);
    }
    let (output, truncated) = observe(root, &args, MAX_DIFF_BYTES)?;
    let data = match path {
        Some(path) => serde_json::json!({"staged": staged, "path": path, "output": output}),
        None => serde_json::json!({"staged": staged, "output": output}),
    };
    encode("git.diff", data, truncated)
}

fn observe(root: &Path, args: &[&str], limit: usize) -> Result<(String, bool), CapabilityError> {
    #[cfg(unix)]
    {
        use super::command_isolation::{refused, Policy};
        let policy = Policy::current().map_err(refused)?;
        view::observe(
            root,
            args,
            limit,
            &policy,
            &std::env::var_os("PATH").unwrap_or_default(),
        )
    }
    #[cfg(not(unix))]
    {
        let _ = (root, args, limit);
        Err(CapabilityError::Unsupported {
            detail: "Git observation requires a Unix host".into(),
        })
    }
}

#[cfg(unix)]
fn decode(mut bytes: Vec<u8>, truncated: bool) -> Result<(String, bool), CapabilityError> {
    if let Err(error) = std::str::from_utf8(&bytes) {
        if truncated && error.error_len().is_none() {
            bytes.truncate(error.valid_up_to());
        } else {
            return Err(CapabilityError::InvalidUtf8 {
                requested: format!("git output: {error}"),
            });
        }
    }
    let text = String::from_utf8(bytes).map_err(|error| CapabilityError::InvalidUtf8 {
        requested: format!("git output: {error}"),
    })?;
    Ok((text, truncated))
}
