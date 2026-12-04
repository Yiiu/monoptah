# Folding and observability

Parent: `12-04-session-overhaul`. Design page "2 折叠与可观测性" (`overhaul-fold`) in the
`native-ui` artboard, boards fold-before, fold-after, fold-retry, fold-silent, fold-user
(`.artideck/artifacts/artboard/native-ui/pages/overhaul/fold.html`, sticky notes `n-fold-*` in
`canvas.json`). Code facts: `research/code-map.md`. Technical design: `design.md`. Steps:
`implement.md`.

## Goal

Nothing the agent says to the user is hidden by folding, and a turn that is retrying, quiet or
running a slash command says so in the transcript.

## Background

- After a background agent or shell finishes, Claude Code wakes Claude, which answers without a
  user message. Monoptah keeps that answer inside the previous turn, so "Fold finished work"
  folds the real question behind one "worked for 9m 12s" line (board fold-before).
- `api_retry` and `local_command_output` frames are dropped, so a retrying turn looks stuck and
  `/context` shows nothing.
- After the reply starts, a turn that stops producing output looks the same as a working one
  (task `11-28-silent-turn-hint`).
- User messages are clamped to 4 lines, so a 10-line instruction needs a click to read.

## Decisions

- **Wake = its own turn** (user, 2026-12-04, matching t3code and Orca): a separator row opens
  each wake; it gets its own "worked for" line and its own final answer.
- **Separator text = the notification summary verbatim**, e.g. `Agent "…" finished`,
  `Background command "…" completed (exit code 0)`; led by the subagent mascot (agents) or a
  terminal glyph (shells), followed by the wake time (user, 2026-12-04).
- Defaults for the open questions below are taken unless the user says otherwise.

## Requirements

### R1 Wake turns (board fold-after)

1. When Claude starts a new run because background work finished (not because of a user or
   queued message), the transcript gets a wake separator before that run's output.
2. The separator shows the notification summary verbatim, a leading glyph (mascot for agents
   and other non-shell tasks, terminal glyph for shells) and the local time of the wake (`16:42`).
3. The separator is a turn boundary: the run after it has its own WorkLine ("Opus 5.5 worked for
   41s") whose duration covers only that run, and "Fold finished work" folds only that run's
   intermediate work. Every run's final answer stays visible.
4. The run before the first wake ends its "worked for" at the moment it yielded, not at the end
   of the whole request.
5. Clicking the task name in the separator scrolls to the subagent row or tool row that launched
   the task, when it is in the transcript.
6. A replayed notification on resume (`num_turns == 0`, no output) creates no separator.
7. The separator is saved with the session and looks the same after reopening it. A session
   saved by this build opens in an older build without errors (it shows a plain interjection).
8. A wake reply leaves the session unread in the sidebar when the user has not looked at it
   since.
9. Codex and other providers are unchanged.

### R2 API retry (board fold-retry, upper half)

1. On each `api_retry` frame the transcript tail shows one live status line:
   `Anthropic API overloaded (529). Retrying 3 of 10 in 8s` (reason from `error_status` /
   `error`, attempt / max, countdown from `retry_delay_ms`), in the warning colour with a spinner.
2. The composer status strip shows phase `Retrying` in the warning colour, the turn's elapsed
   time, and `API overloaded (529) · 3 of 10 in 8s`. Esc still stops.
3. The line and the strip text disappear when the next non-retry provider event arrives or the
   turn ends. The retry line is not saved in the transcript.

### R3 Slash command output (board fold-retry, lower half)

1. A `local_command_output` frame (e.g. `/context`, `/cost`) is shown as an output block in the
   code-block frame with a copy button, under the user's `/command` bubble, and saved with the
   session.

### R4 Long silence (board fold-silent)

This requirement replaces task `11-28-silent-turn-hint` (see Open question Q1).

1. While a local turn is in the Responding phase and no provider event has arrived for
   `SILENCE_HINT` (3 min), the transcript tail shows a live line with a clock icon:
   - a tool is running: `No output from Claude for 3m 10s. Its last step, cargo ntest, is still running.`
   - nothing running: `No output from Claude for 3m 10s.`
   The time counts up.
2. The composer status strip phase turns to `Quiet for` in the warning colour with the same
   time, and the step text `cargo ntest is still running` (or the last step).
3. Both disappear on the next provider event and when the turn ends. No reason while an approval
   or question is pending, or while stopping. Nothing is killed automatically; Stop is the
   existing Stop.
4. The quiet timer shares its clock with the existing pre-reply "No reply from Claude yet"
   reason (`turn_progress.rs`); no second timer.

### R5 User message folding (board fold-user)

1. A user message of at most 12 wrapped lines and at most 2 KB shows in full, with no
   "Show more".
2. A longer message shows its first 8 lines and a button `Show all N lines` (N = total wrapped
   lines; `Show less` when open).
3. A pasted log or stack trace (see Q4 for the detection rule) is shown in the monospace font
   with its indentation preserved, in both states.

## Acceptance criteria

- [ ] AC1 Core test with recorded frames: root run → result → `task_notification` → `init` →
      assistant → result(origin task-notification) emits one wake event carrying the summary,
      task kind, task id and tool_use_id, before the wake run's text.
- [ ] AC2 Core test: a replayed notification (`num_turns: 0`) emits no wake event; a run started
      by a queued user message emits no wake event.
- [ ] AC3 Core test: two notifications before one wake run produce one wake event with both
      summaries.
- [ ] AC4 GPUI test: transcript with prompt, root work, answer, wake row, wake work, wake answer
      and fold on: both answers are visible rows, each turn has its own WorkLine, and the root
      turn's WorkLine does not include the wake rows.
- [ ] AC5 Runtime test: the root receipt's duration ends when the root run yields; the wake
      receipt (keyed after the wake row) has its own start and duration.
- [ ] AC6 Compatibility test: a saved wake row deserializes as an ordinary `Interjection` with
      the new field ignored (simulating an older build) and renders as an interjection.
- [ ] AC7 GPUI test: wake after `Completed`, user had seen the session, the wake run ends → the
      session is unread.
- [ ] AC8 Core tests: `api_retry` → retry event with parsed fields; `local_command_output` →
      output event with its content.
- [ ] AC9 GPUI tests: the retry line appears on a retry event and clears on the next event and
      on turn end; the composer strip shows `Retrying`.
- [ ] AC10 GPUI tests (from 11-28): the quiet line appears after `SILENCE_HINT` in Responding;
      an event clears it; turn end clears it; none while an approval/question is pending or
      while stopping; the tool variant names the running command.
- [ ] AC11 GPUI tests: a 10-line message shows in full; a 40-line message shows 8 lines and
      `Show all 40 lines`; a stack trace renders monospace.
- [ ] AC12 Native Dev on Windows, screenshots beside boards fold-after, fold-retry, fold-silent,
      fold-user (dark theme); differences listed in the PR.
- [ ] AC13 `cargo fmt`, filtered clippy and the related tests pass in one pass; CI green.

## Decisions (user, 2026-12-05: "都按你推荐")

- This task absorbs `11-28-silent-turn-hint` (Q1). When the long-silence requirement lands, archive that task in the same PR.
- All other open questions below take their recommended default.

## Open questions (default applies unless the user decides otherwise)

- **Q1 Silence hint ownership.** Default: this task delivers `11-28-silent-turn-hint`'s
  requirements plus the transcript line; archive 11-28 when this merges.
- **Q2 Several notifications before one wake run.** Default: one separator; label = first
  summary, plus `and N more` with a tooltip listing all summaries; click goes to the first.
- **Q3 Notifications that arrive with a queued user message starting the next run.** Default: no
  separator; the user bubble is the boundary (Claude still sees both).
- **Q4 Log detection for R5.3.** Default: a message of at least 4 lines where at least 40 % of
  non-empty lines are code-like (start with 2+ spaces or a tab, or match `path:line[:col]`,
  `at …(`, `panicked at`, `error[`, `Traceback`, `   N: `). Messages with Markdown fences keep
  their existing rendering.
- **Q5 Other frame kinds on board fold-retry** (status, Codex live diff, title sync, limit
  updates, tool-result images, web search rows). Default: out of scope here; one follow-up task.

## Out of scope

- Codex retry/backoff notices; Codex has no background wakes.
- Changing what "Fold finished work" folds inside a single run.
- Mobile link rendering beyond what it gets for free from `interjection` rows.
