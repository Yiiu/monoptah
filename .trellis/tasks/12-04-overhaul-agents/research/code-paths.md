# Subagent code paths (as of main 9628662e, 2026-12-05)

Read-only survey for `12-04-overhaul-agents`. Paths are relative to `crates/`.

## Claude frames → core

- Parent `Agent` / `Task` call is created from the top-level assistant `tool_use` block:
  `monocode-core/src/provider.rs:1127-1135` (`ToolCall::new`, then `tool.refresh_agent_input()`,
  which fills `AgentRun.name / agent_type / brief` from the call input,
  `monocode-core/src/tool/tasks.rs:581`).
- Parent completion: top-level `user` → `tool_result` sets `output` and `state`
  (`provider.rs:1160-1193`). A backgrounded Agent's launch receipt is skipped
  (`provider.rs:1163-1170`, `activities.background_calls`).
- Child traffic (frames with `parent_tool_use_id`) never reaches the answer:
  `monocode-core/src/provider/tasks.rs:373-462` (`claude_activity`).
  - child `assistant` `tool_use` → `AgentStep::from_tool_call` (kind `tool`) via `agent_step`
    (`provider/tasks.rs:43-58`), which also records the child's `model`.
  - child `text` / `thinking` → steps of kind `message` / `reasoning`, id `"{message_id}:{index}"`.
  - child `user` `tool_result` → the matching step's `state` and `detail` (bounded 16 KB).
  - child `tool_progress` → `claude_progress`.
- `system` task frames (`provider/tasks.rs:465-582`):
  - `task_started` / `task_updated`: upsert the background inventory (`upsert_claude_task`,
    `:584-636`); on the owning Agent call (`tool_use_id`, or `owners[task_id]`) push the task id into
    `AgentRun.ids`, set `state = Running` on start, take `description` as `brief` until the trail
    starts (`:537-543`).
  - `task_progress`: `summary` becomes a `message` step with id `task:{task_id}` (`:544-556`).
  - `task_notification` (terminal): removes the inventory entry, sets state from `status`, copies
    `summary` into the call's `output` = the report (`:558-563`).
  - Frames also carry `usage: {total_tokens, tool_uses, duration_ms}` on `task_notification`
    (seen in t3code fixtures `claude_background_task_wake`, `subagent`); core ignores `usage` today.
- Existing tests to extend: `provider/tasks.rs` test module, e.g.
  `claude_task_ids_progress_and_reports_come_from_task_events` (`:973-997`) and the review-task
  test around `:915-966`.

## Data types

- `ToolCall { id, name, input, output, state, panel: Option<Panel>, display }`
  (`monocode-core/src/tool.rs:22-33`). Transcript tool rows store this JSON; GPUI parses it back
  (`monocode-gpui/src/transcript/phases.rs:69`), so new fields with `#[serde(default)]` persist
  in saved sessions and read back as `None` from older rows.
- `AgentRun { ids, name, model, agent_type, brief, steps }` (`tool/tasks.rs:100-114`) has **no
  time fields**. `AgentStep { id, kind, text, state, detail, tool_kind, preview, detail_omitted,
  display }` (`:116-134`); `to_tool_call()` (`:178`) rebuilds a ToolCall for presentation.
- `AgentRun::status_line` (`:313-331`): `"N steps"` / `"N steps, M failed"` / `"failed"`.
- `ToolCall::agent_report` (`:545-549`): `output` once the call is no longer running.
- `BackgroundTask { id, description, kind, agent, command, started_at }` (`provider.rs:173-182`),
  `TaskKind { Shell, Agent, Monitor, Workflow, Other }` (`:163-170`); `classify_task`
  (`provider/tasks.rs:698-707`) maps `local_agent`/`remote_agent` → Agent, anything unknown
  (e.g. `in_process_teammate`) → Other.

## GPUI

- Subagent row: `monocode-gpui/src/transcript/tasks.rs:358-560` (`agent`): mascot
  (`transcript/mascot.rs:97 subagent_mascot`), name (red when failed, shimmer when active), right
  meta = model + `status_line` at 12px ink .4, chevron; click toggles the trail
  (`agent_trail`, `:656`). `active` = streaming && Running && after the last prompt (`:368-374`).
  Report renders only inside the open panel (`:509-553`).
- Fold: `transcript/phases.rs:69-80` marks an Agent row `pinned` (outside the work fold) only
  `if live_turn.is_some_and(|turn| at >= turn) || state is Failed/Cancelled`. After the turn
  settles a completed run joins a work group (its `steps` cleared, `:99-101`) and is folded into
  "worked for" (`transcript.rs:3848-3858` checks `activity.pinned`). Pinned rows are parked
  right before the turn's final answer (`transcript.rs:4459-4494`). Test:
  `transcript.rs:6889-6920` (`stable_reply_after_tools`, asserts `pinned == agent` while
  streaming) and `streaming_text_reuses_the_pinned_agent` (`:6977`).
- Composer status strip: `conversation/composer_dock.rs:298-353` (`composer_status`) picks the
  phase ("Working", "Stopping…", provider status); `StatusLine` (`:442+`) shows
  `· {step}` from `TranscriptView::live_turn` (`transcript.rs:1160`), the last live tool row.
- Sidebar wait copy: `monocode-core/src/agent_status.rs:174-178` "Waiting on N subtask(s)";
  GPUI test `shell/rails.rs:1233-1242`.
- Background dock clock: `conversation/background_tasks.rs:172-215` (`live_clock`, uses
  `crate::pulse::looping` at `Rate::Low`), formatter `elapsed` (`:220-233`, "4s", "1m 12s",
  "1h 01m").
- Colours: `theme.rs:330 agent_running_color()` = #4da3f5 dark / #2168b7 light (the boards'
  `--running`); failed red is the hardcoded `0xf87171` used by the row.

## Agent Team (teammates)

- Nothing in Monoptah handles teammates (no `teammate` hits in core or GPUI).
- Orca detects a teammate spawn as an `Agent` call whose tool result has
  `status: "teammate_spawned"`, `agent_id`, `name` (Claude 2.1.308 capture;
  `stablyai/orca src/shared/agent-hook-listener/providers/claude/lifecycle/claude-teammate-spawn.ts`).
  Claude registers the teammate's background task under the whitespace-collapsed spawn
  description, with task type `in_process_teammate` (→ `TaskKind::Other` here).
- Without a recorded frame on this machine, teammate rows are out of this task (see prd.md).
