mod capabilities;
#[cfg(any(test, target_os = "linux", target_os = "macos", target_os = "windows"))]
mod gpu;
#[cfg(any(test, target_os = "linux", target_os = "macos", target_os = "windows"))]
mod probe;
mod profile;

#[cfg(any(test, target_os = "linux"))]
mod linux;
#[cfg(any(test, target_os = "macos"))]
mod macos;
#[cfg(any(test, target_os = "windows"))]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "windows")]
use windows as platform;

use clap::Subcommand;
use profile::{AcceleratorInfo, CpuProfile, HostProfile, MemoryProfile};
use std::{thread, time::Instant};

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;

#[derive(Subcommand)]
pub(super) enum HostAction {
    /// Show the full host profile and platform capability fingerprint.
    Status {
        #[arg(long)]
        json: bool,
    },
}

impl HostAction {
    pub(super) fn run(self) -> anyhow::Result<()> {
        match self {
            Self::Status { json } => collect_profile().write(json, std::io::stdout().lock()),
        }
    }
}

fn collect_profile() -> HostProfile {
    collect_profile_with(
        Instant::now() + crate::STATUS_TIMEOUT,
        platform::cpu_profile,
        platform::memory_profile,
        platform::accelerator_info,
    )
}

fn collect_profile_with(
    deadline: Instant,
    cpu: impl FnOnce(Instant) -> CpuProfile + Send,
    memory: impl FnOnce(Instant) -> MemoryProfile + Send,
    accelerators: impl FnOnce(Instant) -> Vec<AcceleratorInfo> + Send,
) -> HostProfile {
    thread::scope(|scope| {
        let cpu = scope.spawn(|| cpu(deadline));
        let memory = scope.spawn(|| memory(deadline));
        let accelerators = scope.spawn(|| accelerators(deadline));
        let capabilities = platform::capabilities();
        HostProfile {
            schema_version: 1,
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            cpu: cpu.join().unwrap(),
            memory: memory.join().unwrap(),
            accelerators: accelerators.join().unwrap(),
            capabilities,
        }
    })
}

fn logical_cores() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

#[cfg(any(
    test,
    not(any(target_os = "linux", target_os = "macos", target_os = "windows"))
))]
mod unsupported;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
use unsupported as platform;
