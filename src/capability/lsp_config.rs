//! Which language servers a project lists, in `.yana-ai/lsp-servers.json`: the entries of the MCP
//! list plus the kinds of file each server answers for. The same rules apply, and nothing is used
//! before a person has confirmed this exact content (`yana-rt trust allow lsp-servers`).

use super::config_trust::{confirmed_bytes, ConfigKind};
use super::error::CapabilityError;
use super::server_list::{find, parse_servers, Entry, ServerConfig};
use serde::Deserialize;
use std::path::Path;

const MAX_EXTENSIONS: usize = 16;
const MAX_EXTENSION_CHARS: usize = 16;
/// Language servers read the whole project before they can answer: longer than for MCP.
pub const DEFAULT_TIMEOUT_SECS: u64 = 60;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct LspServer {
    #[serde(flatten)]
    pub server: ServerConfig,
    /// Without the dot, such as `rs`. An empty list means any file.
    #[serde(default)]
    pub extensions: Vec<String>,
}

impl Entry for LspServer {
    const FILE: &'static str = ".yana-ai/lsp-servers.json";
    const KEYS: &'static [&'static str] = &[
        "name",
        "command",
        "args",
        "env",
        "timeout_secs",
        "extensions",
    ];

    fn server(&self) -> &ServerConfig {
        &self.server
    }

    fn validate(&self) -> Result<(), CapabilityError> {
        self.server.validate()?;
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '+';
        let valid = |extension: &String| {
            !extension.is_empty()
                && extension.len() <= MAX_EXTENSION_CHARS
                && extension.chars().all(plain)
        };
        if self.extensions.len() > MAX_EXTENSIONS || !self.extensions.iter().all(valid) {
            return Err(self.server.refuse(format!(
                "extensions must be up to {MAX_EXTENSIONS} short lower-case names such as \"rs\" (no dot)"
            )));
        }
        Ok(())
    }
}

impl LspServer {
    pub fn timeout_secs(&self) -> u64 {
        self.server.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS)
    }

    pub fn check_extension(&self, path: &str) -> Result<(), CapabilityError> {
        let extension = Path::new(path).extension().and_then(|text| text.to_str());
        let extension = extension.unwrap_or("").to_ascii_lowercase();
        if self.extensions.is_empty() || self.extensions.contains(&extension) {
            return Ok(());
        }
        Err(self.server.refuse(format!(
            "listed for .{} files, not for {path:?}",
            self.extensions.join(", .")
        )))
    }
}

/// The server called `name`. Its command is still as written: whoever starts it must first turn
/// it into the program that will run, with `program_path::resolve_program`.
pub fn find_lsp_server(root: &Path, name: &str) -> Result<LspServer, CapabilityError> {
    find(
        parse_servers(&confirmed_bytes(root, ConfigKind::LspServers)?)?,
        name,
    )
}

#[cfg(test)]
mod tests;
