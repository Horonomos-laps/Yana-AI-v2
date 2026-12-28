//! When two spellings are the same file name.
//!
//! macOS and Windows ignore letter case, and macOS goes further: it opens `settings.json` for
//! `ſettings.json` (a long s), and `config` for a name written with the single letter `ﬁ`. Every
//! guard that compares names must use this one comparison, on every system.

use std::path::{Path, PathBuf};

/// One spelling for all names such a file system treats as equal. Lower case alone leaves `ſ`
/// and `ﬁ` as they are, upper case alone leaves `ẞ`.
pub fn folded(name: &str) -> String {
    name.to_lowercase().to_uppercase().to_lowercase()
}

pub fn folded_path(path: &Path) -> PathBuf {
    PathBuf::from(folded(&path.to_string_lossy()))
}

/// `path` relative to `root`, when some folder on the way is the root itself under another
/// spelling. An accented letter can be stored as one character or as two, and macOS accepts
/// both, which no comparison of text here would notice. `None` when `root` does not exist.
pub fn relative_by_identity(path: &Path, root: &Path) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    path.ancestors()
        .find(|folder| folder.canonicalize().is_ok_and(|real| real == root))
        .and_then(|folder| path.strip_prefix(folder).ok())
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Measured on macOS 27 (APFS): these are all the characters outside ASCII it equates with
    /// ASCII letters.
    #[test]
    fn letters_that_apfs_equates_with_ascii_are_folded() {
        for (other, plain) in [
            ("\u{17F}", "s"),
            ("\u{212A}", "k"),
            ("\u{DF}", "ss"),
            ("\u{1E9E}", "ss"),
            ("\u{FB00}", "ff"),
            ("\u{FB01}", "fi"),
            ("\u{FB02}", "fl"),
            ("\u{FB03}", "ffi"),
            ("\u{FB04}", "ffl"),
            ("\u{FB05}", "st"),
            ("\u{FB06}", "st"),
        ] {
            assert_eq!(folded(other), plain, "{other:?}");
            assert_eq!(folded(&plain.to_uppercase()), plain);
        }
    }

    #[test]
    fn different_names_stay_different() {
        assert_ne!(folded("cấu hình"), folded("cau hinh"));
        assert_ne!(folded("đọc.md"), folded("doc.md"));
        assert_eq!(folded("ĐỌC.md"), folded("đọc.md"));
    }

    #[test]
    fn a_root_is_found_under_another_name_and_only_the_root() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        std::fs::create_dir(&root).unwrap();
        let through_dots = root.join("../repo/core/x");
        let found = relative_by_identity(&through_dots, &root);
        assert_eq!(found, Some(PathBuf::from("core/x")));
        assert_eq!(
            relative_by_identity(&temp.path().join("other/x"), &root),
            None
        );
        assert_eq!(
            relative_by_identity(&root, &temp.path().join("missing")),
            None
        );
    }
}
