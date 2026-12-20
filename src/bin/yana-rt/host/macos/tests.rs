use super::super::capabilities::Support;
use super::*;

fn sample_gpu(vendor: &str, source: &str, status: &str) -> GpuSnapshot {
    GpuSnapshot {
        name: "Test GPU".into(),
        vendor: Some(vendor.into()),
        utilization_percent: None,
        memory_total_bytes: Some(16 * 1024u64.pow(3)),
        memory_used_bytes: None,
        source: source.into(),
        status: status.into(),
    }
}

#[test]
fn real_system_profiler_apple_vendor_string_is_recognized() {
    let info = classify_gpu(sample_gpu(
        "sppci_vendor_Apple",
        "system_profiler",
        "inventory-only",
    ));
    assert_eq!(info.vendor.as_deref(), Some("Apple"));
    assert_eq!(info.memory_model, MemoryModelKind::Unified);
    assert_eq!(info.backend.as_deref(), Some("metal"));
    assert_eq!(info.dedicated_memory_bytes, None);
    assert_eq!(info.telemetry, Support::Unsupported);
}

#[test]
fn nvidia_via_smi_is_dedicated_cuda_and_has_live_telemetry() {
    let info = classify_gpu(sample_gpu("NVIDIA", "nvidia-smi", "ready"));
    assert_eq!(info.memory_model, MemoryModelKind::Dedicated);
    assert_eq!(info.backend.as_deref(), Some("cuda"));
    assert_eq!(info.dedicated_memory_bytes, Some(16 * 1024u64.pow(3)));
    assert_eq!(info.telemetry, Support::Supported);
}

#[test]
fn unrecognized_vendor_stays_unknown() {
    let info = classify_gpu(sample_gpu(
        "Intel(R) UHD",
        "system_profiler",
        "inventory-only",
    ));
    assert_eq!(info.memory_model, MemoryModelKind::Unknown);
    assert_eq!(info.backend, None);
    assert_eq!(info.dedicated_memory_bytes, None);
}

#[test]
fn parses_gpu_inventory_without_fake_usage() {
    let gpus = parse_macos_gpus(
        r#"{"SPDisplaysDataType":[{"sppci_model":"Apple M4","spdisplays_vendor":"Apple","spdisplays_vram":"16 GB"}]}"#,
    );
    assert_eq!(gpus.len(), 1);
    assert_eq!(gpus[0].memory_total_bytes, Some(16 * 1024u64.pow(3)));
    assert_eq!(gpus[0].utilization_percent, None);
}

#[test]
fn sysctl_number_handles_empty_long_and_odd_input() {
    assert_eq!(parse_number::<usize>(" 8\r\n"), Some(8));
    assert_eq!(parse_number::<u64>("17179869184\n"), Some(17_179_869_184));
    for input in ["", &"9".repeat(131_072), "１２\0⚙"] {
        assert_eq!(parse_number::<usize>(input), None);
        assert_eq!(parse_number::<u64>(input), None);
    }
}

#[test]
fn sysctl_vendor_handles_empty_long_and_odd_input() {
    let name = "Apple".repeat(32_768);
    assert_eq!(parse_vendor(""), None);
    assert_eq!(parse_vendor(&format!(" {name}\r\n")), Some(name));
    assert_eq!(parse_vendor(" 顯示\0⚙\r\n"), Some("顯示\0⚙".into()));
}

#[test]
fn gpu_inventory_handles_empty_long_and_odd_input() {
    let name = "GPU".repeat(32_768);
    let input = serde_json::json!({"SPDisplaysDataType": [{"sppci_model": name}]}).to_string();
    assert!(parse_macos_gpus("").is_empty());
    assert_eq!(parse_macos_gpus(&input)[0].name, name);
    assert!(parse_macos_gpus("{\0顯示").is_empty());
    let gpus = parse_macos_gpus(
        r#"{"SPDisplaysDataType":[{"sppci_model":"顯示\u0000⚙","spdisplays_vram":"∞ GB"}]}"#,
    );
    assert_eq!(gpus[0].name, "顯示\0⚙");
    assert_eq!(gpus[0].memory_total_bytes, None);
}

#[test]
fn human_bytes_handles_empty_long_and_odd_input() {
    assert_eq!(parse_human_bytes("1.5 mb"), Some(1_572_864));
    assert_eq!(parse_human_bytes(""), None);
    assert_eq!(
        parse_human_bytes(&format!("1 {}", "X".repeat(131_072))),
        None
    );
    assert_eq!(parse_human_bytes("2 ＧＢ\0"), None);
}
