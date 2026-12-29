//! Deterministic preflight for a workload against available host resources.

use super::pressure::{PressureLevel, ResourcePressure};
use super::reservation::{reserved_totals, Reservation};
use super::topology::ResourceTopology;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlacementRequirements {
    pub cpu_cores: Option<usize>,
    pub memory_bytes: Option<u64>,
    pub requires_accelerator: bool,
    pub accelerator_memory_bytes: Option<u64>,
    pub requires_isolation: bool,
    /// The caller's tolerance for current host load. `None` means the
    /// caller does not care about pressure at all.
    pub max_pressure: Option<PressureLevel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementVerdict {
    /// All checked requirements are satisfied by present evidence.
    Place,
    /// A transient condition (pressure, momentary capacity) blocks
    /// placement now but might not later — worth retrying.
    Defer,
    /// A structural requirement cannot be met by this host at all —
    /// retrying will not help.
    Reject,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlacementDecision {
    pub verdict: PlacementVerdict,
    /// Every check performed, in order, whether it passed or failed —
    /// this is the "explainable" half of "deterministic explainable
    /// placement decision."
    pub reasons: Vec<String>,
}

pub fn place(
    requirements: &PlacementRequirements,
    topology: &ResourceTopology,
    pressure: &ResourcePressure,
    active_reservations: &[Reservation],
) -> PlacementDecision {
    let mut reasons = Vec::new();
    let mut verdict = PlacementVerdict::Place;

    check_isolation(requirements, topology, &mut reasons, &mut verdict);
    check_accelerator(
        requirements,
        topology,
        active_reservations,
        &mut reasons,
        &mut verdict,
    );
    let (reserved_cpu, reserved_memory) = reserved_totals(active_reservations);
    check_cpu(
        requirements,
        topology,
        reserved_cpu,
        &mut reasons,
        &mut verdict,
    );
    check_memory(
        requirements,
        topology,
        reserved_memory,
        &mut reasons,
        &mut verdict,
    );
    check_pressure(requirements, pressure, &mut reasons, &mut verdict);

    PlacementDecision { verdict, reasons }
}

fn escalate(current: &mut PlacementVerdict, to: PlacementVerdict) {
    // Reject always wins; Defer only overrides Place; Place never
    // downgrades an existing Defer/Reject.
    let rank = |v: PlacementVerdict| match v {
        PlacementVerdict::Place => 0,
        PlacementVerdict::Defer => 1,
        PlacementVerdict::Reject => 2,
    };
    if rank(to) > rank(*current) {
        *current = to;
    }
}

fn check_isolation(
    requirements: &PlacementRequirements,
    topology: &ResourceTopology,
    reasons: &mut Vec<String>,
    verdict: &mut PlacementVerdict,
) {
    if !requirements.requires_isolation {
        return;
    }
    if topology.process_containment.is_supported() {
        reasons.push("isolation: required and supported on this host".into());
    } else {
        reasons.push(format!(
            "isolation: required but process containment is {:?} on this host",
            topology.process_containment
        ));
        escalate(verdict, PlacementVerdict::Reject);
    }
}

fn check_accelerator(
    requirements: &PlacementRequirements,
    topology: &ResourceTopology,
    active_reservations: &[Reservation],
    reasons: &mut Vec<String>,
    verdict: &mut PlacementVerdict,
) {
    let floor = requirements.accelerator_memory_bytes;
    if !requirements.requires_accelerator && floor.is_none() {
        return;
    }
    let mut candidates = topology
        .accelerators
        .iter()
        .filter(|accelerator| {
            floor.is_none_or(|required| {
                accelerator
                    .dedicated_memory_bytes
                    .is_some_and(|bytes| bytes >= required)
            })
        })
        .peekable();
    if candidates.peek().is_none() {
        reasons.push("accelerator: no present accelerator meets the requirements".into());
        escalate(verdict, PlacementVerdict::Reject);
        return;
    }
    if let Some(candidate) = candidates.find(|accelerator| {
        !active_reservations
            .iter()
            .any(|entry| entry.accelerator_name.as_deref() == Some(&accelerator.name))
    }) {
        reasons.push(format!(
            "accelerator: '{}' meets the requirements and is available",
            candidate.name
        ));
    } else {
        reasons.push("accelerator: all matching accelerators are reserved".into());
        escalate(verdict, PlacementVerdict::Defer);
    }
}

fn check_cpu(
    requirements: &PlacementRequirements,
    topology: &ResourceTopology,
    reserved: usize,
    reasons: &mut Vec<String>,
    verdict: &mut PlacementVerdict,
) {
    let Some(requested) = requirements.cpu_cores else {
        return;
    };
    let available = topology.cpu_logical_cores.saturating_sub(reserved);
    if requested <= available {
        reasons.push(format!(
            "cpu: {requested} requested <= {available} available"
        ));
    } else {
        reasons.push(format!(
            "cpu: {requested} requested > {available} available ({reserved} already reserved of {})",
            topology.cpu_logical_cores
        ));
        escalate(verdict, PlacementVerdict::Reject);
    }
}

fn check_memory(
    requirements: &PlacementRequirements,
    topology: &ResourceTopology,
    reserved: u64,
    reasons: &mut Vec<String>,
    verdict: &mut PlacementVerdict,
) {
    let Some(requested) = requirements.memory_bytes else {
        return;
    };
    let Some(total) = topology.memory_total_bytes else {
        reasons.push("memory: capacity unknown, cannot verify requirement".into());
        escalate(verdict, PlacementVerdict::Defer);
        return;
    };
    let available = total.saturating_sub(reserved);
    if requested <= available {
        reasons.push(format!(
            "memory: {requested} bytes requested <= {available} bytes available"
        ));
    } else {
        reasons.push(format!(
            "memory: {requested} bytes requested > {available} bytes available"
        ));
        escalate(verdict, PlacementVerdict::Reject);
    }
}

fn check_pressure(
    requirements: &PlacementRequirements,
    pressure: &ResourcePressure,
    reasons: &mut Vec<String>,
    verdict: &mut PlacementVerdict,
) {
    let Some(tolerance) = requirements.max_pressure else {
        return;
    };
    if pressure.overall == PressureLevel::Unknown {
        // Cannot prove pressure is within tolerance, but absence of a
        // reading is not evidence of exceeding it either — Defer, not
        // Reject: this may resolve as soon as telemetry becomes available.
        reasons.push("pressure: unknown, cannot verify tolerance".into());
        escalate(verdict, PlacementVerdict::Defer);
        return;
    }
    if pressure.overall <= tolerance {
        reasons.push(format!(
            "pressure: {:?} within tolerance {:?}",
            pressure.overall, tolerance
        ));
    } else {
        reasons.push(format!(
            "pressure: {:?} exceeds tolerance {:?}",
            pressure.overall, tolerance
        ));
        escalate(verdict, PlacementVerdict::Defer);
    }
}

#[cfg(test)]
mod tests;
