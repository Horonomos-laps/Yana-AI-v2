//! Reading the signed records of what was allowed and what ran. Nothing here writes a file.

use anyhow::{Context, Result};
use clap::Subcommand;
use serde::Serialize;
use std::path::PathBuf;
use std::process::ExitCode;
use yana_guard::capability::untrusted::printable;
use yana_guard::evidence::signing::read_public_key_file;
use yana_guard::runtime::receipt::{
    AuthorityDecisionReceipt, ExecutionOutcome, ExecutionReceipt, ReceiptDecision,
};
use yana_guard::runtime::verify::{
    verify_log, verify_workspace, CheckpointComparison, LogKind, LogRecords, LogReport,
    VerifyOptions, VerifyReport,
};

const ERROR: u8 = 1;
const NOT_VERIFIED: u8 = 2;

#[derive(Subcommand)]
pub(crate) enum AuthorityAction {
    /// List the recorded decisions of this project, oldest first
    ///
    /// Exit code 0: the whole log is verified. 2: it is not, and standard error says why; the
    /// records up to the first broken one are still listed. 1: the log could not be read.
    Receipts {
        /// Show only the last N receipts (default: all)
        #[arg(long)]
        last: Option<usize>,
        #[arg(long)]
        json: bool,
    },
    /// List the recorded tool runs of this project, oldest first
    ///
    /// Exit codes as for `receipts`.
    Executions {
        /// Show only the last N receipts (default: all)
        #[arg(long)]
        last: Option<usize>,
        #[arg(long)]
        json: bool,
    },
    /// Check signatures, order and links of both logs
    ///
    /// Exit code 0: every record is verified. 2: something is unsigned, interrupted, broken or
    /// inconsistent, and is named. 1: the check could not be done. A valid signature shows who
    /// signed a record and that it did not change, not that the decision was right.
    Verify {
        #[arg(long)]
        json: bool,
        /// Trust this public key file instead of the local one (may be repeated)
        #[arg(long, value_name = "FILE")]
        public_key: Vec<PathBuf>,
        /// Also require the saved head of each log, without which a cut-off end goes unnoticed
        #[arg(long)]
        strict: bool,
    },
}

impl AuthorityAction {
    pub(crate) fn run(self) -> ExitCode {
        let verified = match self {
            Self::Receipts { last, json } => list(LogKind::Decisions, last, json),
            Self::Executions { last, json } => list(LogKind::Executions, last, json),
            Self::Verify {
                json,
                public_key,
                strict,
            } => verify(json, &public_key, strict),
        };
        match verified {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(NOT_VERIFIED),
            Err(error) => {
                eprintln!("[authority] {}", shown(&format!("{error:#}")));
                ExitCode::from(ERROR)
            }
        }
    }
}

fn verify(json: bool, key_files: &[PathBuf], strict: bool) -> Result<bool> {
    let root = std::env::current_dir().context("cannot resolve project root")?;
    let keys = key_files
        .iter()
        .map(|path| read_public_key_file(path))
        .collect::<Result<_>>()?;
    let report = verify_workspace(&root, &VerifyOptions::local(keys, strict)?)?;
    let verified = report.is_verified(strict);
    if json {
        let mut value = serde_json::to_value(&report)?;
        value["verified"] = verified.into();
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        print_report(&report, verified, strict);
    }
    Ok(verified)
}

fn print_report(report: &VerifyReport, verified: bool, strict: bool) {
    println!("{}", if verified { "VERIFIED" } else { "NOT VERIFIED" });
    for log in [&report.decisions, &report.executions] {
        println!("{}: {} signed and checked", label(log.kind), log.verified);
        for problem in problems(log, strict) {
            println!("  {problem}");
        }
        if let Some(seq) = log.head.seq {
            println!("  head: seq {seq} hash {}", log.head.hash);
        }
        if log.verified > 0 && log.checkpoint == CheckpointComparison::Missing {
            println!("  no saved head: a cut-off end would go unnoticed");
        }
    }
    for problem in &report.problems {
        println!("[{}] {}", problem.code, shown(&problem.detail));
    }
}

fn label(kind: LogKind) -> &'static str {
    match kind {
        LogKind::Decisions => "decisions",
        LogKind::Executions => "executions",
    }
}

/// Everything that keeps one log from being verified, in words.
fn problems(log: &LogReport, strict: bool) -> Vec<String> {
    let mut found = Vec::new();
    if log.legacy > 0 {
        found.push(format!(
            "{} unsigned record(s) from before signing",
            log.legacy
        ));
    }
    for cut in &log.interruptions {
        let state = if cut.recovered {
            "later records continue after it"
        } else {
            "the log ends in it"
        };
        found.push(format!(
            "line {}: an interrupted record of {} bytes, {state}",
            cut.line, cut.evidence_bytes
        ));
    }
    if let Some(broken) = &log.broken {
        let detail = shown(&broken.detail);
        found.push(format!(
            "line {}: {detail}; nothing after it was checked",
            broken.line
        ));
    }
    match &log.checkpoint {
        CheckpointComparison::Mismatch { .. } => found.push(
            "the log does not match its saved head: its end was cut off or rewritten".to_string(),
        ),
        CheckpointComparison::Unreadable { detail } => {
            found.push(format!("the saved head is unreadable: {}", shown(detail)));
        }
        CheckpointComparison::Missing if strict && log.verified > 0 => {
            found.push("the saved head is missing (--strict)".to_string());
        }
        CheckpointComparison::Missing
        | CheckpointComparison::Matches { .. }
        | CheckpointComparison::OneRecordAhead { .. } => {}
    }
    found
}

fn list(kind: LogKind, last: Option<usize>, json: bool) -> Result<bool> {
    let root = std::env::current_dir().context("cannot resolve project root")?;
    let log = verify_log(&root, kind, &VerifyOptions::local(Vec::new(), false)?)?;
    match &log.records {
        LogRecords::Decisions(records) => print_records(records, last, json, print_decision)?,
        LogRecords::Executions(records) => print_records(records, last, json, print_execution)?,
    }
    for problem in problems(&log.report, false) {
        eprintln!("[authority] not verified: {problem}");
    }
    Ok(log.report.is_verified(false))
}

fn print_records<T: Serialize>(
    records: &[T],
    last: Option<usize>,
    json: bool,
    print: fn(&T),
) -> Result<()> {
    let skipped = last.map_or(0, |last| records.len().saturating_sub(last));
    let records = &records[skipped..];
    if json {
        println!("{}", serde_json::to_string_pretty(records)?);
    } else if records.is_empty() {
        println!("No receipts to show.");
    } else {
        records.iter().for_each(print);
    }
    Ok(())
}

fn print_decision(receipt: &AuthorityDecisionReceipt) {
    let decision = match receipt.decision {
        ReceiptDecision::Allow => "ALLOW",
        ReceiptDecision::Deny => "DENY",
        ReceiptDecision::HumanApprovalRequired => "APPROVAL_REQUIRED",
    };
    println!(
        "[{}] {decision:<18} subject={} capability={} authority={} turn={}",
        receipt.timestamp,
        shown(&receipt.subject),
        shown(&receipt.capability),
        shown(&receipt.authority),
        shown(&receipt.turn_id)
    );
    println!("  reason: {}", shown(&receipt.reason));
    if let Some(lease) = &receipt.lease_id {
        println!("  lease:  {}", shown(lease));
    }
}

fn print_execution(receipt: &ExecutionReceipt) {
    let outcome = match receipt.outcome {
        ExecutionOutcome::Started => "STARTED",
        ExecutionOutcome::Success => "SUCCESS",
        ExecutionOutcome::Error => "ERROR",
        ExecutionOutcome::Cancelled => "CANCELLED",
    };
    println!(
        "[{}] {outcome:<9} subject={} capability={} turn={} decision={} ({}ms)",
        receipt.started_at,
        shown(&receipt.subject),
        shown(&receipt.capability_id),
        shown(&receipt.turn_id),
        shown(receipt.authority_decision_id.as_deref().unwrap_or("-")),
        (receipt.completed_at - receipt.started_at).num_milliseconds()
    );
}

/// Text from a log on one line: it can neither rewrite the terminal nor pass for another record.
fn shown(text: &str) -> String {
    printable(text).replace('\n', "?")
}
