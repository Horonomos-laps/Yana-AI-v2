mod scan;

use anyhow::Result;
use clap::Subcommand;
use scan::{scan_claude_settings, scan_mcp, scan_workflows};

#[derive(Subcommand, Debug)]
pub enum MapAction {
    /// Show agent blast radius — what the AI agent can reach
    Show {
        #[arg(default_value = ".")]
        target: String,
        #[arg(long)]
        json: bool,
    },
}

pub fn dispatch(action: MapAction) {
    let result = match action {
        MapAction::Show { target, json } => cmd_map(&target, json),
    };
    if let Err(e) = result {
        eprintln!("[map] error: {e}");
        std::process::exit(1);
    }
}

#[derive(Debug, serde::Serialize)]
struct BlastMap {
    claude: ClaudeAccess,
    mcps: Vec<McpServer>,
    workflows: Vec<WfPermissions>,
    risk: String,
}

#[derive(Debug, serde::Serialize, Default)]
struct ClaudeAccess {
    found: bool,
    shell: AccessLevel,
    file_read: AccessLevel,
    file_write: AccessLevel,
    git: AccessLevel,
    network: AccessLevel,
    dangerous: bool,
}

#[derive(Debug, serde::Serialize, Default)]
struct AccessLevel {
    level: String,
    detail: String,
}

#[derive(Debug, serde::Serialize)]
struct McpServer {
    name: String,
    transport: String,
    capabilities: Vec<String>,
    risk: String,
}

#[derive(Debug, serde::Serialize)]
struct WfPermissions {
    file: String,
    write_perms: Vec<String>,
    has_secrets: bool,
    risk: String,
}

fn cmd_map(target: &str, as_json: bool) -> Result<()> {
    let claude = scan_claude_settings(target);
    let mcps = scan_mcp(target);
    let workflows = scan_workflows(target);
    let risk = overall_risk(&claude, &mcps, &workflows);

    if as_json {
        let map = BlastMap {
            claude,
            mcps,
            workflows,
            risk,
        };
        println!("{}", serde_json::to_string_pretty(&map)?);
        return Ok(());
    }

    print_map(target, &claude, &mcps, &workflows, &risk);
    Ok(())
}

fn overall_risk(claude: &ClaudeAccess, mcps: &[McpServer], wfs: &[WfPermissions]) -> String {
    if claude.dangerous
        || mcps.iter().any(|m| m.risk == "HIGH")
        || wfs.iter().any(|w| w.risk == "HIGH")
    {
        return "HIGH".into();
    }
    if wfs.iter().any(|w| w.risk == "MEDIUM") || mcps.iter().any(|m| m.risk == "MEDIUM") {
        return "MEDIUM".into();
    }
    "LOW".into()
}

fn print_map(
    target: &str,
    claude: &ClaudeAccess,
    mcps: &[McpServer],
    wfs: &[WfPermissions],
    risk: &str,
) {
    let risk_color = match risk {
        "HIGH" | "CRITICAL" => "\x1b[31m",
        "MEDIUM" => "\x1b[33m",
        _ => "\x1b[32m",
    };
    println!("\n  Agent Blast Radius Map — {}\n", target);
    println!("  Overall risk: {}{}\x1b[0m\n", risk_color, risk);

    println!("  ── Claude Settings ──");
    if !claude.found {
        println!("    not found");
    } else {
        let print_level = |label: &str, al: &AccessLevel| {
            let color = match al.level.as_str() {
                "HIGH" | "CRITICAL" => "\x1b[31m",
                "MEDIUM" => "\x1b[33m",
                "LOW" => "\x1b[32m",
                _ => "\x1b[2m",
            };
            println!(
                "    {:<14} {}{:<8}\x1b[0m  {}",
                label, color, al.level, al.detail
            );
        };
        print_level("shell", &claude.shell);
        print_level("file_read", &claude.file_read);
        print_level("file_write", &claude.file_write);
        print_level("git", &claude.git);
        print_level("network", &claude.network);
    }

    if !mcps.is_empty() {
        println!("\n  ── MCP Servers ({}) ──", mcps.len());
        for m in mcps {
            let color = match m.risk.as_str() {
                "HIGH" => "\x1b[31m",
                "MEDIUM" => "\x1b[33m",
                _ => "\x1b[32m",
            };
            println!(
                "    {}[{}]\x1b[0m  {}  ({})",
                color,
                m.risk,
                m.name,
                m.capabilities.join(", ")
            );
        }
    }

    if !wfs.is_empty() {
        println!("\n  ── GitHub Workflows ({}) ──", wfs.len());
        for w in wfs {
            let color = match w.risk.as_str() {
                "HIGH" => "\x1b[31m",
                "MEDIUM" => "\x1b[33m",
                _ => "\x1b[32m",
            };
            let perms = if w.write_perms.is_empty() {
                "no write perms".to_string()
            } else {
                w.write_perms.join(", ")
            };
            println!(
                "    {}[{}]\x1b[0m  {}  {}{}",
                color,
                w.risk,
                w.file,
                perms,
                if w.has_secrets { " + secrets" } else { "" }
            );
        }
    }
    println!();
}

#[cfg(test)]
mod tests;
