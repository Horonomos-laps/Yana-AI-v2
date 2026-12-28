//! Reading from the person.

use anyhow::{Context, Result};
use std::io::{self, BufRead, Write};

/// `None` at the end of the input.
pub(super) fn read_line(prompt: &str) -> Result<Option<String>> {
    let mut out = io::stdout();
    write!(out, "{prompt}")?;
    out.flush()?;
    let mut line = String::new();
    let read = io::stdin()
        .lock()
        .read_line(&mut line)
        .context("cannot read what was typed")?;
    Ok((read > 0).then_some(line))
}

/// Whether the person types exactly `word` after they were asked.
pub(super) fn confirm(prompt: &str, word: &str) -> Result<bool> {
    discard_typed_ahead()?;
    let answer = read_line(prompt)?;
    Ok(answer.is_some_and(|answer| answer.trim() == word))
}

/// A line typed or pasted before the question was there is not an answer to it. The terminal
/// hands over one line at a time, so what waits is still in the terminal and not in `stdin`.
fn discard_typed_ahead() -> Result<()> {
    #[cfg(unix)]
    {
        // SAFETY: the call takes a descriptor and a constant and touches no memory.
        let done = unsafe { libc::tcflush(libc::STDIN_FILENO, libc::TCIFLUSH) };
        if done != 0 {
            return Err(io::Error::last_os_error()).context("cannot ask at this terminal");
        }
        Ok(())
    }
    #[cfg(not(unix))]
    anyhow::bail!("questions can only be asked on macOS and Linux for now")
}
