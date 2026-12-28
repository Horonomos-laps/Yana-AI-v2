//! Read-only verification for authority and execution receipt logs.

mod relationships;

use super::chain::{scan, ChainedRecord};
use super::{log_file, AuthorityDecisionReceipt, ExecutionReceipt, DECISIONS, EXECUTIONS};
use crate::evidence::signing;
use crate::runtime::checkpoint::Checkpoint;
use anyhow::{Context, Result};
use ed25519_dalek::VerifyingKey;
use serde::Serialize;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

pub use super::chain::scan::{BrokenRecord, Interruption};
pub use crate::runtime::checkpoint::Head as ReceiptHead;
pub use relationships::RelationshipProblem;

pub struct VerifyOptions {
    pub state_dir: PathBuf,
    pub public_keys: Vec<VerifyingKey>,
    /// Require a checkpoint for a log containing signed receipts.
    pub strict: bool,
}

impl VerifyOptions {
    /// Use the local checkpoint directory and, by default, the local public key.
    /// This never loads a private key or creates a directory.
    pub fn local(mut public_keys: Vec<VerifyingKey>, strict: bool) -> Result<Self> {
        let state_dir = signing::state_dir()?;
        if public_keys.is_empty() {
            let path = signing::public_key_path()?;
            if path.try_exists()? {
                public_keys.push(signing::read_public_key_file(&path)?);
            }
        }
        Ok(Self {
            state_dir,
            public_keys,
            strict,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LogKind {
    Decisions,
    Executions,
}

impl LogKind {
    fn name(self) -> &'static str {
        match self {
            Self::Decisions => DECISIONS,
            Self::Executions => EXECUTIONS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CheckpointComparison {
    Missing,
    Matches { saved: ReceiptHead },
    OneRecordAhead { saved: ReceiptHead },
    Mismatch { saved: ReceiptHead },
    Unreadable { detail: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct LogReport {
    pub kind: LogKind,
    pub path: PathBuf,
    pub verified: usize,
    pub legacy: usize,
    pub interruptions: Vec<Interruption>,
    pub broken: Option<BrokenRecord>,
    /// Head of the checked prefix. A legacy-only prefix has no sequence number.
    pub head: ReceiptHead,
    pub checkpoint: CheckpointComparison,
}

impl LogReport {
    pub fn is_verified(&self, strict: bool) -> bool {
        let pinned = match &self.checkpoint {
            CheckpointComparison::Missing => !strict || self.verified == 0,
            CheckpointComparison::Matches { .. } | CheckpointComparison::OneRecordAhead { .. } => {
                true
            }
            CheckpointComparison::Mismatch { .. } | CheckpointComparison::Unreadable { .. } => {
                false
            }
        };
        pinned && self.legacy == 0 && self.interruptions.is_empty() && self.broken.is_none()
    }
}

/// Readable receipts up to the first broken entry. The report identifies legacy entries
/// and interruptions, including an unterminated last line that has no receipt to show.
#[derive(Debug)]
pub enum LogRecords {
    Decisions(Vec<AuthorityDecisionReceipt>),
    Executions(Vec<ExecutionReceipt>),
}

#[derive(Debug)]
pub struct VerifiedLog {
    pub report: LogReport,
    pub records: LogRecords,
}

#[derive(Debug, Serialize)]
pub struct VerifyReport {
    pub decisions: LogReport,
    pub executions: LogReport,
    pub trusted_key_ids: Vec<String>,
    pub problems: Vec<RelationshipProblem>,
}

impl VerifyReport {
    pub fn is_verified(&self, strict: bool) -> bool {
        self.decisions.is_verified(strict)
            && self.executions.is_verified(strict)
            && self.problems.is_empty()
    }
}

/// Check one complete log against its checkpoint under a read-only snapshot lock.
pub fn verify_log(root: &Path, kind: LogKind, options: &VerifyOptions) -> Result<VerifiedLog> {
    let root = root
        .canonicalize()
        .context("cannot resolve receipt workspace")?;
    let keys = trusted_keys(options);
    let (report, records) = match kind {
        LogKind::Decisions => {
            let (report, records) = scan_log(&root, kind, &options.state_dir, &keys)?;
            (report, LogRecords::Decisions(records))
        }
        LogKind::Executions => {
            let (report, records) = scan_log(&root, kind, &options.state_dir, &keys)?;
            (report, LogRecords::Executions(records))
        }
    };
    Ok(VerifiedLog { report, records })
}

/// Check both logs and correlate execution starts and outcomes with their allowing decisions.
pub fn verify_workspace(root: &Path, options: &VerifyOptions) -> Result<VerifyReport> {
    let root = root
        .canonicalize()
        .context("cannot resolve receipt workspace")?;
    let keys = trusted_keys(options);
    // A decision is written before its run. Read in the other order, a run recorded in between
    // would seem to have no decision.
    let (executions, execution_records) =
        scan_log(&root, LogKind::Executions, &options.state_dir, &keys)?;
    let (decisions, decision_records) =
        scan_log(&root, LogKind::Decisions, &options.state_dir, &keys)?;
    let problems = relationships::check(&decision_records, &execution_records);
    Ok(VerifyReport {
        decisions,
        executions,
        trusted_key_ids: keys.into_keys().collect(),
        problems,
    })
}

fn trusted_keys(options: &VerifyOptions) -> BTreeMap<String, VerifyingKey> {
    options
        .public_keys
        .iter()
        .map(|key| (signing::key_id(key), *key))
        .collect()
}

fn scan_log<T: ChainedRecord>(
    root: &Path,
    kind: LogKind,
    state: &Path,
    keys: &BTreeMap<String, VerifyingKey>,
) -> Result<(LogReport, Vec<T>)> {
    let path = root.join(".yana-ai").join(kind.name());
    let mut file = log_file::open_read(root, kind.name())?;
    let mut records = Vec::new();
    let mut read = file.as_mut().map_or_else(
        || Box::new(io::empty()) as Box<dyn io::Read>,
        |file| Box::new(file) as Box<dyn io::Read>,
    );
    let scan = scan::inspect(
        &mut read,
        |id| keys.get(id).copied(),
        |record| records.push(record),
    )
    .with_context(|| format!("cannot read receipt log {}", path.display()))?;
    drop(read);
    let checkpoint = compare_checkpoint(Checkpoint::for_log(state, &path)?.read(), &scan.tail);
    if let Some(file) = file {
        log_file::check_visible(&file, &path)?;
    }
    Ok((
        LogReport {
            kind,
            path,
            verified: scan.verified,
            legacy: scan.legacy,
            interruptions: scan.interruptions,
            broken: scan.broken,
            head: scan.tail.head,
            checkpoint,
        },
        records,
    ))
}

fn compare_checkpoint(
    pinned: Result<Option<ReceiptHead>>,
    tail: &scan::Tail,
) -> CheckpointComparison {
    match pinned {
        Ok(None) => CheckpointComparison::Missing,
        Ok(Some(saved)) if saved == tail.head => CheckpointComparison::Matches { saved },
        Ok(Some(saved)) if Some(&saved) == tail.previous.as_ref() => {
            CheckpointComparison::OneRecordAhead { saved }
        }
        Ok(Some(saved)) => CheckpointComparison::Mismatch { saved },
        Err(error) => CheckpointComparison::Unreadable {
            detail: format!("{error:#}"),
        },
    }
}
