# Implement: External sessions in global search

Ordered steps. Requirements: `prd.md`; design and anchors: `design.md`; code paths:
`research/code-map.md`. Read `.trellis/spec/core/index.md`, `.trellis/spec/native/index.md`
and the files in `implement.jsonl` first.

Three milestones, one PR each, in this order. Each starts from a fresh `origin/main` worktree.

| Milestone | PR title | Boards / requirements |
|---|---|---|
| M1 | `feat(native): find and open Claude sessions started in a terminal` | panel-import: section, title/branch search, running label, Enter import, Ctrl+C (R1, R2.1, R3, R4, R5, R6, R7) |
| M2 | `feat(native): search message text of terminal sessions` | panel-import: "· indexing N / M", snippet hits (R2.2–R2.4) |
| M3 | `feat(native): include Codex terminal sessions in search` | Codex rows and import (R1.2, AC11) |

**Dependency.** Ctrl+C uses `resume_command` from `12-04-overhaul-features` M2. If that has not
merged when M1 starts, build `monocode-core/src/resume_command.rs` here exactly as that design's
"M2 Copy resume command" specifies; whichever lands second rebases. No other overhaul child is
needed.

**Test discipline (CLAUDE.md "Developing the native app").** Make all edits of a milestone
first, then run fmt, clippy and only the related tests once. Fix and re-run only what failed.

## M1 · Claude sessions: list, title search, import, resume command

### A. Confirm the format (no code yet)

1. On this machine, list a few real files under `%USERPROFILE%\.claude\projects\*\*.jsonl`
   (read only). Confirm: `cwd`, `gitBranch`, `entrypoint` (`cli` for a terminal session,
   `sdk-cli` for a Monoptah chat), `timestamp`, `isSidechain`, `isMeta`, `isCompactSummary`,
   `summary` / `custom-title` entry shapes, `compact_boundary`. Write the findings (field names
   only, no real content) to `research/jsonl-format.md`. If a field differs from design §2.3/§5,
   follow the file and note it in the PR.
2. Write fixtures under `crates/monocode-core/tests/fixtures/external_sessions/` (or the module's
   `testdata/`, matching `.trellis/spec/core/testing.md`): a fake Claude home with
   `projects/C--fake-repo/<uuid>.jsonl` sessions covering every row of the design §5 table, one
   `sdk-cli` session, one session whose id is "already imported", one `<uuid>/subagents/…` file
   that must be ignored. Content is obviously fake ("Rename the widget", `fake-repo`). Windows
   and POSIX `cwd` values both appear.

### B. Core

3. `provider_cleanup.rs`: make `provider_homes` and `ProviderHome` `pub(crate)` (no behaviour
   change).
4. New module `monocode-core/src/external_sessions/` (`mod.rs`, `claude.rs`, `index.rs` later in
   M2, `codex.rs` in M3), registered in `lib.rs`:
   - `homes(data_dir)` (design §2.1);
   - `scan_claude(home) -> Vec<ExternalSession>` with bounded head/tail reads and the filter
     (§2.2–§2.3); an in-process fingerprint cache keyed by path so a second scan reads no bodies;
   - `running(mtime_ms, now_ms)` (§2.5);
   - `list(data_dir, store) -> Vec<ExternalSession>` applying dedupe (§2.4).
5. `store.rs`: `provider_ids()` (sessions incl. archived + side threads) (§2.4).
6. `provider/replay.rs` (new, `pub(crate)`): `RowBuilder` and `claude_rows(lines)` driving
   `Protocol::frame` (§5). Register in `provider.rs` `mod` list.
7. `external_sessions::import(store, data_dir, ext) -> Result<i64, String>` (§4), one
   transaction, account settings for account homes.
8. `search.rs`: `Target::External(ExternalRef)`, `Hit::group` slot after Conversation,
   `external_titles(list, query) -> Vec<Hit>` (fuzzy on title and branch, meta
   "branch · age", `running` flag). Fix every `match` on `Target` the compiler reports.
9. `resume_command.rs` if not yet on main (see Dependency).

Core tests (names are the contract):

- `external_sessions::claude::tests::scan_lists_terminal_sessions_only` (AC1)
- `…::scan_skips_subagent_files_and_non_uuid_names`
- `…::title_prefers_custom_title_then_summary_then_first_prompt`
- `…::header_reads_are_bounded` (a 5 MB fixture: at most 128 KB read)
- `…::second_scan_reads_no_bodies` (AC10, counts reads through a test hook)
- `external_sessions::tests::running_rule_is_sixty_seconds` (AC4)
- `external_sessions::tests::dedupe_drops_imported_and_side_threads`
- `external_sessions::tests::import_creates_one_session_with_rows_and_provider_id` (AC5)
- `external_sessions::tests::import_refuses_running_missing_folder_and_duplicates` (AC6, R4.4)
- `external_sessions::tests::scan_and_import_never_change_external_files` (AC9: hash tree
  before/after)
- `provider::replay::tests::claude_rows_match_design_table` (every §5 row)
- `provider::replay::tests::row_builder_matches_live_reducer_rows` (parity with recorded
  stream-json frames)
- `search::tests::external_section_follows_conversations`
- `resume_command::tests::*` (if built here; AC8)

### C. GPUI

10. `monocode-gpui/src/search.rs`:
    - load the external list on open in the background (`cx.background_executor()`), keep it on
      the view, build `external_titles` hits per keystroke;
    - `section()`: `Target::External(_) => "Started in a terminal"`;
    - running label on the row (11 px, `running` token, `.trellis/spec/native/component-guidelines.md`
      theme rules);
    - footer hints "↵ Open in Monoptah" + "Ctrl+C Copy resume command" when the active hit is
      external (`keycap`, existing `hint`);
    - a `CopyResumeCommand` action bound to `secondary-c` in the search view's key context;
    - Enter on an external hit emits `Event::Open(Target::External(..), query)`; on a running
      hit it shows the notice and stops.
11. `monocode-gpui/src/shell/search.rs` (and the shell's `Event::Open` handler): run
    `external_sessions::import` on a background task, show the row busy, then open the new
    session as `Target::Conversation(id)`; on error show the error notice (existing toast path).
12. Copy: write to the clipboard and show the existing "Copied" notice.

GPUI tests (Linux-portable, `secondary-` keys):

- `search::tests::terminal_section_lists_external_hits_after_conversations`
- `search::tests::running_external_hit_does_not_open`
- `search::tests::copy_resume_command_on_external_hit` (asserts clipboard text)
- `search::tests::enter_imports_then_opens_conversation` (fake store + fixture home)

## M2 · Full-text index

13. `external_sessions/index.rs`: second cache file via `search::index` code (design §6):
    refactor `Index::open_at` to take a path (keep `open(database)` for the native index) and add
    `Index::open_external(database)`; `files` table; fingerprints; streaming extraction with the
    converter's text rules; progress `(done, total)`; cancel checks; 50 MB rule.
14. Search: query the external FTS in the same background job as saved sessions; message hits
    use `snippet` / `literal_ranges` highlights; the heading shows "· indexing N / M" while
    running.

Tests:

- `external_sessions::index::tests::indexes_only_changed_files`
- `…::removed_files_leave_the_index`
- `…::cancel_stops_between_files`
- `…::large_files_are_header_only`
- `…::thousand_files_index_in_background` (AC10; `#[ignore = "perf, run by hand"]` if it
  exceeds CI time, with the measured number in the PR)
- GPUI `search::tests::indexing_progress_in_heading`, `…::message_hit_highlights_snippet`

## M3 · Codex

15. Step 0: with a throwaway Codex home, run `codex app-server`, record `thread/list` and
    `thread/read` (with turns) responses as fixtures (fake content), and settle the field names
    in `research/codex-app-server.md`.
16. `external_sessions/codex.rs`: one-shot app-server per home (pattern `provider/rewind.rs:58-108`),
    paginated `thread/list`, source filter, mapping to `ExternalSession`; idle kill after 30 s.
17. `provider/replay.rs`: `codex_rows(turns)` feeding `item/completed` frames; handle the turn-id
    guard (design §5, Codex).
18. Import and Ctrl+C reuse M1 paths with `Kind::Codex`.

Tests: `external_sessions::codex::tests::lists_recorded_threads`,
`…::filters_exec_and_app_server_sources`, `provider::replay::tests::codex_rows_from_recorded_turns`,
`external_sessions::tests::imports_codex_thread` (AC11).

## D. One-pass validation (this Windows machine, every milestone)

Run from the milestone's worktree. The memory note `windows-build-env` applies: no nextest; use
toolchain 1.98.1 for GPUI; reuse the main checkout's target dir instead of copying it.

```bash
export RUSTUP_TOOLCHAIN=1.98.1
export CARGO_TARGET_DIR=C:/dev/monoptah/crates/monocode-gpui/target
M=crates/monocode-gpui/Cargo.toml
cargo fmt --manifest-path $M --all
cargo clippy --locked --manifest-path $M -p monocode-core -p monocode-gpui --all-targets --profile native-dev -- -D warnings
cargo test --locked --manifest-path $M -p monocode-core --profile native-dev --lib -- external_sessions:: provider::replay search:: resume_command
cargo test --locked --manifest-path $M -p monocode-gpui --profile native-dev -- search:: --test-threads=1
```

Read each exit status directly (never through a pipe). Fix and re-run only what failed. CI runs
the full suites on Linux and Windows for the PR.

## E. Verify against the board (Native Dev)

19. `npm run native:dev -- --detach` (isolated data). In a terminal, start `claude` in a
    throwaway folder, send two prompts that run a tool, then exit. Do the same with a second
    session and leave it running.
20. Ctrl+K, type part of the first session's title: "Started in a terminal" lists it after
    Conversations with tile, title and "branch · age" (board `panel-import`). The running one
    shows "Running in a terminal" and Enter does nothing but the notice.
21. (M2) Type a word only in a message: the heading shows "· indexing N / M", then the hit with
    the word highlighted.
22. Ctrl+C on a row: the clipboard holds the resume command; paste it into PowerShell and it
    resumes the session.
23. Enter on the finished session: it opens with the prompts, answer, tool rows; send a message;
    the terminal session's jsonl gains entries (same id). Reopen Ctrl+K: it is under
    Conversations now.
24. Check the external folder is unchanged except for the Claude-written entries from step 23.
25. Capture screenshots per state for the PR (throwaway content only), next to the board render
    (`.artideck/artifacts/artboard/native-ui/tools/preview.sh overhaul/panel.html "state=import" 960 auto`).

## F. Land (each milestone)

26. PR with the title above, body per `.github/pull_request_template.md`, the checklist mapping
    each requirement and AC to `file:line` and test (CLAUDE.md "Review once per request").
    Squash-merge after review.
27. After M1: update `.trellis/spec/core/` (new `external_sessions` module, the read-only rule)
    via `trellis-update-spec`. After M3: archive this task.

## Rollback points

- Each milestone is a separate PR; reverting it removes the section. Imported sessions remain
  as normal sessions. Cache files are disposable.
