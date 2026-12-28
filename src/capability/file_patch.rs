//! `file.patch`: change an existing file with search-and-replace edits.
//!
//! The matching is in `patch.rs`. This reads the current content and hands the result to the
//! governed write, so path checks, diff, backup, replacement and verification are those of
//! `file.write`. Nothing here writes a file itself.

use super::bounded_read::read_text;
use super::error::CapabilityError;
use super::file_mutation::{
    apply_edit_of, propose_file_write, FileMutationDiff, FileMutationKind, FileMutationOutcome,
    MAX_MUTATION_BYTES,
};
use super::patch::{apply_edits, EditReport, FileEdit};
use super::repo::resolve_existing;
use serde::Deserialize;
use std::path::Path;

/// Shape of `patch_file`'s `arguments_json`, mirroring the `file.patch` input schema. Unknown
/// fields are refused so a misspelt `replace_all` is an error, not a silent single replace.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchEditArgs {
    old: String,
    new: String,
    #[serde(default)]
    replace_all: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchCallArgs {
    path: String,
    /// An array of edits. Some models send the array as a JSON *string*; that is accepted only
    /// when the string itself holds a valid array, and each edit is then checked exactly the same.
    edits: serde_json::Value,
}

fn invalid_patch(detail: String) -> CapabilityError {
    CapabilityError::InvalidInput {
        detail: format!("patch_file needs path and edits [{{old, new, replace_all?}}]: {detail}"),
    }
}

/// Parse a `patch_file` call's arguments into the path and the edits. Matching limits (count, empty
/// `old`, `old == new`) are enforced by `apply_edits`, not here.
pub fn parse_patch_call(arguments_json: &str) -> Result<(String, Vec<FileEdit>), CapabilityError> {
    let args: PatchCallArgs =
        serde_json::from_str(arguments_json).map_err(|error| invalid_patch(error.to_string()))?;
    let list: Vec<PatchEditArgs> = match args.edits {
        serde_json::Value::String(text) => serde_json::from_str(&text).map_err(|error| {
            invalid_patch(format!(
                "edits was a string that is not a valid array of edits: {error}"
            ))
        })?,
        other => serde_json::from_value(other).map_err(|error| invalid_patch(error.to_string()))?,
    };
    let edits = list
        .into_iter()
        .map(|edit| FileEdit {
            old: edit.old,
            new: edit.new,
            replace_all: edit.replace_all,
        })
        .collect();
    Ok((args.path, edits))
}

/// An existing file's text, and what it becomes.
struct Patched {
    current: String,
    content: String,
    reports: Vec<EditReport>,
}

fn patched(root: &Path, requested: &str, edits: &[FileEdit]) -> Result<Patched, CapabilityError> {
    let path = resolve_existing(root, requested)?;
    let current = read_text(&path, requested, MAX_MUTATION_BYTES as u64)?;
    let (content, reports) = apply_edits(&current, edits)?;
    Ok(Patched {
        current,
        content,
        reports,
    })
}

/// What `apply_file_patch` would change. Writes nothing, so it can be shown before approval.
pub fn propose_file_patch(
    root: &Path,
    requested: &str,
    edits: &[FileEdit],
) -> Result<(FileMutationDiff, Vec<EditReport>), CapabilityError> {
    let patched = patched(root, requested, edits)?;
    let diff = propose_file_write(
        root,
        requested,
        FileMutationKind::Overwrite,
        &patched.content,
    )?;
    Ok((diff, patched.reports))
}

/// Applies the edits to the file as it is now. Must only be reached after the approval decision.
/// The edits are matched again, so a file changed since the proposal is patched, or refused, on
/// what it holds now.
pub fn apply_file_patch(
    root: &Path,
    requested: &str,
    edits: &[FileEdit],
    session_id: Option<String>,
) -> Result<(FileMutationOutcome, Vec<EditReport>), CapabilityError> {
    let Patched {
        current,
        content,
        reports,
    } = patched(root, requested, edits)?;
    let outcome = apply_edit_of(root, requested, &current, &content, session_id)?;
    Ok((outcome, reports))
}

#[cfg(test)]
mod tests;
