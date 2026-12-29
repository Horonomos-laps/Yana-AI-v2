use anyhow::{bail, Context, Result};
use clap::Subcommand;
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use yana_guard::capability::config_trust::{
    self, confirm_and_allow, not_trusted, review_text, ConfigKind, MissingConfig,
};

#[derive(Subcommand)]
pub(crate) enum TrustAction {
    /// Whether each configuration is confirmed, changed, or missing.
    Status,
    /// Print a configuration exactly as it would be trusted, with its hash.
    Show {
        /// `web-search`, `mcp-servers` or `lsp-servers`
        kind: String,
    },
    /// Confirm the current content in a terminal, revoking leases if it changed.
    Allow {
        /// `web-search`, `mcp-servers` or `lsp-servers`
        kind: String,
    },
    /// Forget a confirmation (and the leases that depended on it).
    Revoke {
        /// `web-search`, `mcp-servers` or `lsp-servers`
        kind: String,
    },
}

impl TrustAction {
    pub(crate) fn run(self) -> Result<()> {
        match self {
            Self::Status => status(),
            Self::Show { kind } => {
                println!("{}", review_text(&project_root()?, parse_kind(&kind)?)?.0);
                Ok(())
            }
            Self::Allow { kind } => allow(&kind),
            Self::Revoke { kind } => {
                let (root, kind) = (project_root()?, parse_kind(&kind)?);
                config_trust::revoke(&config_trust::store_dir()?, &root, kind)?;
                println!("Trust for {} revoked (and its leases).", kind.file_name());
                Ok(())
            }
        }
    }
}

fn parse_kind(text: &str) -> Result<ConfigKind> {
    ConfigKind::parse(text)
        .context("unknown configuration; use web-search, mcp-servers or lsp-servers")
}

fn project_root() -> Result<PathBuf> {
    std::env::current_dir().context("cannot resolve project root")
}

fn status() -> Result<()> {
    let root = project_root()?;
    for kind in ConfigKind::ALL {
        let result = config_trust::store_dir()
            .map_err(|_| not_trusted(kind, "no trust store available"))
            .and_then(|store| config_trust::trusted_bytes(&store, &root, kind));
        let state = match result {
            Ok(_) => "trusted".to_string(),
            Err(error) if error.is::<MissingConfig>() => "not present".to_string(),
            Err(error) => format!("NOT trusted: {error}"),
        };
        println!("{:<12} {state}", kind.label());
    }
    Ok(())
}

fn allow(kind: &str) -> Result<()> {
    if crate::inside_agent_command() {
        bail!("this was started by an agent's command; a person must run `yana-rt trust allow` in their own terminal");
    }
    let (root, kind) = (project_root()?, parse_kind(kind)?);
    let store = config_trust::store_dir()?;
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let interactive = stdin.is_terminal() && stdout.is_terminal();
    let changed = confirm_and_allow(
        &store,
        &root,
        kind,
        interactive,
        &mut stdin.lock(),
        &mut stdout,
    )?;
    let message = if changed {
        "Leases for this capability were revoked; grant them again if needed."
    } else {
        "Content was already trusted."
    };
    println!("\nTrusted. {message}");
    Ok(())
}
