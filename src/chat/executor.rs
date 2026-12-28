//! Runs the tools a chat offers. The runtime calls this only after its decision is recorded, so
//! nothing here asks whether a call may run.

use super::tools::{read_file, run_command, web_search, write_file};
use crate::capability::config_write::apply_config_write;
use crate::capability::file_mutation::{apply_file_write, FileMutationOutcome};
use crate::capability::file_patch::{apply_file_patch, parse_patch_call};
use crate::capability::{git, repo, CommandOutcome};
use crate::model::tool::{ToolCall, ToolResultRecord};
use crate::runtime::{ApprovedTool, ToolExecutor};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::fmt::Write;
use std::path::Path;
use std::time::Duration;

/// How deep a tree goes when the model does not say.
const TREE_DEPTH: usize = 3;

pub struct ChatExecutor {
    command_timeout: Duration,
}

impl Default for ChatExecutor {
    fn default() -> Self {
        Self {
            command_timeout: CommandOutcome::DEFAULT_TIMEOUT,
        }
    }
}

impl ChatExecutor {
    /// For another time limit on commands, at most `CommandOutcome::MAX_TIMEOUT`.
    pub fn with_command_timeout(command_timeout: Duration) -> Self {
        Self { command_timeout }
    }

    fn run(
        &self,
        root: &Path,
        session: &str,
        call: &ToolCall,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Done, String> {
        let arguments = call.arguments_json.as_str();
        let output = match call.name.as_str() {
            "read_file" => {
                let Read { path } = parse(arguments)?;
                read_file::execute(root, &path)?
            }
            "repo_tree" => {
                let Tree { path, depth } = parse(arguments)?;
                repo::repo_tree(root, here(&path), depth.unwrap_or(TREE_DEPTH))?
            }
            "search_code" => {
                let Search { path, query } = parse(arguments)?;
                repo::search_code(root, here(&path), &query)?
            }
            "git_status" => {
                let Nothing {} = parse(arguments)?;
                git::git_status(root)?
            }
            "git_diff" => {
                let Diff { staged } = parse(arguments)?;
                git::git_diff(root, staged)?
            }
            "run_command" => {
                let argv = run_command::prepare_call(arguments)?;
                let outcome = run_command::execute(root, &argv, self.command_timeout, cancelled)?;
                return Ok(command_result(&outcome));
            }
            "write_file" => {
                let write = write_file::parse_call(arguments)?;
                let session = Some(session.to_string());
                written(&apply_file_write(
                    root,
                    &write.path,
                    write.kind,
                    &write.content,
                    session,
                )?)
            }
            "write_config" => {
                let write = write_file::parse_call(arguments)?;
                let session = Some(session.to_string());
                written(&apply_config_write(
                    root,
                    &write.path,
                    write.kind,
                    &write.content,
                    session,
                )?)
            }
            "patch_file" => {
                let (path, edits) = parse_patch_call(arguments)?;
                let session = Some(session.to_string());
                written(&apply_file_patch(root, &path, &edits, session)?.0)
            }
            "web_search" => {
                let query = web_search::parse_call(arguments)?;
                crate::capability::web_search::web_search(root, &query)?
            }
            _ => return Err("this chat has no such tool".into()),
        };
        Ok(Done {
            output,
            failed: false,
        })
    }
}

impl ToolExecutor for ChatExecutor {
    fn execute_approved(&self, approved: ApprovedTool<'_>) -> ToolResultRecord {
        let (session, call) = (&approved.context().session, approved.call());
        let cancelled = || approved.cancellation().is_cancelled();
        let done = self
            .run(&session.repo_root, &session.session_id, call, &cancelled)
            .unwrap_or_else(|error| Done {
                output: format!("{} failed: {error}", call.name),
                failed: true,
            });
        ToolResultRecord {
            call_id: call.id.clone(),
            output: done.output,
            is_error: done.failed,
            denied: false,
        }
    }
}

#[derive(Debug)]
struct Done {
    output: String,
    failed: bool,
}

/// Any other field is refused, as in the tools a person approves: the model expects it to count.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tree {
    path: Option<String>,
    depth: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    path: Option<String>,
    query: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Diff {
    #[serde(default)]
    staged: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

/// A tool without required arguments may be called with none at all.
fn parse<T: DeserializeOwned>(arguments_json: &str) -> Result<T, String> {
    let text = match arguments_json.trim() {
        "" => "{}",
        text => text,
    };
    serde_json::from_str(text).map_err(|error| format!("the arguments are not usable: {error}"))
}

fn here(path: &Option<String>) -> &str {
    path.as_deref()
        .filter(|path| !path.is_empty())
        .unwrap_or(".")
}

fn written(outcome: &FileMutationOutcome) -> String {
    let diff = &outcome.diff;
    let mut text = format!(
        "wrote {} ({} bytes, sha256 {})",
        diff.path, diff.after_bytes, diff.after_sha256
    );
    if let Some(backup) = &outcome.backup_path {
        let _ = write!(text, ", old content kept at {backup}");
    }
    text
}

/// How it ended comes first, so that a long output cannot push it out of sight.
fn command_result(outcome: &CommandOutcome) -> Done {
    let mut text = if outcome.cancelled {
        "stopped by the person; the output so far:".to_string()
    } else if outcome.timed_out {
        "stopped at the time limit; the output so far:".to_string()
    } else {
        match outcome.exit_code {
            Some(code) => format!("exit code {code}"),
            None => "ended by a signal".to_string(),
        }
    };
    if outcome.truncated {
        text.push_str("\n(the output was longer and is cut off)");
    }
    for (name, stream) in [("stdout", &outcome.stdout), ("stderr", &outcome.stderr)] {
        if !stream.is_empty() {
            let _ = write!(text, "\n{name}:\n{stream}");
        }
    }
    Done {
        output: text,
        failed: outcome.exit_code != Some(0) || outcome.cancelled || outcome.timed_out,
    }
}

#[cfg(all(test, unix))]
mod tests;
