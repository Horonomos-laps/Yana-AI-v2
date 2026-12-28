//! Approved commands inherit the environment. Confined children get the filtered form.

use std::ffi::OsString;
use std::process::Command;

pub(super) fn apply(
    command: &mut Command,
    inherited: impl IntoIterator<Item = (OsString, OsString)>,
    confined: bool,
) {
    command.envs(inherited.into_iter().filter(|(name, value)| {
        !confined || {
            let name = name.to_string_lossy();
            !is_secret(&name, &value.to_string_lossy()) && !can_run_code(&name)
        }
    }));
}

fn can_run_code(name: &str) -> bool {
    ["DYLD_", "LD_", "GIT_CONFIG_KEY_", "GIT_CONFIG_VALUE_"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || matches!(
            name,
            "BASH_ENV"
                | "ENV"
                | "ZDOTDIR"
                | "NODE_OPTIONS"
                | "PYTHONSTARTUP"
                | "PERL5OPT"
                | "RUBYOPT"
                | "GIT_SSH"
                | "GIT_SSH_COMMAND"
                | "GIT_ASKPASS"
                | "GIT_EDITOR"
                | "GIT_SEQUENCE_EDITOR"
                | "GIT_PAGER"
                | "GIT_EXTERNAL_DIFF"
                | "GIT_PROXY_COMMAND"
                | "GIT_EXEC_PATH"
                | "GIT_CONFIG"
                | "GIT_CONFIG_GLOBAL"
                | "GIT_CONFIG_SYSTEM"
                | "GIT_CONFIG_PARAMETERS"
                | "GIT_CONFIG_COUNT"
                | "GIT_DIR"
                | "GIT_COMMON_DIR"
                | "GIT_TEMPLATE_DIR"
        )
}

/// Screen values as well as names, including URLs containing a password.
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

#[cfg(test)]
#[test]
fn confinement_filters_credential_and_startup_variables_but_keeps_tool_settings() {
    const KEPT: &[&str] = &[
        "CARGO_HOME",
        "RUSTUP_HOME",
        "JAVA_HOME",
        "GIT_AUTHOR_NAME",
        "GIT_OPTIONAL_LOCKS",
    ];
    const FILTERED: &[&str] = &[
        "SSH_AUTH_SOCK",
        "PROBE_TOKEN",
        "DYLD_INSERT_LIBRARIES",
        "LD_PRELOAD",
        "BASH_ENV",
        "ENV",
        "NODE_OPTIONS",
        "PYTHONSTARTUP",
        "PERL5OPT",
        "RUBYOPT",
        "GIT_SSH",
        "GIT_ASKPASS",
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_VALUE_0",
        "GIT_EXTERNAL_DIFF",
    ];
    for confined in [false, true] {
        let mut command = Command::new("/usr/bin/env");
        command.env_clear();
        apply(
            &mut command,
            KEPT.iter()
                .chain(FILTERED)
                .map(|name| ((*name).into(), "stand-in".into())),
            confined,
        );
        let values: std::collections::HashMap<_, _> = command.get_envs().collect();
        for name in KEPT {
            assert!(values.contains_key(std::ffi::OsStr::new(name)), "{name}");
        }
        for name in FILTERED {
            assert_eq!(
                values.contains_key(std::ffi::OsStr::new(name)),
                !confined,
                "{name}"
            );
        }
    }
}
