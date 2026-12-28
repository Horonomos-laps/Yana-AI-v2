//! Where each provider of the catalog answers, and the model it uses when none is chosen. The
//! key's variable and whether one is needed are in `model::catalog`.
//!
//! Addresses and models are those of the original at commit `ef588ab2`; none was called here.
//! Left out there on purpose: hyperbolic, anyscale and octoai (gone), and lepton, replicate,
//! bedrock, azure and cloudflare (an address per account, or another way to log in).

use crate::chat::http::Reach;

pub(super) struct Endpoint {
    pub(super) id: &'static str,
    pub(super) url: &'static str,
    pub(super) default_model: &'static str,
}

impl Endpoint {
    /// Plain HTTP is written only for servers on this machine, and `Local` accepts no other.
    pub(super) fn reach(&self) -> Reach {
        if self.url.starts_with("http://") {
            Reach::Local
        } else {
            Reach::BuiltIn
        }
    }
}

const fn at(id: &'static str, url: &'static str, default_model: &'static str) -> Endpoint {
    Endpoint {
        id,
        url,
        default_model,
    }
}

pub(super) const ENDPOINTS: &[Endpoint] = &[
    at(
        "openai",
        "https://api.openai.com/v1/chat/completions",
        "gpt-4o-mini",
    ),
    at(
        "groq",
        "https://api.groq.com/openai/v1/chat/completions",
        "openai/gpt-oss-120b",
    ),
    at(
        "deepseek",
        "https://api.deepseek.com/v1/chat/completions",
        "deepseek-chat",
    ),
    at(
        "openrouter",
        "https://openrouter.ai/api/v1/chat/completions",
        "google/gemma-3-27b-it",
    ),
    at("xai", "https://api.x.ai/v1/chat/completions", "grok-4.6"),
    at(
        "novita",
        "https://api.novita.ai/v3/openai/chat/completions",
        "meta-llama/llama-3.1-70b-instruct",
    ),
    at(
        "nvidia",
        "https://integrate.api.nvidia.com/v1/chat/completions",
        "nvidia/llama-3.1-nemotron-70b-instruct",
    ),
    at(
        "minimax",
        "https://api.minimax.io/v1/chat/completions",
        "MiniMax-M2.7",
    ),
    at(
        "glm",
        "https://open.bigmodel.cn/api/paas/v4/chat/completions",
        "glm-5.3",
    ),
    at(
        "huggingface",
        "https://router.huggingface.co/v1/chat/completions",
        "meta-llama/Llama-3.3-70B-Instruct",
    ),
    at(
        "9router",
        "http://127.0.0.1:20128/v1/chat/completions",
        "kr/claude-sonnet-4.5",
    ),
    at(
        "kimi",
        "https://api.moonshot.ai/v1/chat/completions",
        "kimi-k3",
    ),
    at(
        "ollama",
        "http://127.0.0.1:11434/v1/chat/completions",
        "llama3.2",
    ),
    at(
        "mistral",
        "https://api.mistral.ai/v1/chat/completions",
        "mistral-large-latest",
    ),
    at(
        "together",
        "https://api.together.xyz/v1/chat/completions",
        "meta-llama/Llama-3.3-70B-Instruct-Turbo",
    ),
    at(
        "fireworks",
        "https://api.fireworks.ai/inference/v1/chat/completions",
        "accounts/fireworks/models/llama-v3p3-70b-instruct",
    ),
    at(
        "deepinfra",
        "https://api.deepinfra.com/v1/openai/chat/completions",
        "meta-llama/Llama-3.3-70B-Instruct",
    ),
    at(
        "cerebras",
        "https://api.cerebras.ai/v1/chat/completions",
        "gpt-oss-120b",
    ),
    at(
        "sambanova",
        "https://api.sambanova.ai/v1/chat/completions",
        "Meta-Llama-3.3-70B-Instruct",
    ),
    at(
        "perplexity",
        "https://api.perplexity.ai/chat/completions",
        "sonar-pro",
    ),
    at(
        "qwen",
        "https://dashscope-intl.aliyuncs.com/compatible-mode/v1/chat/completions",
        "qwen-plus",
    ),
    at(
        "cohere",
        "https://api.cohere.ai/compatibility/v1/chat/completions",
        "command-a-03-2025",
    ),
    at(
        "ai21",
        "https://api.ai21.com/studio/v1/chat/completions",
        "jamba-large",
    ),
    at(
        "ernie",
        "https://qianfan.baidubce.com/v2/chat/completions",
        "ernie-4.0-8k",
    ),
    at(
        "vllm",
        "http://127.0.0.1:8000/v1/chat/completions",
        "local-model",
    ),
    at(
        "jan",
        "http://127.0.0.1:1337/v1/chat/completions",
        "local-model",
    ),
    at(
        "lmstudio",
        "http://127.0.0.1:1234/v1/chat/completions",
        "local-model",
    ),
    at(
        "llamacpp",
        "http://127.0.0.1:8080/v1/chat/completions",
        "local-model",
    ),
    at(
        "turbofieldfare",
        "http://127.0.0.1:8091/v1/chat/completions",
        "gemma-4-26b-a4b-it",
    ),
    at(
        "airllm",
        "http://127.0.0.1:8100/v1/chat/completions",
        "meta-llama/Llama-3.2-3B-Instruct",
    ),
];

pub(super) fn find(id: &str) -> Option<&'static Endpoint> {
    ENDPOINTS.iter().find(|endpoint| endpoint.id == id)
}
