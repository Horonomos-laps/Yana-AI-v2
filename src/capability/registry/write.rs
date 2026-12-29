//! The capabilities that can change something. A person approves every call.

use super::{always, on_unix, AccessMode, ApprovalRequirement, CapabilityDescriptor, RiskTier};
use crate::capability::patch::{MAX_EDITS, MAX_EDIT_TEXT};
use serde_json::{json, Value};

fn change(
    name: &'static str,
    tool_name: &'static str,
    description: &'static str,
    input_schema: Value,
) -> CapabilityDescriptor {
    CapabilityDescriptor {
        name,
        tool_name,
        description,
        access_mode: AccessMode::Mutating,
        risk_tier: RiskTier::High,
        approval: ApprovalRequirement::HumanApprovalPerCall,
        input_schema,
        availability: always,
    }
}

fn whole_file() -> Value {
    json!({
        "type": "object",
        "properties": {
            "path": {"type": "string"},
            "content": {"type": "string"},
            "kind": {"type": "string", "enum": ["create", "overwrite"]}
        },
        "required": ["path", "content", "kind"]
    })
}

pub(super) fn descriptors() -> Vec<CapabilityDescriptor> {
    vec![
        CapabilityDescriptor {
            availability: on_unix,
            ..change(
                "command.execute",
                "run_command",
                "Run one program with its arguments in the project folder, without a shell: pipes, redirections and && are not interpreted. A person approves each call. It runs with this user's rights; it is confined to the project only where a person turned isolation on. Time and output are limited.",
                json!({
                    "type": "object",
                    "properties": {"command": {"type": "string"}},
                    "required": ["command"]
                }),
            )
        },
        change(
            "file.write",
            "write_file",
            "Create one UTF-8 file of the project, or replace all of its content, at most 256 KiB. Folders are not created. A person approves each call after seeing the difference. The old content is backed up, and the result is read back and compared.",
            whole_file(),
        ),
        change(
            "config.write",
            "write_config",
            "Create or replace one .json file directly in core/config/, under the same rules as file.write. The content must be valid JSON, and core-lock.json is always refused.",
            whole_file(),
        ),
        change(
            "file.patch",
            "patch_file",
            "Change one existing UTF-8 file of the project with search-and-replace edits, under the same rules as file.write. The text is looked for exactly, then as whole lines ignoring white space at the end, then also at the start; more than one match is refused unless replace_all is set.",
            edits(),
        ),
    ]
}

fn edits() -> Value {
    json!({
        "type": "object",
        "properties": {
            "path": {"type": "string"},
            "edits": {
                "type": "array",
                "maxItems": MAX_EDITS,
                "items": {
                    "type": "object",
                    "properties": {
                        "old": {"type": "string", "maxLength": MAX_EDIT_TEXT},
                        "new": {"type": "string", "maxLength": MAX_EDIT_TEXT},
                        "replace_all": {"type": "boolean"}
                    },
                    "required": ["old", "new"]
                }
            }
        },
        "required": ["path", "edits"]
    })
}
