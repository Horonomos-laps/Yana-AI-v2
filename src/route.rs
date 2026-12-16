use clap::Subcommand;
use serde::{Deserialize, Serialize};

use commands::{cmd_classify, cmd_patterns};
use complex_patterns::COMPLEX;
use patterns::{EXTERNAL, SIMPLE};
use sensitivity::sensitivity_policy;

pub use sensitivity::classify_sensitivity;

mod commands;
mod complex_patterns;
mod patterns;
mod sensitivity;

// ── Public CLI surface ────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum RouteAction {
    /// Classify a task and return routing decision (JSON)
    Classify {
        /// Task description (omit to read from stdin)
        task: Option<String>,
        /// Output plain text instead of JSON
        #[arg(long)]
        plain: bool,
    },
    /// Show pattern tables used for classification
    Patterns,
}

pub fn dispatch(action: RouteAction) {
    match action {
        RouteAction::Classify { task, plain } => cmd_classify(task, plain),
        RouteAction::Patterns => cmd_patterns(),
    }
}

// ── Output types ──────────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    Simple,
    Complex,
    External,
}

/// Rule 68 — principal-confidentiality tier. The tier decides whether the
/// text may be persisted and which model class may see it at all.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Sensitivity {
    Public,
    Internal,
    Confidential,
    Sovereign,
}

#[derive(Serialize)]
pub struct RouteDecision {
    pub route: Route,
    pub gate: &'static str,
    pub confidence: f32,
    pub reason: String,
    pub matched_signals: Vec<String>,
    pub suggested_agents: &'static [&'static str],
    pub sensitivity: Sensitivity,
    /// false for CONFIDENTIAL+ — caller must not write to memory/git/logs
    pub allow_persist: bool,
    /// "any" | "cloud-redacted" | "local-only"
    pub model_scope: &'static str,
    pub sensitivity_signals: Vec<String>,
}

// ── Classifier ────────────────────────────────────────────────────────────────

/// Pattern entry: keyword (lowercase), weight, explanation
struct Pattern {
    keyword: &'static str,
    weight: f32,
    label: &'static str,
}

/// Whether `needle` appears in `haystack` bounded by non-alphanumeric
/// characters (or the start/end of the string) on both sides. Plain
/// `str::contains` treats `"test"` as present inside `"latest"`,
/// `"fastest"`, `"contest"` — a purely explanatory question like "what's
/// the latest version" silently inflated the COMPLEX score via a
/// substring that has nothing to do with the intended "test" signal.
/// `char::is_alphanumeric` covers Vietnamese diacritic letters the same as
/// ASCII, so `"sửa"` inside `"sửa lại"` still matches while avoiding
/// false hits inside unrelated longer words.
fn contains_word_boundary(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let hay: Vec<char> = haystack.chars().collect();
    let need: Vec<char> = needle.chars().collect();
    if need.len() > hay.len() {
        return false;
    }
    for start in 0..=(hay.len() - need.len()) {
        if hay[start..start + need.len()] != need[..] {
            continue;
        }
        let before_ok = start == 0 || !hay[start - 1].is_alphanumeric();
        let end = start + need.len();
        let after_ok = end == hay.len() || !hay[end].is_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
    }
    false
}

fn score_patterns(text: &str, patterns: &[Pattern]) -> (f32, Vec<String>) {
    let lower = text.to_lowercase();
    let mut total = 0f32;
    let mut signals = Vec::new();
    for p in patterns {
        if contains_word_boundary(&lower, p.keyword) {
            total += p.weight;
            signals.push(format!("{}({})", p.keyword, p.label));
        }
    }
    (total, signals)
}

pub fn classify(task: &str) -> RouteDecision {
    let (ext_score, ext_signals) = score_patterns(task, EXTERNAL);
    let (cplx_score, cplx_signals) = score_patterns(task, COMPLEX);
    let (simp_score, simp_signals) = score_patterns(task, SIMPLE);

    let (sensitivity, sensitivity_signals) = classify_sensitivity(task);
    let (allow_persist, model_scope) = sensitivity_policy(sensitivity);

    // External wins if any strong signal present
    if ext_score >= 0.7 {
        let conf = (ext_score / 3.0).min(1.0);
        return RouteDecision {
            route: Route::External,
            gate: "confirm",
            confidence: conf,
            reason:
                "Task involves irreversible or cross-boundary action — human confirmation required"
                    .into(),
            matched_signals: ext_signals,
            suggested_agents: &["security-engineer", "deployment-engineer"],
            sensitivity,
            allow_persist,
            model_scope,
            sensitivity_signals,
        };
    }

    // Complex if write/modify signals dominate
    if cplx_score > simp_score || cplx_score >= 0.8 {
        let conf = (cplx_score / 2.5).min(1.0);
        let lower = task.to_lowercase();
        let agents: &[&str] = if cplx_signals
            .iter()
            .any(|s| s.contains("test") || s.contains("debug"))
        {
            &["qa-engineer", "debugger", "backend-developer"]
        } else if cplx_signals
            .iter()
            .any(|s| s.contains("refactor") || s.contains("review") || s.contains("audit"))
        {
            &["refactoring-specialist", "code-reviewer-pro"]
        } else if lower.contains("auth")
            || lower.contains("security")
            || lower.contains("jwt")
            || lower.contains("oauth")
            || lower.contains("permission")
            || lower.contains("bảo mật")
        {
            &["security-engineer", "backend-developer"]
        } else if lower.contains("database")
            || lower.contains("sql")
            || lower.contains("migration")
            || lower.contains("schema")
            || lower.contains("query")
            || lower.contains("cơ sở dữ liệu")
        {
            &["database-expert", "backend-developer"]
        } else if lower.contains("ui")
            || lower.contains("frontend")
            || lower.contains("component")
            || lower.contains("style")
            || lower.contains("css")
            || lower.contains("giao diện")
        {
            &["frontend-developer", "ui-ux-designer"]
        } else if lower.contains("api")
            || lower.contains("endpoint")
            || lower.contains("route")
            || lower.contains("rest")
            || lower.contains("graphql")
        {
            &["backend-developer", "api-designer"]
        } else if lower.contains("deploy")
            || lower.contains("docker")
            || lower.contains("ci")
            || lower.contains("pipeline")
            || lower.contains("triển khai")
        {
            &["devops-engineer", "deployment-engineer"]
        } else {
            &[
                "backend-developer",
                "frontend-developer",
                "fullstack-engineer",
            ]
        };
        return RouteDecision {
            route: Route::Complex,
            gate: "harness",
            confidence: conf,
            reason: "Task requires code changes — spawning mini harness and agent dispatch".into(),
            matched_signals: cplx_signals,
            suggested_agents: agents,
            sensitivity,
            allow_persist,
            model_scope,
            sensitivity_signals,
        };
    }

    // Default: simple
    let conf = if simp_score > 0.0 {
        (simp_score / 3.0).min(1.0)
    } else {
        0.5
    };
    RouteDecision {
        route: Route::Simple,
        gate: "auto",
        confidence: conf,
        reason: "Read-only or explanatory task — Yana handles directly".into(),
        matched_signals: simp_signals,
        suggested_agents: &[],
        sensitivity,
        allow_persist,
        model_scope,
        sensitivity_signals,
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests;
