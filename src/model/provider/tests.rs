use super::*;

#[test]
fn merge_carries_cache_counts_and_never_zeroes_them() {
    let mut usage = ChatUsage::default();
    usage.merge(ChatUsage {
        input_tokens: 12,
        cache_read_tokens: 300,
        cache_write_tokens: 40,
        ..ChatUsage::default()
    });
    // A later event with only output tokens (Anthropic's message_delta)
    // must not wipe what the first event reported.
    usage.merge(ChatUsage {
        output_tokens: 55,
        ..ChatUsage::default()
    });
    assert_eq!(usage.input_tokens, 12);
    assert_eq!(usage.cache_read_tokens, 300);
    assert_eq!(usage.cache_write_tokens, 40);
    assert_eq!(usage.output_tokens, 55);
}

struct UnavailableProvider;

impl ChatProvider for UnavailableProvider {
    fn name(&self) -> &str {
        "offline"
    }
    fn default_model(&self) -> &str {
        "none"
    }
    fn requires_key(&self) -> bool {
        false
    }
    fn env_var(&self) -> &str {
        ""
    }
    fn list_models(&self, _api_key: Option<&str>) -> Result<Vec<ModelInfo>> {
        anyhow::bail!("backend unavailable")
    }
    fn stream_chat(
        &self,
        _api_key: Option<&str>,
        _model: &str,
        _system: Option<&str>,
        _messages: &[ChatMessage],
        _tools: &[ToolSpec],
        _on_chunk: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<(ChatUsage, StreamOutcome)> {
        anyhow::bail!("backend unavailable")
    }
}

#[test]
fn unavailable_provider_health_is_actionable() {
    assert_eq!(
        UnavailableProvider.health(None),
        ProviderHealth::Unavailable("backend unavailable".to_string())
    );
}

#[test]
fn provider_id_and_model_id_display_their_inner_string() {
    assert_eq!(ProviderId::from("anthropic").to_string(), "anthropic");
    assert_eq!(ModelId::from("claude").to_string(), "claude");
}
