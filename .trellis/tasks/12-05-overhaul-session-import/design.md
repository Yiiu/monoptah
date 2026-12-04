# Design: External sessions in global search

Requirements: `prd.md`. File:line anchors: `research/code-map.md`. Board: `panel-import`.

## 1. Boundaries

| Layer | New / changed |
|---|---|
| core `external_sessions/` (new module) | homes, scanner, header reader, running rule, dedupe, Claude converter, Codex lister/converter, index cache, import |
| core `provider` | `pub(crate)` replay helpers that feed recorded frames through `Protocol::frame` (the decoder stays private) |
| core `search.rs` | `Target::External(ExternalRef)`, its group, title/branch hits |
| core `store.rs` | `provider_ids()` for dedupe; import through existing `create` + `write_rows` + `provider_id` + `title` in one transaction |
| core `provider_cleanup.rs` | expose `provider_homes` / `mono_codex_homes` as `pub(crate)` (no behaviour change) |
| GPUI `search.rs` | section, progress heading, running label, footer hints, Enter/Ctrl+C handling |
| GPUI `shell/search.rs` / shell | open the imported session; "Copied" notice |

Everything that reads files or parses lives in core (`.trellis/spec/native/directory-structure.md`,
"Core vs GPUI"). GPUI only renders hits and dispatches.

## 2. Discovery

### 2.1 Homes

`external_sessions::homes(data_dir) -> Vec<Home { kind, path, account: Option<String> }>`:
`provider_homes(data_dir, Kind::Claude)` and `(…, Kind::Codex)` (`provider_cleanup.rs:305`),
which already returns the default home plus every Monoptah account home. Mono Codex homes are not
included (they are Monoptah's own chats). A home that does not exist is skipped silently.

### 2.2 Claude files

For each Claude home: `read_dir(home/projects)` → each real directory (not symlinks:
`DirEntry::file_type`) → each `*.jsonl` file directly inside it. Never descend further (that is
where `<id>/subagents/*.jsonl` live). The file stem must be a UUID (`provider_cleanup::is_uuid`).

Per file, `stat` first: `(path, len, mtime)` is the fingerprint. If the cache (§6) has the same
fingerprint, reuse its header; otherwise read the header (§2.3).

### 2.3 Header (bounded reads)

Read at most the first 64 KB and the last 64 KB of the file (two `seek` + `read`, never the whole
file). Parse whole lines only (drop the partial first/last line of each window). From the head:
first entry carrying `cwd`, `gitBranch`, `entrypoint`, `version`; the first real user prompt
(§5 rules) as a fallback title; first `timestamp`. From the tail: the last `timestamp`, the
latest `custom-title` entry (`customTitle`) and the latest `summary` entry (`summary`).
Title order: custom title → summary → first prompt (first line, 80 chars) → "Untitled session".

`ExternalSession { kind: Claude, id, path, home, account, cwd, branch, title, entrypoint,
started_at, updated_at (last timestamp, else mtime), len, mtime }`.

Filter (open question 1): keep `entrypoint == "cli"` or absent; drop `sdk-cli`, `sdk-ts`,
`sdk-py`, `monocode` and any other value. Drop files whose head has no user prompt at all.

### 2.4 Dedupe

`Store::provider_ids() -> HashSet<(String provider, String id)>`: every session row's
`(provider, provider_id)` (archived included, `store.rs:627` query without the archive filter)
plus side-thread ids (`store/side_threads.rs`). Drop matching external sessions. Recomputed on
every search open (cheap) and re-checked inside the import transaction (R4.5).

### 2.5 Running rule

`fn running(mtime, now) -> bool { now - mtime < 60_000 }` (pure, tested). Evaluated when hits are
built and again on Enter. On Windows reading a file another process appends to is fine
(`File::open` shares read/write).

### 2.6 Codex (M3)

Spawn `codex app-server` once per Codex home per search session (copy the one-shot pattern of
`provider/rewind.rs:58-108`: `apply_gui_env`, `launch_args::apply_env`, account env,
`process::isolate`, `Rpc`), `initialize`, then `thread/list` paginated (`limit 200`,
`cursor`) with source filter = CLI + IDE (open question 2). Map each item to
`ExternalSession { kind: Codex, id, cwd, branch (gitInfo.branch), title (name, else preview),
updated_at }`; running = the thread's status is active or its rollout file mtime < 60 s.
Step 0 of M3 records real `thread/list` and `thread/read` responses as fixtures and fixes the
exact field names before coding (the app-server schema is not used elsewhere in the code yet).
The process is killed when the search closes or after 30 s idle.

## 3. Search integration

### 3.1 Target and hits

`search::Target::External(ExternalRef { kind: Kind, id: String })`. `Hit::group` gets a slot
between `Conversation` (0) and `Message` (1), so the section sits right after Conversations
(R1.1). Hit `meta` = "`<branch> · <age>`", `provider` = kind id, `highlights` from `fuzzy` on
title and branch (`search.rs:143`), or from `snippet`/`literal_ranges` for a message match.
The hit carries `running: bool` and the progress counters live on the view, not the hit.

### 3.2 GPUI (`monocode-gpui/src/search.rs`)

- `Sources` gains nothing heavy: the view asks core for the external list on open (background),
  keeps `Vec<ExternalSession>` and builds title/branch hits on each keystroke (in-memory fuzzy,
  same as `titles`).
- Full-text hits come from the external index (§6) in the same background job as saved-session
  search (`start`, `:302-345`), behind the same cancel flag.
- `section()` (`:506`): `Target::External(_) => "Started in a terminal"`. While indexing, the
  heading appends `· indexing N / M` in the meta colour (board).
- Running rows: the existing conversation row plus a trailing label "Running in a terminal",
  11 px, `running` token colour (board `.pn-run-label`); Enter on it shows a tooltip-style notice
  "This session is open in a terminal. Close it there first, or copy the resume command." and does
  nothing else.
- Footer (`:1231-1233`): when the active hit is external, "↵ Open in Monoptah" replaces "↵ Open"
  and "Ctrl+C Copy resume command" is added (board). Use `secondary-c` in the keymap so macOS
  shows ⌘C; the action is bound in the search view's key context only, so normal copy elsewhere
  is untouched.
- Enter → `Event::Open(Target::External(r), query)`; the shell runs the import on a background
  task, shows the existing busy state on the row, then opens `Target::Conversation(new_id)`.

## 4. Import

`external_sessions::import(store, ext, home) -> Result<i64, String>` (core, worker thread):

1. Re-stat the file; refuse if `running` (R3.2) or the file vanished.
2. Refuse if `cwd` is not an existing directory (open question 4).
3. Convert (§5) the whole file, streaming line by line; this is the only full read.
4. In one store transaction: re-check dedupe (R4.5); `create(provider, cwd)`; `title`;
   `write_rows(id, 0, rows)`; `provider_id(id, external id)`; set `updated_at` to the last
   entry time; when the home is an account home, save agent settings with that account so a
   resume uses the same `CLAUDE_CONFIG_DIR` (`store.rs:547` `save_agent_settings`).
   Any error rolls back; nothing is created (R4.4). The shared-database path (`store.shared`)
   must take the same route as `local_create_as` does (`store.rs:781`).
5. Return the id; GPUI opens it. A later send resumes with `--resume <id>` (Claude) / thread
   resume (Codex) because `provider_id` is set; the existing launch path needs no change.

## 5. Converter (Claude jsonl → `Transcript`)

New `pub(crate) fn provider::replay::claude_rows(lines) -> Result<Transcript, String>` inside the
provider module, so it can drive `Protocol::frame` (`provider.rs:506`). It keeps the same
row-building rules as the live reducer (`monocode-gpui/src/runtime.rs:1257-1310`), reimplemented
as a small core `RowBuilder` (begin assistant / append text / reasoning / tool by id → row index).
A parity test feeds the same recorded stream-json frames through `RowBuilder` and asserts the rows
match a stored expectation, so a later move of the GPUI reducer onto `RowBuilder` is safe
(follow-up, not this task).

Entry mapping (skip entries with `isSidechain: true` in the main file; skip anything whose
`parentUuid` chain is a sidechain):

| Entry | Becomes |
|---|---|
| `type:user`, `message.content` string, not `isMeta`, not `isCompactSummary`, not a harness text | `user` row, `first`, `sent_at` = `timestamp` |
| `type:user` with content array: `text` blocks | `user` row (joined); `image` blocks → `[image]` placeholder line |
| `type:user` with `tool_result` blocks | fed to `Protocol::frame` as a `user` frame → tool output/state on the known tool row |
| `type:assistant` | `thinking` blocks → `reasoning` rows (the decoder only streams thinking deltas, `provider.rs:1105`); then the entry is fed to `Protocol::frame` as an `assistant` frame → tool rows and text |
| `type:assistant` with `isApiErrorMessage` or synthetic API errors | `interjection` row (custom type `error`, severity `concern`) |
| `type:system`, `subtype:compact_boundary` | completed `contextCompaction` tool row (`tool.rs:46`), like a live compaction milestone |
| user text `[Request interrupted by user]` / `[Request interrupted by user for tool use]` | `interjection` row "Interrupted" (custom) |
| user text that is a slash command (`<command-name>…</command-name>` + `<command-args>`) | `user` row `/<name> <args>` |
| `<local-command-stdout>` / `<local-command-caveat>` / `<system-reminder>` / `<task-notification>` / `<user-prompt-submit-hook>` texts, `isCompactSummary`, `isMeta` | dropped |
| `summary`, `custom-title`, `file-history-snapshot`, `queue-operation`, `attachment`, `progress`, unknown types | dropped (title uses the first two) |

Subagent inner steps live in separate files and are not imported; the Agent tool row keeps the
final report from its `tool_result`. Tools left running at the end of the file are closed as
`Cancelled` (same as `Row::cancel_running_tool`, `transcript.rs:60`). Every tool row's output is
bounded with `ToolCall::bound_output`, as live rows are.

Codex (M3): `thread/read` (with turns) → per turn: `userMessage` items → `user` rows with the
turn's start time; every other item is fed as an `item/completed` frame through
`Protocol::frame` (`provider.rs:939-965`). Step 0 confirms the decoder accepts replayed items
without a live turn id (`codex_reply_candidate`, `provider.rs:516`); if it filters them, the
replay sets the expected turn id first.

## 6. Index cache

A second disposable cache file beside the database, `path_for(database)` with an
`external` suffix, built on the same code as `search/index.rs` (open with corrupt-rebuild,
`user_version` stamp, WAL, `progress_handler` cancel, FTS5 `rows_fts`). Separate file because the
native index's `retain` would delete foreign keys. Schema additions: `files(path PRIMARY KEY,
kind, home, session_id, fingerprint, header_json)`; messages keyed by `ext:<kind>:<id>`.

Indexer (one background task owned by the search view, cancelled when the panel closes or the
query changes scope):

1. List (§2) → diff fingerprints with `files`. Unchanged: no read. Removed files: delete.
2. For changed files, in order of `updated_at` desc: stream the file, extract searchable text per
   message with the converter's rules (user and assistant text only, `searchable_text`
   `search.rs:297` caps), `replace` its messages. Files over 50 MB: header only (open question 5).
3. Publish progress `(done, total)` to the view every 25 files or 200 ms.
4. Check the cancel flag between files and inside long files every 1,000 lines.

Budget (fixture: 1,000 files × 200 KB): first index ≤ 60 s on this machine without blocking the UI
thread; re-open with nothing changed ≤ 300 ms (stat only). The listing alone (two 64 KB reads per
new file) ≤ 2 s for 1,000 new files.

## 7. Resume command (Ctrl+C)

Reuse `resume_command(ResumeInput)` from `12-04-overhaul-features` M2. `ResumeInput { kind,
provider_id: ext.id, cwd: ext.cwd, binary: the app's launch command for the kind, account_env:
Some(("CLAUDE_CONFIG_DIR", home)) for an account home, None for the default home, windows }`.
If M2 has not merged when this task starts, build `resume_command.rs` here exactly as that design
specifies (one shared module); the second task to land rebases.

## 8. Privacy and safety

- Only the homes Monoptah already manages are read; no arbitrary folder scan.
- Files are opened with `File::open` (read-only). No `OpenOptions::write`, rename, remove or
  lock on any external path; a core test hashes the fixture tree before and after (AC9).
- The cache file holds titles, cwd, branch and message text of the user's own sessions, on the
  same disk, with `0o600` on Unix (as `search/index.rs:112`). It is deleted and rebuilt freely.
- No network. Codex listing uses the local app-server process.

## 9. Compatibility

- Imported sessions are ordinary rows; older Native builds and the Tauri app open them.
- `Target::External` is new in core; every `match` on `Target` must handle it (compiler-checked).
- Cache files are disposable; a version bump rebuilds them.

## 10. Risks

- Claude jsonl is an internal format. Unknown entry types are dropped, never fatal; a malformed
  line is skipped and counted (shown in the import error only if nothing was converted).
- Large trees: bounded header reads and fingerprints keep listing cheap; full text is background.
- Two writers: the 60 s rule is a heuristic. A session idle longer in an open terminal can still
  be imported; the next send in Monoptah would then append to the same file. Documented in the
  notice text and the PR.
- Codex app-server schema: verified in M3 step 0 against recorded responses.

## 11. Rollback

Revert the PR. Imported sessions stay as normal sessions; cache files are ignored and can be
deleted.
