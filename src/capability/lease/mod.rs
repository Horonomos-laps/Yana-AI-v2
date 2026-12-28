//! Capability leases: a time-boxed, scope-boxed, budget-boxed delegation that lets an agent
//! satisfy an approval gate without a person answering every single call.
//!
//! A lease is evidence supplied to an authority decision, never a cached decision. Every use
//! re-reads the store and re-checks expiry, revocation and budget, so a lease granted before a
//! policy change does not outlive it.
//!
//! Every change runs its whole read, decide, write cycle inside one `flock-v1` critical section.
//! Atomic replacement alone is not enough: two callers could both read `remaining: 1`, both
//! decide to allow, and both write 0.

mod consume;
mod grant;
mod revoke_all;
mod scope;
mod store;

pub use grant::{GrantRequest, MAX_EXACT_COMMAND_CHARS};
pub use revoke_all::{revoke_everywhere, safe_error};
pub use scope::command_matches;
pub use store::LeaseStore;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Lease {
    pub id: String,
    pub subject: String,
    pub capability: String,
    pub repo_root: PathBuf,
    pub allow: Vec<String>,
    pub deny: Vec<String>,
    pub issued_by: String,
    pub issued_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub invocation_budget: Option<u32>,
    pub remaining: Option<u32>,
    pub revoked: bool,
    /// The lease this one was delegated from. A store written before this field existed reads as
    /// `None`, a root lease.
    #[serde(default)]
    pub parent_lease_id: Option<String>,
}

impl Lease {
    /// Not revoked, not expired, and with budget left.
    fn is_live(&self, now: DateTime<Utc>) -> bool {
        !self.revoked && self.expires_at > now && self.has_budget()
    }

    fn has_budget(&self) -> bool {
        self.remaining.is_none_or(|remaining| remaining > 0)
    }

    pub fn status(&self, now: DateTime<Utc>) -> &'static str {
        if self.revoked {
            "revoked"
        } else if self.expires_at <= now {
            "expired"
        } else if !self.has_budget() {
            "budget exhausted"
        } else {
            "active"
        }
    }
}

/// Subjects of leases that record a person's own answer. Reserved, because callers choose their
/// own agent name: without this a caller could name itself after a person's grant and spend it.
pub const HUMAN_GRANT_SUBJECT_PREFIX: &str = "human-grant:";

pub fn is_human_grant_subject(subject: &str) -> bool {
    subject.trim().starts_with(HUMAN_GRANT_SUBJECT_PREFIX)
}

/// Capabilities a lease must never cover. `lsp.query` has no command text, so a lease on it would
/// match every question to every listed language server without asking.
const NEVER_LEASED: [&str; 1] = ["lsp.query"];

fn is_never_leased(capability: &str) -> bool {
    NEVER_LEASED.contains(&capability.trim())
}

#[cfg(test)]
mod tests;
