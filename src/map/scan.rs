use super::{AccessLevel, ClaudeAccess, McpServer, WfPermissions};
use serde_json::Value;
use std::path::Path;

pub(super) fn scan_claude_settings(target: &str) -> ClaudeAccess {
    let path = Path::new(target).join(".claude/settings.json");
    if !path.exists() {
        return ClaudeAccess::default();
    }
    let Ok(data) = std::fs::read_to_string(&path)
        .and_then(|s| serde_json::from_str::<Value>(&s).map_err(std::io::Error::other))
    else {
        return ClaudeAccess::default();
    };

    let mut ca = ClaudeAccess {
        found: true,
        ..Default::default()
    };

    // Check allowedTools
    if let Some(tools) = data["allowedTools"].as_array() {
        let tools_str: Vec<&str> = tools.iter().filter_map(|v| v.as_str()).collect();
        if tools_str.contains(&"Bash") || tools_str.iter().any(|t| t.contains("Bash")) {
            ca.shell = AccessLevel {
                level: "HIGH".into(),
                detail: "Bash tool allowed".into(),
            };
            ca.dangerous = true;
        }
        if tools_str.contains(&"Read") {
            ca.file_read = AccessLevel {
                level: "MEDIUM".into(),
                detail: "Read tool allowed".into(),
            };
        }
        if tools_str
            .iter()
            .any(|t| t.contains("Write") || t.contains("Edit"))
        {
            ca.file_write = AccessLevel {
                level: "HIGH".into(),
                detail: "Write/Edit tool allowed".into(),
            };
        }
    }

    // Check permissions
    if let Some(perms) = data["permissions"].as_object() {
        if let Some(allow) = perms.get("allow").and_then(|v| v.as_array()) {
            let allow_str: Vec<String> = allow
                .iter()
                .filter_map(|v| v.as_str())
                .map(String::from)
                .collect();
            if allow_str.iter().any(|s| s.contains("Bash")) {
                ca.shell = AccessLevel {
                    level: "HIGH".into(),
                    detail: format!(
                        "{} Bash patterns allowed",
                        allow_str.iter().filter(|s| s.contains("Bash")).count()
                    ),
                };
                ca.dangerous = true;
            }
            if allow_str
                .iter()
                .any(|s| s.contains("git push") || s.contains("git push"))
            {
                ca.git = AccessLevel {
                    level: "HIGH".into(),
                    detail: "git push allowed".into(),
                };
            }
            if allow_str
                .iter()
                .any(|s| s.contains("WebFetch") || s.contains("WebSearch"))
            {
                ca.network = AccessLevel {
                    level: "MEDIUM".into(),
                    detail: "network access allowed".into(),
                };
            }
        }
    }
    ca
}

pub(super) fn scan_mcp(target: &str) -> Vec<McpServer> {
    let paths = [".mcp.json", ".claude/mcp.json"];
    for p in &paths {
        let full = Path::new(target).join(p);
        if !full.exists() {
            continue;
        }
        let Ok(data) = std::fs::read_to_string(&full)
            .and_then(|s| serde_json::from_str::<Value>(&s).map_err(std::io::Error::other))
        else {
            continue;
        };

        let mut servers = Vec::new();
        let mcps = data["mcpServers"]
            .as_object()
            .or(data["servers"].as_object());
        if let Some(map) = mcps {
            for (name, cfg) in map {
                let transport = cfg["transport"]
                    .as_str()
                    .or(cfg["command"].as_str().map(|_| "stdio"))
                    .unwrap_or("unknown")
                    .to_string();
                let caps = infer_mcp_capabilities(name, cfg);
                let risk = if caps
                    .iter()
                    .any(|c| c.contains("write") || c.contains("exec"))
                {
                    "HIGH"
                } else if caps.iter().any(|c| c.contains("read")) {
                    "MEDIUM"
                } else {
                    "LOW"
                };
                servers.push(McpServer {
                    name: name.clone(),
                    transport,
                    capabilities: caps,
                    risk: risk.into(),
                });
            }
        }
        return servers;
    }
    vec![]
}

fn infer_mcp_capabilities(name: &str, cfg: &Value) -> Vec<String> {
    let mut caps = Vec::new();
    let n = name.to_lowercase();
    if n.contains("file") || n.contains("fs") {
        caps.push("file-read".into());
        caps.push("file-write".into());
    }
    if n.contains("github") || n.contains("git") {
        caps.push("git-read".into());
        caps.push("git-write".into());
    }
    if n.contains("postgres") || n.contains("sqlite") || n.contains("db") {
        caps.push("db-read".into());
        caps.push("db-write".into());
    }
    if n.contains("browser") || n.contains("playwright") {
        caps.push("browser-exec".into());
    }
    if n.contains("search") || n.contains("web") {
        caps.push("network-read".into());
    }
    // Check args for clues
    if let Some(args) = cfg["args"].as_array() {
        for a in args {
            if let Some(s) = a.as_str() {
                if s.contains("write") {
                    caps.push("write".into());
                }
                if s.contains("read-only") {
                    caps.retain(|c: &String| !c.contains("write"));
                }
            }
        }
    }
    if caps.is_empty() {
        caps.push("unknown".into());
    }
    caps
}

/// Workflow text without YAML comments (whole-line `#` and trailing ` #`), so a
/// commented-out permission or secret is not reported as live.
fn strip_comments(content: &str) -> String {
    content
        .lines()
        .map(|l| {
            if l.trim_start().starts_with('#') {
                ""
            } else {
                l.split(" #").next().unwrap_or(l)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn scan_workflows(target: &str) -> Vec<WfPermissions> {
    let wf_dir = Path::new(target).join(".github/workflows");
    if !wf_dir.exists() {
        return vec![];
    }
    let mut results = Vec::new();
    for entry in std::fs::read_dir(&wf_dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("yml")
            && path.extension().and_then(|e| e.to_str()) != Some("yaml")
        {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let live = strip_comments(&content);
        let mut write_perms = Vec::new();
        if live.lines().any(|l| l.trim() == "permissions: write-all") {
            write_perms.push("write-all".to_string());
        }
        for perm in &[
            "contents: write",
            "packages: write",
            "id-token: write",
            "deployments: write",
        ] {
            if live.contains(perm) {
                write_perms.push(perm.split(':').next().unwrap_or("").trim().to_string());
            }
        }
        let has_secrets = live.contains("secrets.") || live.contains("${{ secrets");
        let write_all = write_perms.iter().any(|p| p == "write-all");
        let risk = if write_all || write_perms.len() >= 2 {
            "HIGH"
        } else if !write_perms.is_empty() || has_secrets {
            "MEDIUM"
        } else {
            "LOW"
        };
        results.push(WfPermissions {
            file: name,
            write_perms,
            has_secrets,
            risk: risk.into(),
        });
    }
    results
}
