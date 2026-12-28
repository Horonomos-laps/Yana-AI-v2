//! Spending a lease, and saying why none matched.

use super::scope::{deny_entry_matches, lease_scope_allows};
use super::{is_never_leased, Lease, LeaseStore};
use anyhow::Result;
use chrono::{DateTime, Utc};
use std::path::Path;

/// Delegation depth walked before refusing. Generous for a coordinator and its helpers, and it
/// ends a cycle that someone wrote into the file by hand.
const MAX_DELEGATION_CHAIN_DEPTH: usize = 8;

impl LeaseStore {
    /// Finds a lease that is valid right now, spends one use of it and of every lease it was
    /// delegated from, and returns its id. `None` means the caller must ask a person.
    ///
    /// A delegated lease never exceeds its parent: every ancestor must itself still be live and
    /// allow this command. That holds for any `allow` list a child was given, and revoking a
    /// parent cuts off its children with no extra step.
    pub fn try_consume_matching(
        &self,
        subject: &str,
        capability: &str,
        repo_root: &Path,
        command_text: Option<&str>,
    ) -> Result<Option<String>> {
        // Also refused here, so a lease written into the file by hand never matches.
        if is_never_leased(capability) {
            return Ok(None);
        }
        // A scoped lease says which commands; a call whose command cannot be read matches none.
        if capability == "command.execute" && command_text.is_none() {
            return Ok(None);
        }
        self.update(|leases| {
            let now = Utc::now();
            let leaf = leases.iter().position(|lease| {
                is_for(lease, subject, capability, repo_root)
                    && lease.is_live(now)
                    && lease_scope_allows(lease, command_text)
            });
            let chain = leaf.and_then(|leaf| valid_chain(leases, leaf, command_text, now));
            let Some(chain) = chain else {
                return Ok((None, false));
            };
            for &index in &chain {
                if let Some(remaining) = leases[index].remaining.as_mut() {
                    *remaining = remaining.saturating_sub(1);
                }
            }
            Ok((Some(leases[chain[0]].id.clone()), true))
        })
    }

    /// The first reason `try_consume_matching` found no lease, from the broadest cause to the
    /// narrowest, so a refusal can say which rule refused it. Reads only; an unreadable store
    /// gives `None`.
    pub fn explain_miss(
        &self,
        subject: &str,
        capability: &str,
        repo_root: &Path,
        command_text: Option<&str>,
    ) -> Option<String> {
        if is_never_leased(capability) {
            return Some(format!("'{capability}' cannot be leased"));
        }
        let leases = self.list().ok()?;
        let now = Utc::now();
        let mut left: Vec<&Lease> = leases
            .iter()
            .filter(|lease| is_for(lease, subject, capability, repo_root))
            .collect();
        if left.is_empty() {
            return Some(format!(
                "no lease granted to '{subject}' for '{capability}'"
            ));
        }
        left.retain(|lease| !lease.revoked);
        if left.is_empty() {
            return Some("every matching lease is revoked".into());
        }
        left.retain(|lease| lease.expires_at > now);
        if left.is_empty() {
            return Some("every matching lease has expired".into());
        }
        left.retain(|lease| lease.has_budget());
        if left.is_empty() {
            return Some("invocation budget exhausted".into());
        }
        Some(scope_miss(&left, capability, command_text))
    }
}

fn is_for(lease: &Lease, subject: &str, capability: &str, repo_root: &Path) -> bool {
    lease.subject == subject && lease.capability == capability && lease.repo_root == repo_root
}

fn scope_miss(live: &[&Lease], capability: &str, command_text: Option<&str>) -> String {
    let Some(text) = command_text else {
        return if capability == "command.execute" {
            "the command could not be read".into()
        } else {
            BROKEN_CHAIN.into()
        };
    };
    if live
        .iter()
        .any(|lease| lease_scope_allows(lease, command_text))
    {
        return BROKEN_CHAIN.into();
    }
    let denied = live
        .iter()
        .flat_map(|lease| &lease.deny)
        .find(|entry| deny_entry_matches(entry, text));
    match denied {
        Some(entry) => format!("command is on the lease deny list ('{entry}')"),
        None => "command is outside the lease scope".into(),
    }
}

const BROKEN_CHAIN: &str = "a parent lease in the delegation chain no longer permits this call";

/// The leaf and every ancestor, or `None` when any link is not valid for this call, is missing,
/// is ambiguous (two leases with the parent's id), or the chain does not end.
fn valid_chain(
    leases: &[Lease],
    leaf: usize,
    command_text: Option<&str>,
    now: DateTime<Utc>,
) -> Option<Vec<usize>> {
    let mut chain = vec![leaf];
    let mut current = &leases[leaf];
    while let Some(parent_id) = &current.parent_lease_id {
        if chain.len() >= MAX_DELEGATION_CHAIN_DEPTH {
            return None;
        }
        let mut matching = (0..leases.len()).filter(|&index| &leases[index].id == parent_id);
        let index = matching.next()?;
        let parent = &leases[index];
        let valid = matching.next().is_none()
            && parent.is_live(now)
            && lease_scope_allows(parent, command_text);
        if !valid {
            return None;
        }
        chain.push(index);
        current = parent;
    }
    Some(chain)
}
