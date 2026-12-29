# Yana AI v2

Yana AI is a local-first system for running, connecting and governing AI tools, with deterministic control over what they can access, change and run.

This repository is the redesign of [Yana AI](https://github.com/Horonomos-laps/Yana-AI). It exists to produce a complete, well-ordered release of it.

## Status

**Early: there is no release yet, and it is not ready for daily use.** Until then the original repository remains the working source.

| Part | State |
|---|---|
| `yana-guard`: hooks that block dangerous commands, and an audit log | Works; tried in a real Claude Code session |
| `yana-rt chat`: talk to a model about a project | Written and tested with stand-in servers only. **No real AI provider was called yet** ([#33](https://github.com/Horonomos-laps/Yana-AI-v2/issues/33)) |
| macOS and Linux | Every change is tested on both |
| Linux: confining commands, storing keys | Not there yet ([#34](https://github.com/Horonomos-laps/Yana-AI-v2/issues/34), [#35](https://github.com/Horonomos-laps/Yana-AI-v2/issues/35)) |
| Windows | Not tested ([#36](https://github.com/Horonomos-laps/Yana-AI-v2/issues/36)) |

Open work is in the [issues](https://github.com/Horonomos-laps/Yana-AI-v2/issues). What moved here so far, part by part, is in [docs/MODULES.md](docs/MODULES.md).

## Build

You need a current stable [Rust](https://www.rust-lang.org/tools/install).

```
cargo build --release --features yana-rt
```

This makes two programs in `target/release`: `yana-guard` and `yana-rt`. Without `--features yana-rt` only `yana-guard` is built.

## Guard a project

From the project folder:

```
yana-guard install            # registers four hooks in .claude/settings.json
yana-guard status             # shows which are registered
yana-guard install --dry-run  # prints what would be written, changes nothing
yana-guard uninstall          # removes only the hooks it added
```

The hooks it registers: `destructive` and `blast-radius` before Bash commands, `self-mod` before file writes, and `audit-log` after every tool call. Each runs the absolute path of the binary, so keep the binary where it is or run `install` again after moving it.

`install` follows a few rules so it cannot hurt a project:

- A `settings.json` it cannot read is never treated as empty. The install stops with exit code 2 and leaves the file as it was.
- The file is replaced atomically, keeps its permissions, is written through a symlink, and the first version is backed up once as `settings.json.yana-backup`.
- Hooks you wrote are never touched. Only commands that run `yana-guard` are managed, and they keep extra fields such as `timeout`.
- Two installs at once cannot lose each other's changes.
- Nothing needs `jq`.

The guard reads the tool call from stdin and exits with code 2 to block. Subcommands you can also register by hand: `entry-point-check`, `token-budget`, `lock-with`, `lock-identity`.

### What the guard cannot do

The guard reads the text of a command: the whole line, with its pipes, folders, variables and nested scripts. It cannot know names that exist only at run time, or what a script does that is written and then run. It lowers the risk; it is not a sandbox. It also refuses some harmless commands ([#37](https://github.com/Horonomos-laps/Yana-AI-v2/issues/37)).

### Tried for real

Tried in a real Claude Code session (version 2.1.346, 2026-12-14), with the project settings only (`claude -p ... --setting-sources project`) and a throwaway folder as the target:

- Without the hooks, asking Claude to run `rm -rf ./victim` deleted the folder.
- After `yana-guard install`, the same request was blocked with the guard's message and the folder was untouched.
- An allowed command (`echo`) ran, and the audit log got one entry that verified.

## Audit log

`yana-guard audit-log` is a `PostToolUse` hook that appends each tool call to `.claude/state/audit-chain.log`. Every line carries the hash of the line before it, so editing or deleting any line breaks the chain. It never blocks a tool call. Secrets in the input are replaced by `[REDACTED]`.

`yana-guard audit-verify [--log FILE]` checks the chain: exit 0 intact, 1 broken (it names the first bad line), 2 log missing or unreadable.

The format is the one the original Yana AI shell hook wrote. A log written by either side verifies with the other.

## Chat about a project

```
yana-rt chat                        # Ollama on this machine
yana-rt chat --provider anthropic   # another provider; it needs a key
yana-rt chat --plan                 # may look, but propose no change and no command
yana-rt chat --resume <session>     # go on with an earlier conversation
```

`/exit` ends the chat, and Ctrl-C stops the current answer. The model can read and search the project, write files, run commands and search the web. A call that needs approval is shown first and runs only after you type `yes`.

A provider other than Ollama needs a key:

- On macOS, save it in the Keychain. Copy the key, then run `pbpaste | yana-rt os credential set anthropic`.
- Anywhere, set the provider's environment variable, for example `ANTHROPIC_API_KEY`.

`yana-rt os credential status` lists the providers.

## Stay in control

```
yana-rt halt on --reason "..."   # stop all work in this project; only a person can lift it
yana-rt level get                # how much may be done without asking, from 1 to 5
yana-rt trust status             # which project settings a person has confirmed
yana-rt authority verify         # check the signed logs of what was allowed and what ran
```

## Other tools

| Command | What it does |
|---|---|
| `yana-guard evidence` | Runs a command and signs its output, or verifies such a receipt |
| `yana-guard hunt` | Looks for secrets and for risks in code, dependencies and the supply chain |
| `yana-guard ci` | Checks CI workflows for security and reliability issues |
| `yana-guard filescan` | Looks up the hash of a downloaded file at VirusTotal; the file itself is not uploaded |
| `yana-guard map` | Shows what an AI agent can reach in a project |
| `yana-guard harness` | Checks a project's agent and skill files, and estimates the tokens they cost |
| `yana-guard observability` | Summarises recent tool calls from the audit log |
| `yana-guard route` | Says whether a task looks too sensitive for a cloud model |
| `yana-guard research` | Records and ranks research notes with their sources |
| `yana-guard design` | Reads design tokens from a page or a file |
| `yana-rt os host status` | Shows what this machine is and can do |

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

## License

Apache License 2.0. See [LICENSE](LICENSE).
