//! What Ollama says about its models.

use anyhow::{anyhow, Result};
use serde_json::Value;

/// One installed model, with what only Ollama's own API reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OllamaModel {
    pub name: String,
    pub size_bytes: Option<u64>,
    pub parameter_size: Option<String>,
    pub quantization: Option<String>,
}

impl OllamaModel {
    /// `"<name>  <size>  <quantization>"`. The first word is always the name.
    pub fn display_row(&self) -> String {
        let size = self.size_bytes.map(format_size);
        [Some(self.name.clone()), size, self.quantization.clone()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("  ")
    }
}

fn format_size(bytes: u64) -> String {
    const GB: f64 = 1e9;
    const MB: f64 = 1e6;
    let bytes = bytes as f64;
    if bytes >= GB {
        format!("{:.1}GB", bytes / GB)
    } else {
        format!("{:.0}MB", bytes / MB)
    }
}

/// `/api/tags`: the models on disk.
pub(super) fn parse_tags(document: &Value) -> Result<Vec<OllamaModel>> {
    let detail = |entry: &Value, field: &str| {
        let value = entry.get("details")?.get(field)?;
        value.as_str().map(str::to_string)
    };
    Ok(entries(document, "/api/tags")?
        .iter()
        .filter_map(|entry| {
            Some(OllamaModel {
                name: name(entry)?,
                size_bytes: entry.get("size").and_then(Value::as_u64),
                parameter_size: detail(entry, "parameter_size"),
                quantization: detail(entry, "quantization_level"),
            })
        })
        .collect())
}

/// `/api/ps`: the names of the models in memory.
pub(super) fn parse_ps(document: &Value) -> Result<Vec<String>> {
    Ok(entries(document, "/api/ps")?
        .iter()
        .filter_map(name)
        .collect())
}

/// An answer without the list is an error, not an empty list: "nothing installed" must be true.
fn entries<'v>(document: &'v Value, path: &str) -> Result<&'v Vec<Value>> {
    let models = document
        .get("models")
        .ok_or_else(|| anyhow!("malformed {path} response: missing \"models\" field"))?;
    models
        .as_array()
        .ok_or_else(|| anyhow!("malformed {path} response: \"models\" is not an array"))
}

/// Ollama's names have no spaces. One that does could pass for another model in a list.
fn name(entry: &Value) -> Option<String> {
    let name = entry.get("name")?.as_str()?;
    let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_graphic());
    plain.then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_tags_response_with_full_and_partial_details() {
        let models = parse_tags(&json!({
            "models": [
                {
                    "name": "llama3.2:latest",
                    "size": 2_019_393_189u64,
                    "details": { "parameter_size": "3.2B", "quantization_level": "Q4_K_M" }
                },
                { "name": "no-details-model" },
                { "name": "two words" },
                { "name": "escape\u{1b}[2J" }
            ]
        }))
        .unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].name, "llama3.2:latest");
        assert_eq!(models[0].size_bytes, Some(2_019_393_189));
        assert_eq!(models[0].parameter_size.as_deref(), Some("3.2B"));
        assert_eq!(models[0].quantization.as_deref(), Some("Q4_K_M"));
        assert_eq!(models[1].name, "no-details-model");
        assert_eq!(models[1].size_bytes, None);
        assert_eq!(models[1].quantization, None);
    }

    #[test]
    fn an_empty_list_is_an_empty_list_not_an_error() {
        let empty = json!({ "models": [] });
        assert_eq!(parse_tags(&empty).unwrap(), vec![]);
        assert_eq!(parse_ps(&empty).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_missing_list_is_malformed_not_empty() {
        let error_body = json!({ "error": "model \"ghost\" not found, try pulling it first" });
        let tags = parse_tags(&error_body).unwrap_err().to_string();
        let ps = parse_ps(&json!({ "unexpected": [] })).unwrap_err();
        assert!(tags.contains("missing") && ps.to_string().contains("missing"));
    }

    #[test]
    fn a_list_of_the_wrong_type_is_malformed_not_empty() {
        let tags = parse_tags(&json!({ "models": {} })).unwrap_err();
        let ps = parse_ps(&json!({ "models": "not-an-array" })).unwrap_err();
        assert!(tags.to_string().contains("not an array"));
        assert!(ps.to_string().contains("not an array"));
    }

    #[test]
    fn parses_ps_response() {
        let body = json!({ "models": [{ "name": "llama3.2:latest" }, { "name": "qwen2.5:7b" }] });
        assert_eq!(parse_ps(&body).unwrap(), ["llama3.2:latest", "qwen2.5:7b"]);
    }

    #[test]
    fn display_row_omits_missing_fields_without_stray_whitespace() {
        let full = OllamaModel {
            name: "llama3.2:latest".to_string(),
            size_bytes: Some(2_000_000_000),
            parameter_size: Some("3.2B".to_string()),
            quantization: Some("Q4_K_M".to_string()),
        };
        assert_eq!(full.display_row(), "llama3.2:latest  2.0GB  Q4_K_M");
        let bare = OllamaModel {
            name: "no-details-model".to_string(),
            size_bytes: None,
            parameter_size: None,
            quantization: None,
        };
        assert_eq!(bare.display_row(), "no-details-model");
    }
}
