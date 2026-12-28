//! Shared inventory used by the library and the runtime host status command.

use std::{
    thread,
    time::{Duration, Instant},
};

use super::capabilities;
use super::contract::{AcceleratorBackend, IsolationBackend, TelemetryBackend};
use super::profile::{self, AcceleratorInfo, CpuProfile, HostProfile, MemoryProfile};

#[cfg(any(test, target_os = "linux", target_os = "macos", target_os = "windows"))]
pub(crate) mod gpu;
#[cfg(any(test, target_os = "linux", target_os = "macos", target_os = "windows"))]
pub(crate) mod probe;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
pub mod program;

#[cfg(any(test, target_os = "linux"))]
pub(in crate::os) mod linux;
#[cfg(any(test, target_os = "macos"))]
pub(in crate::os) mod macos;
pub mod unsupported;
#[cfg(any(test, target_os = "windows"))]
pub(in crate::os) mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
use unsupported as platform;
#[cfg(target_os = "windows")]
use windows as platform;

pub(crate) const PROBE_TIMEOUT: Duration = Duration::from_millis(3800);

pub(super) struct Backend;

impl TelemetryBackend for Backend {
    fn host_profile(&self) -> anyhow::Result<HostProfile> {
        let deadline = Instant::now() + PROBE_TIMEOUT;
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        return Ok(collect_with_probe(deadline, &program::probe_stdout));
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        Ok(collect_profile_with(
            deadline,
            platform::cpu_profile,
            platform::memory_profile,
            platform::accelerator_info,
        ))
    }
}

impl AcceleratorBackend for Backend {
    fn accelerators(&self) -> anyhow::Result<Vec<AcceleratorInfo>> {
        let deadline = Instant::now() + PROBE_TIMEOUT;
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        return Ok(platform::accelerator_info(deadline, &program::probe_stdout));
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        Ok(platform::accelerator_info(deadline))
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
pub fn collect_with_probe(deadline: Instant, probe: program::Probe<'_>) -> HostProfile {
    #[cfg(target_os = "linux")]
    let (cpu, memory) = (platform::cpu_profile, platform::memory_profile);
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let (cpu, memory) = (
        |deadline| platform::cpu_profile(deadline, probe),
        |deadline| platform::memory_profile(deadline, probe),
    );
    collect_profile_with(deadline, cpu, memory, |deadline| {
        platform::accelerator_info(deadline, probe)
    })
}

pub fn collect_profile_with(
    deadline: Instant,
    cpu: impl FnOnce(Instant) -> CpuProfile + Send,
    memory: impl FnOnce(Instant) -> MemoryProfile + Send,
    accelerators: impl FnOnce(Instant) -> Vec<AcceleratorInfo> + Send,
) -> HostProfile {
    thread::scope(|scope| {
        let cpu = scope.spawn(|| cpu(deadline));
        let memory = scope.spawn(|| memory(deadline));
        let accelerators = scope.spawn(|| accelerators(deadline));
        let mut capabilities = platform::capabilities();
        capabilities.process_containment = super::isolation_backend().is_available();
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

pub fn logical_cores() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}
