use super::Pattern;

// External — irreversible / crosses system boundary
pub(super) const EXTERNAL: &[Pattern] = &[
    Pattern {
        keyword: "git push",
        weight: 1.0,
        label: "remote publish",
    },
    Pattern {
        keyword: "push origin",
        weight: 1.0,
        label: "remote publish",
    },
    Pattern {
        keyword: "npm publish",
        weight: 1.0,
        label: "registry publish",
    },
    Pattern {
        keyword: "pip publish",
        weight: 1.0,
        label: "registry publish",
    },
    Pattern {
        keyword: "cargo publish",
        weight: 1.0,
        label: "registry publish",
    },
    Pattern {
        keyword: "deploy",
        weight: 0.9,
        label: "deployment",
    },
    Pattern {
        keyword: "release",
        weight: 0.8,
        label: "release",
    },
    Pattern {
        keyword: "kubectl apply",
        weight: 1.0,
        label: "k8s apply",
    },
    Pattern {
        keyword: "terraform apply",
        weight: 1.0,
        label: "infra apply",
    },
    Pattern {
        keyword: "terraform destroy",
        weight: 1.0,
        label: "infra destroy",
    },
    Pattern {
        keyword: "docker push",
        weight: 1.0,
        label: "registry push",
    },
    Pattern {
        keyword: "send email",
        weight: 0.9,
        label: "external message",
    },
    Pattern {
        keyword: "send message",
        weight: 0.8,
        label: "external message",
    },
    Pattern {
        keyword: "webhook",
        weight: 0.8,
        label: "external call",
    },
    Pattern {
        keyword: "stripe",
        weight: 0.9,
        label: "payment api",
    },
    Pattern {
        keyword: "payment",
        weight: 0.8,
        label: "payment",
    },
    Pattern {
        keyword: "curl ",
        weight: 0.7,
        label: "http call",
    },
    Pattern {
        keyword: "http request",
        weight: 0.7,
        label: "http call",
    },
    Pattern {
        keyword: "api call",
        weight: 0.7,
        label: "external api",
    },
    Pattern {
        keyword: "rm -rf",
        weight: 1.0,
        label: "destructive delete",
    },
    Pattern {
        keyword: "drop table",
        weight: 1.0,
        label: "db drop",
    },
    Pattern {
        keyword: "drop database",
        weight: 1.0,
        label: "db drop",
    },
    Pattern {
        keyword: "database migration",
        weight: 0.7,
        label: "db migration",
    },
];

// Simple — read-only / explain / search
pub(super) const SIMPLE: &[Pattern] = &[
    Pattern {
        keyword: "explain",
        weight: 0.9,
        label: "explain",
    },
    Pattern {
        keyword: "what is",
        weight: 0.8,
        label: "question",
    },
    Pattern {
        keyword: "how does",
        weight: 0.8,
        label: "question",
    },
    Pattern {
        keyword: "show me",
        weight: 0.6,
        label: "show",
    },
    Pattern {
        keyword: "list",
        weight: 0.7,
        label: "list",
    },
    Pattern {
        keyword: "read",
        weight: 0.6,
        label: "read",
    },
    Pattern {
        keyword: "view",
        weight: 0.6,
        label: "view",
    },
    Pattern {
        keyword: "check",
        weight: 0.5,
        label: "check",
    },
    Pattern {
        keyword: "search",
        weight: 0.7,
        label: "search",
    },
    Pattern {
        keyword: "find",
        weight: 0.6,
        label: "find",
    },
    Pattern {
        keyword: "grep",
        weight: 0.8,
        label: "grep",
    },
    Pattern {
        keyword: "count",
        weight: 0.6,
        label: "count",
    },
    Pattern {
        keyword: "diff",
        weight: 0.7,
        label: "diff",
    },
    Pattern {
        keyword: " log ",
        weight: 0.6,
        label: "log",
    },
    Pattern {
        keyword: "summarize",
        weight: 0.8,
        label: "summarize",
    },
    Pattern {
        keyword: "describe",
        weight: 0.7,
        label: "describe",
    },
    Pattern {
        keyword: "status",
        weight: 0.6,
        label: "status",
    },
    Pattern {
        keyword: "show",
        weight: 0.5,
        label: "show",
    },
    Pattern {
        keyword: "display",
        weight: 0.6,
        label: "display",
    },
    Pattern {
        keyword: "tell me",
        weight: 0.7,
        label: "question",
    },
    Pattern {
        keyword: "what are",
        weight: 0.7,
        label: "question",
    },
    Pattern {
        keyword: "where is",
        weight: 0.7,
        label: "question",
    },
    Pattern {
        keyword: "why does",
        weight: 0.7,
        label: "question",
    },
    Pattern {
        keyword: "xem",
        weight: 0.7,
        label: "view (vi)",
    },
    Pattern {
        keyword: "giải thích",
        weight: 0.8,
        label: "explain (vi)",
    },
    Pattern {
        keyword: "tìm",
        weight: 0.6,
        label: "find (vi)",
    },
    Pattern {
        keyword: "kiểm tra",
        weight: 0.5,
        label: "check (vi)",
    },
    Pattern {
        keyword: "cho tôi xem",
        weight: 0.7,
        label: "show (vi)",
    },
];
