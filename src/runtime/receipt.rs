//! Signed authority and execution receipts for a workspace. A private
//! checkpoint pins each log's head. Normal appends check the tail and its pin.
//! An unsigned legacy prefix uses the original v2 digest. Its bytes are bound
//! to the first signed receipt, and its authorship remains unverified.
//!
//! Recovery verifies every complete record and the private checkpoint before
//! touching an unterminated tail. It leaves the torn bytes in place and appends
//! ASCII Record Separator (0x1e), the signed receipt JSON, and LF on the same
//! physical line. The signed `prev_hash` binds both the preceding head and the
//! exact torn bytes under a separate domain. Later receipts link to the entire
//! physical line. A reader can identify the interruption even after more appends.

mod chain;
pub(super) mod log_file;
mod record;
pub mod verify;

use super::{AuthorityDecision, AuthorityLayer, TurnContext};
use crate::evidence::signing::{self, Signer};
use crate::model::tool::{ToolCall, ToolResultRecord};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use std::path::PathBuf;
use uuid::Uuid;

pub use record::{AuthorityDecisionReceipt, ExecutionOutcome, ExecutionReceipt, ReceiptDecision};

const DECISIONS: &str = "authority-receipts.jsonl";
const EXECUTIONS: &str = "execution-receipts.jsonl";

pub struct ReceiptStore {
    state: PathBuf,
    signer: Signer,
}

impl ReceiptStore {
    /// Load the shared evidence signer and its private checkpoint directory.
    pub fn open() -> Result<Self> {
        Ok(Self {
            state: signing::state_dir()?,
            signer: signing::load_or_create_signer()?,
        })
    }

    pub(super) fn record_decision(
        &self,
        context: &TurnContext,
        call: &ToolCall,
        decision: &AuthorityDecision,
        timestamp: DateTime<Utc>,
    ) -> Result<RecordedDecision> {
        let (decision, authority, reason, capability, lease_id) = match decision {
            AuthorityDecision::Allow {
                capability,
                lease_id,
            } => (
                ReceiptDecision::Allow,
                AuthorityLayer::YanaControlPlane,
                "allowed",
                capability.as_str(),
                lease_id.clone(),
            ),
            AuthorityDecision::HumanApprovalRequired {
                authority, reason, ..
            } => (
                ReceiptDecision::HumanApprovalRequired,
                *authority,
                reason.as_str(),
                call.name.as_str(),
                None,
            ),
            AuthorityDecision::Deny(denial) => (
                ReceiptDecision::Deny,
                denial.authority,
                denial.reason.as_str(),
                call.name.as_str(),
                None,
            ),
        };
        let workspace = context
            .session
            .repo_root
            .canonicalize()
            .context("cannot resolve receipt workspace")?;
        let subject = context
            .agent_id
            .clone()
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| {
                if context.human_initiated {
                    "human".into()
                } else {
                    "system".into()
                }
            });
        let record = AuthorityDecisionReceipt {
            decision_id: Uuid::new_v4().to_string(),
            turn_id: context.turn_id.clone(),
            subject,
            capability: capability.into(),
            workspace,
            decision,
            authority: authority.label().into(),
            reason: reason.into(),
            lease_id,
            policy_snapshot: None,
            timestamp,
            seq: None,
            prev_hash: None,
            key_id: None,
            sig: None,
        };
        chain::append(
            &record.workspace,
            DECISIONS,
            &self.state,
            &self.signer,
            record.clone(),
        )?;
        Ok(RecordedDecision(record))
    }

    pub(super) fn start(
        &self,
        decision: RecordedDecision,
        call: &ToolCall,
        timestamp: DateTime<Utc>,
    ) -> Result<ExecutionTicket> {
        anyhow::ensure!(
            decision.0.decision == ReceiptDecision::Allow,
            "tool decision did not allow execution"
        );
        let record = ExecutionReceipt {
            invocation_id: Uuid::new_v4().to_string(),
            authority_decision_id: Some(decision.0.decision_id),
            turn_id: decision.0.turn_id,
            subject: decision.0.subject,
            workspace: decision.0.workspace,
            capability_id: call.name.clone(),
            input_hash: signing::sha256_hex(call.arguments_json.as_bytes()),
            output_hash: None,
            started_at: timestamp,
            completed_at: timestamp,
            outcome: ExecutionOutcome::Started,
            seq: None,
            prev_hash: None,
            key_id: None,
            sig: None,
        };
        self.append_execution(&record)?;
        Ok(ExecutionTicket(record))
    }

    pub(super) fn finish(
        &self,
        ticket: ExecutionTicket,
        result: Option<&ToolResultRecord>,
        timestamp: DateTime<Utc>,
    ) -> Result<()> {
        let mut record = ticket.0;
        record.completed_at = timestamp.max(record.started_at);
        record.outcome = match result {
            None => ExecutionOutcome::Cancelled,
            Some(result) if result.is_error => ExecutionOutcome::Error,
            Some(_) => ExecutionOutcome::Success,
        };
        record.output_hash = result
            .filter(|result| !result.output.is_empty())
            .map(|result| signing::sha256_hex(result.output.as_bytes()));
        self.append_execution(&record)
    }

    fn append_execution(&self, record: &ExecutionReceipt) -> Result<()> {
        chain::append(
            &record.workspace,
            EXECUTIONS,
            &self.state,
            &self.signer,
            record.clone(),
        )
    }
}

#[derive(Debug)]
pub(super) struct RecordedDecision(AuthorityDecisionReceipt);

impl RecordedDecision {
    pub fn id(&self) -> &str {
        &self.0.decision_id
    }
}
pub(super) struct ExecutionTicket(ExecutionReceipt);

#[cfg(all(test, unix))]
pub(super) mod tests;
