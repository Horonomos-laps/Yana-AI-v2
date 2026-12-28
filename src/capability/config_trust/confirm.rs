//! What a person is shown before confirming, and the confirmation itself.

use super::{read_config, record, ConfigKind};
use anyhow::{bail, Result};
use std::io::{BufRead, Write};
use std::path::Path;

/// Most of the file shown for review. A longer file is refused, not shown cut off.
pub(super) const MAX_REVIEW_BYTES: usize = 8 * 1024;

/// What a person is shown, and the hash of exactly those bytes (from one read).
pub fn review_text(root: &Path, kind: ConfigKind) -> Result<(String, String)> {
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

/// Refuses unless a person is at a terminal and types `yes`. What is recorded is the hash of the
/// bytes that were shown: a file rewritten while the person was reading is refused.
pub fn confirm_and_allow(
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

/// Control, invisible and direction-changing characters become `?`: what is printed must neither
/// rewrite the terminal nor hide or reorder what a person reads.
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
pub fn is_invisible_format_char(c: char) -> bool {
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
