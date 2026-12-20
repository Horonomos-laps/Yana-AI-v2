use serde::{Deserialize, Serialize};

use super::capabilities::Support;
use super::profile::{AcceleratorInfo, AcceleratorKind, MemoryModelKind};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(super) struct GpuSnapshot {
    pub(super) name: String,
    pub(super) vendor: Option<String>,
    pub(super) utilization_percent: Option<f64>,
    pub(super) memory_total_bytes: Option<u64>,
    pub(super) memory_used_bytes: Option<u64>,
    pub(super) source: String,
    pub(super) status: String,
}

impl From<GpuSnapshot> for AcceleratorInfo {
    fn from(gpu: GpuSnapshot) -> Self {
        let is_nvidia = gpu.source == "nvidia-smi";
        Self {
            kind: AcceleratorKind::Gpu,
            vendor: gpu.vendor,
            name: gpu.name,
            backend: is_nvidia.then(|| "cuda".into()),
            memory_model: if is_nvidia {
                MemoryModelKind::Dedicated
            } else {
                MemoryModelKind::Unknown
            },
            dedicated_memory_bytes: gpu.memory_total_bytes.filter(|_| is_nvidia),
            telemetry: if gpu.status == "ready" {
                Support::Supported
            } else {
                Support::Unsupported
            },
        }
    }
}
