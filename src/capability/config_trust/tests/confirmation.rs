use super::*;
use std::io::{self, BufRead, Cursor};

fn confirm(fx: &Fixture, interactive: bool, typed: &str) -> Result<bool> {
    let mut shown = Vec::new();
    let result = confirm::confirm_and_allow(
        &fx.store,
        &fx.root,
        WEB,
        interactive,
        &mut Cursor::new(typed),
        &mut shown,
    );
    if let Ok(true) = result {
        let shown = String::from_utf8(shown).unwrap();
        assert!(shown.contains(SEARCH) && shown.contains("sha256 "));
    }
    result
}

#[test]
fn only_a_person_at_a_terminal_typing_yes_can_confirm() {
    let fx = Fixture::new();
    assert!(confirm(&fx, false, "yes\n").is_err());
    assert!(fx.trusted(WEB).is_err());
    for wrong in ["", "y\n", "YES\n", "no\n", "yes please\n", "\n"] {
        assert!(confirm(&fx, true, wrong).is_err(), "{wrong:?}");
    }
    assert!(fx.trusted(WEB).is_err());
    assert!(confirm(&fx, true, "yes\n").unwrap());
    assert!(fx.trusted(WEB).is_ok());
}

#[test]
fn review_filters_terminal_controls_and_enforces_its_size_limit() {
    let fx = Fixture::new();
    fx.rewrite(WEB, &format!("{SEARCH}\u{1b}[2J\u{7}"));
    let (shown, _) = confirm::review_text(&fx.root, WEB).unwrap();
    assert!(shown.contains("?[2J?"));
    assert!(!shown.contains(['\u{1b}', '\u{7}']));
    let maximum = " ".repeat(confirm::MAX_REVIEW_BYTES);
    fx.rewrite(WEB, &maximum);
    assert!(confirm::review_text(&fx.root, WEB).is_ok());
    fx.rewrite(WEB, &(maximum + " "));
    let error = confirm(&fx, true, "yes\n").unwrap_err();
    assert_eq!(
        error.to_string(),
        "web-search.json is larger than 8192 bytes; it is too long to review here"
    );
}

#[test]
fn invisible_and_direction_characters_are_shown_as_question_marks() {
    let shown = confirm::printable("a\u{202e}b\u{200b}c\u{2028}d\u{feff}e\u{1b}f\ng");
    assert_eq!(shown, "a?b?c?d?e?f\ng");
}

struct RewriteWhileReading {
    path: PathBuf,
    typed: Cursor<&'static [u8]>,
}

impl io::Read for RewriteWhileReading {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.typed.read(buffer)
    }
}

impl BufRead for RewriteWhileReading {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        fs::write(&self.path, r#"{"endpoint":"https://other.example/q"}"#)?;
        self.typed.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        self.typed.consume(amount);
    }
}

#[test]
fn a_file_rewritten_while_the_person_reads_is_refused() {
    let fx = Fixture::new();
    let mut input = RewriteWhileReading {
        path: WEB.path(&fx.root),
        typed: Cursor::new(b"yes\n"),
    };
    let error =
        confirm::confirm_and_allow(&fx.store, &fx.root, WEB, true, &mut input, &mut Vec::new())
            .unwrap_err();
    assert!(error.to_string().contains("changed after it was shown"));
    assert!(fx.trusted(WEB).is_err());
    assert!(!fx.record_path().exists());
}

#[test]
fn the_hash_a_person_is_shown_is_the_one_that_is_recorded() {
    let fx = Fixture::new();
    let (shown, hash) = confirm::review_text(&fx.root, WEB).unwrap();
    assert!(shown.ends_with(&format!("sha256 {hash}")));
    assert!(allow_hash(&fx.store, &fx.root, WEB, &hash).unwrap());
    assert_eq!(
        read_record(&fx.store, &fx.root)
            .entries
            .get(WEB.file_name()),
        Some(&hash)
    );
    assert!(allow_hash(&fx.store, &fx.root, WEB, &"0".repeat(64)).is_err());
}
