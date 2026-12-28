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

- `src/guard` (command and path guards) and `src/flock_v1` (the file-lock primitive the lock and token-budget guards use), imported from the original repository at commit `ef588ab2`.
- The audit log and its verifier, rewritten in Rust from three shell and Python files.
- The installer, rewritten in Rust. It replaces the old copy-14,000-files installer with four lines in `settings.json`.
- `src/evidence` (signed receipts), imported from the original repository at commit `ef588ab2`. `evidence run` runs a command and signs its output with an Ed25519 key kept outside the project; `evidence verify` checks a receipt with the public key only. Not moved: `git_measure`, which needs the command-isolation helper from the original `capability` module.
- `src/harness` (`yana-guard harness audit --root DIR`), imported from the original repository at commit `ef588ab2`. A read-only check of the agent and skill files a project carries: duplicate skill names, skills over the line limit, references to removed APIs, reviewer agents that hold write tools. Exit 0 when clean or warnings only, 1 on an error, 2 when the root cannot be read.
- `yana-guard harness cost --root DIR` (new, written here): a rough estimate of the tokens a project puts in front of the model before any work starts: skill and agent listings, `CLAUDE.md`, `AGENTS.md`, `.claude/rules` and slash commands. It counts characters divided by 3.5, not the model's own tokenizer, and it does not see user-level skills or MCP tool lists, so use it to compare a project with itself. On the original repository it reports about 189,000 tokens (skills 99,000, rules 79,000).
- `yana-guard harness trim --root DIR` (new, written here): which skills could leave the always-loaded listing, and what it would save. It reports skills that share a name, skills the audit marks as errors, and the longest listings. It does not say which skills are unused (no usage data). On the original repository, duplicates and broken skills together are worth well under 1,000 of the roughly 100,000 listing tokens: the listing is large because it holds 2,036 skills at about 49 tokens each, so only listing fewer skills up front would change the number materially.
- `yana-guard observability show` and `observability breakdown tool|hook|decision|agent`, imported from the original repository at commit `ef588ab2`: a summary of recent tool-call activity read from the audit log. Checked against a log written by `yana-guard audit-log`.
- `src/capability`, first part, imported from the original repository at commit `ef588ab2`: capability leases (granting, spending with a budget, delegation, revoking), the record of configurations a person has confirmed, the lookup that never runs a program supplied by the project, command splitting, and evidence about a file a tool read. `yana-rt trust` and `yana-rt lease` use this code. Nothing in this repository spends a lease yet, so there is no `lease grant` command: it comes with the runtime that enforces leases.
- `src/capability`, reading a project: listing a tree, reading a file and searching text, with links resolved and nothing outside the project returned, and the screen for text that came from outside (search results, tool output), which refuses known injection phrasings and labels the rest as data. The screen catches known phrasings only; it is no guarantee. No command uses these yet: the chat and the runtime will.
- `src/capability`, writing a project file: propose a write and see its diff, apply it with a backup in `.yana-ai/file-mutation-backups`, a whole-file replacement and a hash check of what landed, search-and-replace edits, and writes limited to the JSON files in `core/config/`. Refused whoever asks: a path that goes through a link, anything in `.git`, the agents' hook wiring, the receipt logs, the backups, Yana's own trust, lease and server files, and `core-lock.json`, also under look-alike letters (`ſ` for `s`) or a second hard link. A folder that holds such a file accepts only ASCII names for new files directly in it. These functions do not ask for approval themselves, and no command calls them yet. On Linux and macOS, reads and writes stay in the folder that was checked even if it is swapped for a link in the meantime; on other systems (Windows) that gap is open, and protected files are recognised by name only. The optional checkpoint before a write (`YANA_CHECKPOINTS=1`) is not moved: it needs the session database.
- `src/capability`, running an approved command and looking at Git, rewritten from the original at commit `ef588ab2`: a command runs without a shell, for 10 minutes unless the caller says otherwise (60 at most), and can be cancelled; what it printed until then is returned. A program approved by name alone is never taken from the project. A person can confine the commands of a folder. Then they write only in the folder and in a temporary one, have no network, and cannot read the usual credential folders or change Git hooks and settings or the agents' configuration; variables that hold secrets or load code are left out. Confinement exists only on macOS and is refused elsewhere, and commands do not run on Windows at all. A file with a second name outside the folder is read-only there. `git status` and `git diff` run on a private copy of the repository's settings, so nothing the project configures is started; they work in subfolders and in worktrees, not in submodules, nor with object alternates or reftable. These functions do not ask for approval themselves, and no command calls them yet.
- `src/capability`, requests to the internet (`egress`): HTTPS only, no credentials in the address, no internal or reserved address, every redirect checked before it is followed, and an API key sent only to the host it was meant for. A name is looked up once for the check and again for the connection, so a DNS answer that changes in between is not caught.
- `src/capability`, web search (`web_search`): one query to the service named in `.yana-ai/web-search.json`, used only after `yana-rt trust allow web-search`. Before a search it can say where the query goes and whether a key goes with it, so a person can decide; the search itself does not ask. Results are shortened, screened and labelled as data. The key is read from a `YANA_SEARCH_` variable and never shown. No command uses it yet.
- `src/capability`, the list of external MCP servers (`mcp_config`): `.yana-ai/mcp-servers.json`, used only after `yana-rt trust allow mcp-servers`. Stricter than the original in three ways: an unknown or repeated key is refused (a misspelt `allowed_tools` would be a limit that does not exist), a command given as a relative path such as `./server` is refused, and more variables that change how programs load code cannot be passed on. The client that starts these servers is not moved yet.
- `src/capability`, the list of language servers (`lsp_config`): `.yana-ai/lsp-servers.json`, the same rules as for MCP servers, used only after `yana-rt trust allow lsp-servers`. The client that starts them, and what a person is shown before that, are not moved yet.
- `src/capability`, what a person is shown before an external MCP program runs (`mcp_disclosure`): the full program path and arguments, the names of the variables it gets, the time limit and the tool. A tool outside `allowed_tools` is refused before anyone is asked. It starts nothing and asks nothing itself.
- `src/capability`, the harness check as an observation (`harness`): the result of `yana-guard harness audit` as JSON for a model, with every error and at most 100 warnings.
- `src/runtime`, first part, imported from the original repository at commit `ef588ab2`: the loop that runs one turn, the decision whether a tool call is allowed, needs a person or is refused, and the signed logs of decisions and runs. `yana-rt chat` starts turns; another program that uses it supplies its own list of capabilities. `yana-rt halt on --reason <text>` stops all of it in a project, also from an agent's command; `halt off` needs a person at a terminal. The lock is kept outside the project, and the lock file of the original inside the project counts too. `yana-rt level get` and `level set <1-5>` show and change how much may be done without asking; making it stricter is open to anyone, raising it needs a person at a terminal, and levels above 2 only record what they would have allowed. `yana-rt authority verify` checks both logs; `receipts` and `executions` list them. Stricter than the original: exit code 0 only when every record is signed and whole, so a log with unsigned records from before signing, or with an interrupted one, gives 2 and says which. Writing these logs needs Unix file locks, so it is refused on Windows. `pending` keeps a turn that waits for a person's answer longer than the program runs: outside the project, readable only by its owner, for at most 24 hours, answered once and used once. The original kept it in the project, where an agent could write the answer. No command uses it yet.
- `src/chat`, the connections to model providers, first part: what they share, and Anthropic. A key is never in an error or a debug output and no redirect is followed. A stream has a limit for silence, for its size, for one line and for its tool calls. An answer that ends before the provider says it is complete is an error, and a tool call is handed on only when it is whole. In the original a cut stream counted as a complete answer. Nothing calls these connections yet: the chat commands are not moved.
- `src/chat`, the providers that speak the OpenAI format (`openai_compat`): 30 built-in ones and an address a person enters. A built-in address is HTTPS or a server on this machine. An entered one is this machine or public HTTPS; the original accepted any, so a key could leave in the clear. A local server is contacted without the proxy from the environment, and a provider that needs no key is never given one. No real provider was called.
- `src/chat`, Google Gemini (`gemini`): text and images. An answer that a filter stopped is an error; in the original it counted as complete. A conversation that used tools is refused, because this connection cannot send those turns yet; the original sent them empty.
- `src/chat`, Ollama's own API (`ollama_native`): listing installed and loaded models, pulling and deleting one, always on this machine. A download counts as whole only when the server says so. Pulling and deleting ask nobody here; the caller must.
- `src/chat`, choosing a connection by the id or alias of a provider (`select_provider`), for `model::wiring` and the failover. Tested together with the real failover: a backup answers when the first provider fails before it says anything, and never continues half an answer.
- `src/capability/registry`, the list of what Yana can do: for each capability whether it only looks, its risk, whether a person must approve each call, and its arguments. Only what this version can run is listed. `browser.fetch` stays out: the outside browser makes requests that cannot be checked.
- `src/chat/tools`, what a chat offers to a model: the tools in their order, plan mode (only what the registry says changes nothing and needs no approval), the limit on tool rounds, and one reading of the arguments of `run_command`, `write_file`, `write_config` and `web_search`. A command the guard denies is never prepared.
- `src/chat/approval_preview`, what a person sees before approving a call: the arguments a command would really get, where a search goes, or the changed lines of a file. Unseen characters are spelled out, an added line is never hidden, and anything cut is marked.
- `src/chat/environment` and `src/chat/executor`, the runtime's side of a chat: which capability a tool is, whether work is stopped, and running the ten tools. A person's yes counts for one call of one turn, and only while the call would still do what they were shown; if the file or the search address changed since, it is refused.
- `src/chat/input`, the text a person is typing: several lines, any language, the cursor by character, word and line.
- `src/chat/history` and `src/chat/settings`, the conversations and preferences of a project, in the original's files. The files are private, limited in size, and no link is followed. A damaged line costs only itself, and a tool call that never got a result is completed, so that the conversation can go on.
- `src/chat/session`, one conversation for any client, without a screen of its own: it saves each message, runs the turn, and stops when a call needs a person's yes. A yes counts for exactly the call that was shown, once. When a provider fails or the person stops a turn, what was said and done until then is kept, and the conversation can go on.
- `yana-rt chat`, a conversation line by line. Without options it uses Ollama on this machine; `--provider`, `--model`, `--url`, `--resume` and `--plan` change that. A call that needs approval is shown and runs only after a typed `yes` at a real terminal, never inside an agent's command, and what was typed before the question does not count. A provider named in the project's settings is used only after a yes in the same run. Text of a model cannot steer the terminal. Ctrl-C stops the turn and keeps the conversation.

Looked at and left in the original repository on purpose: `init` (a second installer with its own settings template and bash hook), `compact` (needs the `capability` module), `bridge` (an experimental local socket hub), `config` and `session_context` (nothing here uses them yet), `provenance` (checks the original layout only) and `skill_quality` (needs data that only the original `eval judge` command writes).

CI runs format, clippy and the tests on Linux and macOS. Windows is not tested.

Tried in a real Claude Code session (version 2.1.346, 2026-12-14), with the project settings only (`claude -p ... --setting-sources project`) and a throwaway folder as the target:

- Without the hooks, asking Claude to run `rm -rf ./victim` deleted the folder.
- After `yana-guard install`, the same request was blocked with the guard's message and the folder was untouched.
- An allowed command (`echo`) ran, and the audit log got one entry that verified.

## Use it in a project

Build from source (`cargo build --release`), then, from your project folder:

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

## Audit log

`yana-guard audit-log` is a `PostToolUse` hook that appends each tool call to `.claude/state/audit-chain.log`. Every line carries the hash of the line before it, so editing or deleting any line breaks the chain. It never blocks a tool call. Secrets in the input are replaced by `[REDACTED]`.

`yana-guard audit-verify [--log FILE]` checks the chain: exit 0 intact, 1 broken (it names the first bad line), 2 log missing or unreadable.

The format is the one the original Yana AI shell hook wrote. A log written by either side verifies with the other.

## License

Apache License 2.0. See [LICENSE](LICENSE).
