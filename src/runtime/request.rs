use super::TurnContext;
use crate::model::credential_pool::Secret;
use crate::model::provider::ChatMessage;
use crate::model::tool::ToolSpec;

pub struct TurnRequest {
    pub context: TurnContext,
    pub model: String,
    pub system: Option<String>,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolSpec>,
    pub tool_rounds_completed: usize,
    api_key: Option<Secret>,
}

impl TurnRequest {
    pub fn new(context: TurnContext, model: impl Into<String>, messages: Vec<ChatMessage>) -> Self {
        Self {
            context,
            model: model.into(),
            system: None,
            messages,
            tools: Vec::new(),
            tool_rounds_completed: 0,
            api_key: None,
        }
    }

    pub fn with_system(mut self, system: impl Into<String>) -> Self {
        self.system = Some(system.into());
        self
    }

    pub fn with_tools(mut self, tools: Vec<ToolSpec>) -> Self {
        self.tools = tools;
        self
    }

    pub fn with_tool_rounds_completed(mut self, rounds: usize) -> Self {
        self.tool_rounds_completed = rounds;
        self
    }

    pub fn with_api_key(mut self, api_key: &str) -> Self {
        self.api_key = Some(Secret::new(api_key));
        self
    }

    pub(super) fn api_key(&self) -> Option<&str> {
        self.api_key.as_ref().map(Secret::expose)
    }
}
