//! `yana-rt halt`: stop all work of Yana's runtime in this project, and let it go on again.

use anyhow::{Context, Result};
use clap::Subcommand;
use yana_guard::runtime::{HaltStatus, HaltStore};

#[derive(Subcommand)]
pub(crate) enum HaltAction {
    /// Whether work is stopped in this project.
    Status,
    /// Stop: no turn starts and no tool runs until a person lifts it.
    On {
        #[arg(long)]
        reason: String,
    },
    /// Lift the stop. Asks for confirmation in a terminal.
    Off,
}

impl HaltAction {
    pub(crate) fn run(self) -> Result<()> {
        let root = std::env::current_dir().context("cannot resolve project root")?;
        let store = HaltStore::for_user()?;
        match self {
            Self::Status => {
                println!("{}", describe(store.status(&root)?));
                Ok(())
            }
            // Anyone may stop, an agent too: that is always the safe direction.
            Self::On { reason } => {
                let new = store.engage(
                    &root,
                    &crate::person::name(),
                    reason.trim(),
                    chrono::Utc::now(),
                )?;
                println!(
                    "{}",
                    if new {
                        "Stopped."
                    } else {
                        "Was stopped already."
                    }
                );
                Ok(())
            }
            Self::Off => {
                crate::person::confirm(
                    &format!("Let Yana work in {} again?", root.display()),
                    "yana-rt halt off",
                )?;
                let removed = store.release(&root)?;
                println!(
                    "{}",
                    if removed {
                        "Lifted."
                    } else {
                        "It was not stopped."
                    }
                );
                Ok(())
            }
        }
    }
}

fn describe(status: HaltStatus) -> &'static str {
    match status {
        HaltStatus::Clear => "clear",
        HaltStatus::Active => "stopped",
        HaltStatus::Unknown => "unknown (treated as stopped)",
    }
}
