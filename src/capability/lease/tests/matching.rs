use super::*;

#[test]
fn a_grant_is_listed_and_spends_its_budget_down_to_zero() {
    let fx = Fixture::new();
    let granted = fx.grant(Some(2));
    assert_eq!(fx.leases()[0].id, granted.id);
    assert_eq!(fx.leases()[0].remaining, Some(2));
    assert_eq!(
        fx.consume(AGENT, "cargo test --release"),
        Some(granted.id.clone())
    );
    assert_eq!(fx.leases()[0].remaining, Some(1));
    assert!(fx.consume(AGENT, "cargo test").is_some());
    assert!(fx.consume(AGENT, "cargo test").is_none());
    assert_eq!(fx.leases()[0].remaining, Some(0));
    assert_eq!(
        fx.miss(AGENT, Some("cargo test")),
        "invocation budget exhausted"
    );
}

#[test]
fn another_subject_capability_or_project_does_not_match() {
    let fx = Fixture::new();
    let other = Fixture::new();
    fx.grant(None);
    let ask = |subject, capability, root: &Path| {
        fx.store()
            .try_consume_matching(subject, capability, root, Some("cargo test"))
            .unwrap()
    };
    assert!(ask(AGENT, RUN, &fx.root).is_some());
    assert!(ask("agent:someone-else", RUN, &fx.root).is_none());
    assert!(ask(AGENT, "repo.search", &fx.root).is_none());
    assert!(ask(AGENT, RUN, &other.root).is_none());
    assert_eq!(
        fx.miss("agent:someone-else", Some("cargo test")),
        "no lease granted to 'agent:someone-else' for 'command.execute'"
    );
}

#[test]
fn a_command_that_cannot_be_read_never_matches() {
    let fx = Fixture::new();
    fx.grant(None);
    assert!(fx.consume(AGENT, "cargo test").is_some());
    let unread = fx
        .store()
        .try_consume_matching(AGENT, RUN, &fx.root, None)
        .unwrap();
    assert_eq!(unread, None);
    assert_eq!(fx.miss(AGENT, None), "the command could not be read");
    assert!(fx.consume(AGENT, "cargo test \"unterminated").is_none());
}

#[test]
fn expired_and_revoked_leases_do_not_match() {
    let fx = Fixture::new();
    let granted = fx.grant(None);
    let mut expired = fx.leases();
    expired[0].expires_at = Utc::now() - chrono::Duration::minutes(10);
    fx.write(&expired);
    assert!(fx.consume(AGENT, "cargo test").is_none());
    assert_eq!(expired[0].status(Utc::now()), "expired");
    assert_eq!(
        fx.miss(AGENT, Some("cargo test")),
        "every matching lease has expired"
    );

    fx.write(std::slice::from_ref(&granted));
    assert!(fx.consume(AGENT, "cargo test").is_some());
    fx.store().revoke(&granted.id).unwrap();
    assert!(fx.consume(AGENT, "cargo test").is_none());
    assert_eq!(
        fx.miss(AGENT, Some("cargo test")),
        "every matching lease is revoked"
    );
}

#[test]
fn a_command_outside_the_allow_list_does_not_match() {
    let fx = Fixture::new();
    fx.grant(None);
    for outside in ["rm -rf /", "cargo testing-tool --wipe-everything", "cargo"] {
        assert!(fx.consume(AGENT, outside).is_none(), "{outside}");
        assert_eq!(
            fx.miss(AGENT, Some(outside)),
            "command is outside the lease scope"
        );
    }
}

#[test]
fn matching_is_by_whole_tokens_and_refuses_what_it_cannot_parse() {
    assert!(command_matches("cargo test", "cargo test --release"));
    assert!(!command_matches("cargo test", "cargo testing-tool"));
    assert!(!command_matches("cargo test", "cargo test \"unterminated"));
    assert!(!command_matches("cargo \"unterminated", "cargo test"));
    assert!(!command_matches("", "cargo test"));
}

#[test]
fn deny_wins_over_allow() {
    let fx = Fixture::new();
    fx.store()
        .grant(request(AGENT, &["cargo"], &["cargo publish"]))
        .unwrap();
    assert!(fx.consume(AGENT, "cargo publish --dry-run").is_none());
    assert_eq!(
        fx.miss(AGENT, Some("cargo publish")),
        "command is on the lease deny list ('cargo publish')"
    );
    assert!(fx.consume(AGENT, "cargo build").is_some());
}

#[test]
fn a_deny_entry_that_cannot_be_read_denies_everything() {
    let fx = Fixture::new();
    fx.grant(None);
    let mut edited = fx.leases();
    for unreadable in ["cargo \"publish", ""] {
        edited[0].deny = vec![unreadable.into()];
        fx.write(&edited);
        assert!(fx.consume(AGENT, "cargo test").is_none(), "{unreadable:?}");
    }
    edited[0].deny.clear();
    fx.write(&edited);
    assert!(fx.consume(AGENT, "cargo test").is_some());
}

#[test]
fn lsp_query_is_never_leased_even_when_written_into_the_file() {
    let fx = Fixture::new();
    for name in ["lsp.query", " lsp.query "] {
        let error = fx.store().grant(GrantRequest {
            capability: name.into(),
            ..request(AGENT, &[], &[])
        });
        let error = error.unwrap_err().to_string();
        assert!(error.contains("cannot be leased"), "{error}");
    }
    fx.grant(None);
    let mut edited = fx.leases();
    edited[0].capability = "lsp.query".into();
    fx.write(&edited);
    for command in [Some("cargo test"), None] {
        let consumed = fx
            .store()
            .try_consume_matching(AGENT, "lsp.query", &fx.root, command);
        assert!(consumed.unwrap().is_none());
    }
}

#[test]
fn unusable_requests_are_refused_and_leave_nothing_behind() {
    let fx = Fixture::new();
    let valid = request(AGENT, &["cargo test"], &[]);
    let refused = [
        (
            "wildcard",
            GrantRequest {
                subject: " * ".into(),
                ..valid.clone()
            },
        ),
        (
            "subject must not be empty",
            GrantRequest {
                subject: " ".into(),
                ..valid.clone()
            },
        ),
        (
            "capability must not be empty",
            GrantRequest {
                capability: " ".into(),
                ..valid.clone()
            },
        ),
        (
            "too long",
            GrantRequest {
                expires_in_minutes: u64::MAX,
                ..valid.clone()
            },
        ),
        (
            "too long",
            GrantRequest {
                expires_in_minutes: i64::MAX as u64,
                ..valid.clone()
            },
        ),
        (
            "could not be parsed",
            request(AGENT, &["cargo \"test"], &[]),
        ),
        (
            "could not be parsed",
            request(AGENT, &["cargo"], &["cargo \"publish"]),
        ),
        ("could not be parsed", request(AGENT, &["cargo"], &[""])),
        (
            "deny entry",
            request(AGENT, &["cargo"], &["exact:cargo publish"]),
        ),
        (
            "does not exist",
            GrantRequest {
                parent_lease_id: Some("nope".into()),
                ..valid.clone()
            },
        ),
    ];
    for (expected, request) in refused {
        let error = format!("{:#}", fx.store().grant(request).unwrap_err());
        assert!(error.contains(expected), "{expected}: {error}");
    }
    assert!(fx.leases().is_empty());
    assert!(fx.store().grant(valid).is_ok());
}

#[test]
fn a_lease_on_a_capability_without_commands_covers_calls_without_text() {
    let fx = Fixture::new();
    let request = GrantRequest {
        capability: "file.write".into(),
        ..request(AGENT, &[], &[])
    };
    fx.store().grant(request).unwrap();
    let ask = |text| {
        fx.store()
            .try_consume_matching(AGENT, "file.write", &fx.root, text)
            .unwrap()
    };
    assert!(ask(None).is_some());
    assert!(ask(Some("anything")).is_none(), "an empty allow list");
}
