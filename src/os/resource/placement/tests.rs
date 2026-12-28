use super::*;
use crate::os::platform::capabilities::Support;
use crate::os::platform::profile::{AcceleratorKind, MemoryModelKind};
use crate::os::resource::topology::AcceleratorTopology;

fn topology() -> ResourceTopology {
    ResourceTopology {
        schema_version: 1,
        os: "macos".into(),
        arch: "aarch64".into(),
        cpu_logical_cores: 10,
        cpu_physical_cores: Some(10),
        memory_total_bytes: Some(16 * 1024u64.pow(3)),
        memory_model: MemoryModelKind::Unified,
        accelerators: vec![AcceleratorTopology {
            name: "Apple M4".into(),
            kind: AcceleratorKind::Gpu,
            memory_model: MemoryModelKind::Unified,
            dedicated_memory_bytes: None,
            telemetry_available: false,
        }],
        process_containment: Support::Supported,
        accelerator_telemetry: Support::Unknown,
    }
}

fn pressure(overall: PressureLevel) -> ResourcePressure {
    ResourcePressure {
        schema_version: 1,
        captured_at: "2026-01-01T00:00:00Z".into(),
        cpu: overall,
        cpu_utilization_percent: None,
        memory: overall,
        memory_used_percent: None,
        accelerators: Vec::new(),
        overall,
    }
}

#[test]
fn plain_requirements_with_available_capacity_places() {
    let requirements = PlacementRequirements {
        cpu_cores: Some(4),
        ..Default::default()
    };
    let decision = place(
        &requirements,
        &topology(),
        &pressure(PressureLevel::Normal),
        &[],
    );
    assert_eq!(decision.verdict, PlacementVerdict::Place);
}

#[test]
fn insufficient_cpu_rejects_not_defers() {
    let requirements = PlacementRequirements {
        cpu_cores: Some(20),
        ..Default::default()
    };
    let decision = place(
        &requirements,
        &topology(),
        &pressure(PressureLevel::Normal),
        &[],
    );
    assert_eq!(decision.verdict, PlacementVerdict::Reject);
}

#[test]
fn requiring_isolation_on_an_unsupporting_host_rejects() {
    let mut host = topology();
    host.process_containment = Support::Unsupported;
    let requirements = PlacementRequirements {
        requires_isolation: true,
        ..Default::default()
    };
    let decision = place(&requirements, &host, &pressure(PressureLevel::Normal), &[]);
    assert_eq!(decision.verdict, PlacementVerdict::Reject);
}

#[test]
fn excess_pressure_defers_not_rejects() {
    let requirements = PlacementRequirements {
        max_pressure: Some(PressureLevel::Normal),
        ..Default::default()
    };
    let decision = place(
        &requirements,
        &topology(),
        &pressure(PressureLevel::Critical),
        &[],
    );
    assert_eq!(decision.verdict, PlacementVerdict::Defer);
}

#[test]
fn unknown_pressure_defers_rather_than_silently_placing_or_rejecting() {
    let requirements = PlacementRequirements {
        max_pressure: Some(PressureLevel::Normal),
        ..Default::default()
    };
    let decision = place(
        &requirements,
        &topology(),
        &pressure(PressureLevel::Unknown),
        &[],
    );
    assert_eq!(decision.verdict, PlacementVerdict::Defer);
}

#[test]
fn reject_outranks_defer_when_both_apply() {
    let requirements = PlacementRequirements {
        cpu_cores: Some(20),
        max_pressure: Some(PressureLevel::Normal),
        ..Default::default()
    };
    let decision = place(
        &requirements,
        &topology(),
        &pressure(PressureLevel::Critical),
        &[],
    );
    assert_eq!(decision.verdict, PlacementVerdict::Reject);
}

#[test]
fn accelerator_memory_floor_checks_dedicated_bytes() {
    let mut host = topology();
    host.accelerators[0].dedicated_memory_bytes = Some(8 * 1024u64.pow(3));
    let requirements = PlacementRequirements {
        requires_accelerator: true,
        accelerator_memory_bytes: Some(16 * 1024u64.pow(3)),
        ..Default::default()
    };
    let decision = place(&requirements, &host, &pressure(PressureLevel::Normal), &[]);
    assert_eq!(decision.verdict, PlacementVerdict::Reject);
}

#[test]
fn active_reservations_reduce_available_cpu() {
    let reservation = Reservation {
        id: "r1".into(),
        actor: "agent-1".into(),
        cpu_cores: Some(8),
        memory_bytes: None,
        accelerator_name: None,
        created_at: "2026-01-01T00:00:00Z".into(),
        expires_at: None,
        reason: "test".into(),
    };
    let requirements = PlacementRequirements {
        cpu_cores: Some(4),
        ..Default::default()
    };
    let decision = place(
        &requirements,
        &topology(),
        &pressure(PressureLevel::Normal),
        &[reservation],
    );
    assert_eq!(decision.verdict, PlacementVerdict::Reject);
}
#[test]
fn unknown_memory_capacity_defers_when_memory_is_required() {
    let mut host = topology();
    host.memory_total_bytes = None;
    let requirements = PlacementRequirements {
        memory_bytes: Some(1),
        ..Default::default()
    };
    assert_eq!(
        place(&requirements, &host, &pressure(PressureLevel::Normal), &[]).verdict,
        PlacementVerdict::Defer
    );
}

#[test]
fn a_memory_floor_alone_requires_an_accelerator_with_known_dedicated_bytes() {
    let requirements = PlacementRequirements {
        accelerator_memory_bytes: Some(1),
        ..Default::default()
    };
    assert_eq!(
        place(
            &requirements,
            &topology(),
            &pressure(PressureLevel::Normal),
            &[]
        )
        .verdict,
        PlacementVerdict::Reject
    );
}

#[test]
fn a_reserved_accelerator_defers_placement() {
    let reservation = Reservation {
        id: "r1".into(),
        actor: "agent-1".into(),
        cpu_cores: None,
        memory_bytes: None,
        accelerator_name: Some("Apple M4".into()),
        created_at: "2026-01-01T00:00:00Z".into(),
        expires_at: None,
        reason: "test".into(),
    };
    let requirements = PlacementRequirements {
        requires_accelerator: true,
        ..Default::default()
    };
    assert_eq!(
        place(
            &requirements,
            &topology(),
            &pressure(PressureLevel::Normal),
            &[reservation]
        )
        .verdict,
        PlacementVerdict::Defer
    );
}

#[test]
fn unknown_isolation_support_rejects_a_required_sandbox() {
    let mut host = topology();
    host.process_containment = Support::Unknown;
    let requirements = PlacementRequirements {
        requires_isolation: true,
        ..Default::default()
    };
    assert_eq!(
        place(&requirements, &host, &pressure(PressureLevel::Normal), &[]).verdict,
        PlacementVerdict::Reject
    );
}
