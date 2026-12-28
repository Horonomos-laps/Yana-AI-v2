//! Durable, bounded resource reservations for a project.

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::path::Path;
use uuid::Uuid;

use super::topology::ResourceTopology;

mod store;
use store::Store;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Reservation {
    pub id: String,
    pub actor: String,
    pub cpu_cores: Option<usize>,
    pub memory_bytes: Option<u64>,
    pub accelerator_name: Option<String>,
    pub created_at: String,
    /// `None` means the reservation lives until explicitly released, not
    /// that it never expires by accident — every caller must pass an
    /// explicit choice, there is no silent default lifetime.
    pub expires_at: Option<String>,
    pub reason: String,
}

fn is_active(reservation: &Reservation, now: DateTime<Utc>) -> Result<bool> {
    match reservation.expires_at.as_deref() {
        None => Ok(true),
        Some(text) => DateTime::parse_from_rfc3339(text)
            .map(|expiry| expiry > now)
            .with_context(|| format!("invalid expiry for reservation {}", reservation.id)),
    }
}

pub(super) fn reserved_totals(active: &[Reservation]) -> (usize, u64) {
    active.iter().fold((0usize, 0u64), |(cpu, memory), entry| {
        (
            cpu.saturating_add(entry.cpu_cores.unwrap_or(0)),
            memory.saturating_add(entry.memory_bytes.unwrap_or(0)),
        )
    })
}

#[derive(Debug, Clone)]
pub struct ReserveRequest {
    pub actor: String,
    pub cpu_cores: Option<usize>,
    pub memory_bytes: Option<u64>,
    pub accelerator_name: Option<String>,
    pub ttl_secs: Option<i64>,
    pub reason: String,
    pub allow_overcommit: bool,
}

fn reserve_against(
    active: &[Reservation],
    topology: &ResourceTopology,
    request: &ReserveRequest,
    now: DateTime<Utc>,
) -> Result<Reservation> {
    if request.actor.trim().is_empty() {
        bail!("reservation actor must not be empty");
    }
    if request.reason.trim().is_empty() {
        bail!("reservation reason must not be empty");
    }
    if request.cpu_cores.is_none()
        && request.memory_bytes.is_none()
        && request.accelerator_name.is_none()
    {
        bail!("reservation must request at least one dimension (cpu, memory, or accelerator)");
    }
    if request.cpu_cores == Some(0) || request.memory_bytes == Some(0) {
        bail!("requested CPU cores and memory bytes must be positive");
    }
    let (reserved_cpu, reserved_memory) = reserved_totals(active);
    if !request.allow_overcommit {
        if let Some(requested) = request.cpu_cores {
            if requested > topology.cpu_logical_cores.saturating_sub(reserved_cpu) {
                bail!("cpu reservation would overcommit: {reserved_cpu} reserved + {requested} requested > {} available", topology.cpu_logical_cores);
            }
        }
        if let Some(requested) = request.memory_bytes {
            let total = topology
                .memory_total_bytes
                .context("memory reservation requires a known capacity")?;
            if requested > total.saturating_sub(reserved_memory) {
                bail!("memory reservation would overcommit: {reserved_memory} reserved + {requested} requested > {total} available");
            }
        }
    }
    if let Some(name) = request.accelerator_name.as_deref() {
        if !topology
            .accelerators
            .iter()
            .any(|accelerator| accelerator.name == name)
        {
            bail!("accelerator '{name}' is not present in current host topology");
        }
        if !request.allow_overcommit
            && active
                .iter()
                .any(|entry| entry.accelerator_name.as_deref() == Some(name))
        {
            bail!("accelerator '{name}' is already reserved");
        }
    }
    let expires_at = request
        .ttl_secs
        .map(|secs| {
            if secs <= 0 {
                bail!("reservation TTL must be positive");
            }
            let ttl = Duration::try_seconds(secs).context("reservation TTL is out of range")?;
            let expiry = now
                .checked_add_signed(ttl)
                .context("reservation expiry is out of range")?;
            if !(0..=9999).contains(&chrono::Datelike::year(&expiry)) {
                bail!("reservation expiry is outside the RFC 3339 year range");
            }
            Ok(expiry.to_rfc3339())
        })
        .transpose()?;
    Ok(Reservation {
        id: Uuid::new_v4().to_string(),
        actor: request.actor.clone(),
        cpu_cores: request.cpu_cores,
        memory_bytes: request.memory_bytes,
        accelerator_name: request.accelerator_name.clone(),
        created_at: now.to_rfc3339(),
        expires_at,
        reason: request.reason.clone(),
    })
}

/// Persist a reservation against a fresh topology and clock reading.
pub fn reserve(root: &Path, request: ReserveRequest) -> Result<Reservation> {
    let topology = super::topology::collect()?;
    reserve_at(root, &topology, &request, Utc::now())
}

/// Reserve against caller-provided inventory and time.
pub fn reserve_at(
    root: &Path,
    topology: &ResourceTopology,
    request: &ReserveRequest,
    now: DateTime<Utc>,
) -> Result<Reservation> {
    let store = Store::open(root, true)?.context("reservation store directory missing")?;
    let _lock = store.lock()?;
    let mut active = active_entries(store.load()?, now)?;
    let reservation = reserve_against(&active, topology, request, now)?;
    active.push(reservation.clone());
    store.persist(&active)?;
    Ok(reservation)
}

pub fn release(root: &Path, id: &str) -> Result<()> {
    let store =
        Store::open(root, false)?.with_context(|| format!("no reservation with id {id}"))?;
    let _lock = store.lock()?;
    let mut entries = store.load()?;
    let before = entries.len();
    entries.retain(|reservation| reservation.id != id);
    if entries.len() == before {
        bail!("no reservation with id {id}");
    }
    store.persist(&entries)
}

/// Read active reservations without changing the store.
pub fn list(root: &Path) -> Result<Vec<Reservation>> {
    list_at(root, Utc::now())
}

pub fn list_at(root: &Path, now: DateTime<Utc>) -> Result<Vec<Reservation>> {
    let Some(store) = Store::open(root, false)? else {
        return Ok(Vec::new());
    };
    active_entries(store.load()?, now)
}

fn active_entries(entries: Vec<Reservation>, now: DateTime<Utc>) -> Result<Vec<Reservation>> {
    let mut active = Vec::new();
    for entry in entries {
        if is_active(&entry, now)? {
            active.push(entry);
        }
    }
    Ok(active)
}

#[cfg(test)]
mod tests;
