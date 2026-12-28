//! What Yana can do for a model or an app: the one list that says, for each capability, whether
//! it only looks, how risky it is, whether a person must approve each call, and what it takes.
//!
//! Only what this version can run is listed, so nothing is offered that cannot work. In the
//! original and not here yet: `process.list`, `process.inspect`, `mcp.call` and `lsp.query`
//! (their code is not in this version), and `browser.fetch` (see below). The original's
//! `output_schema` is left out: nothing read it, so nothing kept it true.
//!
//! `browser.fetch` started an outside browser after checking only the address it was given. The
//! browser then follows redirects, loads what the page names and runs its scripts, and none of
//! those requests can be checked from here, so a page could reach this machine or its network.
//! It has to stay out until every request goes through `egress`.

use serde_json::Value;
use std::path::Path;

mod read;
mod write;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessMode {
    /// Changes nothing. It can still send data out: see `approval`.
    ReadOnly,
    Mutating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RiskTier {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalRequirement {
    None,
    /// The decision itself is made by the runtime; this only says that it is needed.
    HumanApprovalPerCall,
}

#[derive(Debug, Clone)]
pub struct CapabilityDescriptor {
    /// The same name as in observations, leases and receipts, such as `repo.read`.
    pub name: &'static str,
    /// The name a model calls it by. Model services do not accept dots.
    pub tool_name: &'static str,
    pub description: &'static str,
    pub access_mode: AccessMode,
    pub risk_tier: RiskTier,
    pub approval: ApprovalRequirement,
    pub input_schema: Value,
    /// Whether it can work in this project on this machine now.
    pub availability: fn(&Path) -> bool,
}

impl CapabilityDescriptor {
    /// It changes nothing and may run without asking anyone.
    pub fn only_looks(&self) -> bool {
        self.access_mode == AccessMode::ReadOnly && self.approval == ApprovalRequirement::None
    }
}

pub struct Manifest {
    descriptors: Vec<CapabilityDescriptor>,
}

impl Manifest {
    pub fn all() -> Self {
        let mut descriptors = read::descriptors();
        descriptors.extend(write::descriptors());
        Self { descriptors }
    }

    pub fn get(&self, name: &str) -> Option<&CapabilityDescriptor> {
        self.descriptors.iter().find(|d| d.name == name)
    }

    pub fn get_by_tool_name(&self, tool_name: &str) -> Option<&CapabilityDescriptor> {
        self.descriptors.iter().find(|d| d.tool_name == tool_name)
    }

    /// All of them, for a person to look through, also those that cannot be used now.
    pub fn descriptors(&self) -> &[CapabilityDescriptor] {
        &self.descriptors
    }

    pub fn available(&self, root: &Path) -> Vec<&CapabilityDescriptor> {
        self.descriptors
            .iter()
            .filter(|d| (d.availability)(root))
            .collect()
    }
}

fn always(_root: &Path) -> bool {
    true
}

/// Running commands and git needs a Unix system in this version.
fn on_unix(_root: &Path) -> bool {
    cfg!(unix)
}

/// For tests of what is built on this list.
#[cfg(test)]
pub(crate) mod testing {
    use crate::capability::config_trust::{testing, ConfigKind};
    use std::path::{Path, PathBuf};

    pub fn project_with(kind: ConfigKind, text: &str) -> (tempfile::TempDir, PathBuf) {
        testing::project_with(kind, text)
    }

    pub fn confirm_search(root: &Path) {
        testing::confirm(root, ConfigKind::WebSearch);
    }
}

#[cfg(test)]
mod tests;
