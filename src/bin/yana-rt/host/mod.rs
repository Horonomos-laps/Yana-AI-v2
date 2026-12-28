#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use std::time::Instant;

use clap::Subcommand;
use yana_guard::os::platform::profile::HostProfile;

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
use yana_guard::os::platform::host::{collect_profile_with, logical_cores};
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod unsupported;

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
            Self::Status { json } => collect_profile()?.write(json, std::io::stdout().lock()),
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn collect_profile() -> anyhow::Result<HostProfile> {
    use crate::program::{run, Program};
    use yana_guard::os::platform::host::{
        collect_with_probe,
        program::{probe_with, ProbeProgram},
    };

    let deadline = Instant::now() + crate::STATUS_TIMEOUT;
    Ok(collect_with_probe(deadline, &|program, args, deadline| {
        let program = match program {
            ProbeProgram::NvidiaSmi => Program::NvidiaSmi,
            #[cfg(target_os = "macos")]
            ProbeProgram::Sysctl => Program::Sysctl,
            #[cfg(target_os = "macos")]
            ProbeProgram::SystemProfiler => Program::SystemProfiler,
            #[cfg(target_os = "windows")]
            ProbeProgram::PowerShell => Program::PowerShell,
        };
        probe_with(args, deadline, || program.command(), run)
    }))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn collect_profile() -> anyhow::Result<HostProfile> {
    use yana_guard::os::platform::{backend, contract::TelemetryBackend};
    backend().host_profile()
}
