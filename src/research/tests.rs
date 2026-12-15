use super::*;

pub(super) fn record(id: &str, claim: &str, source: &str, tags: &[&str]) -> ResearchRecord {
    ResearchRecord {
        id: id.into(),
        claim: claim.into(),
        source: source.into(),
        title: None,
        confidence: "medium".into(),
        tags: tags.iter().map(|tag| (*tag).into()).collect(),
        observed_at: "2026-08-27".into(),
    }
}

#[test]
fn only_accepts_non_whitespace_http_sources() {
    assert!(valid_source("https://example.com/report"));
    assert!(valid_source("http://localhost:3000/a"));
    assert!(!valid_source("file:///tmp/report"));
    assert!(!valid_source("https://example.com/a b"));
    assert!(!valid_source("example.com/report"));
}

#[test]
fn ranks_claim_and_tags_transparently() {
    let records = vec![
        record("a", "GLM coding benchmark", "https://a.test", &["model"]),
        record("b", "Calendar update", "https://b.test", &["calendar"]),
    ];
    assert_eq!(rank(&records, "model benchmark", 1)[0].id, "a");
}

#[test]
fn refuses_sensitive_content() {
    assert!(!is_safe_to_persist("client M&A confidential roadmap"));
    assert!(is_safe_to_persist("public Rust release notes"));
}
