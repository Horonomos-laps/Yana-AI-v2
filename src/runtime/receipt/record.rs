use super::chain::{ChainFields, ChainedRecord};
use crate::evidence::signing::Canonical;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ReceiptDecision {
    Allow,
    Deny,
    HumanApprovalRequired,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorityDecisionReceipt {
    pub decision_id: String,
    /// Correlates every capability decision made within one logical turn
    /// — including delegated subagent calls, which inherit their parent's
    /// `turn_id` (see `TurnContext::for_subagent`) rather than minting a
    /// fresh one, so a receipt reader can reconstruct the full causal
    /// chain for one human-initiated turn even across delegation.
    pub turn_id: String,
    /// `context.agent_id` for a delegated/subagent call, or `"human"` for
    /// a directly human-driven turn — never empty.
    pub subject: String,
    pub capability: String,
    pub workspace: PathBuf,
    pub decision: ReceiptDecision,
    /// Which authority layer produced this decision — `"giam_thi"` (HALT)
    /// or `"yana_control_plane"` (registry/lease/approval logic). Mirrors
    /// `AuthorityLayer::label()`.
    pub authority: String,
    pub reason: String,
    /// The specific lease that is the evidence behind an `Allow`, if this
    /// decision was satisfied by a Capability Lease rather than a
    /// no-approval-required capability or a live human click.
    pub lease_id: Option<String>,
    /// Reserved for a policy version or digest.
    pub policy_snapshot: Option<String>,
    pub timestamp: DateTime<Utc>,
    /// Chain and signature fields (v2). `None` on legacy lines written before signing existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sig: Option<String>,
}

const DECISION_DOMAIN: &str = "YANA-AUTHORITY-DECISION v2";
const EXECUTION_DOMAIN: &str = "YANA-AUTHORITY-EXECUTION v2";
fn time_text(time: &DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Nanos, true)
}

fn chain_part(
    canonical: Canonical,
    seq: Option<u64>,
    prev_hash: Option<&str>,
    key_id: Option<&str>,
) -> Canonical {
    canonical
        .optional("seq", seq.map(|n| n.to_string()).as_deref())
        .optional("prev_hash", prev_hash)
        .optional("key_id", key_id)
}

impl ReceiptDecision {
    fn as_str(&self) -> &'static str {
        match self {
            ReceiptDecision::Allow => "Allow",
            ReceiptDecision::Deny => "Deny",
            ReceiptDecision::HumanApprovalRequired => "HumanApprovalRequired",
        }
    }
}

impl ExecutionOutcome {
    fn as_str(&self) -> &'static str {
        match self {
            ExecutionOutcome::Started => "Started",
            ExecutionOutcome::Success => "Success",
            ExecutionOutcome::Error => "Error",
            ExecutionOutcome::Cancelled => "Cancelled",
        }
    }
}

impl ChainedRecord for AuthorityDecisionReceipt {
    fn chain(&self) -> ChainFields<'_> {
        ChainFields {
            seq: self.seq,
            prev_hash: self.prev_hash.as_deref(),
            key_id: self.key_id.as_deref(),
            sig: self.sig.as_deref(),
        }
    }
    fn set_chain(&mut self, seq: u64, prev_hash: String, key_id: String) {
        self.seq = Some(seq);
        self.prev_hash = Some(prev_hash);
        self.key_id = Some(key_id);
    }
    fn set_sig(&mut self, sig: String) {
        self.sig = Some(sig);
    }
    fn signing_bytes(&self) -> Vec<u8> {
        let canonical = Canonical::new(DECISION_DOMAIN)
            .text("decision_id", &self.decision_id)
            .text("turn_id", &self.turn_id)
            .text("subject", &self.subject)
            .text("capability", &self.capability)
            .text("workspace", &self.workspace.to_string_lossy())
            .text("decision", self.decision.as_str())
            .text("authority", &self.authority)
            .text("reason", &self.reason)
            .optional("lease_id", self.lease_id.as_deref())
            .optional("policy_snapshot", self.policy_snapshot.as_deref())
            .text("timestamp", &time_text(&self.timestamp));
        chain_part(
            canonical,
            self.seq,
            self.prev_hash.as_deref(),
            self.key_id.as_deref(),
        )
        .finish()
    }
}

impl ChainedRecord for ExecutionReceipt {
    fn chain(&self) -> ChainFields<'_> {
        ChainFields {
            seq: self.seq,
            prev_hash: self.prev_hash.as_deref(),
            key_id: self.key_id.as_deref(),
            sig: self.sig.as_deref(),
        }
    }
    fn set_chain(&mut self, seq: u64, prev_hash: String, key_id: String) {
        self.seq = Some(seq);
        self.prev_hash = Some(prev_hash);
        self.key_id = Some(key_id);
    }
    fn set_sig(&mut self, sig: String) {
        self.sig = Some(sig);
    }
    fn signing_bytes(&self) -> Vec<u8> {
        let canonical = Canonical::new(EXECUTION_DOMAIN)
            .text("invocation_id", &self.invocation_id)
            .optional(
                "authority_decision_id",
                self.authority_decision_id.as_deref(),
            )
            .text("turn_id", &self.turn_id)
            .text("subject", &self.subject)
            .text("capability_id", &self.capability_id)
            .text("workspace", &self.workspace.to_string_lossy())
            .text("input_hash", &self.input_hash)
            .optional("output_hash", self.output_hash.as_deref())
            .text("started_at", &time_text(&self.started_at))
            .text("completed_at", &time_text(&self.completed_at))
            .text("outcome", self.outcome.as_str());
        chain_part(
            canonical,
            self.seq,
            self.prev_hash.as_deref(),
            self.key_id.as_deref(),
        )
        .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ExecutionOutcome {
    /// Written, signed and durable BEFORE the tool runs. A log that ends in a
    /// `Started` with no completion means the tool may have run unrecorded.
    Started,
    Success,
    Error,
    /// Cancelled after signing Started and before calling the executor.
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionReceipt {
    pub invocation_id: String,
    /// Links to the signed decision that allowed this invocation.
    pub authority_decision_id: Option<String>,
    pub turn_id: String,
    pub subject: String,
    /// The tool name as the provider proposed it (`call.name`) — the
    /// identifier actually available at this call site. Distinct from the
    /// canonical capability descriptor name `AuthorityDecisionReceipt`
    /// records, which `capability_decision` resolves one layer above this.
    pub capability_id: String,
    pub workspace: PathBuf,
    pub input_hash: String,
    /// `None` when the result output is empty (nothing meaningful to
    /// hash), not an error case.
    pub output_hash: Option<String>,
    pub started_at: DateTime<Utc>,
    pub completed_at: DateTime<Utc>,
    pub outcome: ExecutionOutcome,
    /// Chain and signature fields (v2). `None` on legacy lines written before signing existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sig: Option<String>,
}
