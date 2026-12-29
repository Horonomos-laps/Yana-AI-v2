/// Programs that delete, move, change permissions or reach outside the
/// project. Matched on the program's file name, so `/bin/rm` counts too.
pub(super) const DANGEROUS_PROGRAMS: &[&str] = &[
    "rm",
    "rmdir",
    "mv",
    "dd",
    "mkfs",
    "chmod",
    "chown",
    "sudo",
    "doas",
    "kill",
    "pkill",
    "launchctl",
    "systemctl",
    "gh",
    "curl",
    "wget",
    "ssh",
    "scp",
    "rsync",
    "docker",
    "kubectl",
    "terraform",
    // Reads and changes the Keychain, where provider keys are stored.
    "security",
];

/// Shells and interpreters run whatever they are handed, so the command text
/// says nothing about what will happen. Never approved by a level.
pub(super) const OPAQUE_PROGRAMS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "ksh",
    "env",
    "xargs",
    "eval",
    "exec",
    "nohup",
    "time",
    "timeout",
    "watch",
    "nice",
    "arch",
    "caffeinate",
    "stdbuf",
    "node",
    "deno",
    "bun",
    "ruby",
    "perl",
    "php",
    "lua",
    "osascript",
    "open",
];

/// Package managers and the subcommands that change what is installed or published.
pub(super) const PACKAGE_CHANGES: &[(&str, &[&str])] = &[
    (
        "npm",
        &[
            "install",
            "i",
            "add",
            "uninstall",
            "publish",
            "update",
            "ci",
        ],
    ),
    (
        "pnpm",
        &["install", "i", "add", "remove", "publish", "update"],
    ),
    ("yarn", &["install", "add", "remove", "publish", "upgrade"]),
    ("pip", &["install", "uninstall"]),
    ("pip3", &["install", "uninstall"]),
    (
        "cargo",
        &["install", "publish", "add", "remove", "yank", "update"],
    ),
    ("brew", &["install", "uninstall", "upgrade", "tap"]),
    ("go", &["install", "get"]),
];
