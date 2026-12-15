/// How the guard treats one tool call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    /// Not an MCP tool, or its name says it only reads.
    Skip,
    /// Test the candidate strings.
    Check,
    /// Test the candidate strings and the words inside them.
    Shell,
}

/// Name tokens that mean the tool changes files. Words of four letters or more
/// match inside a token (`rewrite`, `updates`); short ones must be a whole token.
const WRITE_LONG: [&str; 37] = [
    "write",
    "edit",
    "move",
    "rename",
    "create",
    "delete",
    "remove",
    "patch",
    "copy",
    "append",
    "update",
    "save",
    "replace",
    "mkdir",
    "upload",
    "link",
    "modify",
    "insert",
    "change",
    "store",
    "export",
    "apply",
    "truncate",
    "touch",
    "chmod",
    "chown",
    "install",
    "overwrite",
    "download",
    "extract",
    "unzip",
    "clone",
    "dump",
    "pull",
    "checkout",
    "sync",
    "clobber",
];
const WRITE_SHORT: [&str; 9] = ["put", "mv", "rm", "cp", "set", "sed", "tee", "dd", "ln"];
const SHELL_WORDS: [&str; 22] = [
    "shell",
    "bash",
    "zsh",
    "sh",
    "exec",
    "execute",
    "run",
    "command",
    "cmd",
    "terminal",
    "process",
    "spawn",
    "powershell",
    "pwsh",
    "python",
    "repl",
    "eval",
    "ssh",
    "interact",
    "console",
    "interpreter",
    "invoke",
];
const READ_WORDS: [&str; 16] = [
    "read", "get", "list", "search", "find", "view", "fetch", "show", "stat", "info", "query",
    "describe", "tree", "head", "cat", "ls",
];

/// Lower-case tokens of the tool's own name: split on anything that is not a
/// letter or digit and on a lower-to-upper change (`readFile`).
fn name_tokens(tool: &str) -> Vec<String> {
    let rest =
        if tool.len() >= 5 && tool.is_char_boundary(5) && tool[..5].eq_ignore_ascii_case("mcp__") {
            &tool[5..]
        } else {
            tool
        };
    let own = rest.split_once("__").map_or(rest, |(_, t)| t);
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in own.chars() {
        if (!c.is_alphanumeric() || (c.is_uppercase() && prev_lower)) && !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur).to_lowercase());
        }
        if c.is_alphanumeric() {
            cur.push(c);
        }
        prev_lower = c.is_lowercase();
    }
    if !cur.is_empty() {
        tokens.push(cur.to_lowercase());
    }
    tokens
}

pub fn classify(tool: &str) -> Class {
    if !tool.to_lowercase().starts_with("mcp__") {
        return Class::Skip;
    }
    let tokens = name_tokens(tool);
    let has = |words: &[&str]| tokens.iter().any(|t| words.contains(&t.as_str()));
    if has(&SHELL_WORDS) {
        return Class::Shell;
    }
    let writes = tokens
        .iter()
        .any(|t| WRITE_SHORT.contains(&t.as_str()) || WRITE_LONG.iter().any(|w| t.contains(w)));
    if !writes && has(&READ_WORDS) {
        return Class::Skip;
    }
    Class::Check
}
