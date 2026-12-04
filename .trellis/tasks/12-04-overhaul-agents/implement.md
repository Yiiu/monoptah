# Implement: subagent rows (overhaul page 4)

Read first: `prd.md`, `design.md`, `research/code-paths.md`, then the specs in
`implement.jsonl`. Follow CLAUDE.md "Developing the native app": make all edits, then run fmt,
clippy and the related tests **once**; fix and rerun only what failed.

## 0. Setup

1. Branch `feat/overhaul-agents` from `origin/main` in a new worktree
   (`git worktree add .worktrees/overhaul-agents -b feat/overhaul-agents origin/main`).
2. Windows machine (see "Validation" below): do not copy the 85 GB target; point
   `CARGO_TARGET_DIR` at the main checkout's `crates/monocode-gpui/target` and build with
   `RUSTUP_TOOLCHAIN=1.98.1` (the default stable is too old for vendored gpui).

## 1. Core data (`crates/monocode-core/src/tool/tasks.rs`)

1. Add `started_at`, `ended_at`, `duration_ms` to `AgentRun` (design §2), all
   `#[serde(default, skip_serializing_if = "Option::is_none")]`.
2. Add `mark_started`, `mark_ended`, `elapsed_ms`, `current_step`, `step_counts`; make
   `status_line` use `step_counts` (output unchanged).
3. Add `ToolCall::agent_report_preview` and `AgentSummary` + `ToolCall::agent_summary`
   (design §5). Export `AgentSummary` next to `AgentRun`.
   Include `parent_tool_id` (design §5.1): set it in `agent_runs()` when walking nested
   `Panel::Agent` steps; test one nested run.

## 2. Core stamping

4. `crates/monocode-core/src/provider.rs:1127-1135`: after `refresh_agent_input()`, if the call
   has an Agent panel, `mark_started(now_ms())`.
5. `crates/monocode-core/src/provider.rs:1170-1190` (`tool_result`): `mark_ended` on the call's run.
6. `crates/monocode-core/src/provider/tasks.rs`:
   - `agent_step` (`:43-58`): `mark_started` before `upsert`.
   - task frames (`:520-563`): `mark_started` on `task_started` / running `task_updated`;
     on terminal frames `mark_ended`, and read `value["usage"]["duration_ms"]` into `duration_ms`.
   - Codex child path (`codex_child`, around `:179`): `mark_started` on spawn, `mark_ended` when
     the child's state leaves `Running`.

## 3. GPUI

7. Shared clock: move `elapsed` from `crates/monocode-gpui/src/conversation/background_tasks.rs:220`
   into a small shared module (e.g. `crates/monocode-gpui/src/clock.rs`, registered in
   `main.rs`), add `clock(ms)` → `m:ss` / `h:mm:ss`. Background dock keeps calling `elapsed`.
8. `crates/monocode-gpui/src/transcript/tasks.rs` `agent` (`:358-560`): timer in the meta cluster;
   step/report line under the collapsed header (design §4.1). Use `agent_running_color()`
   (`theme.rs:330`) for the live timer; existing red `0xf87171` for failures.
9. `crates/monocode-gpui/src/transcript/phases.rs:72-80`: pin every Agent row; update the field
   doc comment (design §4.2).
10. `crates/monocode-gpui/src/transcript.rs`: `waiting_subagents()` (cached), `agent_runs(now)`,
    `is_live_agent()`, `set_live_tasks()` (design §4.3–§5).
11. `crates/monocode-gpui/src/conversation/composer_dock.rs:298-353` and `StatusLine` (`:442+`):
    `Waiting on N subagent(s)` phase and names as the step (design §4.3).
12. Where `ConversationView` updates `self.background.tasks` (`conversation/background_tasks.rs`),
    call `transcript.set_live_tasks(ids)`.

## 4. Tests (write with the code, run once at the end)

Core (`crates/monocode-core/src/provider/tasks.rs` test module; `tool/tasks.rs` tests):

- `claude_subagent_times_come_from_tool_use_and_task_notification`: tool_use → `started_at`
  set; `task_notification` with `usage.duration_ms: 5183` → `ended_at` set, `duration_ms == 5183`,
  `elapsed_ms == Some(5183)`.
- `background_launch_receipt_keeps_the_subagent_running`: `task_started` with
  `is_backgrounded: true`, then the launch `tool_result` → `ended_at` still `None`.
- `replayed_terminal_frame_keeps_the_first_end_time`.
- `current_step_prefers_the_running_tool_then_progress_summary`.
- `report_preview_keeps_two_non_blank_lines`.
- `agent_run_without_time_fields_parses` (old JSON → `None`s) and round-trip keeps the fields.
- Existing `claude_task_ids_progress_and_reports_come_from_task_events` and the review-task test
  stay green unchanged.

GPUI (Linux-portable: `#[gpui::test]`, no `cmd-` keys, no macOS paths), in the
`crates/monocode-gpui/src/transcript.rs` test module next to `stable_reply_after_tools` (`:6889`):

- `settled_completed_subagent_stays_pinned`: same fixture as `stable_reply_after_tools(agent:
  true)` but `view.streaming(false)` after the answer → `patch_perf::last().pinned == 1` and the
  agent row is not inside the fold.
- `collapsed_subagent_shows_step_then_report_line`: a running Agent call with a child `Grep` step
  → element with `debug_selector("subagent-line-…")` contains the target; set state Completed
  with output → the line shows the first report line.
- `waiting_subagents_only_when_all_running_tools_are_agents`: two running Agent calls → two names;
  add a running `Bash` call → empty.
- Clock formatter unit test: `clock(161_000) == "2:41"`, `clock(3_725_000) == "1:02:05"`;
  background `elapsed_reads_as_a_running_clock` (`conversation/background_tasks.rs:335`) still passes.

## 5. Validation (one pass, this Windows machine)

From the worktree, PowerShell:

```powershell
$env:RUSTUP_TOOLCHAIN = "1.98.1"
$env:CARGO_TARGET_DIR = "C:\dev\monoptah\crates\monocode-gpui\target"
cd crates/monocode-gpui
cargo fmt --all
cargo nclippy -p monocode-core -p monocode-gpui --all-targets -- -D warnings
cargo ntest -p monocode-core --lib -- provider::tasks tool::tasks
cargo ntest -p monocode-gpui -- transcript:: background_tasks clock --test-threads=1
```

`cargo nextest` is not installed here. Old local clippy may flag `nonminimal_bool` in untouched
files; CI's newer clippy does not, so do not chase those. Read exit codes directly, not through a
pipe.

## 6. Native Dev check against the boards

1. `$env:RUSTUP_TOOLCHAIN="1.98.1"; npm run native:dev -- --detach` (isolated data).
2. In a new Claude session in Native Dev ask: "Launch three Explore subagents in parallel: list
   the crates, count Rust files per crate, and summarize README.md. Then answer in one line."
   (costs a few cents).
3. While they run, screenshot (PrintWindow, see `.artideck/artifacts/artboard/native-ui/tools/capture.ps1`)
   and compare with board `agents-running`: blue ticking timers, step lines changing, strip
   `Waiting on 3 subagents` with names.
4. After the answer, with Settings › Chat › "Fold finished work" on, compare with board
   `agents-settled`: rows above the answer, final durations, two-line reports.
5. Reopen an older session that has subagents: rows intact, no timer.
6. Keep screenshots out of the repo if they show real session content.

## 7. Review and land

- One review pass (CLAUDE.md "Review once per request"): hand the reviewer the PRD requirement
  list mapped to `file:line` and test names.
- PR title `feat(native): show live progress and results on subagent rows`, body per
  `.github/pull_request_template.md`, `Refs` the parent task. Squash-merge after CI is green.

## Rollback points

After step 3 (core only) the app behaves as before. After step 9 the fold change can be reverted
alone (one match arm in `phases.rs`).
