//! Provider identity, circuit state and persisted usage history.

use super::circuit_breaker::{CircuitBreaker, ProviderHealthState};
use super::provider::{ChatProvider, ProviderId, RuntimeKind};
use super::runtime::{identity, LocalRuntimeKind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

mod stats;
pub use stats::{load_stats, save_stats};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct ProviderQuota {
    pub rpm_limit: Option<u32>,
    pub rpm_used: u32,
    pub quota_remaining: Option<f64>,
    pub cost_usd_total: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct ProviderStats {
    pub total_calls: u64,
    pub total_failures: u64,
    pub last_success_ts: Option<String>,
    pub last_failure_ts: Option<String>,
    #[serde(deserialize_with = "stats::object")]
    pub quota: ProviderQuota,
}

/// Session circuit state and a snapshot of usage history. The owner supplies
/// the circuit and decides when to save updated stats.
pub struct Provider {
    pub id: ProviderId,
    pub runtime_kind: RuntimeKind,
    pub local_runtime: Option<LocalRuntimeKind>,
    pub circuit: CircuitBreaker,
    pub stats: ProviderStats,
}

impl Provider {
    pub fn new(provider: &dyn ChatProvider, circuit: CircuitBreaker) -> Self {
        let (id, runtime_kind, local_runtime) = identity(provider);
        Self {
            id,
            runtime_kind,
            local_runtime,
            circuit,
            stats: ProviderStats::default(),
        }
    }

    pub fn with_stats(mut self, stats: ProviderStats) -> Self {
        self.stats = stats;
        self
    }

    pub fn health_state(&self) -> ProviderHealthState {
        self.circuit.health_state()
    }
}

/// Keep history for the supplied provider IDs, default new entries and drop
/// obsolete ones. Supply canonical IDs from the configured catalog.
pub fn rebuild_stats(
    catalog_names: &[&str],
    mut persisted: HashMap<String, ProviderStats>,
) -> HashMap<String, ProviderStats> {
    let mut rebuilt = HashMap::with_capacity(catalog_names.len());
    for &name in catalog_names {
        if !rebuilt.contains_key(name) {
            rebuilt.insert(name.to_string(), persisted.remove(name).unwrap_or_default());
        }
    }
    rebuilt
}

#[cfg(test)]
mod tests;
