//! A short allowlist avoids forwarding credentials or loader and shell configuration.

use std::process::Command;

const PASSTHROUGH: &[&str] = &[
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "LC_MESSAGES",
    "TERM",
    "COLORTERM",
    "TZ",
    "GIT_AUTHOR_NAME",
    "GIT_AUTHOR_EMAIL",
    "GIT_COMMITTER_NAME",
    "GIT_COMMITTER_EMAIL",
];

pub(super) fn apply(command: &mut Command) {
    for name in PASSTHROUGH {
        if let Ok(value) = std::env::var(name) {
            if !is_secret(name, &value) {
                command.env(name, value);
            }
        }
    }
}

/// Screen the few forwarded values as well. HOME and PATH are supplied by the runner.
fn is_secret(name: &str, value: &str) -> bool {
    const PARTS: &[&str] = &[
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "CREDENTIAL",
        "APIKEY",
    ];
    const WORDS: &[&str] = &["KEY", "KEYS", "PAT", "AUTH", "DSN"];
    let upper = name.to_ascii_uppercase();
    let password_word = upper.contains('_') && upper.split('_').any(|word| word == "PWD");
    let url_with_password = value
        .split_once("://")
        .and_then(|(_, rest)| rest.split(['/', '?', '#']).next())
        .is_some_and(|authority| authority.contains('@') && authority.contains(':'));
    PARTS.iter().any(|part| upper.contains(part))
        || upper.split('_').any(|word| WORDS.contains(&word))
        || password_word
        || url_with_password
}

#[cfg(test)]
#[test]
fn names_that_hold_secrets_are_recognised_without_taking_ordinary_ones() {
    for (name, value) in [
        ("OPENAI_API_KEY", "x"),
        ("GH_PAT", "x"),
        ("MYSQL_PWD", "x"),
        ("SSH_AUTH_SOCK", "/tmp/s"),
        ("DATABASE_URL", "postgres://u:p@host/db"),
        ("npm_config__authToken", "x"),
        ("SENTRY_DSN", "x"),
    ] {
        assert!(is_secret(name, value), "{name}");
        assert!(!PASSTHROUGH.contains(&name));
    }
    for (name, value) in [
        ("GIT_AUTHOR_NAME", "a"),
        ("GIT_AUTHOR_EMAIL", "a@b.c"),
        ("PWD", "/w"),
        ("OLDPWD", "/w"),
        ("PATH", "/bin"),
        ("HOME", "/h"),
        ("HOMEPAGE_URL", "https://example.invalid/a@b"),
        ("KEYBOARD_LAYOUT", "us"),
        ("", ""),
    ] {
        assert!(!is_secret(name, value), "{name}");
    }
}
