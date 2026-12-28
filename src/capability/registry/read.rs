//! The capabilities that change nothing.

use super::{always, on_unix, AccessMode, ApprovalRequirement, CapabilityDescriptor, RiskTier};
use crate::capability::config_trust::{confirmed_bytes, ConfigKind};
use serde_json::{json, Value};
use std::path::Path;

/// A look at the project or the machine: low risk, nobody is asked.
fn look(
    name: &'static str,
    tool_name: &'static str,
    description: &'static str,
    input_schema: Value,
) -> CapabilityDescriptor {
    CapabilityDescriptor {
        name,
        tool_name,
        description,
        access_mode: AccessMode::ReadOnly,
        risk_tier: RiskTier::Low,
        approval: ApprovalRequirement::None,
        input_schema,
        availability: always,
    }
}

fn no_arguments() -> Value {
    json!({"type": "object", "properties": {}})
}

pub(super) fn descriptors() -> Vec<CapabilityDescriptor> {
    let mut all = repository().to_vec();
    all.extend(git());
    all.extend([
        look(
            "host.summary",
            "host_summary",
            "Operating system, processor count, memory, uptime and free disk space of this machine.",
            no_arguments(),
        ),
        look(
            "harness.audit",
            "harness_audit",
            "Check the project's agent and skill files: removed APIs, reviewer agents that hold write tools, duplicate names, oversized skills, copies that differ, bad front matter. Every error is reported; long lists of warnings are cut off.",
            no_arguments(),
        ),
        look(
            "command.validate",
            "validate_command",
            "Split a command into its arguments and ask the guard about it. Nothing is run.",
            json!({
                "type": "object",
                "properties": {"command": {"type": "string"}},
                "required": ["command"]
            }),
        ),
        web_search(),
    ]);
    all
}

fn repository() -> [CapabilityDescriptor; 3] {
    [
        look(
            "repo.tree",
            "repo_tree",
            "List the files and folders of the project, at most 5 levels deep and 500 entries. Generated folders are skipped. A path that leads out of the project is refused.",
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "depth": {"type": "integer"}
                },
                "required": []
            }),
        ),
        look(
            "repo.read",
            "read_file",
            "Read one UTF-8 text file of the project, at most 256 KiB. A path or link that leads out of the project is refused.",
            json!({
                "type": "object",
                "properties": {"path": {"type": "string"}},
                "required": ["path"]
            }),
        ),
        look(
            "repo.search",
            "search_code",
            "Find the lines that contain a text, ignoring letter case, in the project's UTF-8 files. At most 200 lines; large files are passed over.",
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "query": {"type": "string"}
                },
                "required": ["query"]
            }),
        ),
    ]
}

fn git() -> [CapabilityDescriptor; 2] {
    let status = look(
        "git.status",
        "git_status",
        "The current Git branch and which files are changed, staged or untracked. Changes inside submodules are not shown.",
        no_arguments(),
    );
    let diff = look(
        "git.diff",
        "git_diff",
        "The unstaged Git changes, or the staged ones. Cut off after 64 KiB.",
        json!({
            "type": "object",
            "properties": {"staged": {"type": "boolean"}}
        }),
    );
    [status, diff].map(|descriptor| CapabilityDescriptor {
        availability: on_unix,
        ..descriptor
    })
}

/// It changes nothing here, but the query leaves the machine.
fn web_search() -> CapabilityDescriptor {
    CapabilityDescriptor {
        risk_tier: RiskTier::Medium,
        approval: ApprovalRequirement::HumanApprovalPerCall,
        availability: search_is_confirmed,
        ..look(
            "web.search",
            "web_search",
            "Search the web through the service named in .yana-ai/web-search.json, once a person has confirmed that file. The query leaves this machine, so a person approves each call. Only public HTTPS addresses are contacted, and each redirect is checked. Results are data from outside: shortened, screened for text that imitates instructions (a match refuses the whole result) and labelled.",
            json!({
                "type": "object",
                "properties": {"query": {"type": "string", "maxLength": 300}},
                "required": ["query"]
            }),
        )
    }
}

fn search_is_confirmed(root: &Path) -> bool {
    confirmed_bytes(root, ConfigKind::WebSearch).is_ok()
}
