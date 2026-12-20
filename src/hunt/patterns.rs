// ── Patterns ─────────────────────────────────────────────────────────────────

pub(super) static SECRET_PATTERNS: &[(&str, &str, &str)] = &[
    (
        r#"(?i)(api[_-]?key|apikey)\s*[=:]\s*['"]?[A-Za-z0-9_\-]{20,}"#,
        "API Key hardcoded",
        "HIGH",
    ),
    (
        r#"(?i)(secret[_-]?key|client_secret)\s*[=:]\s*['"]?[A-Za-z0-9_\-]{20,}"#,
        "Secret Key hardcoded",
        "HIGH",
    ),
    (
        r#"(?i)(password|passwd|pwd)\s*[=:]\s*['"][^'"]{6,}['"]"#,
        "Password hardcoded",
        "HIGH",
    ),
    (r#"sk-[A-Za-z0-9]{32,}"#, "OpenAI API key", "CRITICAL"),
    (r#"gh[ps]_[A-Za-z0-9]{36}"#, "GitHub token", "CRITICAL"),
    (r#"AKIA[0-9A-Z]{16}"#, "AWS Access Key", "CRITICAL"),
    (
        r#"(?i)bearer\s+[A-Za-z0-9\-._~+/]{20,}"#,
        "Bearer token",
        "HIGH",
    ),
    (
        r#"-----BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY"#,
        "Private key",
        "CRITICAL",
    ),
    (
        r#"(?i)(database_url|db_url)\s*=\s*['"](postgres|mysql|mongodb)[^'"]{10,}"#,
        "DB URL with credentials",
        "HIGH",
    ),
];

pub(super) static CODE_PATTERNS: &[(&str, &str, &str)] = &[
    (r#"eval\s*\("#, "eval() usage", "MEDIUM"),
    (r#"exec\s*\("#, "exec() usage", "MEDIUM"),
    (
        r#"subprocess\.(call|run|Popen)\s*\([^)]*shell\s*=\s*True"#,
        "shell=True subprocess",
        "HIGH",
    ),
    (r#"os\.system\s*\("#, "os.system() call", "MEDIUM"),
    (
        r#"child_process\.exec\s*\("#,
        "child_process.exec (no shell guard)",
        "MEDIUM",
    ),
    (
        r#"dangerouslySetInnerHTML"#,
        "dangerouslySetInnerHTML (XSS risk)",
        "HIGH",
    ),
    (
        r#"innerHTML\s*="#,
        "innerHTML assignment (XSS risk)",
        "MEDIUM",
    ),
    (
        r#"(?i)TODO.*(?:fixme|hack|xxx|security|vuln)"#,
        "Security TODO comment",
        "LOW",
    ),
    (
        r#"(?i)#\s*nosec|#\s*noqa\s*S"#,
        "Security check bypass comment",
        "LOW",
    ),
];

pub(super) static SUPPLY_CHAIN_PATTERNS: &[(&str, &str, &str)] = &[
    (
        r#"\|\s*(bash|sh|zsh|python3?|node|perl)\b"#,
        "Pipe to interpreter (RCE risk)",
        "CRITICAL",
    ),
    (r#"curl[^|]*\|"#, "curl pipe (potential RCE)", "HIGH"),
    (r#"wget[^|]*\|"#, "wget pipe (potential RCE)", "HIGH"),
    (r#"base64\s+-d[^|]*\|"#, "base64 decode pipe", "HIGH"),
    (r#"source\s+<\("#, "source <() process substitution", "HIGH"),
    (r#"eval\s+['"]\$\("#, "eval with subshell", "HIGH"),
];
