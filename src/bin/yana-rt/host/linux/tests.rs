use super::*;

#[test]
fn counts_unique_physical_core_pairs_and_collapses_hyperthreads() {
    let cpuinfo = "processor\t: 0\nphysical id\t: 0\ncore id\t: 0\n\n\
processor\t: 1\nphysical id\t: 0\ncore id\t: 1\n\n\
processor\t: 2\nphysical id\t: 0\ncore id\t: 0\n\n\
processor\t: 3\nphysical id\t: 0\ncore id\t: 1\n";
    assert_eq!(parse_physical_cores(cpuinfo), Some(2));
}

#[test]
fn missing_physical_or_core_id_fields_stay_none() {
    assert_eq!(
        parse_physical_cores("processor\t: 0\nmodel name\t: ARM\n"),
        None
    );
}

#[test]
fn vendor_prefers_vendor_id_falls_back_to_model_name() {
    assert_eq!(
        parse_vendor("processor\t: 0\nvendor_id\t: GenuineIntel\nmodel name: CPU\n"),
        Some("GenuineIntel".into())
    );
    assert_eq!(
        parse_vendor("processor\t: 0\nmodel name\t: ARM Cortex-A72\n"),
        Some("ARM Cortex-A72".into())
    );
}

#[test]
fn parses_linux_memory() {
    assert_eq!(
        parse_proc_meminfo("MemTotal: 1000 kB\nMemAvailable: 250 kB\n"),
        Some((1_024_000, 256_000))
    );
    assert_eq!(parse_proc_meminfo("MemTotal: 1000 kB\n"), None);
}

#[test]
fn physical_cores_handle_empty_long_and_odd_input() {
    let long_id = "socket".repeat(32_768);
    assert_eq!(parse_physical_cores(""), None);
    assert_eq!(
        parse_physical_cores(&format!("physical id: {long_id}\ncore id: 0")),
        Some(1)
    );
    assert_eq!(
        parse_physical_cores("physical id: ⚙\0\r\ncore id: ∞"),
        Some(1)
    );
}

#[test]
fn vendor_handles_empty_long_and_odd_input() {
    let name = "processor".repeat(16_384);
    assert_eq!(parse_vendor(""), None);
    assert_eq!(parse_vendor(&format!("model name: {name}\n")), Some(name));
    assert_eq!(
        parse_vendor("vendor_id: \nmodel name: 顯示\0⚙\r\n"),
        Some("顯示\0⚙".into())
    );
}

#[test]
fn memory_handles_empty_long_and_odd_input() {
    let digits = "9".repeat(131_072);
    assert_eq!(parse_proc_meminfo(""), None);
    assert_eq!(
        parse_proc_meminfo(&format!("MemTotal: {digits} kB\nMemAvailable: 250 kB")),
        None
    );
    assert_eq!(
        parse_proc_meminfo("MemTotal: 1000 kB\r\nMemAvailable: ∞\0 kB"),
        None
    );
    assert_eq!(
        parse_proc_meminfo(&format!("MemTotal: {} kB\nMemAvailable: 1 kB", u64::MAX)),
        None
    );
}

#[test]
fn pci_vendor_handles_empty_long_and_odd_input() {
    assert_eq!(pci_vendor("0x10de"), "NVIDIA");
    assert_eq!(pci_vendor("0x1002"), "AMD");
    assert_eq!(pci_vendor("0x8086"), "Intel");
    assert_eq!(pci_vendor(""), "Unknown");
    assert_eq!(pci_vendor(&"9".repeat(131_072)), "Unknown");
    assert_eq!(pci_vendor("0x顯示\0"), "Unknown");
}
