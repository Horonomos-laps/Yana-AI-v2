use super::{Lease, LeaseStore};
use anyhow::{Context, Result};
use chrono::Utc;
use clap::Subcommand;
use std::path::Path;

#[derive(Subcommand)]
pub(crate) enum LeaseAction {
    /// List every lease recorded for this project, with a computed status
    /// (active / expired / budget exhausted / revoked)
    List {
        #[arg(long)]
        json: bool,
    },
    /// Revoke a lease immediately by id — it stops matching on the very
    /// next authority check, no grace period
    Revoke {
        id: String,
        #[arg(long)]
        json: bool,
    },
}

impl LeaseAction {
    pub(crate) fn run(self) -> Result<()> {
        let root = std::env::current_dir().context("cannot resolve project root")?;
        match self {
            Self::List { json } => list(&root, json),
            Self::Revoke { id, json } => revoke(&root, &id, json),
        }
    }
}

fn append_leases(leases: &mut Vec<Lease>, store: Result<LeaseStore<'_>>, description: &str) {
    match store.and_then(|store| store.list()) {
        Ok(entries) => leases.extend(entries),
        Err(error) => eprintln!("[lease] could not read {description}: {error:#}"),
    }
}

fn list(root: &Path, json: bool) -> Result<()> {
    let mut leases = Vec::new();
    append_leases(
        &mut leases,
        Ok(LeaseStore::for_root(root)),
        "this folder's leases",
    );
    append_leases(
        &mut leases,
        LeaseStore::for_human_grants(root),
        "the answers a person remembered",
    );
    append_leases(
        &mut leases,
        LeaseStore::for_app_grants(root),
        "the grants given to the app",
    );
    if json {
        println!("{}", serde_json::to_string_pretty(&leases)?);
        return Ok(());
    }
    if leases.is_empty() {
        println!("No leases.");
        return Ok(());
    }
    let now = Utc::now();
    for lease in &leases {
        let status = if lease.revoked {
            "revoked"
        } else if lease.expires_at <= now {
            "expired"
        } else if lease.remaining == Some(0) {
            "budget exhausted"
        } else {
            "active"
        };
        println!(
            "#{}  {}  {} → {}  [{status}]",
            lease.id,
            lease.subject,
            lease.capability,
            lease.allow.join(", ")
        );
    }
    Ok(())
}

fn revoke(root: &Path, id: &str, json: bool) -> Result<()> {
    // Every store: a folder that plants the same id must not keep the person's own grant alive.
    let project = LeaseStore::for_root(root).revoke(id);
    let mut elsewhere = false;
    for store in [
        LeaseStore::for_human_grants(root),
        LeaseStore::for_app_grants(root),
    ] {
        let Ok(store) = store else { continue };
        if store.list()?.iter().any(|lease| lease.id == id) {
            store.revoke(id)?;
            elsewhere = true;
        }
    }
    if !elsewhere {
        project?;
    }
    if json {
        println!("{}", serde_json::json!({ "revoked": id }));
    } else {
        println!("Lease #{id} revoked.");
    }
    Ok(())
}
