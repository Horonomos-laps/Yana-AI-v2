# Yana AI v2

This repository is the redesign of [Yana AI](https://github.com/Horonomos-laps/Yana-AI). It exists to produce a complete, well-ordered release of Yana AI.

Yana AI is a local-first system for running, connecting and governing AI tools, with deterministic control over what they can access, change and run.

## Why a new repository

The original repository grew fast. A review on 2026-12-14 found what a fast start tends to leave behind:

- A session loaded roughly 200k to 400k tokens of rules, skills and tool lists before any work began.
- The same skill set was copied into every working folder.
- Several rule files described mechanisms that were never built.
- Valuable work sat in places that are easy to lose.

Patching one problem exposed the next, so the work moves here in ordered layers. Nothing is thrown away: the original repository stays as the archive, with its full history.

## What this repository will contain

1. **A small core.** The runtime (`yana-rt`), the hooks that block dangerous commands, and the installer. Only parts that are tested and enforced.
2. **Skills on demand.** A small set loaded by default. The full catalogue stays on GitHub and is fetched when needed, pinned to a commit and checked against a hash.
3. **A tidy way of working.** One task per worktree, shared build caches, notes kept apart from code.
4. **Profiles.** A `lite` and a `full` setup for the whole session, not only for the installer.

## Status

Early. A part of the original repository moves here only when it is being fixed or redesigned, and only after it passes review. Until then the original repository remains the working source. Nothing here is ready to use yet.

Moved so far:

- `src/guard` (command and path guards) and `src/flock_v1` (the file-lock primitive the lock and token-budget guards use), imported from the original repository at commit `ef588ab2`. 184 unit tests pass.

## Try the guard as a hook

Build from source (`cargo build --release`), then register it in a project's `.claude/settings.json`:

```json
{
  "hooks": {
    "PreToolUse": [
      { "matcher": "Bash", "hooks": [{ "type": "command", "command": "/path/to/yana-guard destructive" }] }
    ]
  }
}
```

The guard reads the tool call from stdin and exits with code 2 to block. Subcommands: `destructive`, `blast-radius`, `self-mod`, `entry-point-check`, `token-budget`, `lock-with`, `lock-identity`.

## Audit log

`yana-guard audit-log` is a `PostToolUse` hook that appends each tool call to `.claude/state/audit-chain.log`. Every line carries the hash of the line before it, so editing or deleting any line breaks the chain. It never blocks a tool call. Secrets in the input are replaced by `[REDACTED]`.

`yana-guard audit-verify [--log FILE]` checks the chain: exit 0 intact, 1 broken (it names the first bad line), 2 log missing or unreadable.

The format is the one the original Yana AI shell hook wrote. A log written by either side verifies with the other.

## License

Apache License 2.0. See [LICENSE](LICENSE).
