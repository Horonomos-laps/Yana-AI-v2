//! Issuing leases.

use super::scope::EXACT_PREFIX;
use super::HUMAN_GRANT_SUBJECT_PREFIX;
use super::{is_human_grant_subject, is_never_leased, Lease, LeaseStore};
use crate::capability::command::tokenize_command;
use anyhow::{bail, Context, Result};
use chrono::{DateTime, TimeDelta, Utc};
use uuid::Uuid;

/// Longest command a person's grant may record. Anything longer is almost certainly pasted text,
/// not something to approve once and remember.
pub const MAX_EXACT_COMMAND_CHARS: usize = 4096;

#[derive(Debug, Clone, Default)]
pub struct GrantRequest {
    pub subject: String,
    pub capability: String,
    pub allow: Vec<String>,
    pub deny: Vec<String>,
    pub issued_by: String,
    pub expires_in_minutes: u64,
    pub invocation_budget: Option<u32>,
    pub parent_lease_id: Option<String>,
}

impl LeaseStore {
    /// The general entry point (delegation, command line). Refuses the reserved `human-grant:`
    /// subjects: those mean "a person said yes", and only [`Self::grant_exact`] issues them.
    pub fn grant(&self, request: GrantRequest) -> Result<Lease> {
        if is_human_grant_subject(&request.subject) {
            bail!("subjects starting with '{HUMAN_GRANT_SUBJECT_PREFIX}' are reserved for answers a person gave");
        }
        self.grant_checked(request)
    }

    /// Grants one command, token for token: what a person's "allow for this session" answer
    /// needs. A refused command leaves nothing behind.
    pub fn grant_exact(
        &self,
        subject: &str,
        capability: &str,
        command: &str,
        issued_by: &str,
        expires_in_minutes: u64,
    ) -> Result<Lease> {
        if !is_human_grant_subject(subject) {
            bail!("an exact grant is issued to a '{HUMAN_GRANT_SUBJECT_PREFIX}' subject only");
        }
        let command = command.trim();
        check_exact_command(command)?;
        self.grant_checked(GrantRequest {
            subject: subject.into(),
            capability: capability.into(),
            allow: vec![format!("{EXACT_PREFIX}{command}")],
            issued_by: issued_by.into(),
            expires_in_minutes,
            ..GrantRequest::default()
        })
    }

    /// A live grant that `grant_exact` already issued for this very command, so answering the same
    /// question twice does not pile up copies. An unreadable store counts as "none": the caller
    /// then tries to grant, which fails on the same error.
    pub fn find_live_exact(&self, subject: &str, capability: &str, command: &str) -> Option<Lease> {
        let entry = format!("{EXACT_PREFIX}{}", command.trim());
        let now = Utc::now();
        self.list().ok()?.into_iter().find(|lease| {
            lease.subject == subject
                && lease.capability == capability
                && lease.is_live(now)
                && lease.allow == [entry.as_str()]
                && lease.deny.is_empty()
                && lease.parent_lease_id.is_none()
        })
    }

    fn grant_checked(&self, request: GrantRequest) -> Result<Lease> {
        check_request(&request)?;
        self.update(|leases| {
            // An early, readable refusal. The rule that a child never exceeds its parent is
            // enforced at every use, by walking the chain in `try_consume_matching`.
            if let Some(parent) = &request.parent_lease_id {
                if !leases.iter().any(|lease| &lease.id == parent) {
                    bail!("parent lease '{parent}' does not exist");
                }
            }
            let now = Utc::now();
            let lease = Lease {
                id: unused_id(leases),
                subject: request.subject,
                capability: request.capability,
                repo_root: self.root().to_path_buf(),
                allow: request.allow,
                deny: request.deny,
                issued_by: request.issued_by,
                issued_at: now,
                expires_at: expiry(now, request.expires_in_minutes)?,
                invocation_budget: request.invocation_budget,
                remaining: request.invocation_budget,
                revoked: false,
                parent_lease_id: request.parent_lease_id,
            };
            leases.push(lease.clone());
            Ok((lease, true))
        })
    }
}

fn check_exact_command(command: &str) -> Result<()> {
    if command.is_empty() {
        bail!("an exact grant needs a command");
    }
    if command.chars().count() > MAX_EXACT_COMMAND_CHARS {
        bail!("an exact grant is limited to {MAX_EXACT_COMMAND_CHARS} characters");
    }
    if command.chars().any(char::is_control) {
        bail!("an exact grant cannot hold control characters");
    }
    if tokenize_command(command).is_err() {
        bail!("an exact grant command could not be parsed");
    }
    Ok(())
}

fn check_request(request: &GrantRequest) -> Result<()> {
    let capability = request.capability.trim();
    if request.subject.trim().is_empty() {
        bail!("lease subject must not be empty");
    }
    if request.subject.trim() == "*" {
        bail!("lease subject must name one agent; wildcard '*' is not allowed");
    }
    if capability.is_empty() {
        bail!("lease capability must not be empty");
    }
    if is_never_leased(capability) {
        bail!("'{capability}' cannot be leased: every call needs a person's approval");
    }
    for entry in request.allow.iter().chain(&request.deny) {
        let command = entry.strip_prefix(EXACT_PREFIX).unwrap_or(entry);
        tokenize_command(command)
            .with_context(|| format!("lease scope entry '{entry}' could not be parsed"))?;
    }
    // Only `allow` has exact entries; in `deny` the marker would make the entry match nothing.
    if request.deny.iter().any(|e| e.starts_with(EXACT_PREFIX)) {
        bail!("a deny entry cannot start with '{EXACT_PREFIX}'");
    }
    Ok(())
}

fn expiry(now: DateTime<Utc>, minutes: u64) -> Result<DateTime<Utc>> {
    i64::try_from(minutes)
        .ok()
        .and_then(TimeDelta::try_minutes)
        .and_then(|duration| now.checked_add_signed(duration))
        .context("the lease duration is too long")
}

/// Short ids can collide, and two leases sharing one could not be told apart when delegating.
fn unused_id(leases: &[Lease]) -> String {
    loop {
        let id = Uuid::new_v4().simple().to_string()[..8].to_string();
        if !leases.iter().any(|lease| lease.id == id) {
            return id;
        }
    }
}
