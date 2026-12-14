//! Which hooks yana-guard registers, and the edits that add, move and remove them in a
//! parsed settings value. Nothing here touches the disk.

use serde_json::{json, Value};
use std::path::Path;

pub struct HookSpec {
    pub event: &'static str,
    pub matcher: &'static str,
    pub subcommand: &'static str,
}

pub const DEFAULT_HOOKS: [HookSpec; 4] = [
    HookSpec {
        event: "PreToolUse",
        matcher: "Bash",
        subcommand: "destructive",
    },
    HookSpec {
        event: "PreToolUse",
        matcher: "Bash",
        subcommand: "blast-radius",
    },
    HookSpec {
        event: "PreToolUse",
        matcher: "Write|Edit|MultiEdit",
        subcommand: "self-mod",
    },
    HookSpec {
        event: "PostToolUse",
        matcher: "",
        subcommand: "audit-log",
    },
];

pub(crate) const BINARY_NAME: &str = "yana-guard";

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum State {
    Absent,
    Current,
    /// Runs yana-guard but from another path or under another matcher; install rewrites it.
    Stale,
}

/// The command a hook runs: the absolute path of the binary, quoted for the shell.
pub fn command_for(binary: &Path, subcommand: &str) -> String {
    let escaped: String = binary
        .to_string_lossy()
        .chars()
        .flat_map(|c| match c {
            '"' | '\\' | '$' | '`' => vec!['\\', c],
            _ => vec![c],
        })
        .collect();
    format!("\"{escaped}\" {subcommand}")
}

/// True for a command that runs `yana-guard <subcommand>` (any path, quoted or not).
pub(crate) fn is_ours(command: &str, subcommand: &str) -> bool {
    let Some(head) = command.trim().strip_suffix(subcommand) else {
        return false;
    };
    // `head` is the binary followed by a space, e.g. `"/path/yana-guard" ` or `yana-guard `.
    let binary = head.trim_end().trim_matches('"');
    head.ends_with(char::is_whitespace)
        && (binary == BINARY_NAME || binary.ends_with(&format!("/{BINARY_NAME}")))
}

/// Remove every managed entry for `subcommand`, returning the first one so its extra keys
/// (such as `timeout`) survive a re-registration. Groups and events it empties are pruned.
pub(crate) fn detach(settings: &mut Value, subcommand: &str) -> Option<Value> {
    let mut found = None;
    let events = settings.get_mut("hooks").and_then(Value::as_object_mut)?;
    for groups in events.values_mut().filter_map(Value::as_array_mut) {
        for group in groups.iter_mut() {
            let Some(entries) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                continue;
            };
            let (ours, keep): (Vec<Value>, Vec<Value>) = entries.drain(..).partition(|h| {
                h.get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|c| is_ours(c, subcommand))
            });
            *entries = keep;
            found = found.or_else(|| ours.into_iter().next());
        }
        groups.retain(|g| {
            g.get("hooks")
                .and_then(Value::as_array)
                .is_none_or(|a| !a.is_empty())
        });
    }
    events.retain(|_, v| v.as_array().is_none_or(|a| !a.is_empty()));
    found
}

pub(crate) fn register(settings: &mut Value, spec: &HookSpec, binary: &Path) {
    let mut entry = detach(settings, spec.subcommand).unwrap_or_else(|| json!({"type": "command"}));
    entry["command"] = json!(command_for(binary, spec.subcommand));
    let root = settings.as_object_mut().expect("settings is an object");
    let groups = root.entry("hooks").or_insert_with(|| json!({}));
    if !groups.is_object() {
        *groups = json!({});
    }
    let list = groups
        .as_object_mut()
        .expect("hooks is an object")
        .entry(spec.event)
        .or_insert_with(|| json!([]));
    let list = list.as_array_mut().expect("event holds a list");
    if let Some(group) = list
        .iter_mut()
        .find(|g| g.get("matcher").and_then(Value::as_str).unwrap_or("") == spec.matcher)
    {
        group["hooks"]
            .as_array_mut()
            .expect("group hooks is a list")
            .push(entry);
    } else {
        list.push(json!({"matcher": spec.matcher, "hooks": [entry]}));
    }
}

pub fn state_of(settings: &Value, spec: &HookSpec, binary: &Path) -> State {
    let wanted = command_for(binary, spec.subcommand);
    let mut state = State::Absent;
    let Some(events) = settings.get("hooks").and_then(Value::as_object) else {
        return state;
    };
    for (event, groups) in events {
        for group in groups.as_array().into_iter().flatten() {
            let matcher = group.get("matcher").and_then(Value::as_str).unwrap_or("");
            for hook in group
                .get("hooks")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(cmd) = hook.get("command").and_then(Value::as_str) else {
                    continue;
                };
                if !is_ours(cmd, spec.subcommand) {
                    continue;
                }
                let right = cmd == wanted && event == spec.event && matcher == spec.matcher;
                state = if right && state == State::Absent {
                    State::Current
                } else {
                    State::Stale
                };
            }
        }
    }
    state
}
