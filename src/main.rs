//! `yana-guard`: runs one guard as a Claude Code (or Codex, Gemini, Cursor) hook.
//! It reads the tool-call payload on stdin and answers on stdout, exit code 2 blocks.

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use yana_guard::ci::{self, CiAction};
use yana_guard::design::{self, DesignAction};
use yana_guard::evidence::{self, EvidenceAction};
use yana_guard::filescan::{self, FilescanAction};
use yana_guard::guard::{dispatch, GuardAction};
use yana_guard::harness::{self, HarnessAction};
use yana_guard::hunt::{self, HuntAction};
use yana_guard::map::{self, MapAction};
use yana_guard::observability::{self, ObservabilityAction};
use yana_guard::research::{self, ResearchAction};
use yana_guard::route::{self, RouteAction};
use yana_guard::{audit, install};

#[derive(Parser)]
#[command(
    name = "yana-guard",
    version,
    about = "Command and path guards for AI coding agents"
)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    #[command(flatten)]
    Guard(GuardAction),
    /// Signed receipts: run a command and sign its output, or verify a receipt with a public key.
    Evidence {
        #[command(subcommand)]
        action: EvidenceAction,
    },
    /// Check the agent and skill files a project carries (read-only).
    Harness {
        #[command(subcommand)]
        action: HarnessAction,
    },
    /// Tool-call activity summarised from the audit log (read-only).
    Observability {
        #[command(subcommand)]
        action: ObservabilityAction,
    },
    /// Decide whether a task may go to a cloud model or must stay local, by how sensitive it looks.
    Route {
        #[command(subcommand)]
        action: RouteAction,
    },
    /// Design helpers: fetch a page safely (private addresses refused) and read design tokens.
    Design {
        #[command(subcommand)]
        action: DesignAction,
    },
    /// Record and rank research notes.
    Research {
        #[command(subcommand)]
        action: ResearchAction,
    },
    /// Scan files for risky content.
    Filescan {
        #[command(subcommand)]
        action: FilescanAction,
    },
    /// Security hunt over a project: secrets, code, dependencies and supply chain.
    Hunt {
        #[command(subcommand)]
        action: HuntAction,
    },
    /// Show the agent's blast radius: what an AI agent can reach in a project.
    Map {
        #[command(subcommand)]
        action: MapAction,
    },
    /// Check CI/CD workflows for security and reliability issues.
    Ci {
        #[command(subcommand)]
        action: CiAction,
    },
    /// PostToolUse hook: append the tool call to the hash-chained audit log. Never blocks.
    AuditLog,
    /// Check the audit log chain. Exit 0 intact, 1 broken, 2 log missing or unreadable.
    AuditVerify {
        /// Log file; defaults to .claude/state/audit-chain.log under CLAUDE_PROJECT_DIR or the current directory
        #[arg(long)]
        log: Option<PathBuf>,
    },
    /// Register the default hooks in a project's .claude/settings.json.
    Install {
        /// Project folder (default: the current directory)
        #[arg(long)]
        project: Option<PathBuf>,
        /// The yana-guard binary the hooks should run (default: this one)
        #[arg(long)]
        binary: Option<PathBuf>,
        /// Print the hooks that would be written and change nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove the hooks that install added. Hooks you wrote yourself are left alone.
    Uninstall {
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Show whether each default hook is registered.
    Status {
        #[arg(long)]
        project: Option<PathBuf>,
        #[arg(long)]
        binary: Option<PathBuf>,
    },
}

fn main() {
    match Cli::parse().action {
        Action::Guard(action) => dispatch(action),
        Action::Evidence { action } => evidence::dispatch(action),
        Action::Harness { action } => std::process::exit(harness::dispatch(action)),
        Action::Observability { action } => match action {
            ObservabilityAction::Show { last, json } => {
                observability::cmd_observability_show(last, json)
            }
            ObservabilityAction::Breakdown { by, last } => {
                observability::cmd_observability_breakdown(by, last)
            }
        },
        Action::Route { action } => route::dispatch(action),
        Action::Design { action } => design::dispatch(action),
        Action::Research { action } => research::dispatch(action),
        Action::Filescan { action } => filescan::dispatch(action),
        Action::Hunt { action } => hunt::dispatch(action),
        Action::Map { action } => map::dispatch(action),
        Action::Ci { action } => ci::dispatch(action),
        Action::AuditLog => std::process::exit(audit::cmd_audit_log()),
        Action::AuditVerify { log } => std::process::exit(audit::cmd_audit_verify(log)),
        Action::Install {
            project,
            binary,
            dry_run,
        } => std::process::exit(install::cmd_install(project, binary, dry_run)),
        Action::Uninstall { project } => std::process::exit(install::cmd_uninstall(project)),
        Action::Status { project, binary } => {
            std::process::exit(install::cmd_status(project, binary))
        }
    }
}
