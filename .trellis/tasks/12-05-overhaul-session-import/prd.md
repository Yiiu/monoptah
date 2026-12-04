# External sessions in global search

## Goal

Claude Code and Codex sessions the user started in a terminal, outside Monoptah, are findable
in global search (Ctrl+K) under "Started in a terminal". Enter imports one as an ordinary
Monoptah session and opens it; Ctrl+C copies the command to resume it in a terminal. External
files are never modified.

## Design source

Approved board `panel-import` in the Artideck artboard `native-ui`, page "6 右侧面板整合"
(`.artideck/artifacts/artboard/native-ui/pages/overhaul/panel.html`, state `import`) and its note
`n-panel-import` in `canvas.json`. Split out of `12-04-overhaul-panel` (its M5) by the user on
2026-12-05; requirements R5.1–R5.5 come from there. Parent: `12-04-session-overhaul`.

Code paths: `research/code-map.md`. Design: `design.md`. Steps: `implement.md`.

## Scope

- Claude Code sessions from every Claude config dir Monoptah knows (the default `~/.claude` and
  each account home Monoptah created).
- Codex sessions from the default Codex home and account homes (milestone M3).
- Listing, title/branch search, full-text search, import, resume command, running detection.

## Requirements

### R1 Group in global search (R5.1, board `panel-import`)

- R1.1 The search panel (and the search page) shows a section "Started in a terminal" directly
  after "Conversations" when the scope is All or Conversations.
- R1.2 It lists Claude Code sessions found in `<config dir>/projects/*/*.jsonl` of every known
  Claude home, and (M3) Codex threads, each with its provider tile, title and meta
  "`<branch> · <age>`" (branch omitted when unknown), as on the board.
- R1.3 Excluded: sessions whose id is already a Monoptah session's `provider_id` (archived ones
  included), side-question threads, Monoptah's own runs (Claude `entrypoint` other than `cli`;
  Codex sources other than the interactive CLI and IDE), Mono Codex homes, subagent files.
- R1.4 With an empty query the section is hidden (the panel's suggestions stay as they are).

### R2 Search and indexing (R5.2)

- R2.1 Title and branch are searchable as soon as the list is read (fuzzy, like conversation
  titles).
- R2.2 Message text is indexed in the background; the section heading shows
  "· indexing N / M" while it runs (board) and drops it when done.
- R2.3 A message match shows the row with the matching snippet highlighted (same snippet rules as
  "Messages").
- R2.4 Indexing is incremental (unchanged files are not read again), cancellable, and never
  blocks typing or the UI thread.

### R3 Running sessions (R5.3)

- R3.1 A session whose file changed in the last 60 s is labelled "Running in a terminal" in the
  running colour (board), and Enter does nothing for it except a tooltip/notice explaining why.
- R3.2 The check is repeated at the moment Enter is pressed.
- R3.3 Ctrl+C still copies its resume command.

### R4 Import and resume (R5.4)

- R4.1 Enter on a row imports the session: a new chat session in the session's own folder, with
  its title, its rows converted from the provider history, `provider_id` set, account set to the
  home it was found in, and `updated_at` = the last entry's time. Then it opens.
- R4.2 Afterwards it appears only under "Conversations" (R1.3 dedupe) and in the sidebar like any
  session. Sending a message resumes the same provider session.
- R4.3 Ctrl+C on a row copies the resume command (PowerShell on Windows, sh elsewhere, with the
  account's config dir when not the default) and shows the "Copied" notice. The footer shows
  "↵ Open in Monoptah" and "Ctrl+C Copy resume command" when such a row is active (board).
- R4.4 Import is all-or-nothing: on any failure no session is created and the error says what
  failed (unreadable file, folder no longer exists, conversion error).
- R4.5 Importing the same session twice is impossible (dedupe re-checked inside the import).

### R5 Read-only and privacy (R5.5)

- R5.1 External files and folders are only ever opened for reading. Nothing is written, moved,
  renamed, truncated or deleted there; no lock files are created.
- R5.2 The index lives in a disposable cache file beside the Monoptah database (user-only
  permissions on Unix), is rebuilt when its version changes, and holds only what search needs.
- R5.3 Nothing is sent over the network; Codex listing uses the local app-server only.

### R6 Conversion fidelity

- R6.1 User prompts, assistant text, thinking, tool calls with their results and failed state,
  compaction points and interrupts become the same row kinds a live session produces.
- R6.2 Harness-injected text (system reminders, command caveats, compact summaries, meta
  entries, task notifications) does not become user rows.
- R6.3 What is not converted (subagent inner steps, images, file-history snapshots) is listed in
  design §5; tools that ran a subagent keep their final report.

### R7 Platforms

- R7.1 Works on Windows (`C:\…` cwd values, `USERPROFILE`), macOS and Linux.
- R7.2 Tests are Linux-portable and use obviously fake fixture content.

## Acceptance Criteria

- [ ] AC1 With two fake Claude homes (default + one account) holding 3 terminal sessions, 1
      `sdk-cli` session and 1 already-imported id, the section lists exactly the 3 (core test).
- [ ] AC2 Typing part of a title or branch shows the session immediately; typing a word that
      only occurs in a message shows it after indexing, with the word highlighted (Native Dev).
- [ ] AC3 The heading shows "· indexing N / M" during indexing and not after (Native Dev).
- [ ] AC4 A file touched within 60 s shows "Running in a terminal" and Enter does not import it
      (core test for the rule; Native Dev for the label).
- [ ] AC5 Enter imports and opens; the imported transcript shows the fixture's prompts, answer
      text, a tool row with its output, a failed tool, a thinking row and a compaction milestone,
      and no system-reminder text (core converter test + Native Dev).
- [ ] AC6 After import the row moves to "Conversations"; a second Enter on a stale list does not
      create a duplicate (core test).
- [ ] AC7 Sending a message in the imported session resumes the same Claude session id (the
      jsonl gains entries; Native Dev, manual).
- [ ] AC8 Ctrl+C copies the exact command `resume_command` builds, quoting a path with spaces
      (core test on both shells, from `overhaul-features` M2 or this task).
- [ ] AC9 After a scan and an import, the external files' bytes and mtimes are unchanged (core
      test hashes the fixture tree before and after).
- [ ] AC10 Indexing 1,000 fixture files of ~200 KB finishes in the background while typing stays
      responsive; listing an unchanged tree a second time reads no file bodies (core test counts
      reads).
- [ ] AC11 (M3) Codex threads from a recorded `thread/list` response appear with tile and title;
      Enter imports a recorded `thread/read` history.
- [ ] AC12 fmt, clippy `-D warnings` and the listed tests pass; CI green.

## Decisions (user, 2026-12-05)

- This is its own child task, split from `overhaul-panel` M5.

## Open questions (recommended default in bold; the design implements the default)

1. Which Claude sessions count as "started in a terminal"? **`entrypoint == "cli"`, plus files
   with no `entrypoint` field (older CLI versions); `sdk-*` and `monocode` are hidden.**
2. Codex sources shown: **interactive CLI and IDE (`cli`, `vscode`); `exec` and app-server
   threads hidden.**
3. Turns made in the terminal after an import: **not merged back; the imported session shows
   what existed at import time plus what is done in Monoptah. A later "Refresh from terminal"
   is a follow-up.**
4. Session whose folder no longer exists: **import refused with "The folder <cwd> no longer
   exists"; Ctrl+C still works.**
5. Files over 50 MB: **listed (title from the head) but not full-text indexed; import still
   works.**
6. Sessions older than a cutoff: **no cutoff; the list is ordered by last activity and capped at
   the search panel's per-section limit.**

## Out of scope

- Writing to or cleaning up external sessions; moving them into Monoptah's own storage.
- Merging terminal turns into an already-imported session (open question 3).
- Other providers (OpenCode, Pi, Devin, Gemini).
- The Tauri app.
