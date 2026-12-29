//! `harness.audit`: the read-only check of a project's agent and skill files, as an observation.
//!
//! Every error is returned; warnings are cut at `MAX_WARNINGS`, so that thousands of copied
//! skills do not fill a model's context, and `truncated` says so. The counts are always complete.
//! Paths and messages can quote the project's files: a caller must treat them as data.

use super::envelope::encode;
use super::error::CapabilityError;
use crate::harness::audit::{Finding, Severity};
use std::path::Path;

/// `yana-guard harness audit --all` prints the rest.
const MAX_WARNINGS: usize = 100;

pub fn harness_audit(root: &Path) -> Result<String, CapabilityError> {
    let report =
        crate::harness::audit_project(root).map_err(|detail| CapabilityError::Io { detail })?;
    let (errors, warnings): (Vec<&Finding>, Vec<&Finding>) = report
        .findings
        .iter()
        .partition(|finding| finding.severity == Severity::Error);
    let truncated = warnings.len() > MAX_WARNINGS;
    let shown: Vec<&Finding> = errors
        .into_iter()
        .chain(warnings.into_iter().take(MAX_WARNINGS))
        .collect();
    encode(
        "harness.audit",
        serde_json::json!({
            "schema_version": report.schema_version,
            "agents": report.agents,
            "skills": report.skills,
            "errors": report.errors,
            "warnings": report.warnings,
            "findings": shown,
            "skipped": report.skipped,
        }),
        truncated,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, rel: &str, body: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    #[test]
    fn reports_counts_and_findings_for_a_small_project() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "core/agents/a.md",
            "---\nname: a\ndescription: d\n---\n",
        );
        write(
            dir.path(),
            "core/skills/s/SKILL.md",
            "---\nname: s\ndescription: d\n---\nUse TeamCreate.\n",
        );
        let parsed: serde_json::Value =
            serde_json::from_str(&harness_audit(dir.path()).unwrap()).unwrap();
        assert_eq!(parsed["capability"], "harness.audit");
        assert_eq!(parsed["data"]["agents"], 1);
        assert_eq!(parsed["data"]["errors"], 1);
        assert_eq!(parsed["data"]["findings"][0]["code"], "H002");
        assert_eq!(parsed["truncated"], false);
    }

    #[test]
    fn caps_warnings_but_keeps_every_error() {
        let dir = tempfile::tempdir().unwrap();
        let long = format!(
            "---\nname: n\ndescription: d\n---\n{}",
            "line\n".repeat(230)
        );
        for index in 0..(MAX_WARNINGS + 20) {
            write(
                dir.path(),
                &format!("core/skills/s{index}/SKILL.md"),
                &long.replace("name: n", &format!("name: s{index}")),
            );
        }
        write(dir.path(), "core/skills/bad/SKILL.md", "# no frontmatter\n");
        let parsed: serde_json::Value =
            serde_json::from_str(&harness_audit(dir.path()).unwrap()).unwrap();
        let findings = parsed["data"]["findings"].as_array().unwrap();
        assert_eq!(parsed["truncated"], true);
        assert_eq!(parsed["data"]["warnings"], MAX_WARNINGS + 20);
        assert_eq!(
            findings.len(),
            1 + MAX_WARNINGS,
            "one error plus the capped warnings"
        );
        assert_eq!(findings[0]["severity"], "error");
    }

    #[test]
    fn an_unreadable_root_is_an_error() {
        assert!(harness_audit(Path::new("/definitely/not/here")).is_err());
    }
}
