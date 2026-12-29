//! `yana-rt level`: how much Yana may do in this project without asking.
//!
//! The report says whether a level is enforced or only observed, so that no screen shows a
//! level as protection that is not applied.

use anyhow::{Context, Result};
use clap::Subcommand;
use yana_guard::runtime::level::ControlLevel;
use yana_guard::runtime::{LevelRecord, LevelStore, MAX_ENFORCED_LEVEL};

#[derive(Subcommand)]
pub(crate) enum LevelAction {
    /// The level of this project.
    Get {
        #[arg(long)]
        json: bool,
    },
    /// Change it, from 1 (ask about everything) to 5. Raising it asks for confirmation in a
    /// terminal.
    Set {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=5))]
        level: u8,
        #[arg(long)]
        json: bool,
    },
}

/// The level that applies, and the record it comes from or why that cannot be used.
struct Current {
    level: ControlLevel,
    record: Option<LevelRecord>,
    problem: Option<String>,
}

impl LevelAction {
    pub(crate) fn run(self) -> Result<()> {
        let root = std::env::current_dir().context("cannot resolve project root")?;
        let store = LevelStore::for_user()?;
        let current = || match store.read(&root) {
            Ok(record) => Current {
                level: record.as_ref().map_or(ControlLevel::default(), |r| r.level),
                record,
                problem: None,
            },
            Err(error) => Current {
                level: ControlLevel::Strict,
                record: None,
                problem: Some(format!("{error:#}")),
            },
        };
        let json = match self {
            Self::Get { json } => json,
            Self::Set { level, json } => {
                let new = ControlLevel::from_number(level).context("not a level")?;
                // Anyone may make it stricter, an agent too: that is the safe direction.
                if new > current().level {
                    crate::person::confirm(
                        &format!("Raise the level of {} to {level}?", root.display()),
                        &format!("yana-rt level set {level}"),
                    )?;
                }
                store.write(&root, new, &crate::person::name(), chrono::Utc::now())?;
                json
            }
        };
        let current = current();
        if json {
            println!("{}", serde_json::to_string_pretty(&current.report())?);
        } else {
            println!("{}", current.in_words());
        }
        Ok(())
    }
}

impl Current {
    fn report(&self) -> serde_json::Value {
        serde_json::json!({
            "level": self.level.number(),
            "name": self.level,
            "enforced": self.level <= MAX_ENFORCED_LEVEL,
            "enforced_up_to": MAX_ENFORCED_LEVEL.number(),
            "set_by": self.record.as_ref().map(|record| &record.set_by),
            "set_at": self.record.as_ref().map(|record| record.set_at),
            "problem": self.problem,
        })
    }

    fn in_words(&self) -> String {
        let number = self.level.number();
        let highest = MAX_ENFORCED_LEVEL.number();
        let mut text = if self.level <= MAX_ENFORCED_LEVEL {
            format!("control level {number}")
        } else {
            format!("control level {number}, observed only: what it would allow is recorded, and level {highest} applies")
        };
        if let Some(problem) = &self.problem {
            text.push_str(&format!(
                "\nwarning: the record cannot be used, so the strictest level applies: {problem}"
            ));
        }
        text
    }
}
