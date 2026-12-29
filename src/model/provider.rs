//! Provider identities, messages and streaming interface.

use super::provider_error::ProviderError;
use super::tool::{StreamOutcome, ToolCallRecord, ToolResultRecord, ToolSpec};
use anyhow::Result;

/// Opaque provider identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
pub struct ProviderId(pub String);

impl std::fmt::Display for ProviderId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<&str> for ProviderId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

/// Opaque model identifier, same rationale as `ProviderId`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
pub struct ModelId(pub String);

impl std::fmt::Display for ModelId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<&str> for ModelId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeKind {
    Local,
    Remote,
}

impl RuntimeKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "LOCAL",
            Self::Remote => "REMOTE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: String,
    pub context_length: Option<u64>,
    pub size_bytes: Option<u64>,
    pub quantization: Option<String>,
}

impl ModelInfo {
    pub fn named(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            context_length: None,
            size_bytes: None,
            quantization: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderHealth {
    Checking,
    Ready,
    Unavailable(String),
}

impl ProviderHealth {
    pub(super) fn without_backend_detail(self) -> Self {
        match self {
            Self::Unavailable(_) => Self::Unavailable("backend unavailable".into()),
            state => state,
        }
    }
}

/// Deliberately has no `System` variant. The system prompt is its own
/// separate parameter on `ChatProvider::stream_chat`, never part of the
/// message array — a message loaded from a `--resume` history file
/// therefore cannot deserialize into a system-role turn even if the file
/// were hand-edited (never trust a stored/imported message's role as
/// "system" — see rule 71 plan's decision-4 write-up).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ImageAttachment {
    pub mime_type: String,
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
    /// Base64 image payloads attached to this turn. Kept on the canonical
    /// message type so every provider receives the same multimodal input;
    /// wire-format conversion remains provider-owned.
    pub images: Vec<ImageAttachment>,
    /// Set when this turn is the model proposing a tool call (always
    /// paired with `role: Assistant`). Additive field, not a new `Role`
    /// variant — see `Role`'s own doc comment for why.
    pub tool_call: Option<ToolCallRecord>,
    /// Set when this turn is a tool-execution result being reported back
    /// (always paired with `role: User` — matches both providers' own
    /// wire convention of addressing tool results back as a user-facing
    /// turn). See `history.rs`'s module doc for the full reasoning.
    pub tool_result: Option<ToolResultRecord>,
}

impl ChatMessage {
    /// Plain-text turn constructor — the common case at every existing
    /// call site, now that the struct has two more fields to fill in.
    pub fn text(role: Role, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
            images: Vec::new(),
            tool_call: None,
            tool_result: None,
        }
    }

    pub fn with_images(mut self, images: Vec<ImageAttachment>) -> Self {
        self.images = images;
        self
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ChatUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Prompt tokens served from the provider's cache (billed at a lower
    /// rate). Zero when the provider does not report it.
    pub cache_read_tokens: u64,
    /// Prompt tokens written to the provider's cache on this call.
    pub cache_write_tokens: u64,
}

impl ChatUsage {
    /// Overwrite only nonzero fields. Needed because Anthropic splits usage
    /// across two SSE events: `message_start` carries `input_tokens`
    /// (`output_tokens` is a zero placeholder at that point), and
    /// `message_delta` carries the real final `output_tokens` with no
    /// `input_tokens` field at all — a plain overwrite would let the second
    /// event zero out the first event's input count.
    pub fn merge(&mut self, other: ChatUsage) {
        if other.input_tokens > 0 {
            self.input_tokens = other.input_tokens;
        }
        if other.output_tokens > 0 {
            self.output_tokens = other.output_tokens;
        }
        if other.cache_read_tokens > 0 {
            self.cache_read_tokens = other.cache_read_tokens;
        }
        if other.cache_write_tokens > 0 {
            self.cache_write_tokens = other.cache_write_tokens;
        }
    }
}

/// The provider-neutral interface shared by routing and runtime callers.
pub trait ChatProvider: Send + Sync {
    fn name(&self) -> &str;
    fn default_model(&self) -> &str;
    /// Whether calls require a credential.
    fn requires_key(&self) -> bool;
    /// Credential variable name. Empty for keyless providers.
    fn env_var(&self) -> &str;
    fn runtime_kind(&self) -> RuntimeKind {
        RuntimeKind::Remote
    }
    /// Whether the provider accepts tool definitions and can return tool calls.
    fn supports_tool_calling(&self) -> bool {
        true
    }
    fn supports_vision(&self) -> bool {
        false
    }
    fn list_models(&self, _api_key: Option<&str>) -> Result<Vec<ModelInfo>> {
        Ok(vec![ModelInfo::named(self.default_model())])
    }
    fn health(&self, api_key: Option<&str>) -> ProviderHealth {
        match self.list_models(api_key) {
            Ok(_) => ProviderHealth::Ready,
            Err(error) => ProviderHealth::Unavailable(
                error
                    .downcast_ref::<ProviderError>()
                    .map_or_else(|| "backend unavailable".to_string(), ToString::to_string),
            ),
        }
    }

    /// Stream text and return final usage and outcome. Implementations must
    /// never emit tool calls for an empty tool list or include credentials
    /// in diagnostics. Return a `ProviderError` for classifiable failures.
    fn stream_chat(
        &self,
        api_key: Option<&str>,
        model: &str,
        system: Option<&str>,
        messages: &[ChatMessage],
        tools: &[ToolSpec],
        on_chunk: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<(ChatUsage, StreamOutcome)>;
}

#[cfg(test)]
mod tests;
