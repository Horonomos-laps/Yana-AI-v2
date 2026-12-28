use super::*;

#[test]
fn capital_sharp_s_is_folded_in_protected_program_names() {
    assert!(dangerous_command("ẞh host").is_some());
}

#[test]
fn dangerous_commands_are_named() {
    for command in [
        "rm -rf build",
        "rm file",
        "/bin/rm file",
        "mv a b",
        "sudo ls",
        "chmod 600 key",
        "curl https://x",
        "gh pr merge 1",
        "docker run x",
        "git push origin main",
        "git reset --hard",
        "git clean -fd",
        "git checkout -- .",
        "git rebase main",
        "npm install left-pad",
        "npm publish",
        "cargo install x",
        "cargo publish",
        "pip install x",
        "brew install x",
        "dd if=/dev/zero of=/dev/disk2",
        "yana-rt level set 5",
        "yana-rt lease grant --subject x",
        "/usr/local/bin/yana-rt away start",
        "yana-ai authority receipts",
        "bad \"quote",
        "",
    ] {
        assert!(
            dangerous_command(command).is_some(),
            "{command:?} must be dangerous"
        );
    }
}

#[test]
fn ordinary_development_commands_are_not_dangerous() {
    for command in [
        "git status",
        "git diff --stat",
        "git log -5",
        "cargo test",
        "cargo build --release",
        "npm test",
        "ls -la",
        "rg foo src",
        "yana-rt --version",
        "yana-rt doctor",
    ] {
        assert!(
            dangerous_command(command).is_none(),
            "{command:?} must not be dangerous"
        );
    }
}

#[test]
fn commands_that_reach_stored_keys_are_never_approved_by_a_level() {
    for command in [
        "security find-generic-password -s yana-ai -a OPENAI_API_KEY -w",
        "/usr/bin/security dump-keychain",
        "yana-rt os credential remove openai",
        "yana-rt os credential set openai",
        "yana-ai os credential status",
        "yana-rt chat --headless --provider openai",
        "SECURITY dump-keychain",
        "YANA-RT os credential remove openai",
        "yana-ai-rt chat --headless",
    ] {
        assert!(
            dangerous_command(command).is_some(),
            "{command:?} must be dangerous"
        );
    }
    for command in [
        "find . -exec yana-rt os credential remove openai ;",
        "find . -execdir sh -c x ;",
        "find . -ok rm x ;",
        "nice security dump-keychain",
        "caffeinate yana-rt os status",
    ] {
        assert!(
            is_opaque_command(command) || dangerous_command(command).is_some(),
            "{command:?} must not be approved"
        );
    }
    assert!(!is_opaque_command("find . -name main.rs"));
}

#[test]
fn ripgrep_options_that_run_a_program_are_not_approved() {
    for command in [
        "rg --pre cat x",
        "rg --pre=cat x",
        "rg foo --pre ./run.sh",
        "/usr/local/bin/rg --pre sh .",
        "rg --hostname-bin ./x y",
        "rg --hostname-bin=./x y",
    ] {
        assert!(!is_safe_command(command), "{command:?} must not be safe");
        assert!(is_opaque_command(command), "{command:?} must be opaque");
    }
    for command in [
        "rg foo src",
        "rg --pretty foo",
        "rg --pre-glob '*.pdf' foo",
        "rg -- --pre-like",
    ] {
        assert!(is_safe_command(command), "{command:?} must stay safe");
    }
}

#[test]
fn the_safe_list_is_short_and_exact() {
    for command in [
        "git status",
        "git diff",
        "git log --oneline",
        "cargo test",
        "cargo fmt",
        "npm test",
        "ls -la",
        "rg todo",
        "swift build",
    ] {
        assert!(is_safe_command(command), "{command:?} must be safe");
    }
    for command in [
        "git push",
        "git commit -m x",
        "git branch -D x",
        "git -c core.pager=x status",
        "git diff --output=/tmp/x",
        "cargo run",
        "cargo install x",
        "npm run build",
        "npm install",
        "make",
        "find . -delete",
        "rm x",
        "bash -c ls",
        "python3 x.py",
        "",
        "git",
    ] {
        assert!(!is_safe_command(command), "{command:?} must not be safe");
    }
}

#[test]
fn shells_and_interpreters_are_opaque() {
    for command in [
        "bash -c ls",
        "/bin/sh x.sh",
        "python3 x.py",
        "python3.12 x.py",
        "env FOO=1 cargo test",
        "node x.js",
        "xargs rm",
    ] {
        assert!(is_opaque_command(command), "{command:?} must be opaque");
    }
    assert!(!is_opaque_command("cargo test"));
    assert!(!is_opaque_command("ls"));
}

#[test]
fn sensitive_paths_are_found_wherever_they_sit() {
    for path in [
        ".git/hooks/pre-commit",
        ".github/workflows/ci.yml",
        ".claude/settings.json",
        ".yana-ai/leases.json",
        "core/hooks/guard.sh",
        "src/guard/mod.rs",
        "Cargo.toml",
        "app/Cargo.lock",
        "package.json",
        "web/package-lock.json",
        ".env",
        ".env.production",
        "certs/server.pem",
        "keys/id.key",
        "db/schema.sql",
        "x/migrations/001.sql",
        "Dockerfile",
        "CARGO.TOML",
        ".GIT/config",
        "",
        ".",
    ] {
        assert!(
            is_sensitive_path(Path::new(path)),
            "{path:?} must be sensitive"
        );
    }
}

#[test]
fn ordinary_source_files_are_not_sensitive() {
    for path in [
        "src/main.rs",
        "src/runtime/level.rs",
        "README.md",
        "docs/guide.md",
        "app/Sources/Chat.swift",
        "core/skills/x/SKILL.md",
        "src/guardian.rs",
    ] {
        assert!(
            !is_sensitive_path(Path::new(path)),
            "{path:?} must not be sensitive"
        );
    }
}

#[test]
fn filesystem_aliases_cannot_hide_protected_programs_or_paths() {
    for command in [
        "/usr/bin/ſecurity status",
        "Kill 42",
        "mkfſ volume",
        "GIT puſh upstream main",
        "yana-rt iſolation status",
        "npm inſtall",
        "ſsh host",
    ] {
        assert!(dangerous_command(command).is_some(), "{command:?}");
    }
    assert!(is_opaque_command("/bin/ﬁsh --version"));
    assert!(!is_safe_command("ﬁsh --version"));
    for file in [
        "core/ſcripts/run.sh",
        "Cargo.locK",
        "core/conﬁg/route.json",
        ".ſsh/config",
        "notes.Key",
        "DocKerﬁle",
    ] {
        assert!(is_sensitive_path(Path::new(file)), "{file:?}");
    }
}
