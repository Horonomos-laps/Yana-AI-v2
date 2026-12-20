use std::io::{self, Write};

use serde::{Deserialize, Serialize};

use super::capabilities::{PlatformCapabilities, Support};

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct HostProfile {
    pub(super) schema_version: u32,
    pub(super) os: String,
    pub(super) arch: String,
    pub(super) cpu: CpuProfile,
    pub(super) memory: MemoryProfile,
    pub(super) accelerators: Vec<AcceleratorInfo>,
    pub(super) capabilities: PlatformCapabilities,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct CpuProfile {
    pub(super) logical_cores: usize,
    pub(super) physical_cores: Option<usize>,
    pub(super) vendor: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct MemoryProfile {
    pub(super) total_bytes: Option<u64>,
    pub(super) model: MemoryModelKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum MemoryModelKind {
    Unified,
    Dedicated,
    Shared,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum AcceleratorKind {
    Gpu,
    Npu,
    Unknown,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct AcceleratorInfo {
    pub(super) kind: AcceleratorKind,
    pub(super) vendor: Option<String>,
    pub(super) name: String,
    pub(super) backend: Option<String>,
    pub(super) memory_model: MemoryModelKind,
    pub(super) dedicated_memory_bytes: Option<u64>,
    pub(super) telemetry: Support,
}

impl HostProfile {
    pub(super) fn write(&self, json: bool, mut output: impl Write) -> anyhow::Result<()> {
        if json {
            serde_json::to_writer_pretty(&mut output, self)?;
            writeln!(output)?;
        } else {
            self.write_text(&mut output)?;
        }
        output.flush()?;
        Ok(())
    }

    fn write_text(&self, mut output: impl Write) -> io::Result<()> {
        writeln!(output, "Yana host profile — {} on {}", self.os, self.arch)?;
        writeln!(
            output,
            "  CPU           {} logical{} · {}",
            self.cpu.logical_cores,
            self.cpu
                .physical_cores
                .map_or_else(String::new, |v| format!(" / {v} physical")),
            self.cpu.vendor.as_deref().unwrap_or("—")
        )?;
        writeln!(
            output,
            "  Memory        {} · {:?}",
            self.memory.total_bytes.map_or_else(
                || "—".into(),
                |v| format!("{:.1} GiB", v as f64 / 1024f64.powi(3))
            ),
            self.memory.model
        )?;
        if self.accelerators.is_empty() {
            writeln!(output, "  Accelerators  — none detected")?;
        }
        for accelerator in &self.accelerators {
            writeln!(
                output,
                "  Accelerator   {} · {:?} · {:?} memory · telemetry {:?}",
                accelerator.name, accelerator.kind, accelerator.memory_model, accelerator.telemetry
            )?;
        }
        self.capabilities.write(output)
    }
}

#[cfg(test)]
mod tests;
