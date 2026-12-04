# Design: subagent rows (overhaul page 4)

Requirements: `prd.md`. Code survey with line references: `research/code-paths.md`.

## 1. Boundaries

- `monocode-core` owns the data: timestamps on `AgentRun`, derived summaries, and stamping them
  from provider frames. No GPUI types.
- `monocode-gpui` owns drawing: timer, step/report line, pinning, the composer phase.
- No storage schema change. Tool rows already persist `ToolCall` JSON including
  `panel: Panel::Agent(AgentRun)`; new fields are `#[serde(default, skip_serializing_if =
  "Option::is_none")]`, so old rows parse and old builds ignore the new keys (serde ignores
  unknown fields on these structs; verify no `deny_unknown_fields` on `AgentRun`/`ToolCall`).

## 2. Data model (core, `monocode-core/src/tool/tasks.rs`)

Add to `AgentRun`:

```rust
/// Unix ms when the run was first seen (the parent call or its task started).
#[serde(default, skip_serializing_if = "Option::is_none")]
pub started_at: Option<u64>,
/// Unix ms when the run reached a terminal state.
#[serde(default, skip_serializing_if = "Option::is_none")]
pub ended_at: Option<u64>,
/// Provider-reported run time (Claude `task_notification.usage.duration_ms`); wins over
/// `ended_at - started_at` when present.
#[serde(default, skip_serializing_if = "Option::is_none")]
pub duration_ms: Option<u64>,
```

Methods on `AgentRun`:

- `fn mark_started(&mut self, now: u64)`: sets `started_at` if `None`.
- `fn mark_ended(&mut self, now: u64)`: sets `ended_at` if `None` (never overwrites; a replayed
  terminal frame keeps the first time).
- `fn elapsed_ms(&self, state: &ToolState, now: u64) -> Option<u64>`:
  - terminal state: `duration_ms` or `ended_at - started_at` (both needed), else `None`;
  - `Running`: `now - started_at` if started, else `None`.
- `fn current_step(&self) -> Option<&AgentStep>`: the last step with `kind == "tool"` whose state
  is `Running`; else the last `kind == "tool"` step; else the last `kind == "message"` step whose
  id starts with `task:` (a `task_progress` summary). Reasoning steps never count.
- `fn step_counts(&self) -> (usize, usize)`: (tool steps, failed or cancelled tool steps), the
  numbers `status_line` already computes; refactor `status_line` to use it.

On `ToolCall` (same file, the `impl ToolCall` at `:544`):

- `fn agent_report_preview(&self) -> Option<String>`: `agent_report()` → trim, drop blank lines,
  first two lines joined with `\n`, markdown markers stripped only for leading `#`, `-`, `*`,
  `>`; `None` if empty.
- `fn agent_summary(&self, now: u64) -> Option<AgentSummary>` (contract §5).

## 3. Stamping (core, `monocode-core/src/provider.rs`, `provider/tasks.rs`)

Use `crate::time::now_ms()`. Stamp only when the call has an Agent panel (`agent_mut()` is
`Some`). Places:

| Frame | Where | Action |
|---|---|---|
| Claude top-level `assistant` `tool_use` (Agent/Task) | `provider.rs:1127-1135`, after `refresh_agent_input()` | `mark_started` |
| `system` `task_started` / `task_updated` (running) on the owning call | `provider/tasks.rs:520-545` | `mark_started` |
| child frames (`parent_tool_use_id`) | `agent_step` `provider/tasks.rs:43-58` | `mark_started` (covers runs whose start we missed) |
| `task_notification` / terminal `task_updated` | `provider/tasks.rs:530-535` | `mark_ended`; if `value["usage"]["duration_ms"]` is a u64, set `duration_ms` |
| top-level `user` `tool_result` for the call | `provider.rs:1170-1190` | `mark_ended` (the background launch receipt is already skipped at `:1163`, so a backgrounded run keeps ticking) |
| Codex child spawn / completion | `provider/tasks.rs` codex child path (`:179`) | `mark_started` / `mark_ended` on state change |

Turn interruption: when the provider cancels running tools at turn end (search for where running
tool calls are set to `Cancelled` on stop), also `mark_ended`. If no such central place exists,
GPUI treats a non-running state without `ended_at` as "no final duration" (R9 path), which is
acceptable.

## 4. GPUI

### 4.1 Row (`monocode-gpui/src/transcript/tasks.rs`, `agent`)

- Meta cluster (`:450-470`): after `status`, add the timer element.
  - Live when `call.state == Running` and (`active` or the run's `ids` intersect the view's live
    background task ids, §4.4). Live timer: `crate::pulse::looping` at `Rate::Low`
    (as `conversation/background_tasks.rs:172`) with a 1 s period, text
    `clock(elapsed)` (`m:ss` / `h:mm:ss`), colour `agent_running_color()`, tabular figures
    (`crate::right_panel::tabular()`).
  - Not live: `elapsed_ms(state, now)` formatted like `background_tasks::elapsed`
    ("3m 16s"), ink .4. Running-but-not-live (stale after a restart): no timer.
  - Put both formatters in one place: move `elapsed` from `conversation/background_tasks.rs:220`
    to a shared `crate::clock` (or `activity.rs`) and add `clock()`; keep the background dock's
    output identical (its test at `:335` must still pass).
- Line under the header, only when the row is collapsed (`!open`), indented to the name
  (pl 22px = mascot slot 14 + gap 8), 12.5px/20px:
  - Running: spinner (the 12px wave spinner used by tiles, scaled 0.85) + current step. Build the
    label from `step.to_tool_call().presentation_in(Some(cwd))` action/target, the way
    `LiveStep::refresh_label` does (`transcript.rs:745-761`); action ink .45, target mono 12px
    ink .6; a `task:` message step shows its text ink .5. Truncate to one line.
  - Ended: `agent_report_preview()`, 2-line clamp, ink .62; failed/cancelled: red mono 12px, or
    `Stopped` when cancelled with no report.
- Keep the header's click (toggle trail), tooltip (brief) and `debug_selector("subagent-{start}")`.
  Give the line `debug_selector("subagent-line-{start}")` for tests.

### 4.2 Pinning (`monocode-gpui/src/transcript/phases.rs:72-80`)

Pin every `Panel::Agent` row regardless of live turn or state:

```rust
Some(Panel::Agent(_)) => { result.pinned.insert(at); true }
```

Update the field doc (`:14-16`) to "Delegated runs always stay outside the work fold." The
parking pass (`transcript.rs:4459-4494`) already places pinned rows before the final answer.
Check `has_work` (`transcript.rs:3837-3841`): a turn whose only tools are subagents still counts
as work, so the "worked for" line stays (board `agents-settled` shows it).

### 4.3 Composer phase (`conversation/composer_dock.rs:298-320`)

- `TranscriptView::waiting_subagents(&self) -> Vec<String>` (new, `transcript.rs` near
  `live_turn` `:1160`): over the live turn's tool rows (`live_turn_rows.tools` after the last
  prompt), parse each (reuse `patch_perf::parse`), collect `display_name()` of calls in state
  `Running` with an Agent panel; return empty if any other tool in the live turn is `Running`.
  Cache by `(live_turn_rows.epoch, tools.len())` to avoid reparsing every frame.
- In `composer_status`, in the `busy && status is Ready/Loading/Thinking` branch: if
  `waiting_subagents` is non-empty use phase
  `format!("Waiting on {n} subagent{s}")`. `StatusLine::render` (`:500-510`) shows the names
  joined by `, ` as the step instead of `live_turn`'s step when that phase is active (pass the
  names through `StatusState`).

### 4.4 Live background runs

A backgrounded subagent keeps `Running` after the turn yields, when `view.streaming` is false.
`ConversationView` already holds `self.background.tasks` (Claude task ids). When that list
changes, push the ids into `TranscriptView` (`set_live_tasks(HashSet<String>)`, `cx.notify()`
only on change). The row is live if `run.ids` intersects that set.

## 5. Contract for `overhaul-panel`

Core (`monocode-core/src/tool/tasks.rs`):

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSummary {
    pub tool_id: String,          // parent tool_use id: the stable key
    pub task_ids: Vec<String>,    // AgentRun.ids (Claude task ids / Codex thread ids)
    pub name: String,             // AgentRun::display_name()
    pub brief: String,            // AgentRun::display_brief()
    pub model: Option<String>,    // raw id; GPUI resolves the label with model_name(provider)
    pub agent_type: Option<String>,
    pub state: ToolState,
    pub started_at: Option<u64>,
    pub ended_at: Option<u64>,
    pub elapsed_ms: Option<u64>,  // AgentRun::elapsed_ms(state, now)
    pub steps: usize,
    pub failed_steps: usize,
    pub current_step: Option<AgentStep>,
    pub report_preview: Option<String>,
    pub report: Option<String>,   // full agent_report()
}
impl ToolCall { pub fn agent_summary(&self, now: u64) -> Option<AgentSummary> }
```

GPUI (`monocode-gpui/src/transcript.rs`):

- `TranscriptView::agent_runs(&self, now: u64) -> Vec<(usize, AgentSummary)>`: every Agent tool
  row of the session in source order with its source index (for scrolling to the row), latest
  state per tool id. Cached per patch epoch; the panel observes the `TranscriptView` entity.
- `TranscriptView::is_live_agent(&self, summary) -> bool`: the liveness rule of §4.1/§4.4, so the
  panel's timers match the transcript's.
- Nested runs: a child step whose `tool_kind == "agent"` carries its own `Panel::Agent` in
  `display.nativePanel`; the panel task decides how deep to show. This task does not change it.
- Hover **Open** and the `OpenSubagent { tool_id }` action are defined by `overhaul-panel`; this
  task leaves the chevron.

### 5.1 Reconciled with `overhaul-panel` (2026-12-05)

`overhaul-panel` design §4 asked for a slightly different shape. This section is the agreed
contract; `AgentSummary` above is canonical and the panel adapts its reader to these names.

| Panel asked for | Agreed |
|---|---|
| `key` | `tool_id` |
| `finished_at` | `ended_at` |
| `current` (one line) | `current_step` (the panel renders it to one line) |
| `parent` (nesting) | **Added here:** `parent_tool_id: Option<String>`, the enclosing Agent call's `tool_id` for a nested run, `None` under the main thread. Filled by `agent_runs()` while walking nested `Panel::Agent` steps. |
| `state` incl. `NeedsInput` | `ToolState` stays `Running/Completed/Failed/Cancelled` (`tool.rs:14`). The panel derives "needs input" from a pending approval or question owned by that run. |
| `kind` (Subagent/Teammate), `unread` | Not in this task. `overhaul-panel` M3 adds `kind` (serde-default `Subagent`) when it captures a real teammate frame; `unread` is panel view state, not core. |
| teammate message row | `overhaul-panel` M3. |
| `trail` | Not copied: the panel reads the `AgentRun` from the row index `agent_runs()` returns. |

## 6. Compatibility

- Old saved rows: new fields absent → `None` → no timer; step/report lines work from existing
  `steps` / `output`.
- Old builds reading new rows: extra JSON keys ignored.
- `status_line` output unchanged (refactor only).

## 7. Risks

- Timer ticks cost frames: one `pulse::looping` per live row at `Rate::Low`; rows scrolled out of
  view are not rendered, so cost is bounded by visible rows.
- Pinning every run changes fold layout for long sessions with many completed subagents; they now
  stack above each answer. That is the approved design.
- `waiting_subagents` must not reparse large tool rows each frame (cache, §4.3).

## 8. Rollback

Revert the commit. Saved rows that gained the new fields stay readable by the old code.
