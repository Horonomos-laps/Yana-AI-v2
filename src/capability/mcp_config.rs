//! Which external MCP servers a project lists, in `.yana-ai/mcp-servers.json`.
//!
//! The file can come with a cloned project. Nothing in it is used before a person has confirmed
//! this exact content (`yana-rt trust allow mcp-servers`), an agent's file writes cannot change
//! it, and each call still needs approval.

use super::config_trust::{confirmed_bytes, ConfigKind};
use super::error::CapabilityError;
use super::program_path::{canonical_home, repository_bounds, resolve_program};
use super::server_list::{find, parse_servers, Entry};
pub use super::server_list::{valid_server_name, valid_tool_name, ServerConfig};
use std::ffi::OsStr;
use std::path::Path;

/// For a server that does not say how long a call may take.
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;

impl Entry for ServerConfig {
    const FILE: &'static str = ".yana-ai/mcp-servers.json";
    const KEYS: &'static [&'static str] = &[
        "name",
        "command",
        "args",
        "env",
        "timeout_secs",
        "allowed_tools",
    ];

    fn server(&self) -> &ServerConfig {
        self
    }

    fn validate(&self) -> Result<(), CapabilityError> {
        ServerConfig::validate(self)
    }
}

/// The server called `name`, with its command as the program that will really run.
pub fn find_server(root: &Path, name: &str) -> Result<ServerConfig, CapabilityError> {
    find_server_with_path(root, name, std::env::var_os("PATH").as_deref())
}

fn find_server_with_path(
    root: &Path,
    name: &str,
    path: Option<&OsStr>,
) -> Result<ServerConfig, CapabilityError> {
    let bytes = confirmed_bytes(root, ConfigKind::McpServers)?;
    let mut server: ServerConfig = find(parse_servers(&bytes)?, name)?;
    let project = repository_bounds(root, canonical_home().as_deref()).ok_or_else(|| {
        CapabilityError::NotFound {
            requested: root.display().to_string(),
        }
    })?;
    server.command = resolve_program(&server.command, &project, path)?;
    // The full path is what a person is shown, so it must pass the same rules.
    server.validate()?;
    Ok(server)
}

#[cfg(test)]
mod tests;
