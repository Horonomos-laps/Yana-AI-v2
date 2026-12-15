use super::Pattern;

// Complex — writes / multi-file / needs agents
pub(super) const COMPLEX: &[Pattern] = &[
    Pattern {
        keyword: "implement",
        weight: 0.9,
        label: "implementation",
    },
    Pattern {
        keyword: "build",
        weight: 0.7,
        label: "build task",
    },
    Pattern {
        keyword: "create",
        weight: 0.6,
        label: "create",
    },
    Pattern {
        keyword: "write",
        weight: 0.6,
        label: "write",
    },
    Pattern {
        keyword: "add feature",
        weight: 0.9,
        label: "feature",
    },
    Pattern {
        keyword: "add ",
        weight: 0.4,
        label: "add",
    },
    Pattern {
        keyword: "fix",
        weight: 0.7,
        label: "bug fix",
    },
    Pattern {
        keyword: "refactor",
        weight: 0.9,
        label: "refactor",
    },
    Pattern {
        keyword: "update",
        weight: 0.5,
        label: "update",
    },
    Pattern {
        keyword: "modify",
        weight: 0.6,
        label: "modify",
    },
    Pattern {
        keyword: "migrate",
        weight: 0.8,
        label: "migration",
    },
    Pattern {
        keyword: "upgrade",
        weight: 0.7,
        label: "upgrade",
    },
    Pattern {
        keyword: "optimize",
        weight: 0.8,
        label: "optimization",
    },
    Pattern {
        keyword: "debug",
        weight: 0.8,
        label: "debug",
    },
    Pattern {
        keyword: "test",
        weight: 0.6,
        label: "test",
    },
    Pattern {
        keyword: "review",
        weight: 0.6,
        label: "review",
    },
    Pattern {
        keyword: "audit",
        weight: 0.7,
        label: "audit",
    },
    Pattern {
        keyword: "architect",
        weight: 0.8,
        label: "architecture",
    },
    Pattern {
        keyword: "design",
        weight: 0.6,
        label: "design",
    },
    Pattern {
        keyword: "set up",
        weight: 0.6,
        label: "setup",
    },
    Pattern {
        keyword: "setup",
        weight: 0.6,
        label: "setup",
    },
    Pattern {
        keyword: "integrate",
        weight: 0.8,
        label: "integration",
    },
    Pattern {
        keyword: "rename",
        weight: 0.6,
        label: "rename",
    },
    Pattern {
        keyword: "delete",
        weight: 0.6,
        label: "delete",
    },
    Pattern {
        keyword: "remove",
        weight: 0.5,
        label: "remove",
    },
    Pattern {
        keyword: "skill",
        weight: 0.5,
        label: "skill work",
    },
    Pattern {
        keyword: "nâng cấp",
        weight: 0.8,
        label: "upgrade (vi)",
    },
    Pattern {
        keyword: "viết",
        weight: 0.7,
        label: "write (vi)",
    },
    Pattern {
        keyword: "tạo",
        weight: 0.6,
        label: "create (vi)",
    },
    Pattern {
        keyword: "sửa",
        weight: 0.7,
        label: "fix (vi)",
    },
    Pattern {
        keyword: "thêm",
        weight: 0.5,
        label: "add (vi)",
    },
    Pattern {
        keyword: "xây",
        weight: 0.7,
        label: "build (vi)",
    },
    Pattern {
        keyword: "phát triển",
        weight: 0.8,
        label: "develop (vi)",
    },
    Pattern {
        keyword: "triển khai",
        weight: 0.8,
        label: "deploy/implement (vi)",
    },
    Pattern {
        keyword: "xây dựng",
        weight: 0.8,
        label: "build (vi)",
    },
    Pattern {
        keyword: "cải thiện",
        weight: 0.7,
        label: "improve (vi)",
    },
    Pattern {
        keyword: "tái cấu trúc",
        weight: 0.9,
        label: "refactor (vi)",
    },
    Pattern {
        keyword: "tối ưu",
        weight: 0.8,
        label: "optimize (vi)",
    },
    Pattern {
        keyword: "tích hợp",
        weight: 0.8,
        label: "integrate (vi)",
    },
    Pattern {
        keyword: "migrate",
        weight: 0.8,
        label: "migrate (vi)",
    },
];
