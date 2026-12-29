//! Host telemetry and execution mechanisms. Callers decide policy.

pub mod capabilities;
pub mod contract;
#[doc(hidden)]
pub mod host;
#[cfg(any(test, target_os = "macos"))]
pub mod macos;
pub mod profile;
#[cfg(any(unix, windows))]
#[doc(hidden)]
pub mod runner;

use contract::{AcceleratorBackend, IsolationBackend, TelemetryBackend};

/// The telemetry implementation for the current host.
pub fn backend() -> impl TelemetryBackend + AcceleratorBackend {
    host::Backend
}

/// The isolation implementation for the current host.
pub fn isolation_backend() -> impl IsolationBackend {
    #[cfg(target_os = "macos")]
    return macos::isolation::Backend;
    #[cfg(not(target_os = "macos"))]
    contract::UnsupportedIsolation
}
