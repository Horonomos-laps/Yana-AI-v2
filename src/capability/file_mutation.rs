//! Writing one file of the project, in steps a person can follow.
//!
//! `propose_file_write` changes nothing and returns a diff, so it can be shown before anyone has
//! approved. `apply_file_write` backs the old content up, replaces the file whole, and checks
//! what is on disk. It decides nothing about permission: the caller must have approval first.
//!
//! Only creating a file and replacing a file are supported. Folders are never created.

mod diff;
mod protected;
mod replace;
mod target;

pub(super) use protected::folded;
pub use target::canonical_write_target;

use super::bounded_read::read_text;
use super::error::CapabilityError;
use super::evidence::ToolEvidence;
use super::swap_point::{reached, At};
use crate::evidence::signing::sha256_hex;
use std::path::Path;
use target::Target;

/// The most a file may hold, before and after a write.
pub(super) const MAX_MUTATION_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileMutationKind {
    /// The file must not exist yet.
    Create,
    /// The file must exist; its whole content is replaced.
    Overwrite,
}

impl FileMutationKind {
    fn label(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Overwrite => "overwrite",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FileMutationDiff {
    pub path: String,
    pub kind_label: &'static str,
    pub existed_before: bool,
    pub before_sha256: Option<String>,
    pub after_sha256: String,
    pub before_bytes: Option<u64>,
    pub after_bytes: u64,
    pub unified_diff: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct FileMutationOutcome {
    pub diff: FileMutationDiff,
    /// Where the old content was kept, relative to the project. `None` when the file is new.
    pub backup_path: Option<String>,
    pub evidence: ToolEvidence,
}

/// A checked write: where it goes, what is there now, and what a person is shown.
#[derive(Debug)]
struct Prepared {
    target: Target,
    before: Option<String>,
    diff: FileMutationDiff,
}

/// What `apply_file_write` would do. Writes nothing.
pub fn propose_file_write(
    root: &Path,
    requested: &str,
    kind: FileMutationKind,
    new_content: &str,
) -> Result<FileMutationDiff, CapabilityError> {
    prepare(root, requested, kind, new_content).map(|prepared| prepared.diff)
}

/// Makes the write. Must only be reached after the approval decision.
pub fn apply_file_write(
    root: &Path,
    requested: &str,
    kind: FileMutationKind,
    new_content: &str,
    session_id: Option<String>,
) -> Result<FileMutationOutcome, CapabilityError> {
    prepare(root, requested, kind, new_content)?.apply(new_content, session_id)
}

/// `apply_file_write` for content that was worked out from `based_on`: refused when the file
/// holds something else by now.
pub(super) fn apply_edit_of(
    root: &Path,
    requested: &str,
    based_on: &str,
    new_content: &str,
    session_id: Option<String>,
) -> Result<FileMutationOutcome, CapabilityError> {
    let prepared = prepare(root, requested, FileMutationKind::Overwrite, new_content)?;
    if prepared.before.as_deref() != Some(based_on) {
        return Err(replace::changed_meanwhile(requested));
    }
    prepared.apply(new_content, session_id)
}

fn prepare(
    root: &Path,
    requested: &str,
    kind: FileMutationKind,
    new_content: &str,
) -> Result<Prepared, CapabilityError> {
    if new_content.len() > MAX_MUTATION_BYTES {
        return Err(CapabilityError::TooLarge {
            bytes: new_content.len() as u64,
            limit: MAX_MUTATION_BYTES as u64,
        });
    }
    let target = target::resolve_for_write(root, requested)?;
    let before = content_before(&target, requested, kind)?;
    let diff = FileMutationDiff {
        path: requested.to_string(),
        kind_label: kind.label(),
        existed_before: before.is_some(),
        before_sha256: before.as_ref().map(|text| sha256_hex(text.as_bytes())),
        after_sha256: sha256_hex(new_content.as_bytes()),
        before_bytes: before.as_ref().map(|text| text.len() as u64),
        after_bytes: new_content.len() as u64,
        unified_diff: diff::line_diff(before.as_deref().unwrap_or(""), new_content),
    };
    Ok(Prepared {
        target,
        before,
        diff,
    })
}

fn content_before(
    target: &Target,
    requested: &str,
    kind: FileMutationKind,
) -> Result<Option<String>, CapabilityError> {
    match kind {
        FileMutationKind::Create if target.exists() => Err(CapabilityError::InvalidInput {
            detail: format!("'{requested}' already exists — use kind=overwrite"),
        }),
        FileMutationKind::Create => Ok(None),
        FileMutationKind::Overwrite => {
            let opened = target.folder.open_file(&target.name);
            read_text(opened, requested, MAX_MUTATION_BYTES as u64).map(Some)
        }
    }
}

impl Prepared {
    fn apply(
        self,
        new_content: &str,
        session_id: Option<String>,
    ) -> Result<FileMutationOutcome, CapabilityError> {
        let requested = self.diff.path.as_str();
        reached(At::WriteChecked);
        let backup_path = match &self.before {
            Some(before) => Some(replace::write_backup(&self.target, before)?),
            None => None,
        };
        replace::replace_file(&self.target, self.before.as_deref(), new_content, requested)?;
        // Hash what is on disk: a write that reported no error is not proof of what landed.
        let written = self.target.folder.open_file(&self.target.name);
        let written = written.map_err(|error| CapabilityError::Io {
            detail: format!("verify '{requested}' after write: {error}"),
        })?;
        let evidence = ToolEvidence::for_open_file(written, &self.target.path, session_id)?;
        if evidence.sha256.as_deref() != Some(self.diff.after_sha256.as_str()) {
            return Err(CapabilityError::Io {
                detail: format!(
                    "verification failed for '{requested}': on-disk hash does not match the proposed content"
                ),
            });
        }
        Ok(FileMutationOutcome {
            diff: self.diff,
            backup_path,
            evidence,
        })
    }
}

#[cfg(test)]
mod alias_tests;
#[cfg(test)]
mod protected_tests;
#[cfg(all(test, unix))]
mod swap_tests;
#[cfg(test)]
mod tests;
