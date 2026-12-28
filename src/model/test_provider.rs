use super::provider::{ChatMessage, ChatProvider, ChatUsage, ProviderHealth, RuntimeKind};
use super::provider_error::ProviderError;
use super::tool::{StreamOutcome, ToolSpec};
use anyhow::Result;
use std::sync::Mutex;

pub(super) struct TestProvider {
    pub name: &'static str,
    pub env_var: &'static str,
    pub runtime: RuntimeKind,
    pub status: Option<u16>,
    pub health: ProviderHealth,
    pub keys: Mutex<Vec<Option<String>>>,
}

impl TestProvider {
    pub fn new(name: &'static str, env_var: &'static str) -> Self {
        Self {
            name,
            env_var,
            runtime: RuntimeKind::Remote,
            status: None,
            health: ProviderHealth::Ready,
            keys: Mutex::default(),
        }
    }

    pub fn keys_seen(&self) -> Vec<Option<String>> {
        self.keys.lock().unwrap().clone()
    }
}

impl ChatProvider for TestProvider {
    fn name(&self) -> &str {
        self.name
    }

    fn default_model(&self) -> &str {
        "test-model"
    }

    fn requires_key(&self) -> bool {
        !self.env_var.is_empty()
    }

    fn env_var(&self) -> &str {
        self.env_var
    }

    fn runtime_kind(&self) -> RuntimeKind {
        self.runtime
    }

    fn health(&self, key: Option<&str>) -> ProviderHealth {
        match &self.health {
            ProviderHealth::Unavailable(_) => {
                ProviderHealth::Unavailable(format!("backend echoed {}", key.unwrap_or_default()))
            }
            state => state.clone(),
        }
    }

    fn stream_chat(
        &self,
        key: Option<&str>,
        _: &str,
        _: Option<&str>,
        _: &[ChatMessage],
        _: &[ToolSpec],
        on_chunk: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<(ChatUsage, StreamOutcome)> {
        self.keys.lock().unwrap().push(key.map(str::to_owned));
        if let Some(status) = self.status {
            return Err(ProviderError::from_http(self.name, status, "", None).into());
        }
        on_chunk(self.name)?;
        Ok((ChatUsage::default(), StreamOutcome::Text))
    }
}
