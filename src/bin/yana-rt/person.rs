//! What only a person may do: they say yes themselves, in a terminal of their own.

use anyhow::{bail, Result};
use std::io::{self, BufRead, IsTerminal, Write};

/// An error unless a person confirms. `command` is what they should run themselves.
pub(crate) fn confirm(question: &str, command: &str) -> Result<()> {
    if crate::inside_agent_command() {
        bail!("this was started by an agent's command; a person must run `{command}` in their own terminal");
    }
    let stdin = io::stdin();
    if !(stdin.is_terminal() && io::stdout().is_terminal()) {
        bail!("only a person in a terminal can do this: `{command}`");
    }
    print!("{question} Type 'yes' to confirm: ");
    io::stdout().flush()?;
    let mut answer = String::new();
    stdin.lock().read_line(&mut answer)?;
    if answer.trim() != "yes" {
        bail!("not confirmed; nothing was changed");
    }
    Ok(())
}

/// Who runs this, for a record that people read. It proves nothing.
pub(crate) fn name() -> String {
    if crate::inside_agent_command() {
        return "an agent's command".into();
    }
    std::env::var("USER")
        .ok()
        .filter(|name| !name.trim().is_empty() && !name.chars().any(char::is_control))
        .unwrap_or_else(|| "unknown".into())
}
