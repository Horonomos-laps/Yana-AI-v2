use super::{is_pattern, names, reach as reach_in, Reach};
use Reach::{Above, Inside, No};

fn reach(pattern: &str, protected: &str) -> Reach {
    reach_in(pattern, protected, false)
}

fn reach_with_dots(pattern: &str, protected: &str) -> Reach {
    reach_in(pattern, protected, true)
}

#[test]
fn names_only_the_path_itself() {
    for (pattern, path, expected) in [
        ("core/**/*.o", "core/rules/a.md", false),
        ("core/**/*.md", "core/rules/a.md", true),
        ("core/*", "core/rules/a.md", false),
        ("core/rules/a.md/*", "core/rules/a.md", false),
        (".claude/settings.*", ".claude/settings.json", true),
    ] {
        assert_eq!(names(pattern, path, false), expected, "{pattern:?}");
    }
}

fn check(cases: &[(&str, &str, Reach)]) {
    for &(pattern, protected, expected) in cases {
        assert_eq!(
            reach(pattern, protected),
            expected,
            "{pattern:?} vs {protected:?}"
        );
    }
}

#[test]
fn identifies_pattern_syntax_even_if_a_bracket_is_unclosed() {
    for pattern in ["*", "?", "[", "core/**/rules"] {
        assert!(is_pattern(pattern), "{pattern:?}");
    }
    for path in ["", ".claude/settings.json", "core/rules]", "file-5"] {
        assert!(!is_pattern(path), "{path:?}");
    }
}

#[test]
fn compares_whole_components_and_tolerates_separators() {
    check(&[
        ("", ".git", Above),
        ("./", ".git", Above),
        ("", "/.git", No),
        ("/", "/.git", Above),
        ("/.git", ".git", No),
        ("./core//rules/", "./core/rules//", Inside),
        ("//repo/core/rules/", "/repo//core/rules", Inside),
        (".claude", ".claude/settings.json", Above),
        (".git/config", ".git", Inside),
        (".gitignore", ".git", No),
        ("core/rulesets/a", "core/rules", No),
        ("core*/rules", "core/sub/rules", No),
        ("core?rules", "core/rules", No),
        ("core[/]rules", "core/rules", No),
    ]);
}

#[test]
fn finds_globs_at_above_and_below_protected_paths() {
    check(&[
        (".claude/settings.*", ".claude/settings.json", Inside),
        (".cl*/sett?ngs.json", ".claude/settings.json", Inside),
        (".cla[tu]de", ".claude/settings.json", Above),
        (".claude/hooks/*/script", ".claude/hooks", Inside),
        (".claude/settings.?", ".claude/settings.json", No),
        ("core/rule[sz]", "core/rules", Inside),
        ("core/[z-a]", "core", No),
        ("core/[![:alpha:]]", "core", No),
    ]);
}

#[test]
fn understands_bracket_classes_and_folds_their_members() {
    check(&[
        (".CLAUDE/SETT*", ".claude/settings.json", Inside),
        (".claude/[A-Z]ettings.json", ".claude/ſettings.json", Inside),
        (
            ".claude/[!A-R]ettings.json",
            ".claude/settings.json",
            Inside,
        ),
        (".claude/[^S]ettings.json", ".claude/settings.json", No),
        ("[]a]", "]", Inside),
        ("[]a]", "A", Inside),
        ("[!]]", "]", No),
        ("[-a]", "-", Inside),
        ("[a-]", "-", Inside),
        ("[[:alpha:]]", "7", Inside),
        ("[[:alpha:]z]", "!", Inside),
        ("[![:alpha:]]", "7", No),
        ("[star*", "[starter", Inside),
        ("a[", "a[", Inside),
        ("[[:alpha:]", "[a", Inside),
        ("conﬁ*", "config", Inside),
        ("ss", "ẞ", Inside),
        ("[ß]", "ẞ", Inside),
        ("[ß]", "s", No),
        ("[!ß]", "ẞ", No),
        ("?", "ẞ", Inside),
    ]);
}

#[test]
fn only_whole_double_star_components_can_cross_slashes() {
    check(&[
        ("core/**/rules", "core/rules", Inside),
        ("core/**/rules", "core/a/b/rules", Inside),
        ("core/**/rules/deep", "core/a/b/rules", Inside),
        ("core/**", "core/rules", Inside),
        ("core/**", "core", Inside),
        ("core/**/other", "core/a/b/rules", Inside),
        ("**/core", "core/rules", Inside),
        ("**/core", "core/.rules", Above),
        ("core/**/**/other", "core/a/b/.rules", No),
        ("core/***/.rules", "core/.rules", No),
        ("core/***/rules", "core/rules", Inside),
        ("core/***/rules", "core/a/b/rules", No),
    ]);
}

#[test]
fn only_an_explicit_dot_matches_a_hidden_component_by_default() {
    for pattern in [
        "*/settings.json",
        "?claude/settings.json",
        "[.]claude/settings.json",
        "**/settings.json",
    ] {
        assert_eq!(reach(pattern, ".claude/settings.json"), No, "{pattern:?}");
        assert_eq!(
            reach_with_dots(pattern, ".claude/settings.json"),
            Inside,
            "{pattern:?}"
        );
    }
    check(&[
        (".*/settings.json", ".claude/settings.json", Inside),
        (".claude/*/x", ".claude/.hidden/x", No),
        ("**/.claude/settings.json", ".claude/settings.json", Inside),
        ("**", ".claude/settings.json", Above),
        ("core/[.]hidden", "core", No),
        ("core/*[.]hidden", "core", Inside),
    ]);
    assert_eq!(reach_with_dots("**", ".claude/settings.json"), Inside);
    assert_eq!(reach_with_dots("core/[.]hidden", "core"), Inside);
}

#[test]
fn repeated_stars_do_not_backtrack() {
    let letters = "a".repeat(200);
    assert_eq!(reach("*a*a*a*a*a*a*a*a*a*b", &letters), No);
    assert_eq!(reach("*a*a*a*a*a*a*a*a*a*", &letters), Inside);

    let globstars = "**/".repeat(30);
    let folders = "folder/".repeat(30);
    assert_eq!(reach(&format!("{globstars}b"), &format!("{folders}.a")), No);
    assert_eq!(
        reach(&format!("{globstars}a"), &format!("{folders}a")),
        Inside
    );

    let unclosed = format!("{}[:alpha:]", "[".repeat(200));
    assert_eq!(reach(&unclosed, &format!("{}a", "[".repeat(200))), Inside);
}

#[test]
fn covers_every_live_wiring_path() {
    for path in super::super::key_paths::live_wiring_paths() {
        assert_eq!(reach(&path, &path), Inside, "{path:?}");
        let mut parent = path.as_str();
        while let Some((folder, _)) = parent.rsplit_once('/') {
            assert_eq!(reach(folder, &path), Above, "{folder:?} vs {path:?}");
            parent = folder;
        }
        assert_eq!(reach("", &path), Above, "{path:?}");

        let (folder, name) = path.rsplit_once('/').unwrap();
        let mut wildcard = name.to_owned();
        let (i, letter) = name
            .char_indices()
            .find(|(_, c)| c.is_alphabetic())
            .unwrap();
        wildcard.replace_range(i..i + letter.len_utf8(), "?");
        let wildcard = format!("{folder}/{wildcard}");
        assert_eq!(reach(&wildcard, &path), Inside, "{wildcard:?} vs {path:?}");

        for sibling in [".claude/settings.json.bak", ".claudex", "core/rulesets"] {
            assert_eq!(reach(sibling, &path), No, "{sibling:?} vs {path:?}");
        }
    }
}
