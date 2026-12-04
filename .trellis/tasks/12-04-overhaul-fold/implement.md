# Implement: Folding and observability

Read first: `prd.md` (requirements, AC, open-question defaults), `design.md`,
`research/code-map.md`, then the specs in `implement.jsonl`. Line numbers are from `main` @
`467606a0`; re-locate them before editing.

Rules (CLAUDE.md, "Developing the native app"): make all edits for a part first, then run fmt,
clippy and only the related tests in **one pass**; no test runs after each small edit. Fix at the
shared component. Tests stay Linux-portable (`secondary-` keys, no macOS paths).

## A. Setup (Windows machine)

1. Worktree from `origin/main`, branch `feat/overhaul-fold` (or one branch per part, see F).
2. Do not copy the 85 GB target. From the worktree, build with the main checkout's target dir and
   the newer toolchain (memory `windows-build-env`):

   ```bash
   export CARGO_TARGET_DIR='C:\dev\monoptah\crates\monocode-gpui\target'
   export RUSTUP_TOOLCHAIN=1.98.1
   ```

   `cargo nextest` is not installed here; use `cargo ntest` (alias in
   `crates/monocode-gpui/.cargo/config.toml`) from inside `crates/monocode-gpui`.

## B. Core (`crates/monocode-core`)

0. **Confirm frame shapes** (no code): in a scratch directory run
   `claude -p --output-format stream-json --verbose "/context"` and a background run
   (`Run "ping -n 20 127.0.0.1" with run_in_background, reply STARTED, then reply DONE when it
   finishes`), save the stdout lines you need as test fixtures (strip session ids / paths to
   fictional values). Adjust field names in the design if they differ from code-map §1/§8.
1. `src/provider.rs`: types `WakeKind`, `WakeTask`, `Wake`, `Retry`; `Event::Wake(Wake)`,
   `Event::Retrying(Retry)`, `Event::CommandOutput(String)`. New `Protocol` field
   `claude_pending_wake: Vec<WakeTask>` (init in the constructor ~:412).
2. `src/provider/tasks.rs` terminal branch (~:479-496): collect the `WakeTask` when
   `self.claude_result_seen` (design §2.1.1).
3. `src/provider.rs` run-start branch (~:621-631): emit `Event::Wake` first, or clear on
   `steer_started` (design §2.1.2). Clear on `Done`, Stop and replayed notification results.
4. `src/provider.rs` Claude `system` frames next to `hook_response` (~:1277): `api_retry`,
   `local_command_output` (root frames only).
5. `src/transcript.rs`: `Interjection.wake: Option<Wake>` (serde default, skip if none),
   `label()` → `""` for `wake`; `Row::is_wake`, `Row::starts_turn` (design §2.3).
6. New `src/transcript/paste.rs` (`pub mod paste;` in `transcript.rs`): `looks_like_log` (Q4).
7. Tests (all in the existing `#[cfg(test)]` modules, frames as `json!` literals copied from the
   B0 capture):
   - `claude_wake_after_background_task_opens_its_own_run` (AC1): result → task_notification →
     init → assistant text → result(origin) ⇒ `Event::Wake` with summary/kind/ids is emitted
     before the first `Event::Text` of the run.
   - `claude_replayed_notification_does_not_wake` and
     `claude_queued_message_run_is_not_a_wake` (AC2).
   - `claude_two_notifications_make_one_wake` (AC3).
   - `claude_api_retry_is_reported` / `claude_local_command_output_is_shown` (AC8).
   - `transcript::tests`: `wake_row_round_trips_and_old_readers_ignore_the_field` (AC6: serialize
     with `wake`, deserialize into a local copy of the old struct without the field, and into the
     new one), `starts_turn_matches_prompts_and_wakes`.
   - `paste::tests`: positive (Rust panic, Python traceback, indented log) and negative
     (10-line prose instruction, Markdown list) cases.

## C. Runtime (`crates/monocode-gpui/src/runtime.rs`, `runtime/persistence.rs`)

1. `run_yielded_at` tracking on `Event::TurnActivity` (design §2.2.1).
2. `Event::Wake`: close receipt, write separator row, `begin("assistant")`, open the wake
   receipt (design §2.2).
3. Receipt keys use `Row::starts_turn` (~:529-533, ~:1217-1221); request-end finalize uses
   `run_yielded_at.unwrap_or(completed)` (~:1735).
4. `Event::Retrying` → `status` + update field `retry`; clear on the next non-retry provider
   event. `Event::CommandOutput` → `command-output` row.
5. Tests (runtime tests module or `runtime/turn_log_tests.rs` neighbours; use the existing fake
   provider harness that feeds `Event`s):
   - `wake_splits_the_turn_receipt` (AC5).
   - `retry_status_clears_on_next_event`.

## D. GPUI view

1. `transcript.rs`: segmentation and WorkLine placement on `starts_turn` (design §2.4.1);
   `transcript/phases.rs` likewise. Classify every remaining `is_prompt` site (list in the PR).
2. `transcript.rs`: `Body::Wake`, `Body::CommandOutput`, `Body::TailNotice`; render per design
   §2.4.2, §3, §4.1. Put the wake divider in a new `transcript/wake.rs` (like
   `transcript/provider_switch.rs`) to keep `transcript.rs` from growing.
3. `TranscriptView::set_tail_notice` and the 1 s re-render timer (design §4.1).
4. `conversation.rs`: `retry` state from the update; quiet timer (design §4.2) using
   `agent_event_at`; clear rules. `runtime/turn_progress.rs`: `SILENCE_HINT` + debug override.
5. `conversation/composer_dock.rs` (~:500-590): warning tone for `Retrying` / `Quiet for`, step
   text from the notice (reuse `transcript.live_turn` for the step).
6. User bubble (design §5): `transcript.rs` ~:4251-4262, ~:5900-5912, ~:5987, ~:6051, count cache.
7. Native Dev fixture: `fixtures.rs` adds `wake()` (prompt, root work, answer, two wake rows with
   agent and shell kinds and their work + answers, plus receipts) seeded by `--chat-fixture` in
   `main.rs` (~:522) as session "Overhaul · wake turns"; and a long user message + a pasted stack
   trace in the same fixture for R5.
8. GPUI tests (`#[gpui::test]`, `TestAppContext`, Linux-portable):
   - `wake_rows_split_turns_and_keep_each_answer_visible` (AC4).
   - `wake_after_completed_marks_the_session_unread` (AC7, in `shell/agent_activity.rs` or
     `shell/notifications.rs` tests).
   - `retry_notice_appears_and_clears` (AC9).
   - `quiet_notice_after_silence_hint`, `quiet_notice_clears_on_event_and_turn_end`,
     `no_quiet_notice_while_waiting_for_the_user_or_stopping`, `quiet_notice_names_the_running_command`
     (AC10; drive time with the test executor's `advance_clock`).
   - `ten_line_message_shows_in_full`, `forty_line_message_shows_eight_lines_and_count`,
     `stack_trace_message_renders_monospace` (AC11).

## E. One-pass validation (after all edits)

From `crates/monocode-gpui` with the env of step A; read each exit code directly (no pipes).

```bash
cargo fmt --all
cargo nclippy -p monocode-core -p monocode-gpui --all-targets -- -D warnings
cargo ntest -p monocode-core --lib -- wake api_retry local_command paste starts_turn
cargo ntest -p monocode-gpui --lib -- wake retry quiet message_shows stack_trace receipt
```

Fix and rerun only what failed. Do not run the full `npm run native:check`; CI runs the GPUI and
core suites on Linux and Windows for the PR.

## F. Verify against the boards (AC12)

1. `RUSTUP_TOOLCHAIN=1.98.1 npm run native:dev -- --detach --chat-fixture` (isolated dev data).
   Open "Overhaul · wake turns": compare with board fold-after (separators with mascot/terminal
   glyph and time, one WorkLine per run, all answers visible with "Fold finished work" on) and
   fold-user (10-line message full, long message 8 lines + `Show all N lines`, stack trace mono).
2. Live wake (costs a few cents, isolated data): in a scratch folder ask Claude to run
   `ping -n 25 127.0.0.1` in the background, reply STARTED, and reply DONE when it finishes.
   Expect a `Background command "…" completed (exit code 0)` separator and a second WorkLine.
3. Quiet: set `MONOCODE_SILENCE_HINT_SECS=10` (debug only), ask Claude to run
   `ping -n 40 127.0.0.1` in the foreground; the tail line and the yellow `Quiet for` strip appear
   after 10 s and clear when output arrives. Compare with board fold-silent.
4. Retry cannot be triggered on demand; it is covered by AC9 tests. Note this in the PR.
5. `/context` in a Claude session: the output block under the bubble (board fold-retry lower half).
6. Screenshot each state (dark theme) beside its board; list remaining differences in the PR.

## G. Land

- Split into PRs if it gets large, in this order, each with tests: (1) wake turns R1,
  (2) retry + slash output R2/R3, (3) silence R4, (4) user bubble R5. Titles e.g.
  `feat(native): give each background wake its own turn`.
- PR body: the `is_prompt` site classification, screenshots, the AC checklist.
- When R4 lands, archive `11-28-silent-turn-hint` (Q1) in a `chore(trellis)` PR.

## Rollback points

After each PR in G the app is consistent; reverting one PR does not affect the others. Saved wake
rows remain readable as interjections after a revert.
