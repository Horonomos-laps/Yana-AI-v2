use serde_json::Value;
#[cfg(target_os = "windows")]
use std::time::Instant;

#[cfg(target_os = "windows")]
use super::program::{Probe, ProbeProgram};
#[cfg(target_os = "windows")]
use super::{
    capabilities::{PlatformCapabilities, Support},
    logical_cores,
    probe::nvidia_gpus,
    profile::{AcceleratorInfo, MemoryModelKind, MemoryProfile},
};
use super::{gpu::GpuSnapshot, profile::CpuProfile};

#[cfg(target_os = "windows")]
pub(super) fn cpu_profile(deadline: Instant, probe: Probe<'_>) -> CpuProfile {
    let logical_cores = logical_cores();
    let output = powershell_stdout("@{cores=(Get-CimInstance Win32_Processor | Measure-Object -Property NumberOfCores -Sum).Sum;name=(Get-CimInstance Win32_Processor | Select-Object -First 1).Name}|ConvertTo-Json -Compress", deadline, probe);
    parse_cpu_profile(output.as_deref().unwrap_or_default(), logical_cores)
}

fn parse_cpu_profile(text: &str, logical_cores: usize) -> CpuProfile {
    let value = serde_json::from_str::<Value>(text).ok();
    let physical_cores = value
        .as_ref()
        .and_then(|v| v.get("cores"))
        .and_then(Value::as_u64)
        .map(|v| v as usize);
    let vendor = value
        .as_ref()
        .and_then(|v| v.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    CpuProfile {
        logical_cores,
        physical_cores,
        vendor,
    }
}

#[cfg(target_os = "windows")]
pub(super) fn memory_profile(deadline: Instant, probe: Probe<'_>) -> MemoryProfile {
    let total_bytes = memory_output(deadline, probe)
        .as_deref()
        .and_then(parse_memory_total);
    MemoryProfile {
        total_bytes,
        model: MemoryModelKind::Unknown,
    }
}

#[cfg(target_os = "windows")]
pub(in crate::os) fn memory_output(deadline: Instant, probe: Probe<'_>) -> Option<String> {
    powershell_stdout("$o=Get-CimInstance Win32_OperatingSystem; @{total=[uint64]$o.TotalVisibleMemorySize*1024;free=[uint64]$o.FreePhysicalMemory*1024}|ConvertTo-Json -Compress", deadline, probe)
}

fn parse_memory_total(text: &str) -> Option<u64> {
    serde_json::from_str::<Value>(text)
        .ok()?
        .get("total")?
        .as_u64()
}

#[cfg(target_os = "windows")]
pub(super) fn accelerator_info(deadline: Instant, probe: Probe<'_>) -> Vec<AcceleratorInfo> {
    accelerator_gpus(deadline, probe)
        .into_iter()
        .map(AcceleratorInfo::from)
        .collect()
}

#[cfg(target_os = "windows")]
pub(in crate::os) fn accelerator_gpus(deadline: Instant, probe: Probe<'_>) -> Vec<GpuSnapshot> {
    nvidia_gpus(deadline, probe)
        .unwrap_or_else(|| {
            powershell_stdout("@(Get-CimInstance Win32_VideoController | Select-Object Name,AdapterRAM,AdapterCompatibility)|ConvertTo-Json -Compress", deadline, probe)
                .as_deref()
                .map_or_else(Vec::new, parse_windows_gpus)
        })
}

fn parse_windows_gpus(text: &str) -> Vec<GpuSnapshot> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            Some(GpuSnapshot {
                name: item.get("Name")?.as_str()?.into(),
                vendor: item
                    .get("AdapterCompatibility")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                utilization_percent: None,
                memory_total_bytes: item.get("AdapterRAM").and_then(Value::as_u64),
                memory_used_bytes: None,
                source: "Win32_VideoController".into(),
                status: "inventory-only".into(),
            })
        })
        .collect()
}

#[cfg(target_os = "windows")]
pub(in crate::os) fn powershell_stdout(
    script: &str,
    deadline: Instant,
    probe: Probe<'_>,
) -> Option<String> {
    probe(
        ProbeProgram::PowerShell,
        &["-NoProfile", "-NonInteractive", "-Command", script],
        deadline,
    )
}

#[cfg(target_os = "windows")]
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
