use super::{not_trusted, read_config, record, ConfigKind, MissingConfig};
use anyhow::{bail, Context, Result};
use clap::Subcommand;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

pub(super) const MAX_REVIEW_BYTES: usize = 8 * 1024;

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
                record::revoke(&record::store_dir()?, &root, kind)?;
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
        let result = record::store_dir()
            .map_err(|_| not_trusted(kind, "no trust store available"))
            .and_then(|store| record::trusted_bytes(&store, &root, kind));
        let state = match result {
            Ok(_) => "trusted".to_string(),
            Err(error) if error.is::<MissingConfig>() => "not present".to_string(),
            Err(error) => format!("NOT trusted: {error}"),
        };
        println!("{:<12} {state}", kind.label());
    }
    Ok(())
}

pub(super) fn review_text(root: &Path, kind: ConfigKind) -> Result<(String, String)> {
    let (bytes, hash) = read_config(root, kind)?;
    if bytes.len() > MAX_REVIEW_BYTES {
        bail!(
            "{} is larger than {MAX_REVIEW_BYTES} bytes; it is too long to review here",
            kind.file_name()
        );
    }
    let text = printable(&String::from_utf8_lossy(&bytes));
    Ok((
        format!("{}:\n{text}\n\nsha256 {hash}", kind.path(root).display()),
        hash,
    ))
}

pub(super) fn confirm_and_allow(
    store: &Path,
    root: &Path,
    kind: ConfigKind,
    interactive: bool,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> Result<bool> {
    if !interactive {
        bail!(
            "confirming a configuration must be done by a person in a terminal (stdin is not one)"
        );
    }
    let (shown, hash) = review_text(root, kind)?;
    writeln!(output, "{shown}\n")?;
    write!(
        output,
        "Trust this exact content for {}? Type 'yes' to confirm: ",
        kind.file_name()
    )?;
    output.flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    if answer.trim() != "yes" {
        bail!("not confirmed; nothing was recorded");
    }
    record::allow_hash(store, root, kind, &hash)
}

fn allow(kind: &str) -> Result<()> {
    if crate::inside_agent_command() {
        bail!("this was started by an agent's command; a person must run `yana-rt trust allow` in their own terminal");
    }
    let (root, kind) = (project_root()?, parse_kind(kind)?);
    let store = record::store_dir()?;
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

pub(super) fn printable(text: &str) -> String {
    text.chars()
        .map(|c| {
            if (c.is_control() && c != '\n') || is_invisible_format_char(c) {
                '?'
            } else {
                c
            }
        })
        .collect()
}

/// Unicode characters that invisibly change how review text is laid out or displayed.
fn is_invisible_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'..='\u{200F}' // zero-width and left/right marks
            | '\u{2028}'..='\u{202E}' // separators, embeddings, and overrides
            | '\u{2060}'..='\u{206F}' // invisible operators, isolates, and other format characters
            | '\u{FEFF}' // byte order mark
            | '\u{00AD}' // soft hyphen
            | '\u{034F}' // combining grapheme joiner
            | '\u{061C}' // Arabic letter mark
            | '\u{115F}'..='\u{1160}' // Hangul fillers
            | '\u{17B4}'..='\u{17B5}' // Khmer inherent vowels
            | '\u{180B}'..='\u{180E}' // Mongolian selectors and separator
            | '\u{2800}' // blank Braille pattern
            | '\u{3164}' // Hangul filler
            | '\u{FE00}'..='\u{FE0F}' // variation selectors
            | '\u{FFA0}' // halfwidth Hangul filler
            | '\u{FFF9}'..='\u{FFFB}' // interlinear annotation
            | '\u{E0000}'..='\u{E007F}' // tag characters
            | '\u{E0100}'..='\u{E01EF}' // variation selectors supplement
    )
}
