use super::*;

fn kind_for(status: u16, body: &str) -> ProviderErrorKind {
    ProviderError::from_http("p", status, body, None).kind
}

#[test]
fn status_codes_map_to_kinds() {
    assert_eq!(kind_for(429, "slow down"), ProviderErrorKind::RateLimited);
    assert_eq!(kind_for(402, ""), ProviderErrorKind::QuotaExhausted);
    assert_eq!(kind_for(401, ""), ProviderErrorKind::Auth);
    assert_eq!(kind_for(403, ""), ProviderErrorKind::Auth);
    assert_eq!(kind_for(503, ""), ProviderErrorKind::Overloaded);
    assert_eq!(kind_for(529, ""), ProviderErrorKind::Overloaded);
    assert_eq!(kind_for(500, ""), ProviderErrorKind::ServerError);
    assert_eq!(kind_for(502, ""), ProviderErrorKind::ServerError);
    assert_eq!(kind_for(504, ""), ProviderErrorKind::ServerError);
    assert_eq!(
        kind_for(400, "malformed json"),
        ProviderErrorKind::BadRequest
    );
    assert_eq!(kind_for(413, ""), ProviderErrorKind::BadRequest);
    assert_eq!(kind_for(418, ""), ProviderErrorKind::BadRequest);
    assert_eq!(kind_for(302, ""), ProviderErrorKind::Unknown);
}

#[test]
fn gemini_invalid_key_and_request_timeout_are_classified() {
    let gemini =
        r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key."}}"#;
    assert_eq!(kind_for(400, gemini), ProviderErrorKind::Auth);
    assert_eq!(kind_for(408, ""), ProviderErrorKind::Timeout);
}

#[test]
fn common_key_formats_and_awkward_bearer_tokens_are_omitted() {
    let cases = [
        ("Authorization: Bearer abc/def+ghi==", "def"),
        ("Authorization: Bearer abc/def+ghi==", "ghi"),
        (
            "x-api-key: plainlookingvalue12345",
            "plainlookingvalue12345",
        ),
        (
            r#"{"api_key":"plainlookingvalue12345"}"#,
            "plainlookingvalue12345",
        ),
        (
            "api_key=plainlookingvalue12345&x=1",
            "plainlookingvalue12345",
        ),
        (
            "bad gsk_0123456789abcdefABCDEF here",
            "gsk_0123456789abcdefABCDEF",
        ),
        (
            "bad xai-0123456789abcdefABCDEF here",
            "xai-0123456789abcdefABCDEF",
        ),
        (
            "bad hf_0123456789abcdefABCDEF here",
            "hf_0123456789abcdefABCDEF",
        ),
        (
            "bad ghp_0123456789abcdefABCDEF here",
            "ghp_0123456789abcdefABCDEF",
        ),
        ("bad AKIA0123456789ABCDEF here", "AKIA0123456789ABCDEF"),
    ];
    for (index, (body, secret)) in cases.iter().enumerate() {
        let error = ProviderError::from_http("p", 401, body, None);
        let shown = format!("{error} {error:?}");
        assert!(
            !shown.contains(secret),
            "a secret reached the error text in case {index}"
        );
    }
}

#[test]
fn ordinary_error_text_is_also_omitted() {
    for body in [
        "The model gpt-4o does not exist",
        "authorization failed for this account",
        "rate limit reached for sk-learn users",
        "invalid api key format, see docs",
    ] {
        let error = ProviderError::from_http("p", 401, body, None);
        let shown = format!("{error} {error:?}");
        assert!(!shown.contains(body));
        assert_eq!(error.kind, ProviderErrorKind::Auth);
    }
}

#[test]
fn not_found_is_model_not_found_only_when_body_mentions_model() {
    assert_eq!(
        kind_for(
            404,
            r#"{"error":{"message":"The model `x` does not exist"}}"#
        ),
        ProviderErrorKind::ModelNotFound
    );
    assert_eq!(
        kind_for(404, "page not found"),
        ProviderErrorKind::BadRequest
    );
}

#[test]
fn context_overflow_is_detected_from_body_across_providers() {
    for body in [
        "prompt is too long: 250000 tokens > 200000 maximum",
        r#"{"error":{"code":"context_length_exceeded"}}"#,
        "This model's maximum context length is 8192 tokens",
        "The input token count exceeds the maximum number of tokens allowed",
    ] {
        assert_eq!(
            kind_for(400, body),
            ProviderErrorKind::ContextOverflow,
            "{body}"
        );
    }
}

#[test]
fn quota_body_wins_over_rate_limit_status() {
    assert_eq!(
        kind_for(429, r#"{"error":{"code":"insufficient_quota"}}"#),
        ProviderErrorKind::QuotaExhausted
    );
    assert_eq!(
        kind_for(400, "Your credit balance is too low to access the API"),
        ProviderErrorKind::QuotaExhausted
    );
}

#[test]
fn hint_table_matches_contract() {
    use ProviderErrorKind::*;
    let h = |k: ProviderErrorKind| {
        let x = k.hint();
        (x.retry_same, x.rotate_credential, x.fallback_provider)
    };
    assert_eq!(h(RateLimited), (true, true, true));
    assert_eq!(h(QuotaExhausted), (false, true, true));
    assert_eq!(h(ContextOverflow), (false, false, false));
    assert_eq!(h(Auth), (false, true, true));
    assert_eq!(h(Overloaded), (true, false, true));
    assert_eq!(h(ServerError), (true, false, true));
    assert_eq!(h(Timeout), (true, false, true));
    assert_eq!(h(Network), (true, false, true));
    assert_eq!(h(ModelNotFound), (false, false, true));
    assert_eq!(h(BadRequest), (false, false, false));
    assert_eq!(h(Unknown), (true, false, false));
}

#[test]
fn display_keeps_provider_and_status_with_a_safe_class() {
    let e = ProviderError::from_http("anthropic", 429, "slow down", None);
    assert_eq!(
        e.to_string(),
        "anthropic error (429): RateLimited. The request limit was reached, so wait before trying again."
    );
}

#[test]
fn every_error_kind_offers_fixed_advice_without_reflecting_the_body() {
    let marker = "opaque_test_credential";
    for (status, body, action) in [
        (429, "", "wait before trying again"),
        (402, "", "check your usage and billing"),
        (413, "prompt is too long", "shorten the prompt"),
        (401, "", "check the API key"),
        (503, "", "try another provider"),
        (500, "", "check its status"),
        (408, "", "check your connection"),
        (404, "model missing", "check its ID"),
        (400, "", "check the model settings"),
        (302, "", "check the provider status and configuration"),
    ] {
        let error = ProviderError::from_http("openai", status, &format!("{body} {marker}"), None);
        assert!(error.to_string().contains(action));
        assert!(!format!("{error} {error:?}").contains(marker));
    }
    let transport = ureq::Error::Io(std::io::Error::other(marker));
    let error = ProviderError::from_transport("openai", &transport);
    assert!(error
        .to_string()
        .contains("check your connection and endpoint"));
    assert!(!format!("{error} {error:?}").contains(marker));
}

#[test]
fn retry_after_parses_seconds_and_caps() {
    assert_eq!(parse_retry_after("30"), Some(Duration::from_secs(30)));
    assert_eq!(parse_retry_after(" 7 "), Some(Duration::from_secs(7)));
    assert_eq!(parse_retry_after("999999"), Some(MAX_RETRY_AFTER));
    assert_eq!(parse_retry_after("Wed, 21 Oct 2026 07:28:00 GMT"), None);
    assert_eq!(parse_retry_after(""), None);
    assert_eq!(parse_retry_after("-5"), None);
}

#[test]
fn oversized_unicode_body_is_omitted() {
    let body = "é".repeat(5000);
    let error = ProviderError::from_http("p", 503, &body, None);
    let diagnostic = format!("{error} {error:?}");
    assert!(diagnostic.len() < 200);
    assert!(!diagnostic.contains('é'));
}

#[test]
fn credentials_never_reach_display_or_debug() {
    let body = concat!(
        r#"{"error":"bad key sk-ant-api03-FAKEFAKEFAKE1234567890"#,
        r#" and AIzaSyFAKEFAKEFAKEFAKE12345678 "#,
        r#"and Authorization: Bearer abc.def.ghi-FAKE"}"#
    );
    let e = ProviderError::from_http("p", 401, body, None);
    let shown = format!("{e} {e:?}");
    for (index, secret) in [
        "FAKEFAKEFAKE1234567890",
        "AIzaSyFAKEFAKEFAKEFAKE12345678",
        "abc.def.ghi-FAKE",
    ]
    .iter()
    .enumerate()
    {
        assert!(
            !shown.contains(secret),
            "a secret reached the error text or Debug output, sample {index}"
        );
    }
}

#[test]
fn downcast_survives_anyhow_context() {
    use anyhow::Context;
    let err: anyhow::Error = anyhow::Error::new(ProviderError::from_http("p", 429, "x", None));
    let wrapped: anyhow::Result<()> = Err(err).context("is the daemon running?");
    let err = wrapped.unwrap_err();
    assert_eq!(
        err.downcast_ref::<ProviderError>().map(|e| e.kind),
        Some(ProviderErrorKind::RateLimited)
    );
}

#[test]
fn arbitrary_credentials_and_unknown_provider_names_are_omitted() {
    let key = "madeup-opaque_credential/with=punc";
    let reflected = format!("upstream rejected {key}");
    let http = ProviderError::from_http(key, 401, &reflected, None);
    let io = ureq::Error::Io(std::io::Error::other(reflected));
    let transport = ProviderError::from_transport(key, &io);
    assert_eq!(transport.kind, ProviderErrorKind::Network);
    for error in [http, transport] {
        assert!(!format!("{error} {error:?}").contains(key));
    }
}
