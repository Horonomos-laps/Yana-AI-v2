//! Grants that record a person's own answer to one command.

use super::*;

fn grant_exact(fx: &Fixture, command: &str, minutes: u64) -> anyhow::Result<Lease> {
    fx.store()
        .grant_exact(PERSON, RUN, command, "human:me", minutes)
}

#[test]
fn an_exact_grant_covers_only_the_identical_command() {
    let fx = Fixture::new();
    grant_exact(&fx, "git push origin main", 60).unwrap();
    assert!(fx.consume(PERSON, "git push origin main").is_some());
    for other in ["git push origin main --force", "git push origin", "git"] {
        assert!(fx.consume(PERSON, other).is_none(), "{other}");
    }
    assert!(fx
        .consume("human-grant:other", "git push origin main")
        .is_none());
}

#[test]
fn an_exact_grant_is_not_widened_by_shell_operators() {
    let fx = Fixture::new();
    grant_exact(&fx, "git status", 60).unwrap();
    assert!(fx.consume(PERSON, "git status").is_some());
    for chained in [
        "git status && rm -rf x",
        "git status; rm -rf x",
        "git status | sh",
        "git status $(id)",
    ] {
        assert!(fx.consume(PERSON, chained).is_none(), "{chained}");
    }
}

#[test]
fn empty_oversized_unreadable_and_control_character_commands_are_refused() {
    let fx = Fixture::new();
    let longest = "a".repeat(MAX_EXACT_COMMAND_CHARS);
    let oversized = format!("{longest}a");
    for bad in [
        "",
        "   ",
        "git\0status",
        "git status\r\nrm -rf x",
        "git status\nrm x",
        "git \"status",
        oversized.as_str(),
    ] {
        assert!(grant_exact(&fx, bad, 60).is_err(), "{:.20}", bad);
    }
    assert!(fx.leases().is_empty());
    assert!(grant_exact(&fx, &longest, 60).is_ok());
}

#[test]
fn the_reserved_subjects_and_the_exact_grant_belong_together() {
    let fx = Fixture::new();
    for subject in ["human-grant:workspace", "  human-grant:x"] {
        let result = fx.store().grant(request(subject, &["cargo test"], &[]));
        assert!(result.is_err(), "{subject:?}");
    }
    let store = fx.store();
    assert!(store
        .grant_exact(AGENT, RUN, "cargo test", "x", 60)
        .is_err());
    assert!(store
        .grant_exact(PERSON, "lsp.query", "x", "human:me", 60)
        .is_err());
    assert!(fx.leases().is_empty());
}

#[test]
fn an_older_build_reading_the_entry_as_a_prefix_matches_nothing() {
    assert!(!command_matches("exact:git status", "git status"));
    assert!(!command_matches(
        "exact:git status",
        "git status --porcelain"
    ));
}

#[test]
fn an_exact_grant_ends_when_it_expires_or_is_revoked() {
    let fx = Fixture::new();
    grant_exact(&fx, "cargo test", 0).unwrap();
    assert!(fx.consume(PERSON, "cargo test").is_none());
    let live = grant_exact(&fx, "cargo fmt", 60).unwrap();
    assert!(fx.consume(PERSON, "cargo fmt").is_some());
    fx.store().revoke(&live.id).unwrap();
    assert!(fx.consume(PERSON, "cargo fmt").is_none());
}

#[test]
fn a_live_exact_grant_is_found_again_only_for_the_same_question() {
    let fx = Fixture::new();
    let live = grant_exact(&fx, "cargo test", 60).unwrap();
    let find = |subject, command| {
        fx.store()
            .find_live_exact(subject, RUN, command)
            .map(|lease| lease.id)
    };
    assert_eq!(find(PERSON, " cargo test "), Some(live.id.clone()));
    assert_eq!(find(PERSON, "cargo test --release"), None);
    assert_eq!(find("human-grant:s2", "cargo test"), None);
    fx.store().revoke(&live.id).unwrap();
    assert_eq!(find(PERSON, "cargo test"), None);
}
