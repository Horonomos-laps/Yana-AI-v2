//! What the lists of external servers have in common: one entry names a program that will be
//! started. A person must be able to read all of it before it runs, so it is limited to plain
//! characters and to a length that can be shown whole, and an unknown key is refused: a
//! misspelt `allowed_tools` would otherwise be a limit that silently does not exist.

use super::error::CapabilityError;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

const MAX_SERVERS: usize = 32;
const MAX_ARGS: usize = 64;
const MAX_ENV_NAMES: usize = 32;
const MAX_NAME_CHARS: usize = 32;
const MAX_TOOL_NAME_CHARS: usize = 64;
const MAX_ALLOWED_TOOLS: usize = 64;
const MAX_TIMEOUT_SECS: u64 = 120;
/// What a question can show whole. An entry that needs more is refused, not shown cut off.
pub const MAX_COMMAND_LINE_CHARS: usize = 160;
pub const MAX_ENV_LIST_CHARS: usize = 120;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct ServerConfig {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// NAMES of environment variables the program gets, besides `PATH`.
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    /// When present, only these tools may be called; an empty list allows none. Absent: no
    /// limit beyond the approval of each call.
    #[serde(default)]
    pub allowed_tools: Option<Vec<String>>,
}

impl ServerConfig {
    /// Quoted, so that `a "b c"` and `a b c` cannot look the same.
    pub fn command_line(&self) -> String {
        shell_words::join(
            std::iter::once(self.command.as_str()).chain(self.args.iter().map(String::as_str)),
        )
    }

    pub fn check_tool(&self, tool: &str) -> Result<(), CapabilityError> {
        match &self.allowed_tools {
            Some(allowed) if !allowed.iter().any(|name| name == tool) => Err(self.refuse(format!(
                "tool '{tool}' is not in allowed_tools; nothing was started"
            ))),
            _ => Ok(()),
        }
    }

    pub(super) fn refuse(&self, detail: impl std::fmt::Display) -> CapabilityError {
        invalid(format!("server '{}': {detail}", self.name))
    }

    pub(super) fn validate(&self) -> Result<(), CapabilityError> {
        if !valid_server_name(&self.name) {
            return Err(invalid(format!(
                "server name {:?} must be 1 to {MAX_NAME_CHARS} characters of a-z, 0-9, '-' or '_'",
                self.name
            )));
        }
        self.check_command()?;
        self.check_variables()?;
        self.check_limits()
    }

    fn check_command(&self) -> Result<(), CapabilityError> {
        let command = &self.command;
        if command.trim().is_empty() || !is_plain(command) {
            return Err(self.refuse("command is empty or has characters other than plain ASCII"));
        }
        if self.args.len() > MAX_ARGS || !self.args.iter().all(|arg| is_plain(arg)) {
            return Err(self.refuse(
                "too many arguments, or an argument has characters other than plain ASCII",
            ));
        }
        // In any path style ("./x", "bin/x", ".\\x", "C:x"): it would start whatever the project
        // put there.
        if !Path::new(command).is_absolute() && command.contains(['/', '\\', ':']) {
            return Err(self.refuse(
                "the command must be a program name or an absolute path, not a relative path",
            ));
        }
        if command.starts_with('-') {
            return Err(self.refuse("the command must not start with '-'"));
        }
        if self.command_line().len() > MAX_COMMAND_LINE_CHARS {
            return Err(self.refuse(format!(
                "the command line is longer than {MAX_COMMAND_LINE_CHARS} characters, too long to show an approver"
            )));
        }
        Ok(())
    }

    fn check_variables(&self) -> Result<(), CapabilityError> {
        let plain = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
        let valid = |name: &String| !name.is_empty() && name.chars().all(plain);
        if self.env.len() > MAX_ENV_NAMES || !self.env.iter().all(valid) {
            return Err(self.refuse(format!(
                "env must list up to {MAX_ENV_NAMES} upper-case variable NAMES"
            )));
        }
        if let Some(name) = self.env.iter().find(|name| is_loader_variable(name)) {
            return Err(self.refuse(format!(
                "{name} changes how programs load code and cannot be passed on"
            )));
        }
        if self.env.join(", ").len() > MAX_ENV_LIST_CHARS {
            return Err(self.refuse(format!(
                "the variable names are longer than {MAX_ENV_LIST_CHARS} characters together"
            )));
        }
        Ok(())
    }

    fn check_limits(&self) -> Result<(), CapabilityError> {
        let tools = self.allowed_tools.as_deref().unwrap_or_default();
        if tools.len() > MAX_ALLOWED_TOOLS || !tools.iter().all(|tool| valid_tool_name(tool)) {
            return Err(self.refuse(format!(
                "allowed_tools lists up to {MAX_ALLOWED_TOOLS} plain tool names (letters, digits, '_', '-', '.', ':')"
            )));
        }
        let range = 1..=MAX_TIMEOUT_SECS;
        if self.timeout_secs.is_some_and(|secs| !range.contains(&secs)) {
            return Err(self.refuse(format!("timeout_secs must be 1 to {MAX_TIMEOUT_SECS}")));
        }
        Ok(())
    }
}

pub(super) fn invalid(detail: impl Into<String>) -> CapabilityError {
    CapabilityError::InvalidInput {
        detail: detail.into(),
    }
}

/// Printable ASCII only: nothing invisible or reordering, and one column per character, so the
/// length limits are the width a question needs.
fn is_plain(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_graphic() || c == ' ')
}

/// A server name is one token of the text a lease is matched against.
pub fn valid_server_name(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_');
    !name.is_empty() && name.len() <= MAX_NAME_CHARS && name.chars().all(plain)
}

/// So is a tool name.
pub fn valid_tool_name(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':');
    !name.is_empty() && name.len() <= MAX_TOOL_NAME_CHARS && name.chars().all(plain)
}

/// Variables that decide which code or which programs a program loads. They would be passed on
/// with the person's own value, to a program the project chose.
fn is_loader_variable(name: &str) -> bool {
    const EXACT: [&str; 20] = [
        "PATH",
        "NODE_OPTIONS",
        "NODE_PATH",
        "PYTHONPATH",
        "PYTHONHOME",
        "PYTHONSTARTUP",
        "PYTHONINSPECT",
        "BASH_ENV",
        "ENV",
        "IFS",
        "SHELLOPTS",
        "PROMPT_COMMAND",
        "PERL5LIB",
        "PERL5OPT",
        "RUBYLIB",
        "RUBYOPT",
        "JAVA_TOOL_OPTIONS",
        "JDK_JAVA_OPTIONS",
        "_JAVA_OPTIONS",
        "CLASSPATH",
    ];
    EXACT.contains(&name) || name.starts_with("LD_") || name.starts_with("DYLD_")
}

/// One kind of server list.
pub(super) trait Entry: DeserializeOwned {
    /// Where the list is, for messages.
    const FILE: &'static str;
    const KEYS: &'static [&'static str];
    fn server(&self) -> &ServerConfig;
    fn validate(&self) -> Result<(), CapabilityError>;
}

#[derive(Deserialize)]
struct File<T> {
    servers: Vec<T>,
}

/// Every entry of `{"servers": [..]}`. One bad entry refuses the whole list.
pub(super) fn parse_servers<T: Entry>(bytes: &[u8]) -> Result<Vec<T>, CapabilityError> {
    let file = T::FILE;
    let not_valid = |error: serde_json::Error| invalid(format!("{file} is not valid: {error}"));
    let value: Value = serde_json::from_slice(bytes).map_err(not_valid)?;
    check_keys(&value, &["servers"], file)?;
    let entries = value.get("servers").and_then(Value::as_array);
    for entry in entries.into_iter().flatten() {
        check_keys(entry, T::KEYS, file)?;
    }
    // From the text again, not from `value`: that keeps the last of two equal keys, this
    // refuses them.
    let servers = serde_json::from_slice::<File<T>>(bytes)
        .map_err(not_valid)?
        .servers;
    if servers.len() > MAX_SERVERS {
        return Err(invalid(format!(
            "{file} lists more than {MAX_SERVERS} servers"
        )));
    }
    let mut seen = BTreeSet::new();
    for entry in &servers {
        entry.validate()?;
        if !seen.insert(entry.server().name.as_str()) {
            return Err(entry.server().refuse("the name appears twice"));
        }
    }
    Ok(servers)
}

fn check_keys(value: &Value, known: &[&str], file: &str) -> Result<(), CapabilityError> {
    let mut keys = value.as_object().into_iter().flat_map(|map| map.keys());
    match keys.find(|key| !known.contains(&key.as_str())) {
        Some(key) => Err(invalid(format!(
            "{file}: unknown field {key:?} (allowed: {})",
            known.join(", ")
        ))),
        None => Ok(()),
    }
}

/// The entry called `name`, or an error that says which list it is missing from.
pub(super) fn find<T: Entry>(entries: Vec<T>, name: &str) -> Result<T, CapabilityError> {
    entries
        .into_iter()
        .find(|entry| entry.server().name == name)
        .ok_or_else(|| CapabilityError::NotFound {
            requested: format!("server '{name}' (not listed in {})", T::FILE),
        })
}
