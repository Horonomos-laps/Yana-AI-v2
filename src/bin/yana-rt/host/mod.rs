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
use profile::HostProfile;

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
    HostProfile {
        schema_version: 1,
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        cpu: platform::cpu_profile(),
        memory: platform::memory_profile(),
        accelerators: platform::accelerator_info(),
        capabilities: platform::capabilities(),
    }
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
