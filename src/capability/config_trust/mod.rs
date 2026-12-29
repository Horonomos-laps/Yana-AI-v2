//! A person confirms the exact bytes of repository-supplied configuration.
//!
//! `.yana-ai/web-search.json`, `mcp-servers.json` and `lsp-servers.json` live inside the project,
//! so a project you only cloned can ship them: they name a host that receives your queries, or a
//! program that will be run. None is used until a person has confirmed that exact content. The
//! confirmation is the file's SHA-256, kept outside the project. No record, another hash, an
//! unreadable store or a store inside the project all mean "not trusted".

mod confirm;
mod confirmed;
mod record;

pub use confirm::{confirm_and_allow, review_text};
pub use confirmed::confirmed_bytes;
#[cfg(test)]
pub(super) use confirmed::testing;
pub use record::{allow_hash, revoke, store_dir, trusted_bytes};

use anyhow::{anyhow, bail, Result};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{Error, ErrorKind, Read};
use std::path::{Path, PathBuf};

const MAX_CONFIG_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigKind {
    WebSearch,
    McpServers,
    LspServers,
}

impl ConfigKind {
    pub const ALL: [Self; 3] = [Self::WebSearch, Self::McpServers, Self::LspServers];

    pub fn label(self) -> &'static str {
        match self {
            Self::WebSearch => "web-search",
            Self::McpServers => "mcp-servers",
            Self::LspServers => "lsp-servers",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.label() == text)
    }

    pub fn file_name(self) -> &'static str {
        match self {
            Self::WebSearch => "web-search.json",
            Self::McpServers => "mcp-servers.json",
            Self::LspServers => "lsp-servers.json",
        }
    }

    fn human(self) -> &'static str {
        match self {
            Self::WebSearch => "web search",
            Self::McpServers => "MCP servers",
            Self::LspServers => "language servers",
        }
    }

    fn lease_capability(self) -> &'static str {
        match self {
            Self::WebSearch => "web.search",
            Self::McpServers => "mcp.call",
            Self::LspServers => "lsp.query",
        }
    }

    fn path(self, root: &Path) -> PathBuf {
        root.join(".yana-ai").join(self.file_name())
    }
}

#[derive(Debug)]
pub struct MissingConfig(ConfigKind);

impl std::fmt::Display for MissingConfig {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            output,
            "{} is not configured: there is no .yana-ai/{} in this repository",
            self.0.human(),
            self.0.file_name()
        )
    }
}

impl std::error::Error for MissingConfig {}

/// The file is there and cannot be read: not the same as "not configured".
#[derive(Debug)]
pub struct UnreadableConfig(String);

impl std::fmt::Display for UnreadableConfig {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(&self.0)
    }
}

impl std::error::Error for UnreadableConfig {}

fn not_a_file(kind: ConfigKind) -> anyhow::Error {
    UnreadableConfig(format!("{} is not a regular file", kind.file_name())).into()
}

fn config_read_error(kind: ConfigKind, error: Error) -> anyhow::Error {
    match error.kind() {
        ErrorKind::NotFound => MissingConfig(kind).into(),
        _ => UnreadableConfig(format!("read {}: {error}", kind.file_name())).into(),
    }
}

/// Hash the same bytes that are returned for review, with one bounded read.
pub fn read_config(root: &Path, kind: ConfigKind) -> Result<(Vec<u8>, String)> {
    let path = kind.path(root);
    let io = |error| config_read_error(kind, error);
    if !fs::metadata(&path).map_err(io)?.is_file() {
        return Err(not_a_file(kind));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // If the path is replaced by a FIFO after the metadata check, opening it must not block.
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(io)?;
    if !file.metadata().map_err(io)?.is_file() {
        return Err(not_a_file(kind));
    }
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.len() as u64 > MAX_CONFIG_BYTES {
        bail!(
            "{} is larger than {MAX_CONFIG_BYTES} bytes",
            kind.file_name()
        );
    }
    let hash = format!("{:x}", Sha256::digest(&bytes));
    Ok((bytes, hash))
}

pub fn not_trusted(kind: ConfigKind, why: &str) -> anyhow::Error {
    anyhow!(
        "{} is not trusted ({why}); a person must review it and run `yana-rt trust allow {}` in a terminal",
        kind.file_name(),
        kind.label()
    )
}
