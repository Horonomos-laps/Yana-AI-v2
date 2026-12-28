//! Focused contracts for observing the host and enforcing caller-supplied policy.

use std::path::PathBuf;

use anyhow::Result;

use super::capabilities::Support;
use super::profile::{AcceleratorInfo, HostProfile};

pub trait TelemetryBackend {
    fn host_profile(&self) -> Result<HostProfile>;
}

pub trait AcceleratorBackend {
    fn accelerators(&self) -> Result<Vec<AcceleratorInfo>>;
}

/// The caller selects the restrictions and supplies absolute paths. Paths
/// should include any aliases or symlink targets that must also be covered.
#[derive(Debug, Clone, Default)]
pub struct IsolationPlan {
    pub deny_network: bool,
    /// Empty leaves writes unrestricted except for explicit denials below.
    pub write_allowed_paths: Vec<PathBuf>,
    pub write_denied_paths: Vec<PathBuf>,
    /// Denies writes, renames and removals to each entry, excluding its contents.
    pub write_denied_entries: Vec<PathBuf>,
    pub read_denied_paths: Vec<PathBuf>,
    /// A subtree paired with a caller-supplied, trusted SBPL regular expression.
    pub write_denied_patterns: Vec<(PathBuf, String)>,
    /// Prevent new filesystem aliases from bypassing path-based rules.
    pub deny_hard_links: bool,
    /// Restricts app control, specified system services, terminal devices,
    /// and signalling or inspecting processes outside the sandbox.
    pub deny_system_reach: bool,
}

pub trait IsolationBackend {
    /// Callers requiring isolation must require `Support::Supported`.
    fn is_available(&self) -> Support;

    /// Wrap a caller-authorized command with a trusted absolute executable.
    /// Execute only the wrapped command and treat any setup failure as denial.
    fn wrap(&self, plan: &IsolationPlan, argv: &[String]) -> Result<Vec<String>>;
}

#[cfg(any(test, not(target_os = "macos")))]
pub(super) struct UnsupportedIsolation;

#[cfg(any(test, not(target_os = "macos")))]
impl IsolationBackend for UnsupportedIsolation {
    fn is_available(&self) -> Support {
        Support::Unsupported
    }

    fn wrap(&self, _plan: &IsolationPlan, _argv: &[String]) -> Result<Vec<String>> {
        anyhow::bail!("this platform has no command isolation backend")
    }
}

#[cfg(test)]
#[test]
fn unsupported_isolation_never_returns_original_argv() {
    let backend = UnsupportedIsolation;
    assert_eq!(backend.is_available(), Support::Unsupported);
    assert!(backend
        .wrap(&IsolationPlan::default(), &["/bin/echo".into()])
        .is_err());
}

#[cfg(all(test, not(target_os = "macos")))]
#[test]
fn current_host_selects_unsupported_isolation() {
    assert_eq!(
        super::isolation_backend().is_available(),
        Support::Unsupported
    );
}
