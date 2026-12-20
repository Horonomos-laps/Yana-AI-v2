use clap::{error::ErrorKind, Parser, Subcommand};

#[path = "yana-rt/credential.rs"]
mod credential;
#[path = "yana-rt/presence.rs"]
mod presence;

#[derive(Parser)]
#[command(name = "yana-rt", about = "Inspect Yana runtime credentials")]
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
}

fn parse_cli() -> Cli {
    match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) if matches!(error.kind(), ErrorKind::DisplayHelp) => error.exit(),
        Err(_) => {
            // An unexpected argument could be a credential typed by mistake.
            eprintln!("Usage: yana-rt os credential status [--json]");
            std::process::exit(2);
        }
    }
}

fn main() -> anyhow::Result<()> {
    let Action::Os {
        action:
            OsAction::Credential {
                action: CredentialAction::Status { json },
            },
    } = parse_cli().action;
    credential::status(json, std::io::stdout().lock())
}
