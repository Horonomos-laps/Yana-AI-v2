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

#[test]
fn catalogue_ids_and_aliases_resolve_to_the_canonical_entry() {
    let mut names = std::collections::BTreeSet::new();
    for row in PROVIDERS {
        for name in std::iter::once(row.id).chain(row.aliases.iter().copied()) {
            assert!(names.insert(name), "duplicate catalogue name {name}");
            let spelling = format!("\t{} ", name.to_ascii_uppercase());
            assert!(std::ptr::eq(find_provider(&spelling).unwrap(), row));
        }
    }
}

#[test]
fn providers_without_a_registration_are_unknown() {
    for name in [
        "",
        "nonexistent",
        "hyperbolic",
        "anyscale",
        "octoai",
        "bedrock",
        "azure",
        "cloudflare",
        "replicate",
        "lepton",
    ] {
        assert!(find_provider(name).is_none(), "unexpected provider {name}");
    }
}
