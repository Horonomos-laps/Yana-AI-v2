//! The arguments of `web_search`, read in one place for the question and for the search.

use crate::capability::web_search::validate_query;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    query: String,
}

/// The query as it will be sent.
pub fn parse_call(arguments_json: &str) -> Result<String, String> {
    let arguments: Arguments = serde_json::from_str(arguments_json)
        .map_err(|error| format!("web_search needs only a query: {error}"))?;
    validate_query(&arguments.query).map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_is_read_whole_or_refused() {
        assert_eq!(parse_call(r#"{"query":" rust "}"#).unwrap(), "rust");
        for arguments in [
            "{}",
            r#"{"query":""}"#,
            r#"{"query":"a\u202eb"}"#,
            r#"{"query":"a","engine":"b"}"#,
        ] {
            assert!(parse_call(arguments).is_err(), "{arguments}");
        }
    }
}
