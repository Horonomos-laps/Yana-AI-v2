use super::*;
use std::process::Command;
use std::time::Duration;

use serde_json::{json, Value};

use crate::program::run;

#[test]
fn slow_parallel_probes_share_one_deadline_and_keep_the_json_shape() {
    let start = Instant::now();
    let deadline = start + crate::STATUS_TIMEOUT;
    let slow = |deadline: Instant| {
        assert!(Instant::now() + Duration::from_secs(2) < deadline);
        let mut command = Command::new("/bin/sleep");
        command.arg("8");
        assert!(run(command, deadline, true).is_none());
    };
    let profile = collect_profile_with(
        deadline,
        |deadline| {
            slow(deadline);
            unsupported::cpu_profile(deadline)
        },
        |deadline| {
            slow(deadline);
            unsupported::memory_profile(deadline)
        },
        |deadline| {
            slow(deadline);
            unsupported::accelerator_info(deadline)
        },
    );
    let mut output = Vec::new();
    profile.write(true, &mut output).unwrap();
    assert!((crate::STATUS_TIMEOUT..Duration::from_secs(5)).contains(&start.elapsed()));
    assert_profile_shape(&profile, &output);
}

fn assert_profile_shape(profile: &HostProfile, output: &[u8]) {
    let actual: Value = serde_json::from_slice(output).unwrap();
    assert_eq!(
        actual,
        json!({
            "schema_version": 1,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "cpu": {"logical_cores": logical_cores(), "physical_cores": null, "vendor": null},
            "memory": {"total_bytes": null, "model": "unknown"},
            "accelerators": [],
            "capabilities": {
                "native_service_manager": profile.capabilities.native_service_manager,
                "filesystem_events": profile.capabilities.filesystem_events,
                "secure_secret_storage": profile.capabilities.secure_secret_storage,
                "process_containment": profile.capabilities.process_containment,
                "native_notifications": profile.capabilities.native_notifications,
                "accelerator_telemetry": "unknown"
            }
        })
    );
}
