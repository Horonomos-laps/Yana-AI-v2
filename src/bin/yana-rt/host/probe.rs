use super::gpu::GpuSnapshot;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use crate::program::Program;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use std::time::{Duration, Instant};

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod command;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
pub(super) use command::probe_stdout;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
pub(super) fn nvidia_gpus(deadline: Instant) -> Option<Vec<GpuSnapshot>> {
    let stdout = probe_stdout(
        Program::NvidiaSmi,
        &[
            "--query-gpu=name,utilization.gpu,memory.total,memory.used",
            "--format=csv,noheader,nounits",
        ],
        deadline.min(Instant::now() + Duration::from_millis(1500)),
    )?;
    parse_nvidia_gpus(&stdout)
}

fn parse_nvidia_gpus(text: &str) -> Option<Vec<GpuSnapshot>> {
    let gpus: Vec<_> = text
        .lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.split(',').map(str::trim).collect();
            let [name, utilization, total, used] = fields.as_slice() else {
                return None;
            };
            let mib_bytes = |value: &str| value.parse::<u64>().ok()?.checked_mul(1024 * 1024);
            Some(GpuSnapshot {
                name: (*name).into(),
                vendor: Some("NVIDIA".into()),
                utilization_percent: utilization.parse().ok(),
                memory_total_bytes: mib_bytes(total),
                memory_used_bytes: mib_bytes(used),
                source: "nvidia-smi".into(),
                status: "ready".into(),
            })
        })
        .collect();
    (!gpus.is_empty()).then_some(gpus)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nvidia_csv_and_skips_rows_with_missing_or_extra_columns() {
        assert_eq!(parse_nvidia_gpus("GPU, 1, 2"), None);
        let gpus = parse_nvidia_gpus("Missing, 1, 2\n Extra, 1, 2, 3, 4\n GPU, 42, 4096, 512\r\n")
            .unwrap();
        assert_eq!(gpus.len(), 1);
        let gpu = &gpus[0];
        assert_eq!(gpu.name, "GPU");
        assert_eq!(gpu.utilization_percent, Some(42.0));
        assert_eq!(gpu.memory_total_bytes, Some(4096 * 1024 * 1024));
        assert_eq!(gpu.memory_used_bytes, Some(512 * 1024 * 1024));
    }

    #[test]
    fn nvidia_csv_handles_empty_long_and_odd_input() {
        assert_eq!(parse_nvidia_gpus(""), None);
        let name = "GPU".repeat(32_768);
        let digits = "9".repeat(131_072);
        let row = format!("{name}, N/A, {digits}, {}", u64::MAX);
        let gpus = parse_nvidia_gpus(&row).unwrap();
        assert_eq!(gpus[0].name, name);
        assert_eq!(gpus[0].memory_total_bytes, None);
        assert_eq!(gpus[0].memory_used_bytes, None);
        let gpus = parse_nvidia_gpus("顯示\0🎮, ‽, ∞, 1\r\n").unwrap();
        assert_eq!(gpus[0].name, "顯示\0🎮");
        assert_eq!(gpus[0].utilization_percent, None);
        assert_eq!(gpus[0].memory_total_bytes, None);
        assert_eq!(gpus[0].memory_used_bytes, Some(1024 * 1024));
        assert_eq!(gpus[0].status, "ready");
    }
}
