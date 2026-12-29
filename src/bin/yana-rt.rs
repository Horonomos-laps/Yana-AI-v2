use std::process::ExitCode;
use std::time::Duration;

use clap::{error::ErrorKind, Parser, Subcommand};
use yana_guard::capability::command::AGENT_CHILD_ENV;

#[path = "yana-rt/authority.rs"]
mod authority;
#[path = "yana-rt/chat.rs"]
mod chat;
#[path = "yana-rt/credential.rs"]
mod credential;
#[path = "yana-rt/halt.rs"]
mod halt;
#[path = "yana-rt/host/mod.rs"]
mod host;
#[path = "yana-rt/key_store.rs"]
mod key_store;
#[path = "yana-rt/lease.rs"]
mod lease;
#[path = "yana-rt/level.rs"]
mod level;
#[path = "yana-rt/person.rs"]
mod person;
#[path = "yana-rt/presence.rs"]
mod presence;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
#[path = "yana-rt/program.rs"]
mod program;
#[path = "yana-rt/removal_record.rs"]
mod removal_record;
#[path = "yana-rt/trust.rs"]
mod trust;

const STATUS_TIMEOUT: Duration = Duration::from_millis(3800);

fn inside_agent_command() -> bool {
    std::env::var_os(AGENT_CHILD_ENV).is_some()
}

#[derive(Parser)]
#[command(
    name = "yana-rt",
    about = "Inspect host status and signed records, and manage Yana credentials, configuration trust, and capability leases"
)]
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
    /// Talk to a model about this project.
    Chat(chat::ChatArgs),
    /// Review and confirm repository-supplied configuration.
    Trust {
        #[command(subcommand)]
        action: trust::TrustAction,
    },
    /// List or revoke capability leases.
    Lease {
        #[command(subcommand)]
        action: lease::LeaseAction,
    },
    /// Stop all work in this project, or let it go on again.
    Halt {
        #[command(subcommand)]
        action: halt::HaltAction,
    },
    /// How much Yana may do in this project without asking.
    Level {
        #[command(subcommand)]
        action: level::LevelAction,
    },
    /// Read and verify the signed records of what was allowed and what ran.
    Authority {
        #[command(subcommand)]
        action: authority::AuthorityAction,
    },
}

#[derive(Subcommand)]
enum OsAction {
    Credential {
        #[command(subcommand)]
        action: CredentialAction,
    },
    /// Inspect the normalized host profile and platform capabilities.
    Host {
        #[command(subcommand)]
        action: host::HostAction,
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
            eprintln!("       yana-rt os host status [--json]");
            eprintln!("       yana-rt chat [--provider <id>] [--model <id>] [--url <address>] [--resume <session>] [--plan]");
            eprintln!("       yana-rt trust status");
            eprintln!("       yana-rt trust {{allow|show|revoke}} <kind>");
            eprintln!("       yana-rt lease list [--json]");
            eprintln!("       yana-rt lease revoke <id> [--json]");
            eprintln!("       yana-rt halt {{status|off}}");
            eprintln!("       yana-rt halt on --reason <text>");
            eprintln!("       yana-rt level get [--json]");
            eprintln!("       yana-rt level set <1-5> [--json]");
            eprintln!("       yana-rt authority {{receipts|executions}} [--last <n>] [--json]");
            eprintln!("       yana-rt authority verify [--public-key <file>] [--strict] [--json]");
            std::process::exit(2);
        }
    }
}

fn main() -> ExitCode {
    let (command, result) = match parse_cli().action {
        Action::Os {
            action: OsAction::Credential { action },
        } => ("os", run_credential(action)),
        Action::Os {
            action: OsAction::Host { action },
        } => ("os", action.run().map(|()| ExitCode::SUCCESS)),
        Action::Chat(args) => ("chat", args.run()),
        Action::Trust { action } => ("trust", action.run().map(|()| ExitCode::SUCCESS)),
        Action::Lease { action } => ("lease", action.run().map(|()| ExitCode::SUCCESS)),
        Action::Halt { action } => ("halt", action.run().map(|()| ExitCode::SUCCESS)),
        Action::Level { action } => ("level", action.run().map(|()| ExitCode::SUCCESS)),
        Action::Authority { action } => ("authority", Ok(action.run())),
    };
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("[{command}] {error:#}");
            ExitCode::from(2)
        }
    }
}

fn run_credential(action: CredentialAction) -> anyhow::Result<ExitCode> {
    match action {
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
    }
}
