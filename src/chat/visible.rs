//! Text for a person who has to decide on it: what cannot be seen is spelled out.

use crate::capability::untrusted::{is_invisible_format_char, printable};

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

/// Text of a model, for a terminal: it can neither move the cursor nor change the title, the
/// clipboard or the direction of reading. Line breaks and tabs stay. The two unseen characters
/// that emoji are joined with are left out, and any other becomes `?`. Each character is looked
/// at alone, so a text may arrive in pieces.
pub fn for_terminal(text: &str) -> String {
    let parts: Vec<String> = text
        .split('\t')
        .map(|part| printable(&part.replace(['\u{200d}', '\u{fe0f}'], "")))
        .collect();
    parts.join("\t")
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
    fn a_model_cannot_steer_the_terminal() {
        let steering = "a\u{1b}]0;title\u{7}b\rc\u{9b}2Jd\u{202e}e\u{8}";
        assert_eq!(for_terminal(steering), "a?]0;title?b?c?2Jd?e?");
        let ordinary = "Tệp:\n\tlet a = 1; 🌿\n";
        assert_eq!(for_terminal(ordinary), ordinary);
        assert_eq!(for_terminal("❤\u{fe0f}"), "❤");
    }

    #[test]
    fn ordinary_text_of_any_language_stays_as_it_is() {
        let text = "Tệp của tôi, 한국어, 🌿 {a} \"b\" 'c' \\d";
        assert_eq!(visible(text), text);
    }
}
