use std::collections::BTreeSet;

#[cfg(target_os = "linux")]
use super::{
    capabilities::{PlatformCapabilities, Support},
    gpu::GpuSnapshot,
    logical_cores,
    probe::nvidia_gpus,
    profile::{AcceleratorInfo, CpuProfile, MemoryModelKind, MemoryProfile},
    program::Probe,
};
#[cfg(target_os = "linux")]
use std::{fs, path::Path, time::Instant};

#[cfg(target_os = "linux")]
pub(super) fn cpu_profile(_deadline: Instant) -> CpuProfile {
    let logical_cores = logical_cores();
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").ok();
    let physical_cores = cpuinfo.as_deref().and_then(parse_physical_cores);
    let vendor = cpuinfo.as_deref().and_then(parse_vendor);
    CpuProfile {
        logical_cores,
        physical_cores,
        vendor,
    }
}

fn parse_physical_cores(text: &str) -> Option<usize> {
    let mut pairs = BTreeSet::new();
    let mut physical_id = None;
    let mut core_id = None;
    let field = |line: &str, key: &str| {
        line.strip_prefix(key)
            .and_then(|rest| rest.split(':').nth(1))
            .map(|value| value.trim().to_string())
    };
    for line in text.lines() {
        if let Some(value) = field(line, "physical id") {
            physical_id = Some(value);
        } else if let Some(value) = field(line, "core id") {
            core_id = Some(value);
        } else if line.trim().is_empty() {
            if let (Some(p), Some(c)) = (physical_id.take(), core_id.take()) {
                pairs.insert((p, c));
            }
        }
    }
    if let (Some(p), Some(c)) = (physical_id, core_id) {
        pairs.insert((p, c));
    }
    (!pairs.is_empty()).then_some(pairs.len())
}

fn parse_vendor(text: &str) -> Option<String> {
    let value = |key: &str| {
        text.lines()
            .find(|line| line.starts_with(key))?
            .split(':')
            .nth(1)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    value("vendor_id").or_else(|| value("model name"))
}

#[cfg(target_os = "linux")]
pub(super) fn memory_profile(_deadline: Instant) -> MemoryProfile {
    let total_bytes = memory_stats().map(|(total, _)| total);
    MemoryProfile {
        total_bytes,
        model: MemoryModelKind::Unknown,
    }
}

#[cfg(target_os = "linux")]
pub(in crate::os) fn memory_stats() -> Option<(u64, u64)> {
    parse_proc_meminfo(&fs::read_to_string("/proc/meminfo").ok()?)
}

fn parse_proc_meminfo(text: &str) -> Option<(u64, u64)> {
    let value = |key: &str| {
        text.lines()
            .find(|line| line.starts_with(key))?
            .split_whitespace()
            .nth(1)?
            .parse::<u64>()
            .ok()?
            .checked_mul(1024)
    };
    Some((value("MemTotal:")?, value("MemAvailable:")?))
}

#[cfg(target_os = "linux")]
pub(super) fn accelerator_info(deadline: Instant, probe: Probe<'_>) -> Vec<AcceleratorInfo> {
    accelerator_gpus(deadline, probe)
        .into_iter()
        .map(AcceleratorInfo::from)
        .collect()
}

#[cfg(target_os = "linux")]
pub(in crate::os) fn accelerator_gpus(deadline: Instant, probe: Probe<'_>) -> Vec<GpuSnapshot> {
    nvidia_gpus(deadline, probe).unwrap_or_else(platform_gpus)
}

#[cfg(target_os = "linux")]
fn platform_gpus() -> Vec<GpuSnapshot> {
    let mut gpus = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return gpus;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let vendor = fs::read_to_string(entry.path().join("device/vendor"))
            .ok()
            .map(|v| pci_vendor(v.trim()).into());
        let device = fs::read_to_string(entry.path().join("device/device"))
            .ok()
            .map(|v| v.trim().to_string())
            .unwrap_or_else(|| "unknown".into());
        gpus.push(GpuSnapshot {
            name: format!("{name} ({device})"),
            vendor,
            utilization_percent: None,
            memory_total_bytes: None,
            memory_used_bytes: None,
            source: "sysfs-drm".into(),
            status: "inventory-only".into(),
        });
    }
    gpus
}

fn pci_vendor(id: &str) -> &'static str {
    match id.trim_start_matches("0x") {
        "10de" => "NVIDIA",
        "1002" => "AMD",
        "8086" => "Intel",
        _ => "Unknown",
    }
}

#[cfg(target_os = "linux")]
pub(super) fn capabilities() -> PlatformCapabilities {
    let systemd_is_init = Path::new("/run/systemd/system").is_dir();
    PlatformCapabilities {
        native_service_manager: if systemd_is_init {
            Support::Supported
        } else {
            Support::Unsupported
        },
        ..PlatformCapabilities::default()
    }
}

#[cfg(test)]
mod tests;
