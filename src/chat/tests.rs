//! The connections as the model layer sees them.

use super::testing::{assert_no_key, serve_events, serve_status, Server, KEY};
use super::*;
use crate::model::catalog::PROVIDERS;
use crate::model::credential_pool::SystemClock;
use crate::model::failover::{FailoverPolicy, FailoverProvider, FallbackRoute};
use crate::model::provider::{ChatMessage, Role};
use anyhow::Result;

#[test]
fn every_provider_of_the_catalog_has_a_connection_that_fits_its_entry() {
    for entry in PROVIDERS {
        let provider = select_provider(entry.id).unwrap();
        assert_eq!(provider.name(), entry.id);
        assert_eq!(provider.requires_key(), entry.requires_key, "{}", entry.id);
        assert_eq!(provider.env_var(), entry.env_var.unwrap_or(""));
        assert_eq!(provider.runtime_kind().label(), entry.runtime);
        assert!(!provider.default_model().is_empty());
        for alias in entry.aliases {
            assert_eq!(select_provider(alias).unwrap().name(), entry.id);
        }
    }
}

#[test]
fn an_unknown_name_is_refused_without_repeating_it() {
    for name in ["", "nope", KEY] {
        let error = select_provider(name).err().unwrap();
        assert_eq!(error, "unknown provider");
    }
}

const HELLO: &str = r#"{"choices":[{"delta":{"content":"hello"}}]}"#;
const STOP: &str = r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#;

/// Two servers behind the real failover. Returns the result and what was said.
fn turn(first: &Server, second: &Server) -> (Result<()>, String) {
    let connect =
        |server: &Server| Arc::new(openai_compat::custom(&server.url, "m", true).unwrap());
    let backup = FallbackRoute {
        provider: connect(second),
        model: "m".to_string(),
        api_key: None,
        pool: None,
    };
    let policy = FailoverPolicy {
        max_attempts_per_route: 1,
        ..FailoverPolicy::default()
    };
    let clock = Arc::new(SystemClock);
    let chat = FailoverProvider::new(connect(first), vec![backup], policy, clock, |_| {});
    let mut said = String::new();
    let hello = [ChatMessage::text(Role::User, "hi")];
    let result = chat.stream_chat(None, "m", None, &hello, &[], &mut |part| {
        said.push_str(part);
        Ok(())
    });
    (result.map(|_| ()), said)
}

#[test]
fn the_backup_answers_when_the_first_fails_before_saying_anything() {
    for first in [
        serve_status("503 Service Unavailable", "", KEY),
        serve_events(&[]),
    ] {
        let second = serve_events(&[HELLO, STOP]);
        let (result, said) = turn(&first, &second);
        result.unwrap();
        assert_eq!(said, "hello");
    }
}

#[test]
fn half_an_answer_is_an_error_and_the_backup_does_not_continue_it() {
    let second = serve_events(&[HELLO, STOP]);
    let (result, said) = turn(&serve_events(&[HELLO]), &second);
    assert_no_key(&result.unwrap_err());
    assert_eq!(said, "hello");
    assert!(second.request.try_recv().is_err(), "the backup was asked");
}
