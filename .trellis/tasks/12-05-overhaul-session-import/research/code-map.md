# Code map: external sessions in global search

Read on branch `chore/overhaul-decisions` (main `b0f651fe`). Paths are under `crates/` unless
stated. Line numbers drift; search for the quoted names.

## Where Claude and Codex keep sessions

| What | Where | Notes |
|---|---|---|
| Claude config dir per account | `monocode-core/src/accounts.rs:114` (`Kind::Claude => ("CLAUDE_CONFIG_DIR", ".claude")`), `:144`, `:180` | Default home is `~/.claude`; Monoptah-created accounts live under `<data dir>/provider-accounts/<provider>/<account>/`. |
| Every home for a provider (default + account homes) | `monocode-core/src/provider_cleanup.rs:305` `provider_homes(data_dir, kind)`, `:319` `account_homes` | Private today. Reuse by moving to `pub(crate)` (or a small `provider_homes.rs`). Mono Codex homes: `:232` `mono_codex_homes` (must be EXCLUDED: those are Monoptah's own Mono chats). |
| Claude project folder name | `monocode-core/src/cloud_sessions/convert.rs:263` `claude_project_dir_name(cwd)` | Lossy (every non-alphanumeric → `-`), and folders over 200 chars are hashed (`:270` `CLAUDE_NAME_LIMIT`). Never decode a folder name back to a cwd: read `cwd` from the jsonl entries instead. |
| Default Claude dir | `cloud_sessions/convert.rs:273` `default_claude_dir()` | `CLAUDE_CONFIG_DIR`, else `HOME`/`USERPROFILE` + `.claude`. |
| Locating one session file | `monocode-core/src/context/restore.rs:60-100` `transcript_file` | `projects/<encoded cwd>/<id>.jsonl`, falling back to a scan of every project folder; refuses ambiguity. Shows the read-only open pattern. |
| Claude per-session artifacts | `provider_cleanup.rs:343-380` `clean_claude_home` | `projects/*/<id>.jsonl`, `projects/*/<id>/` (subagent files), `file-history/<id>`, `session-env/<id>`, `tasks/<id>`. Only the top-level `projects/*/*.jsonl` are sessions. |
| Codex homes, rollouts, state DB | `provider_cleanup.rs:383-510` (`sessions/`, `archived_sessions/`, `collect_rollouts` `rollout-*.jsonl[.zst]`), `accounts/transfer/codex.rs:72` `state_db(home)` (`state_<n>.sqlite`, table `threads`) | Codex's own format and schema are versioned; prefer its app-server API (below). |
| Codex one-shot app-server RPC | `monocode-core/src/provider/rewind.rs:58-108` (spawn `codex app-server`, `Rpc { wire, serial }`, `initialize`, `thread/resume`, `thread/turns/list`) | Pattern to copy for `thread/list` / `thread/read`. Env: `apply_gui_env`, `launch_args::apply_env`, `account.apply`, `process::isolate`. |

## Claude entrypoints (filtering out Monoptah's own runs)

- `monocode-core/src/accounts.rs:35-43`, `:174`, `:198`: Monoptah-spawned Claude runs report
  `entrypoint` `sdk-cli` by default, or `monocode` when "Identify as Monoptah to Claude" is on.
  An interactive terminal session reports `cli`. Background jobs (titles, commit messages) also
  run through Claude and leave jsonl files. Filter on the entry's `entrypoint` field.

## The store

| What | Where |
|---|---|
| `Session` (incl. `provider_id`, `surface`) | `monocode-core/src/store.rs:99-114` |
| Create a chat session | `store.rs:772-830` `local_create_as` (title "New … session"), public `create` (`store/remote.rs:639`) / `create_with_surface` (`store.rs:839`) |
| Bind the provider id | `store.rs:1701` `provider_id(id, provider_id)` |
| Title | `store.rs:1786` `title(id, title)` |
| Write rows | `store.rs:1188` `write_rows(session, start, rows)` |
| Session list query (dedupe source) | `store.rs:627` (`SELECT id,title,provider,cwd,provider_id,…`) |
| Terminal sessions already bound to an id | `store.rs:885` `set_terminal_conversation` |
| Side questions (their own provider threads) | `store/side_threads.rs` |
| Precedent: one-time import of another format into `Transcript` + sessions | `store/monocode_import.rs:46` `import_monocode`, `:67` `import_sessions`, `:192` the INSERT with `provider_id`, `:258-330` `transcript(blocks)` (role mapping, tool rows as `ToolCall` JSON, `sent_at` kept from the source) |
| Row and transcript types | `monocode-core/src/transcript.rs:47` `Row { role, text, first, sent_at }`, `:166` `Transcript`, `begin`/`append` |
| Compaction milestone row | `monocode-core/src/tool.rs:46` `ToolCall::is_compaction` (`name == "contextCompaction"`) |

## Decoding Claude and Codex messages (reuse for the converter)

| What | Where |
|---|---|
| Event enum | `monocode-core/src/provider.rs:105-152` |
| Claude `assistant` frame → `Event::Tool` for `tool_use`, `Event::Text` via `self.text(…)`, synthetic goal notices | `provider.rs:1122-1159` |
| Claude `user` frame → tool results onto known tools (`Event::Tool` with output/state) | `provider.rs:1160-1196` |
| Claude thinking only arrives as stream deltas (not in `assistant` frames) | `provider.rs:1105-1110` |
| `compact_boundary` only resets usage, emits no row | `provider.rs:469-473` |
| Failed hooks → interjection | `provider.rs:1277-1303` |
| Codex `item/completed` → text / tools | `provider.rs:939-965`, `:1528` (tool item types), `:645-647` (userMessage items) |
| Frame entry point (private) | `provider.rs:506` `Protocol::frame`; test constructor `provider.rs:2689` `protocol(kind)` |
| Event → rows reducer (GPUI, not reusable from core) | `monocode-gpui/src/runtime.rs:1257-1310` (`BeginAssistant`, `Text`, `Reasoning`, `Tool` with `tool_rows` id → row index) |

## Search

| What | Where |
|---|---|
| Core hits, targets, groups | `monocode-core/src/search.rs:13-70` (`Scope`, `Target`, `Hit`, `Hit::group`), `:181` `titles`, `:143` `fuzzy`, `:271` `snippet`, `:297` `searchable_text`, `:375` `messages` |
| Disposable FTS cache beside the DB | `monocode-core/src/search/index.rs` (`path_for` `:58`, `open`/`open_at` `:92-131` with corrupt-rebuild and `progress_handler` cancel, `Doc { fingerprint, capped }` `:43`, `replace` `:209`, `retain` `:244`, `candidates` FTS5 `:271`) |
| Saved-session search | `monocode-core/src/store.rs:927` `search_sessions` |
| GPUI search view | `monocode-gpui/src/search.rs`: `Event::Open(Target, String)` `:27`, `Sources` `:32`, `start` `:302-345` (background work + cancel flag), `section()` headings `:506-517`, footer hints `:1231-1233`, `keycap` `:518` |
| Shell host of the panel | `monocode-gpui/src/shell/search.rs:20` `search_modal` (Ctrl+K panel, 680 wide) |

## Resume command (dependency)

`12-04-overhaul-features` design "M2 Copy resume command": new
`monocode-core/src/resume_command.rs` with `ResumeInput { kind, provider_id, cwd, binary,
account_env, windows }` and `resume_command(input) -> Option<String>` (PowerShell on Windows,
sh elsewhere; carries `CLAUDE_CONFIG_DIR` for account homes). This task's Ctrl+C reuses it.

## No existing importer

Nothing converts a Claude jsonl or Codex thread history into Monoptah rows today: cloud
conversion fills rows from the Host transcript (`cloud_sessions/convert.rs:1-25`, step 5), and
terminal (TUI) sessions store no rows (`overhaul-features` design, "TUI → Chat").
