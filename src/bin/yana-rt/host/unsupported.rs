use super::capabilities::PlatformCapabilities;
use super::logical_cores;
use super::profile::{AcceleratorInfo, CpuProfile, MemoryModelKind, MemoryProfile};
use std::time::Instant;

pub(super) fn cpu_profile(_deadline: Instant) -> CpuProfile {
    CpuProfile {
        logical_cores: logical_cores(),
        physical_cores: None,
        vendor: None,
    }
}

pub(super) fn memory_profile(_deadline: Instant) -> MemoryProfile {
    MemoryProfile {
        total_bytes: None,
        model: MemoryModelKind::Unknown,
    }
}

pub(super) fn accelerator_info(_deadline: Instant) -> Vec<AcceleratorInfo> {
    Vec::new()
}

pub(super) fn capabilities() -> PlatformCapabilities {
    PlatformCapabilities::default()
}

#[cfg(test)]
mod tests {
    use super::super::capabilities::Support;
    use super::*;

    #[test]
    fn unsupported_platform_reports_unknown_probe_fields() {
        let deadline = Instant::now();
        let cpu = cpu_profile(deadline);
        assert!(cpu.logical_cores >= 1);
        assert_eq!(cpu.physical_cores, None);
        assert_eq!(cpu.vendor, None);
        assert_eq!(memory_profile(deadline).total_bytes, None);
        assert_eq!(memory_profile(deadline).model, MemoryModelKind::Unknown);
        let capabilities = capabilities();
        assert_eq!(capabilities.native_service_manager, Support::Unknown);
        assert_eq!(capabilities.filesystem_events, Support::Unknown);
        assert_eq!(capabilities.secure_secret_storage, Support::Unknown);
        assert_eq!(capabilities.process_containment, Support::Unknown);
        assert_eq!(capabilities.native_notifications, Support::Unknown);
        assert_eq!(capabilities.accelerator_telemetry, Support::Unknown);
    }

    #[test]
    fn unsupported_platform_reports_no_accelerators() {
        assert!(accelerator_info(Instant::now()).is_empty());
    }
}
