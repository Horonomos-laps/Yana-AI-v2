use std::process::ExitCode;

use clap::{error::ErrorKind, Parser, Subcommand};

#[path = "yana-rt/credential.rs"]
mod credential;
#[path = "yana-rt/key_store.rs"]
mod key_store;
#[path = "yana-rt/presence.rs"]
mod presence;
#[path = "yana-rt/removal_record.rs"]
mod removal_record;

#[derive(Parser)]
#[command(name = "yana-rt", about = "Manage Yana runtime credentials")]
struct Cli {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    Os {
        #[command(subcommand)]
        action: OsAction,
    },
}

#[derive(Subcommand)]
enum OsAction {
    Credential {
        #[command(subcommand)]
        action: CredentialAction,
    },
}

#[derive(Subcommand)]
enum CredentialAction {
    /// Show credential presence.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Save a provider key read from standard input.
    Set {
        #[arg(long)]
        if_absent: bool,
        provider: String,
        #[arg(hide = true, trailing_var_arg = true, allow_hyphen_values = true)]
        extra: Vec<String>,
    },
    /// Print a provider's model list, fetched with its stored key
    Models {
        /// Provider ID from the catalog
        provider: String,
        #[arg(hide = true, trailing_var_arg = true, allow_hyphen_values = true)]
        extra: Vec<String>,
    },
    /// Remove a stored provider key.
    Remove {
        provider: String,
        #[arg(hide = true, trailing_var_arg = true, allow_hyphen_values = true)]
        extra: Vec<String>,
    },
}

fn parse_cli() -> Cli {
    match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) if matches!(error.kind(), ErrorKind::DisplayHelp) => error.exit(),
        Err(_) => {
            // An unexpected argument could be a credential typed by mistake.
            eprintln!("Usage: yana-rt os credential status [--json]");
            eprintln!("       yana-rt os credential set [--if-absent] <provider>");
            eprintln!("       yana-rt os credential models <provider>");
            eprintln!("       yana-rt os credential remove <provider>");
            std::process::exit(2);
        }
    }
}

fn main() -> ExitCode {
    let Action::Os {
        action: OsAction::Credential { action },
    } = parse_cli().action;
    let result = match action {
        CredentialAction::Status { json } => {
            credential::status(json, std::io::stdout().lock()).map(|()| ExitCode::SUCCESS)
        }
        CredentialAction::Set {
            if_absent,
            provider,
            extra,
        } => key_store::cmd_set(&provider, if_absent, &extra),
        CredentialAction::Models { provider, extra } => {
            key_store::models::cmd_models(&provider, &extra).map(|()| ExitCode::SUCCESS)
        }
        CredentialAction::Remove { provider, extra } => {
            key_store::cmd_remove(&provider, &extra).map(|()| ExitCode::SUCCESS)
        }
    };
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("[os] {error:#}");
            ExitCode::from(2)
        }
    }
}
