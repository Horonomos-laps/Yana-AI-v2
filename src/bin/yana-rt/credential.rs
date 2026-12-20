use std::collections::BTreeSet;
use std::io::Write;
use std::path::PathBuf;

use serde::Serialize;
use yana_guard::provider_catalog::{Provider, PROVIDERS};

use crate::presence::{self, NativePresence};

#[derive(Serialize)]
struct CredentialStatus {
    provider: &'static str,
    runtime: &'static str,
    credential_required: bool,
    environment_variable: Option<&'static str>,
    native_secret_configured: bool,
    native_secret_unknown: bool,
    native_secret_removed: bool,
    configured: bool,
}

fn recorded_removals(home: Option<PathBuf>) -> BTreeSet<String> {
    home.map(|home| home.join(".yana/credentials-removed.json"))
        .and_then(|file| std::fs::read(file).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

impl CredentialStatus {
    fn new(
        provider: &Provider,
        removed: &BTreeSet<String>,
        environment_present: impl FnOnce(&str) -> bool,
        native_presence: impl FnOnce(&'static str) -> NativePresence,
    ) -> Self {
        let account = provider.env_var;
        let native = account.map(native_presence);
        let native_secret_configured = native == Some(NativePresence::Present);
        Self {
            provider: provider.id,
            runtime: provider.runtime,
            credential_required: provider.requires_key,
            environment_variable: account,
            native_secret_configured,
            native_secret_unknown: native == Some(NativePresence::Unknown),
            native_secret_removed: account.is_some_and(|name| removed.contains(name)),
            configured: account.is_none()
                || native_secret_configured
                || account.is_some_and(environment_present),
        }
    }
}

pub(crate) fn status(json: bool, output: impl Write) -> anyhow::Result<()> {
    let removed = recorded_removals(std::env::var_os("HOME").map(PathBuf::from));
    write_status(
        json,
        output,
        &removed,
        presence::environment_present,
        presence::native_presence,
    )
}

fn write_status(
    json: bool,
    mut output: impl Write,
    removed: &BTreeSet<String>,
    environment_present: impl Fn(&str) -> bool,
    native_presence: impl Fn(&'static str) -> NativePresence,
) -> anyhow::Result<()> {
    let inventory: Vec<_> = PROVIDERS
        .iter()
        .map(|provider| {
            CredentialStatus::new(provider, removed, &environment_present, &native_presence)
        })
        .collect();
    if json {
        serde_json::to_writer_pretty(&mut output, &inventory)?;
        writeln!(output)?;
    } else {
        write_text(output, &inventory)?;
    }
    Ok(())
}

fn write_text(mut output: impl Write, inventory: &[CredentialStatus]) -> std::io::Result<()> {
    writeln!(
        output,
        "Credential status  (presence only — values are never printed)"
    )?;
    writeln!(output, "{}", "─".repeat(68))?;
    for item in inventory {
        let detail = match (item.environment_variable, item.configured) {
            (None, _) => "keyless local runtime".to_string(),
            (Some(name), true) if item.native_secret_configured => {
                format!("configured (native secret store, {name})")
            }
            (Some(name), true) => format!("configured ({name})"),
            (Some(name), false) => format!("not set ({name})"),
        };
        writeln!(
            output,
            "  {:<18} {:<8} {detail}",
            item.provider, item.runtime
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn render_status(json: bool, removed: &BTreeSet<String>) -> String {
        let mut output = Vec::new();
        write_status(
            json,
            &mut output,
            removed,
            |account| account == "OPENAI_API_KEY",
            |account| match account {
                "GROQ_API_KEY" => NativePresence::Present,
                "GEMINI_API_KEY" => NativePresence::Unknown,
                _ => NativePresence::Absent,
            },
        )
        .unwrap();
        String::from_utf8(output).unwrap()
    }

    fn row<'a>(rows: &'a [Value], provider: &str) -> &'a Value {
        rows.iter()
            .find(|item| item["provider"] == provider)
            .unwrap()
    }

    #[test]
    fn json_matches_legacy_inventory_shape_and_order() {
        let rows: Vec<Value> =
            serde_json::from_str(&render_status(true, &BTreeSet::new())).unwrap();
        assert!(rows
            .iter()
            .map(|item| item["provider"].as_str().unwrap())
            .eq(PROVIDERS.iter().map(|provider| provider.id)));
        assert!(rows.iter().all(|item| item.as_object().unwrap().len() == 8));
        assert_eq!(
            *row(&rows, "openai"),
            json!({
                "provider": "openai",
                "runtime": "REMOTE",
                "credential_required": true,
                "environment_variable": "OPENAI_API_KEY",
                "native_secret_configured": false,
                "native_secret_unknown": false,
                "native_secret_removed": false,
                "configured": true
            })
        );
        assert_eq!(row(&rows, "gemini")["native_secret_unknown"], true);
        assert_eq!(row(&rows, "gemini")["configured"], false);
        assert_eq!(row(&rows, "groq")["native_secret_configured"], true);
        assert_eq!(row(&rows, "groq")["configured"], true);
        assert_eq!(
            *row(&rows, "ollama"),
            json!({
                "provider": "ollama",
                "runtime": "LOCAL",
                "credential_required": false,
                "environment_variable": null,
                "native_secret_configured": false,
                "native_secret_unknown": false,
                "native_secret_removed": false,
                "configured": true
            })
        );
    }

    #[test]
    fn removal_marker_uses_account_names_and_survives_an_environment_key() {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join(".yana");
        std::fs::create_dir(&config).unwrap();
        let record = config.join("credentials-removed.json");
        std::fs::write(
            &record,
            r#"["ANTHROPIC_API_KEY","OPENAI_API_KEY","gemini"]"#,
        )
        .unwrap();
        let removed = recorded_removals(Some(home.path().to_path_buf()));
        let rows: Vec<Value> = serde_json::from_str(&render_status(true, &removed)).unwrap();
        assert_eq!(row(&rows, "anthropic")["native_secret_removed"], true);
        assert_eq!(row(&rows, "anthropic")["configured"], false);
        assert_eq!(row(&rows, "openai")["native_secret_removed"], true);
        assert_eq!(row(&rows, "openai")["configured"], true);
        assert_eq!(row(&rows, "gemini")["native_secret_removed"], false);

        std::fs::write(&record, "invalid record").unwrap();
        assert!(recorded_removals(Some(home.path().to_path_buf())).is_empty());
    }

    #[test]
    fn text_reports_presence() {
        let output = render_status(false, &BTreeSet::new());
        assert!(
            output.starts_with("Credential status  (presence only — values are never printed)\n")
        );
        assert!(output.contains("configured (OPENAI_API_KEY)"));
        assert!(output.contains("configured (native secret store, GROQ_API_KEY)"));
        assert!(output.contains("not set (ANTHROPIC_API_KEY)"));
        assert!(output.contains("keyless local runtime"));
    }

    #[test]
    fn native_presence_distinguishes_found_absent_and_unknown() {
        let provider = PROVIDERS.iter().find(|p| p.id == "anthropic").unwrap();
        let removed = BTreeSet::from(["ANTHROPIC_API_KEY".to_string()]);
        for native in [
            NativePresence::Present,
            NativePresence::Absent,
            NativePresence::Unknown,
        ] {
            let item = CredentialStatus::new(
                provider,
                &removed,
                |_| false,
                |account| {
                    assert_eq!(account, "ANTHROPIC_API_KEY");
                    native
                },
            );
            assert_eq!(item.configured, native == NativePresence::Present);
            assert_eq!(
                item.native_secret_configured,
                native == NativePresence::Present
            );
            assert_eq!(
                item.native_secret_unknown,
                native == NativePresence::Unknown
            );
            assert!(item.native_secret_removed);
        }
    }

    #[test]
    fn keyless_provider_skips_both_probes() {
        let provider = PROVIDERS.iter().find(|p| p.id == "ollama").unwrap();
        let item = CredentialStatus::new(
            provider,
            &BTreeSet::new(),
            |_| unreachable!(),
            |_| unreachable!(),
        );
        assert!(item.configured);
        assert!(!item.native_secret_unknown);
    }
}
