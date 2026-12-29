use super::*;

fn sample_profile() -> HostProfile {
    HostProfile {
        schema_version: 1,
        os: "macos".into(),
        arch: "aarch64".into(),
        cpu: CpuProfile {
            logical_cores: 10,
            physical_cores: None,
            vendor: Some("Apple".into()),
        },
        memory: MemoryProfile {
            total_bytes: Some(16 * 1024u64.pow(3)),
            model: MemoryModelKind::Unified,
        },
        accelerators: vec![AcceleratorInfo {
            kind: AcceleratorKind::Gpu,
            vendor: Some("Apple".into()),
            name: "Apple M-series GPU".into(),
            backend: Some("metal".into()),
            memory_model: MemoryModelKind::Unified,
            dedicated_memory_bytes: None,
            telemetry: Support::Unknown,
        }],
        capabilities: PlatformCapabilities {
            native_service_manager: Support::Supported,
            ..PlatformCapabilities::default()
        },
    }
}

#[test]
fn unified_memory_accelerator_has_no_dedicated_bytes_by_construction() {
    let profile = sample_profile();
    assert_eq!(
        profile.accelerators[0].memory_model,
        MemoryModelKind::Unified
    );
    assert_eq!(profile.accelerators[0].dedicated_memory_bytes, None);
}

#[test]
fn profile_round_trips_through_json_without_losing_unknown_states() {
    let text = serde_json::to_string_pretty(&sample_profile()).unwrap();
    let profile: HostProfile = serde_json::from_str(&text).unwrap();
    assert_eq!(profile.accelerators[0].telemetry, Support::Unknown);
    assert_eq!(profile.capabilities.secure_secret_storage, Support::Unknown);
    assert_eq!(profile.memory.model, MemoryModelKind::Unified);
}

#[test]
fn unavailable_cpu_topology_stays_none() {
    assert_eq!(sample_profile().cpu.physical_cores, None);
}

#[test]
fn json_matches_legacy_field_order_and_includes_all_nulls() {
    let mut profile = sample_profile();
    profile.cpu.vendor = None;
    profile.memory.total_bytes = None;
    profile.memory.model = MemoryModelKind::Unknown;
    profile.accelerators[0].vendor = None;
    profile.accelerators[0].name = "Generic GPU".into();
    profile.accelerators[0].backend = None;
    profile.accelerators[0].memory_model = MemoryModelKind::Unknown;
    profile.accelerators[0].telemetry = Support::Unsupported;

    let mut output = Vec::new();
    profile.write(true, &mut output).unwrap();
    assert_eq!(
        output,
        include_bytes!("../../../../../tests/fixtures/host-status.json")
    );
}

#[test]
fn text_matches_legacy_labels_and_values() {
    let mut profile = sample_profile();
    profile.cpu.physical_cores = Some(8);
    let mut output = Vec::new();
    profile.write(false, &mut output).unwrap();
    assert_eq!(
        String::from_utf8(output).unwrap(),
        [
            "Yana host profile — macos on aarch64",
            "  CPU           10 logical / 8 physical · Apple",
            "  Memory        16.0 GiB · Unified",
            "  Accelerator   Apple M-series GPU · Gpu · Unified memory · telemetry Unknown",
            "  Capabilities",
            "    native service manager   Supported",
            "    filesystem events        Unknown",
            "    secure secret storage    Unknown",
            "    process containment      Unknown",
            "    native notifications     Unknown",
            "    accelerator telemetry    Unknown",
            "",
        ]
        .join("\n")
    );
}
