//! The arguments of `write_file` and `write_config`, read in one place: what a person is shown
//! and what is written must come from the same reading.

use crate::capability::file_mutation::FileMutationKind;
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteCall {
    pub path: String,
    pub content: String,
    pub kind: FileMutationKind,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    path: String,
    content: String,
    kind: String,
}

pub fn parse_call(arguments_json: &str) -> Result<WriteCall, String> {
    let arguments: Arguments = serde_json::from_str(arguments_json)
        .map_err(|error| format!("a write needs path, content and kind: {error}"))?;
    let kind = match arguments.kind.as_str() {
        "create" => FileMutationKind::Create,
        "overwrite" => FileMutationKind::Overwrite,
        _ => return Err("unknown kind: it must be create or overwrite".to_string()),
    };
    Ok(WriteCall {
        path: arguments.path,
        content: arguments.content,
        kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_read_whole_or_refused() {
        let call = parse_call(r#"{"path":"a","content":"b","kind":"create"}"#).unwrap();
        assert_eq!((call.path.as_str(), call.content.as_str()), ("a", "b"));
        assert_eq!(call.kind, FileMutationKind::Create);
        for arguments in [
            "not json",
            r#"{"path":"a","content":"b"}"#,
            r#"{"path":"a","content":"b","kind":"delete"}"#,
            r#"{"path":"a","content":"b","kind":"create","mode":"0777"}"#,
            r#"{"path":"a","path":"b","content":"b","kind":"create"}"#,
        ] {
            assert!(parse_call(arguments).is_err(), "{arguments}");
        }
    }
}
