# Subagents and Agent Team in the transcript

## Goal

Make subagent rows in the Native transcript show what each subagent is doing while it runs, and
keep its result visible after the turn ends, as drawn on design page "4 Subagent 与 Agent Team"
(Artideck artboard `native-ui`, page `overhaul-agents`, boards `agents-running` and
`agents-settled`, source `.artideck/artifacts/artboard/native-ui/pages/overhaul/agents.html`).
Also add the subagent data that child `12-04-overhaul-panel` reads for its Agents tab.

Parent: `12-04-session-overhaul`. Code survey: `research/code-paths.md`.

## Background

Today a subagent row shows mascot, name, model and "N steps" (`transcript/tasks.rs:358`). It
has no timer and no hint of its current step, its report is only visible after opening the row,
and once the turn settles a completed run is folded into "worked for" with the tool calls
(`transcript/phases.rs:72-80` pins it only while the turn is live or when it failed).

## Requirements

### Board `agents-running` (并行运行中)

- R1 **Timer.** Each subagent row shows elapsed time at the end of its right-hand meta, after
  model and step count. While the run is live it ticks every second in `agent_running_color()`
  (`theme.rs:330`) as `m:ss` (`2:41`; `h:mm:ss` from one hour). When it ends it shows the final
  duration in the meta colour (ink .4) as `Xs` / `Xm Ys` / `Xh YYm` (`3m 16s`).
- R2 **Current step line.** Under the name of a running, collapsed row: a small spinner, then the
  latest child tool step as action (ink .45) + target (mono 12px, ink .6), e.g.
  `Grep  hook_response crates/monocode-core/src`, truncated to one line. If the run has no tool
  step yet, show its latest `task_progress` summary; if neither exists, no line.
- R3 **Report line.** When a run has ended, the line under the name shows the first two lines of
  its report (clamped to 2 lines, 12.5px, ink .62). A failed or cancelled run shows its failure
  reason in red mono 12px (the existing failed-report style, `transcript/tasks.rs:511-520`); a
  cancelled run with no reason shows `Stopped`.
- R4 The line under the name is shown only while the row is collapsed; an open row shows the
  existing trail and report as today.
- R5 **Composer status strip.** While the turn is busy and every running tool call of the live
  turn is a subagent (at least one), the strip's phase reads `Waiting on N subagent(s)` and its
  step lists their names, comma-separated. Otherwise the strip behaves as today.

### Board `agents-settled` (这一轮结束后)

- R6 **Never folded.** Subagent rows stay outside the "worked for" fold in every state, live or
  settled, completed, failed or cancelled. They keep their current placement: parked just above
  the turn's final answer (`transcript.rs:4459-4494`).
- R7 Settled rows show the final duration (R1) and the report line (R3).

### Data for `overhaul-panel`

- R8 Core exposes per-run start and end time, live elapsed, step and failure counts, the current
  step, a report preview and the full report, keyed by the parent tool call id, as specified in
  design.md §5. Values persist in the saved transcript.

### Compatibility

- R9 Sessions saved before this change open unchanged: rows without time data show no timer;
  everything else (R2–R7) works from data those rows already have.
- R10 Codex subagents (`collabAgentToolCall`) get the same timer, lines and pinning where Codex
  reports the data; nothing Codex-specific is required beyond start/end stamps.

## Acceptance Criteria

- [ ] A Claude turn that launches three parallel subagents shows, per row, a ticking blue timer
      and a current-step line that changes as the child calls tools (Native Dev, compared with
      board `agents-running`).
- [ ] The composer strip reads `Waiting on 2 subagents` with both names while only two
      subagents are running, and returns to the normal phase when the parent resumes tools or
      text.
- [ ] After the turn ends with "Fold finished work" on, every subagent row is still visible above
      the answer, with final duration and a two-line report; the failed one shows its reason in
      red (compared with board `agents-settled`).
- [ ] A session saved before the change opens with its subagent rows intact and no timer.
- [ ] Core tests cover: start/end stamps from `tool_use`, `task_started`, `task_notification`
      (including `usage.duration_ms`) and `tool_result`; a backgrounded run's launch receipt not
      ending the timer; `current_step` and `report_preview`; old JSON without the new fields.
- [ ] GPUI tests (Linux-portable) cover: settled completed run stays pinned; collapsed row shows
      the step line while running and the report line after; `waiting_subagents` result.
- [ ] `cargo fmt`, clippy `-D warnings` and the related tests pass; CI green.

## Out of scope

- Hover **Open** on a subagent row and everything in the right panel (Agents tab, subagent view,
  sidebar child rows): child `12-04-overhaul-panel`.
- Agent Team teammate roster and teammate message dividers: `12-04-overhaul-panel` (needs a
  recorded teammate frame first, see Open questions).
- Changing how the trail inside an open row is drawn.

## Decisions (user, 2026-12-05: "都按你推荐")

- All open questions below take their recommended default.

## Open questions (with the default the implementer uses)

1. Timer format while running: board shows `2:41`, the background dock shows `1m 12s`.
   **Default:** follow the board (`m:ss` live, `Xm Ys` final).
2. Teammates spawned through `Agent` (`status: "teammate_spawned"`) currently render as a
   finished subagent whose report is the spawn receipt. **Default:** leave unchanged here;
   `overhaul-panel` records a teammate session and handles it.
3. Start time for runs replayed from an imported Claude transcript (not the app's own history):
   **Default:** no stamp (no timer) unless the import already carries timestamps; do not use
   import time.
