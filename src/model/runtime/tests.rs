use super::*;
use crate::model::test_provider::TestProvider;

#[test]
fn recognizes_legacy_local_engines_and_catalog_aliases() {
    for (name, kind) in [
        ("ollama", LocalRuntimeKind::Ollama),
        (" LM-STUDIO ", LocalRuntimeKind::LmStudio),
        ("llama.cpp", LocalRuntimeKind::LlamaCpp),
        ("turbofieldfare", LocalRuntimeKind::TurboFieldfare),
        ("airllm", LocalRuntimeKind::AirLlm),
    ] {
        assert_eq!(local_runtime_kind(name), Some(kind));
    }
    assert_eq!(local_runtime_kind("anthropic"), None);
    assert_eq!(local_runtime_kind("unregistered"), None);
}

#[test]
fn probe_reports_actual_runtime_kind_and_health() {
    let mut provider = TestProvider::new("llama.cpp", "");
    provider.runtime = RuntimeKind::Local;
    let status = probe(&provider, None);
    assert_eq!(status.provider_id, ProviderId::from("llamacpp"));
    assert_eq!(status.runtime_kind, RuntimeKind::Local);
    assert_eq!(status.local_runtime, Some(LocalRuntimeKind::LlamaCpp));
    assert!(matches!(status.health, ProviderHealthReport::Ready));

    provider.runtime = RuntimeKind::Remote;
    provider.health = ProviderHealth::Checking;
    let status = probe(&provider, None);
    assert_eq!(status.runtime_kind, RuntimeKind::Remote);
    assert_eq!(status.local_runtime, None);
    assert!(matches!(status.health, ProviderHealthReport::Checking));
}

#[test]
fn probe_never_serializes_provider_supplied_health_details() {
    let mut provider = TestProvider::new("ollama", "");
    provider.health = ProviderHealth::Unavailable(String::new());
    let status = probe(&provider, Some("synthetic-opaque-key"));
    let value = serde_json::to_value(&status).unwrap();
    assert_eq!(value["health"]["state"], "unavailable");
    assert_eq!(value["health"]["detail"], "backend unavailable");
    assert!(!format!("{status:?} {value}").contains("synthetic-opaque-key"));
}
