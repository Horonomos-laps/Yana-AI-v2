//! `config.write`: a governed write limited to the JSON files directly in `core/config/`.
//!
//! The write itself is `file_mutation`'s. Added here: only that folder, only valid JSON (checked
//! before a person is shown anything), and never `core-lock.json`, which a script regenerates
//! after a person has reviewed the change it records.

use super::error::CapabilityError;
use super::file_mutation::{self, FileMutationDiff, FileMutationKind, FileMutationOutcome};
use crate::guard::same_name::folded;
use std::path::Path;

const CONFIG_DIR: &str = "core/config";
const LOCK_FILE_NAME: &str = "core-lock.json";

/// Accepts `requested` either as a bare file name (`"budget.json"`) or
/// already prefixed (`"core/config/budget.json"`) — a caller that already
/// knows this capability is config-scoped shouldn't have to repeat the
/// directory. Anything that would land outside a flat `core/config/`
/// (a subpath, `..`, or a prefix that merely starts with `core/config`
/// like `core/config-legacy/`) is rejected rather than guessed at.
fn config_relative_path(requested: &str) -> Result<String, CapabilityError> {
    let stripped = requested.strip_prefix("core/config/").unwrap_or(requested);
    if stripped.contains('/') || stripped.contains('\\') || stripped.contains("..") {
        return Err(CapabilityError::InvalidInput {
            detail: format!(
                "'{requested}' must be a direct file under {CONFIG_DIR}/, not a subpath"
            ),
        });
    }
    // As a file system that ignores letter case would compare them.
    if folded(stripped) == LOCK_FILE_NAME {
        return Err(CapabilityError::InvalidInput {
            detail: format!(
                "{LOCK_FILE_NAME} cannot be written through config.write — it is regenerated only by core/scripts/update-core-lock.sh after a human reviews the underlying change (67-core-integrity-lock-law)"
            ),
        });
    }
    if !stripped.is_ascii() {
        return Err(CapabilityError::InvalidInput {
            detail: format!(
                "'{requested}': a file name in {CONFIG_DIR}/ may only use ASCII characters"
            ),
        });
    }
    if !stripped.ends_with(".json") {
        return Err(CapabilityError::InvalidInput {
            detail: format!("'{requested}' must be a .json file"),
        });
    }
    Ok(format!("{CONFIG_DIR}/{stripped}"))
}

fn validate_json(content: &str) -> Result<(), CapabilityError> {
    serde_json::from_str::<serde_json::Value>(content)
        .map(|_| ())
        .map_err(|error| CapabilityError::InvalidInput {
            detail: format!("proposed content is not valid JSON: {error}"),
        })
}

/// Read-only: same "propose" role as `file_mutation::propose_file_write`,
/// with the config-specific checks run first so an invalid proposal
/// (wrong scope, `core-lock.json`, malformed JSON) never reaches a diff
/// computation at all.
pub fn propose_config_write(
    root: &Path,
    requested: &str,
    kind: FileMutationKind,
    new_content: &str,
) -> Result<FileMutationDiff, CapabilityError> {
    let scoped_path = config_relative_path(requested)?;
    validate_json(new_content)?;
    file_mutation::propose_file_write(root, &scoped_path, kind, new_content)
}

/// Applies an already-approved config write. No approval logic of its
/// own — same contract as `apply_file_write`, which this delegates to
/// after re-running the same scope/JSON checks `propose_config_write`
/// already ran (defense in depth: a caller must not be able to skip the
/// checks by calling apply directly with a path that never went through
/// propose).
pub fn apply_config_write(
    root: &Path,
    requested: &str,
    kind: FileMutationKind,
    new_content: &str,
    session_id: Option<String>,
) -> Result<FileMutationOutcome, CapabilityError> {
    let scoped_path = config_relative_path(requested)?;
    validate_json(new_content)?;
    file_mutation::apply_file_write(root, &scoped_path, kind, new_content, session_id)
}

#[cfg(test)]
mod tests;
