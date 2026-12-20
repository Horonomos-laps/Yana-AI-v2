//! Provider metadata used by `yana-rt os credential`.

pub struct Provider {
    pub id: &'static str,
    pub aliases: &'static [&'static str],
    pub env_var: Option<&'static str>,
    pub requires_key: bool,
    pub runtime: &'static str,
}

const fn remote(
    id: &'static str,
    aliases: &'static [&'static str],
    env_var: &'static str,
) -> Provider {
    Provider {
        id,
        aliases,
        env_var: Some(env_var),
        requires_key: true,
        runtime: "REMOTE",
    }
}

const fn local(id: &'static str, aliases: &'static [&'static str]) -> Provider {
    Provider {
        id,
        aliases,
        env_var: None,
        requires_key: false,
        runtime: "LOCAL",
    }
}

pub const PROVIDERS: &[Provider] = &[
    remote("anthropic", &["claude"], "ANTHROPIC_API_KEY"),
    remote("openai", &[], "OPENAI_API_KEY"),
    remote("gemini", &["google"], "GEMINI_API_KEY"),
    remote("groq", &[], "GROQ_API_KEY"),
    remote("deepseek", &[], "DEEPSEEK_API_KEY"),
    remote("openrouter", &[], "OPENROUTER_API_KEY"),
    remote("xai", &["grok"], "XAI_API_KEY"),
    remote("novita", &[], "NOVITA_API_KEY"),
    remote("nvidia", &[], "NVIDIA_API_KEY"),
    remote("minimax", &[], "MINIMAX_API_KEY"),
    remote("glm", &["zhipu"], "GLM_API_KEY"),
    remote("huggingface", &["hf"], "HUGGINGFACE_API_KEY"),
    Provider {
        id: "9router",
        aliases: &["nine-router"],
        env_var: Some("NINE_ROUTER_API_KEY"),
        requires_key: true,
        runtime: "LOCAL",
    },
    remote("kimi", &["moonshot"], "MOONSHOT_API_KEY"),
    remote("mistral", &[], "MISTRAL_API_KEY"),
    remote("together", &["togetherai"], "TOGETHER_API_KEY"),
    remote("fireworks", &[], "FIREWORKS_API_KEY"),
    remote("deepinfra", &[], "DEEPINFRA_API_KEY"),
    remote("cerebras", &[], "CEREBRAS_API_KEY"),
    remote("sambanova", &[], "SAMBANOVA_API_KEY"),
    remote("perplexity", &[], "PERPLEXITY_API_KEY"),
    remote("qwen", &["dashscope"], "QWEN_API_KEY"),
    remote("cohere", &[], "COHERE_API_KEY"),
    remote("ai21", &[], "AI21_API_KEY"),
    remote("ernie", &["qianfan"], "ERNIE_API_KEY"),
    local("ollama", &[]),
    local("lmstudio", &["lm-studio"]),
    local("llamacpp", &["llama.cpp", "llama-cpp"]),
    local("turbofieldfare", &[]),
    local("airllm", &[]),
    local("vllm", &[]),
    local("jan", &[]),
];

/// Finds a provider by ID or alias, ignoring surrounding whitespace and ASCII case.
pub fn find_provider(name: &str) -> Option<&'static Provider> {
    let name = name.trim();
    PROVIDERS.iter().find(|provider| {
        provider.id.eq_ignore_ascii_case(name)
            || provider
                .aliases
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(name))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_table_matches_legacy_catalog() {
        let expected = [
            (
                "anthropic",
                Some("ANTHROPIC_API_KEY"),
                true,
                "REMOTE",
                ["claude"].as_slice(),
            ),
            ("openai", Some("OPENAI_API_KEY"), true, "REMOTE", &[]),
            (
                "gemini",
                Some("GEMINI_API_KEY"),
                true,
                "REMOTE",
                &["google"],
            ),
            ("groq", Some("GROQ_API_KEY"), true, "REMOTE", &[]),
            ("deepseek", Some("DEEPSEEK_API_KEY"), true, "REMOTE", &[]),
            (
                "openrouter",
                Some("OPENROUTER_API_KEY"),
                true,
                "REMOTE",
                &[],
            ),
            ("xai", Some("XAI_API_KEY"), true, "REMOTE", &["grok"]),
            ("novita", Some("NOVITA_API_KEY"), true, "REMOTE", &[]),
            ("nvidia", Some("NVIDIA_API_KEY"), true, "REMOTE", &[]),
            ("minimax", Some("MINIMAX_API_KEY"), true, "REMOTE", &[]),
            ("glm", Some("GLM_API_KEY"), true, "REMOTE", &["zhipu"]),
            (
                "huggingface",
                Some("HUGGINGFACE_API_KEY"),
                true,
                "REMOTE",
                &["hf"],
            ),
            (
                "9router",
                Some("NINE_ROUTER_API_KEY"),
                true,
                "LOCAL",
                &["nine-router"],
            ),
            (
                "kimi",
                Some("MOONSHOT_API_KEY"),
                true,
                "REMOTE",
                &["moonshot"],
            ),
            ("mistral", Some("MISTRAL_API_KEY"), true, "REMOTE", &[]),
            (
                "together",
                Some("TOGETHER_API_KEY"),
                true,
                "REMOTE",
                &["togetherai"],
            ),
            ("fireworks", Some("FIREWORKS_API_KEY"), true, "REMOTE", &[]),
            ("deepinfra", Some("DEEPINFRA_API_KEY"), true, "REMOTE", &[]),
            ("cerebras", Some("CEREBRAS_API_KEY"), true, "REMOTE", &[]),
            ("sambanova", Some("SAMBANOVA_API_KEY"), true, "REMOTE", &[]),
            (
                "perplexity",
                Some("PERPLEXITY_API_KEY"),
                true,
                "REMOTE",
                &[],
            ),
            ("qwen", Some("QWEN_API_KEY"), true, "REMOTE", &["dashscope"]),
            ("cohere", Some("COHERE_API_KEY"), true, "REMOTE", &[]),
            ("ai21", Some("AI21_API_KEY"), true, "REMOTE", &[]),
            ("ernie", Some("ERNIE_API_KEY"), true, "REMOTE", &["qianfan"]),
            ("ollama", None, false, "LOCAL", &[]),
            ("lmstudio", None, false, "LOCAL", &["lm-studio"]),
            (
                "llamacpp",
                None,
                false,
                "LOCAL",
                &["llama.cpp", "llama-cpp"],
            ),
            ("turbofieldfare", None, false, "LOCAL", &[]),
            ("airllm", None, false, "LOCAL", &[]),
            ("vllm", None, false, "LOCAL", &[]),
            ("jan", None, false, "LOCAL", &[]),
        ];
        assert_eq!(PROVIDERS.len(), expected.len());
        for (provider, row) in PROVIDERS.iter().zip(expected) {
            assert_eq!(
                (
                    provider.id,
                    provider.env_var,
                    provider.requires_key,
                    provider.runtime,
                    provider.aliases
                ),
                row
            );
        }
    }
}
