//! One set of protected spellings for the filesystem scan and the macOS profile.

use std::ffi::OsStr;
use std::path::{Component, Path};

const PROTECTED: &[&str] = &[
    ".claude",
    ".claude.json",
    ".codex",
    ".cursor",
    ".yana",
    ".yana-ai",
    ".vscode",
    ".husky",
    ".mcp.json",
    "core-lock.json",
    "signing-key.hex",
    "signing-key.pub",
];

pub(super) const GIT_SETTINGS: &[&str] = &[
    "hooks",
    "config",
    "config.worktree",
    "commondir",
    "info",
    "modules",
    "worktrees",
];

const LIGATURES: &[(&str, char)] = &[
    ("ffi", 'ﬃ'),
    ("ffl", 'ﬄ'),
    ("ff", 'ﬀ'),
    ("fi", 'ﬁ'),
    ("fl", 'ﬂ'),
    ("st", 'ﬅ'),
    ("st", 'ﬆ'),
];

fn fold(text: &str) -> String {
    let mut folded = String::new();
    for ch in text.chars() {
        match ch {
            'ſ' => folded.push('s'),
            'K' => folded.push('k'),
            ch => match LIGATURES.iter().find(|(_, ligature)| *ligature == ch) {
                Some((ascii, _)) => folded.push_str(ascii),
                None => folded.push(ch.to_ascii_lowercase()),
            },
        }
    }
    folded
}

pub(super) fn matches(name: &OsStr, expected: &str) -> bool {
    name.to_str().is_some_and(|name| fold(name) == expected)
}

pub(super) fn is_protected(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| {
        let name = fold(name);
        PROTECTED.contains(&name.as_str()) || name.starts_with(".signing-key.")
    })
}

pub(super) fn is_core_wiring(parent: &Path, name: &OsStr) -> bool {
    parent
        .file_name()
        .is_some_and(|parent| matches(parent, "core"))
        && ["hooks", "rules", "gates"]
            .iter()
            .any(|expected| matches(name, expected))
}

pub(super) fn sits_under_a_protected_name(root: &Path) -> bool {
    root.components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name),
            _ => None,
        })
        .any(|name| is_protected(name) || matches(name, ".git"))
        || root.ancestors().any(|path| {
            path.parent()
                .zip(path.file_name())
                .is_some_and(|(parent, name)| is_core_wiring(parent, name))
        })
}

/// POSIX ERE, as accepted by the macOS profile compiler. These names are ASCII.
fn pattern_for(name: &str) -> String {
    let Some(first) = name.chars().next() else {
        return String::new();
    };
    let rest = &name[1..];
    let mut pattern = if first == '.' {
        "[.]".to_string()
    } else if first.is_ascii_lowercase() {
        let ascii = format!("[{first}{}]", first.to_ascii_uppercase());
        match first {
            's' => format!("({ascii}|ſ)"),
            'k' => format!("({ascii}|K)"),
            _ => ascii,
        }
    } else {
        first.to_string()
    };
    pattern.push_str(&pattern_for(rest));
    for (ascii, ligature) in LIGATURES {
        if let Some(tail) = name.strip_prefix(ascii) {
            pattern = format!("({pattern}|{ligature}{})", pattern_for(tail));
        }
    }
    pattern
}

pub(super) fn patterns() -> Vec<String> {
    let alternatives = |names: &[&str]| {
        names
            .iter()
            .map(|name| pattern_for(name))
            .collect::<Vec<_>>()
            .join("|")
    };
    let dot_git = pattern_for(".git");
    let core = pattern_for("core");
    let core_wiring = alternatives(&["hooks", "rules", "gates"]);
    vec![
        format!("/({})(/|$)", alternatives(PROTECTED)),
        format!("/{dot_git}$"),
        format!("/{dot_git}/({})([./]|$)", alternatives(GIT_SETTINGS)),
        format!(
            "/{dot_git}/{}/{}(/|$)",
            pattern_for("objects"),
            pattern_for("info")
        ),
        format!("/{core}/({core_wiring})(/|$)"),
        format!("/{}", pattern_for(".signing-key.")),
    ]
}

pub(super) fn linked_git_patterns() -> [String; 2] {
    let settings = GIT_SETTINGS
        .iter()
        .map(|name| pattern_for(name))
        .collect::<Vec<_>>()
        .join("|");
    [
        format!("/({settings})([./]|$)"),
        format!("/{}/{}(/|$)", pattern_for("objects"), pattern_for("info")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filesystem_aliases_match_both_the_scanner_and_profile() {
        let pattern = regex::Regex::new(&patterns().join("|")).unwrap();
        for (alias, plain) in [
            (".huſKy", ".husky"),
            (".GIT", ".git"),
            ("conﬁg", "config"),
            ("hOOKſ", "hooks"),
            (".vſcode", ".vscode"),
            ("core-locK.json", "core-lock.json"),
        ] {
            assert!(matches(OsStr::new(alias), plain), "{alias}");
        }
        for path in [
            "/p/.huſKy/pre-commit",
            "/p/.GIT/conﬁg",
            "/p/.git/hOOKſ/x",
            "/p/core-locK.json",
            "/p/core/gateſ/x",
        ] {
            assert!(pattern.is_match(path), "{path}");
        }
        for path in [
            "/p/.github",
            "/p/.git/index",
            "/p/.gitattributes",
            "/p/src/hooks.rs",
        ] {
            assert!(!pattern.is_match(path), "{path}");
        }
    }
}
