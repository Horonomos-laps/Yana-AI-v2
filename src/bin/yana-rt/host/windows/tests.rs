use super::super::{
    capabilities::Support,
    profile::{AcceleratorInfo, MemoryModelKind},
};
use super::*;

#[test]
fn cpu_fields_handle_empty_long_and_odd_input() {
    let cpu = parse_cpu_profile(r#"{"cores":8,"name":"  Example CPU  "}"#, 16);
    assert_eq!(cpu.logical_cores, 16);
    assert_eq!(cpu.physical_cores, Some(8));
    assert_eq!(cpu.vendor.as_deref(), Some("Example CPU"));
    let cpu = parse_cpu_profile("", 16);
    assert_eq!(cpu.logical_cores, 16);
    assert_eq!(cpu.physical_cores, None);
    assert_eq!(cpu.vendor, None);
    let name = "cpu".repeat(32_768);
    let input = serde_json::json!({"cores": 8, "name": name}).to_string();
    assert_eq!(parse_cpu_profile(&input, 16).vendor, Some(name));
    let cpu = parse_cpu_profile(r#"{"cores":"∞","name":" 顯示\u0000⚙ "}"#, 16);
    assert_eq!(cpu.physical_cores, None);
    assert_eq!(cpu.vendor.as_deref(), Some("顯示\0⚙"));
}

#[test]
fn memory_total_handles_empty_long_and_odd_input() {
    assert_eq!(parse_memory_total(r#"{"total":1024}"#), Some(1024));
    assert_eq!(parse_memory_total(""), None);
    assert_eq!(
        parse_memory_total(&format!(r#"{{"total":{}}}"#, "9".repeat(131_072))),
        None
    );
    assert_eq!(parse_memory_total(r#"{"total":"∞\u0000"}"#), None);
}

#[test]
fn video_controller_expects_an_array_and_reports_inventory_only() {
    assert!(parse_windows_gpus(r#"{"Name":"One GPU","AdapterRAM":4096}"#).is_empty());
    let mut gpus = parse_windows_gpus(
        r#"[{"Name":"One GPU","AdapterRAM":4096,"AdapterCompatibility":"Example"},{"AdapterRAM":10}]"#,
    );
    assert_eq!(gpus.len(), 1);
    assert_eq!(gpus[0].memory_total_bytes, Some(4096));
    let info = AcceleratorInfo::from(gpus.pop().unwrap());
    assert_eq!(info.vendor.as_deref(), Some("Example"));
    assert_eq!(info.memory_model, MemoryModelKind::Unknown);
    assert_eq!(info.dedicated_memory_bytes, None);
    assert_eq!(info.telemetry, Support::Unsupported);
}

#[test]
fn video_controller_handles_empty_long_and_odd_input() {
    let name = "GPU".repeat(32_768);
    let input = serde_json::json!([{"Name": name}]).to_string();
    assert!(parse_windows_gpus("").is_empty());
    assert_eq!(parse_windows_gpus(&input)[0].name, name);
    assert!(parse_windows_gpus("[\0顯示").is_empty());
    let gpus = parse_windows_gpus(r#"[{"Name":"顯示\u0000⚙","AdapterRAM":"∞"}]"#);
    assert_eq!(gpus[0].name, "顯示\0⚙");
    assert_eq!(gpus[0].memory_total_bytes, None);
}
