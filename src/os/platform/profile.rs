use std::io::{self, Write};

use serde::{Deserialize, Serialize};

use super::capabilities::{PlatformCapabilities, Support};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostProfile {
    pub schema_version: u32,
    pub os: String,
    pub arch: String,
    pub cpu: CpuProfile,
    pub memory: MemoryProfile,
    pub accelerators: Vec<AcceleratorInfo>,
    pub capabilities: PlatformCapabilities,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuProfile {
    pub logical_cores: usize,
    pub physical_cores: Option<usize>,
    pub vendor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryProfile {
    pub total_bytes: Option<u64>,
    pub model: MemoryModelKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryModelKind {
    Unified,
    Dedicated,
    Shared,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceleratorKind {
    Gpu,
    Npu,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceleratorInfo {
    pub kind: AcceleratorKind,
    pub vendor: Option<String>,
    pub name: String,
    pub backend: Option<String>,
    pub memory_model: MemoryModelKind,
    pub dedicated_memory_bytes: Option<u64>,
    pub telemetry: Support,
}

impl HostProfile {
    pub fn write(&self, json: bool, mut output: impl Write) -> anyhow::Result<()> {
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
#[path = "host/profile/tests.rs"]
mod tests;
