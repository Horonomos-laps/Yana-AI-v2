//! `yana-rt halt`: stop all work of Yana's runtime in this project, and let it go on again.

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use std::io::{self, BufRead, IsTerminal, Write};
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
                let new = store.engage(&root, &who(), reason.trim(), chrono::Utc::now())?;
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
                if crate::inside_agent_command() {
                    bail!("this was started by an agent's command; a person must run `yana-rt halt off` in their own terminal");
                }
                let stdin = io::stdin();
                if !(stdin.is_terminal() && io::stdout().is_terminal()) {
                    bail!("a stop is lifted by a person in a terminal");
                }
                print!(
                    "Let Yana work in {} again? Type 'yes' to confirm: ",
                    root.display()
                );
                io::stdout().flush()?;
                let mut answer = String::new();
                stdin.lock().read_line(&mut answer)?;
                if answer.trim() != "yes" {
                    bail!("not confirmed; nothing was changed");
                }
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

fn who() -> String {
    if crate::inside_agent_command() {
        return "an agent's command".into();
    }
    std::env::var("USER")
        .ok()
        .filter(|name| !name.trim().is_empty() && !name.chars().any(char::is_control))
        .unwrap_or_else(|| "unknown".into())
}
