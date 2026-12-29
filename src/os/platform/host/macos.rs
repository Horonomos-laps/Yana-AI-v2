use std::str::FromStr;
#[cfg(target_os = "macos")]
use std::time::Instant;

use serde_json::Value;

use super::gpu::GpuSnapshot;
use super::profile::{AcceleratorInfo, MemoryModelKind};
#[cfg(target_os = "macos")]
use super::program::{Probe, ProbeProgram};
#[cfg(target_os = "macos")]
use super::{
    capabilities::{PlatformCapabilities, Support},
    logical_cores,
    probe::nvidia_gpus,
    profile::{CpuProfile, MemoryProfile},
};

#[cfg(target_os = "macos")]
pub(super) fn cpu_profile(deadline: Instant, probe: Probe<'_>) -> CpuProfile {
    let logical_cores = sysctl("hw.logicalcpu", deadline, probe)
        .as_deref()
        .and_then(parse_number)
        .unwrap_or_else(logical_cores);
    let physical_cores = sysctl("hw.physicalcpu", deadline, probe)
        .as_deref()
        .and_then(parse_number);
    let vendor = sysctl("machdep.cpu.brand_string", deadline, probe)
        .as_deref()
        .and_then(parse_vendor);
    CpuProfile {
        logical_cores,
        physical_cores,
        vendor,
    }
}

#[cfg(target_os = "macos")]
pub(super) fn memory_profile(deadline: Instant, probe: Probe<'_>) -> MemoryProfile {
    let total_bytes = sysctl("hw.memsize", deadline, probe)
        .as_deref()
        .and_then(parse_number);
    let model = if std::env::consts::ARCH == "aarch64" {
        MemoryModelKind::Unified
    } else {
        MemoryModelKind::Unknown
    };
    MemoryProfile { total_bytes, model }
}

#[cfg(target_os = "macos")]
pub(in crate::os) fn sysctl(key: &str, deadline: Instant, probe: Probe<'_>) -> Option<String> {
    probe(ProbeProgram::Sysctl, &["-n", key], deadline)
}

fn parse_number<T: FromStr>(text: &str) -> Option<T> {
    text.trim().parse().ok()
}

fn parse_vendor(text: &str) -> Option<String> {
    let name = text.trim();
    (!name.is_empty()).then(|| name.into())
}

#[cfg(target_os = "macos")]
pub(super) fn accelerator_info(deadline: Instant, probe: Probe<'_>) -> Vec<AcceleratorInfo> {
    accelerator_gpus(deadline, probe)
        .into_iter()
        .map(classify_gpu)
        .collect()
}

#[cfg(target_os = "macos")]
pub(in crate::os) fn accelerator_gpus(deadline: Instant, probe: Probe<'_>) -> Vec<GpuSnapshot> {
    nvidia_gpus(deadline, probe).unwrap_or_else(|| {
        probe(
            ProbeProgram::SystemProfiler,
            &["SPDisplaysDataType", "-json"],
            deadline,
        )
        .as_deref()
        .map_or_else(Vec::new, parse_macos_gpus)
    })
}

fn parse_macos_gpus(text: &str) -> Vec<GpuSnapshot> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    value
        .get("SPDisplaysDataType")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            Some(GpuSnapshot {
                name: item.get("sppci_model")?.as_str()?.into(),
                vendor: item
                    .get("spdisplays_vendor")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                utilization_percent: None,
                memory_total_bytes: item
                    .get("spdisplays_vram")
                    .and_then(Value::as_str)
                    .and_then(parse_human_bytes),
                memory_used_bytes: None,
                source: "system_profiler".into(),
                status: "inventory-only".into(),
            })
        })
        .collect()
}

fn parse_human_bytes(text: &str) -> Option<u64> {
    let mut fields = text.split_whitespace();
    let value = fields.next()?.parse::<f64>().ok()?;
    let multiplier = match fields.next()?.to_ascii_uppercase().as_str() {
        "MB" => 1024u64.pow(2),
        "GB" => 1024u64.pow(3),
        _ => return None,
    };
    Some((value * multiplier as f64) as u64)
}

fn classify_gpu(gpu: GpuSnapshot) -> AcceleratorInfo {
    let is_apple = gpu.vendor.as_deref().is_some_and(|v| v.contains("Apple"));
    let mut accelerator = AcceleratorInfo::from(gpu);
    if is_apple {
        accelerator.vendor = Some("Apple".into());
        accelerator.backend = Some("metal".into());
        accelerator.memory_model = MemoryModelKind::Unified;
        accelerator.dedicated_memory_bytes = None;
    }
    accelerator
}

#[cfg(target_os = "macos")]
pub(super) fn capabilities() -> PlatformCapabilities {
    PlatformCapabilities {
        native_service_manager: Support::Supported,
        filesystem_events: Support::Supported,
        secure_secret_storage: Support::Supported,
        process_containment: Support::Unknown,
        native_notifications: Support::Supported,
        accelerator_telemetry: Support::Unknown,
    }
}

#[cfg(test)]
mod tests;
