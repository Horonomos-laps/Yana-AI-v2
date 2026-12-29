//! Host summary backed by the OS topology inventory.

use super::{envelope::encode, CapabilityError};
use crate::os::resource::topology::{self, ResourceTopology};
use std::path::Path;

pub fn host_summary(root: &Path) -> Result<String, CapabilityError> {
    let topology = topology::collect().map_err(|error| CapabilityError::Io {
        detail: format!("collect host topology: {error:#}"),
    })?;
    let (uptime, disk) = supplementary(root);
    summary(&topology, uptime, disk)
}

fn summary(
    topology: &ResourceTopology,
    uptime: Option<String>,
    disk: Option<String>,
) -> Result<String, CapabilityError> {
    encode(
        "host.summary",
        serde_json::json!({
            "os": topology.os,
            "arch": topology.arch,
            "cpu_parallelism": topology.cpu_logical_cores,
            "uptime": uptime,
            "memory": {"total_bytes": topology.memory_total_bytes, "model": topology.memory_model},
            "disk": disk,
        }),
        false,
    )
}

fn supplementary(root: &Path) -> (Option<String>, Option<String>) {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        use crate::os::platform::host::program::fixed_stdout;
        use std::time::{Duration, Instant};

        let deadline = Instant::now() + Duration::from_secs(1);
        let cwd = Path::new("/");
        let uptime = fixed_stdout(Path::new("/usr/bin/uptime"), cwd, &[], deadline)
            .map(|value| value.trim().to_string());
        let disk = root.canonicalize().ok().and_then(|path| {
            fixed_stdout(Path::new("/bin/df"), cwd, &["-k", path.to_str()?], deadline)
        });
        (uptime, disk)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = root;
        (None, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_summary_reports_memory_from_os_resource_topology() {
        let topology = topology::collect().unwrap();
        let root = tempfile::tempdir().unwrap();
        let json: serde_json::Value =
            serde_json::from_str(&host_summary(root.path()).unwrap()).unwrap();
        assert_eq!(json["capability"], "host.summary");
        assert_eq!(json["data"]["os"], topology.os);
        assert_eq!(json["data"]["arch"], topology.arch);
        assert_eq!(json["data"]["cpu_parallelism"], topology.cpu_logical_cores);
        assert_eq!(
            json["data"]["memory"]["total_bytes"],
            serde_json::json!(topology.memory_total_bytes)
        );
        assert_eq!(json["truncated"], false);
    }
}
