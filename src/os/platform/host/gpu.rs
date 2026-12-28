use serde::{Deserialize, Serialize};

use super::capabilities::Support;
use super::profile::{AcceleratorInfo, AcceleratorKind, MemoryModelKind};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(in crate::os) struct GpuSnapshot {
    pub(in crate::os) name: String,
    pub(in crate::os) vendor: Option<String>,
    pub(in crate::os) utilization_percent: Option<f64>,
    pub(in crate::os) memory_total_bytes: Option<u64>,
    pub(in crate::os) memory_used_bytes: Option<u64>,
    pub(in crate::os) source: String,
    pub(in crate::os) status: String,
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
