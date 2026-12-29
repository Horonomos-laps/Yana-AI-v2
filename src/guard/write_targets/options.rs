//! Tells the options of a program and their values from its operands.

pub(super) fn operands(arguments: &[String]) -> Vec<String> {
    let paths = arguments.iter().filter(|w| !w.starts_with('-'));
    paths.cloned().collect()
}

/// Options whose value is the next word: a value must not pass for the destination in
/// `cp a b -S .bak`.
pub(super) struct Valued {
    pub short: &'static str,
    pub long: &'static [&'static str],
}

pub(super) const COPY: Valued = Valued {
    short: "S",
    long: &["--suffix"],
};
pub(super) const INSTALL: Valued = Valued {
    short: "Smog",
    long: &["--suffix", "--mode", "--owner", "--group"],
};
pub(super) const RSYNC: Valued = Valued {
    short: "efBMT",
    long: &[
        "--rsh",
        "--filter",
        "--exclude",
        "--include",
        "--exclude-from",
        "--include-from",
        "--files-from",
        "--backup-dir",
        "--suffix",
        "--log-file",
        "--log-file-format",
        "--out-format",
        "--partial-dir",
        "--temp-dir",
        "--compare-dest",
        "--copy-dest",
        "--link-dest",
        "--rsync-path",
        "--password-file",
        "--max-size",
        "--min-size",
        "--bwlimit",
        "--timeout",
        "--port",
        "--chmod",
        "--chown",
        "--info",
    ],
};

/// The arguments without the values of these options.
pub(super) fn without_values(arguments: &[String], valued: &Valued) -> Vec<String> {
    let mut out = Vec::new();
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        out.push(word.clone());
        if word == "--" {
            break;
        }
        let takes_next = if word.starts_with("--") {
            valued.long.contains(&word.as_str())
        } else {
            short(word).is_some_and(|letters| {
                // `-S.bak` holds its value, `-rS` takes the next word.
                letters.find(|c| valued.short.contains(c)) == Some(letters.len().wrapping_sub(1))
            })
        };
        if takes_next {
            words.next();
        }
    }
    out.extend(words.cloned());
    out
}

/// The values that `without_values` leaves out.
pub(super) fn values(arguments: &[String], valued: &Valued) -> Vec<String> {
    let mut kept = without_values(arguments, valued).into_iter().peekable();
    let dropped = |word: &&String| kept.next_if(|next| next == *word).is_none();
    arguments.iter().filter(dropped).cloned().collect()
}

/// The letters of `-abc`.
fn short(word: &str) -> Option<&str> {
    word.strip_prefix('-').filter(|rest| !rest.starts_with('-'))
}

pub(super) fn has_letter(arguments: &[String], letters: &[char]) -> bool {
    let mut words = arguments.iter().filter_map(|word| short(word));
    words.any(|word| word.contains(letters))
}

/// Programs accept a long option cut short: `--rec`.
pub(super) fn has_long(arguments: &[String], option: &str) -> bool {
    arguments
        .iter()
        .any(|w| w.len() > 2 && w.starts_with("--") && option.starts_with(w.as_str()))
}

pub(super) fn recursive(arguments: &[String]) -> bool {
    has_letter(arguments, &['r', 'R', 'a'])
        || has_long(arguments, "--recursive")
        || has_long(arguments, "--archive")
}

/// `-t folder`, `-rt folder`, `-tfolder`, `--target-directory folder` or
/// `--target-directory=folder`.
pub(super) fn target_folder(arguments: &[String]) -> Option<String> {
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        if let Some((option, folder)) = word.split_once('=') {
            if option.len() > 3 && "--target-directory".starts_with(option) {
                return Some(folder.to_string());
            }
        }
        if word.len() > 3 && "--target-directory".starts_with(word.as_str()) {
            return words.next().cloned();
        }
        if let Some((_, folder)) = short(word).and_then(|letters| letters.split_once('t')) {
            if folder.is_empty() {
                return words.next().cloned();
            }
            return Some(folder.to_string());
        }
    }
    None
}

/// `-i`, `-i.bak`, `-pi`, `--in-place`: but not an `i` in the value of another option.
pub(super) fn edits_in_place(arguments: &[String]) -> bool {
    arguments.iter().any(|word| {
        if word.starts_with("--") {
            return word.starts_with("--in-place");
        }
        short(word).is_some_and(|letters| {
            letters
                .chars()
                .take_while(|c| !matches!(c, 'e' | 'f' | 'I' | 'M' | 'm'))
                .any(|c| c == 'i')
        })
    })
}
