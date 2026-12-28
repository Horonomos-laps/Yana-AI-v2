//! Text for a person who has to decide on it: what cannot be seen is spelled out.

use crate::capability::untrusted::is_invisible_format_char;

/// `text` on one line. Control, invisible and direction-changing characters, and every white
/// space other than a plain space, become `\u{..}`: nothing can hide, move or imitate a part.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let unseen = c.is_control() || is_invisible_format_char(c) || c.is_whitespace();
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c != ' ' && unseen => out.extend(c.escape_unicode()),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_seen_is_spelled_out() {
        assert_eq!(visible("a\u{1b}[2Kb"), "a\\u{1b}[2Kb");
        assert_eq!(visible("x\u{202e}y\u{200b}z"), "x\\u{202e}y\\u{200b}z");
        assert_eq!(visible("a\nb\r\tc"), "a\\nb\\r\\tc");
        // Looks like a space, and is not one.
        assert_eq!(visible("a\u{a0}b\u{3000}c"), "a\\u{a0}b\\u{3000}c");
    }

    #[test]
    fn ordinary_text_of_any_language_stays_as_it_is() {
        let text = "Tệp của tôi, 한국어, 🌿 {a} \"b\" 'c' \\d";
        assert_eq!(visible(text), text);
    }
}
