//! One set of protected spellings for the filesystem scan and the macOS profile.

use crate::guard::same_name::folded;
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

// The non-ASCII spellings APFS equates with ASCII, measured in guard::same_name.
const APFS_ALIASES: [char; 11] = ['ſ', 'K', 'ß', 'ẞ', 'ﬀ', 'ﬁ', 'ﬂ', 'ﬃ', 'ﬄ', 'ﬅ', 'ﬆ'];

pub(super) fn matches(name: &OsStr, expected: &str) -> bool {
    name.to_str().is_some_and(|name| folded(name) == expected)
}

pub(super) fn is_protected(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| {
        let name = folded(name);
        PROTECTED.contains(&name.as_str()) || name.starts_with(".signing-key.")
    })
}

pub(super) fn is_git_setting(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| {
        let name = folded(name);
        GIT_SETTINGS.iter().any(|setting| {
            name.strip_prefix(setting)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        })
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
        format!("[{first}{}]", first.to_ascii_uppercase())
    } else {
        first.to_string()
    };
    pattern.push_str(&pattern_for(rest));
    for alias in APFS_ALIASES {
        if let Some(tail) = name.strip_prefix(&folded(alias.encode_utf8(&mut [0; 4]))) {
            pattern = format!("({pattern}|{alias}{})", pattern_for(tail));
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

    #[test]
    fn protected_patterns_cover_every_applicable_guard_alias() {
        let names = PROTECTED.iter().chain(GIT_SETTINGS).copied().chain([
            ".git",
            "objects",
            "info",
            "core",
            "hooks",
            "rules",
            "gates",
            ".signing-key.",
        ]);
        for name in names {
            let pattern = regex::Regex::new(&format!("^({})$", pattern_for(name))).unwrap();
            for (alias, plain) in [
                ('ſ', "s"),
                ('K', "k"),
                ('ß', "ss"),
                ('ẞ', "ss"),
                ('ﬀ', "ff"),
                ('ﬁ', "fi"),
                ('ﬂ', "fl"),
                ('ﬃ', "ffi"),
                ('ﬄ', "ffl"),
                ('ﬅ', "st"),
                ('ﬆ', "st"),
            ] {
                for (offset, _) in name.match_indices(plain) {
                    let mut spelling = name.to_string();
                    spelling.replace_range(offset..offset + plain.len(), &alias.to_string());
                    assert!(matches(OsStr::new(&spelling), name), "{spelling}");
                    assert!(pattern.is_match(&spelling), "{spelling}");
                }
            }
        }
    }
}
