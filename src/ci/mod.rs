mod report;
mod workflows;

use anyhow::Result;
use clap::Subcommand;
use report::print_report;
use serde::Serialize;
use workflows::check_target;

#[derive(Subcommand, Debug)]
pub enum CiAction {
    /// Check CI/CD workflows for security and reliability issues
    Check {
        #[arg(default_value = ".")]
        target: String,
        #[arg(long)]
        json: bool,
        #[arg(long, value_parser = ["fail", "warn", "info"], default_value = "fail")]
        fail_on: String,
    },
}

pub fn dispatch(action: CiAction) {
    let result = match action {
        CiAction::Check {
            target,
            json,
            fail_on,
        } => cmd_ci_check(&target, json, &fail_on),
    };
    match result {
        Ok(0) => {}
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("[ci] error: {error}");
            std::process::exit(1);
        }
    }
}

#[derive(Debug, Serialize)]
struct CiFinding {
    id: String,
    level: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    #[serde(rename = "msg")]
    message: String,
    fix: String,
}

#[derive(Serialize)]
struct CiReport<'a> {
    target: &'a str,
    status: &'static str,
    checks: &'a [CiFinding],
}

fn finding(
    id: &str,
    level: &str,
    file: Option<&str>,
    message: impl Into<String>,
    fix: impl Into<String>,
) -> CiFinding {
    CiFinding {
        id: id.into(),
        level: level.into(),
        file: file.map(str::to_owned),
        message: message.into(),
        fix: fix.into(),
    }
}

fn cmd_ci_check(target: &str, as_json: bool, fail_on: &str) -> Result<i32> {
    let findings = check_target(target);
    let status = overall(&findings);

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&CiReport {
                target,
                status,
                checks: &findings,
            })?
        );
    } else {
        print_report(target, status, &findings);
    }

    Ok(if level_rank(status) <= level_rank(fail_on) {
        1
    } else {
        0
    })
}

fn overall(findings: &[CiFinding]) -> &'static str {
    ["FAIL", "WARN", "INFO"]
        .into_iter()
        .find(|level| findings.iter().any(|finding| finding.level == *level))
        .unwrap_or("PASS")
}

fn level_rank(level: &str) -> u8 {
    match level.to_ascii_uppercase().as_str() {
        "FAIL" => 0,
        "WARN" => 1,
        "INFO" => 2,
        _ => 3,
    }
}
