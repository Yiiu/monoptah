# Design: Right panel integration

Requirements: `prd.md`. Code citations: `research/code-map.md` (paths under `crates/`).
Approved boards: Artideck `native-ui`, page `overhaul-panel` (sticky notes `n-panel-*` explain
each board).

## 1. Tab model (M1)

### 1.1 Two kinds of tab

`RightTab` (`monocode-gpui/src/right_panel.rs:64`) gains two variants:

```rust
pub(crate) enum RightTab {
    Files, Changes, Graph, Terminal, Codespace,
    /// Session-scoped: the session's subagents and teammates. Never saved.
    Agents,
    /// Session-scoped and temporary: raw provider frames. Never saved.
    Events,
}
impl RightTab {
    pub(crate) fn session_scoped(self) -> bool { matches!(self, Self::Agents | Self::Events) }
}
```

- `normalize` (:88) also drops `Agents` and `Events`, so a stale saved value can never put them
  in `workspace.right_panel_tabs`.
- The shell's `PanelEvent::Tab` handler (`shell.rs:2487`) skips saving `Codespace` today; extend
  the guard to `tab.session_scoped()`. `workspace.right_panel_tab` therefore always holds a
  project tab; when a session tab is selected, the last project tab stays the saved one.
- Serde: the new variants would serialise as `agents` / `events`, but they are never written,
  so older builds never meet them and no migration is needed. A test asserts that selecting a
  session tab leaves the saved workspace unchanged.

### 1.2 Session segment

`RightPanel` gets the session segment pushed by the shell (it already pushes `terminal_tab` and
`codespace_title` the same way):

```rust
pub(crate) struct SessionTabs {
    pub agents: Option<AgentsBadge>,  // Some when the session has ≥1 subagent or teammate
    pub events: bool,                 // the temporary Events tab is open for this session
}
pub(crate) struct AgentsBadge { pub running: usize, pub needs_you: bool }
```

- `RightPanel::set_session_tabs(Option<SessionTabs>, cx)`; `tabs()` (:391) returns project tabs
  as now; a new `session_tabs()` returns `[Agents?, Events?]`.
- `tab_strip` (:565) draws project tabs, then a 1px divider (`stroke()`, 14px tall, 4px margin
  each side) when `session_tabs()` is non-empty, then the session tabs through the same
  `tab_button`. Events carries a close × (reuse the close affordance of title tabs,
  `project_tabs.rs`). Agents shows its badge (running count; `--warning` text when
  `needs_you`). Drag-reorder stays limited to project tabs (`start_drag` ignores session tabs).
- `tabs_width` / `tab_icons_width` (:28-33) count session tabs plus the divider (9px) so
  `project_tabs_width` in the corner (`shell.rs:5868`) reserves room.
- If `set_session_tabs` removes the selected session tab, the panel selects `Files` and emits
  `PanelEvent::Tab(Files)` (R1.2, R2.8).

### 1.3 Per-session state (shell)

The shell owns `panel_sessions: HashMap<i64, SessionPanelState>` keyed by session id
(`workspace.active` id):

```rust
struct SessionPanelState {
    events_open: bool,
    /// Last tab chosen while this session was in view, if it was a session tab.
    session_tab: Option<RightTab>,
    /// Agents tab: the agent being viewed (tool_use_id), None = list.
    agent: Option<String>,
}
```

On session switch the shell computes `SessionTabs` for the new session (agents from its
conversation, `events_open` from the map), pushes them, and if the new session's state has a
`session_tab` that still exists, selects it; otherwise, if the panel is on a session tab, selects
`Files`. Not persisted: restart starts with no Events tab and Agents only if the restored
transcript has agents.

## 2. Events (M1)

### 2.1 Capture in core

New module `monocode-core/src/provider/raw_log.rs`:

```rust
pub struct RawFrame {
    pub at_ms: u64,
    pub direction: Direction,     // Received | Sent
    pub summary: String,          // "system/hook_response SessionStart:startup", "assistant text", ...
    pub json: Arc<str>,           // compact JSON, truncated at 64 KiB with a marker
    pub shown: bool,              // produced at least one transcript-visible event
    pub hook: bool,               // system subtype hook_* (filter "Hooks")
}
pub struct RawLog { frames: VecDeque<RawFrame>, cap: usize /* 2000 */, revision: u64 }
pub type RawLogHandle = Arc<Mutex<RawLog>>;
```

- Tap: the read loop at `provider.rs:2283` (`let events = protocol.frame(value, &mut stdin)`):
  when the request carries `raw_log: Option<RawLogHandle>` (set only while the Diagnostics
  toggle is on), push a `RawFrame` after `frame` returns, with `shown` computed from the events
  (`Text`, `Reasoning`, `Tool`, `Approval`, `Question`, `Interjection`, … any variant the
  transcript renders → true; bookkeeping such as usage or status only → false). Sent frames:
  wrap `write_json` for Claude stream-json in the same place (open question 2).
- The handle is created per session by the GPUI side and passed in the run request, so it
  survives turns (a new process per turn reuses the session's handle).
- Cost when off: one `Option` check per frame. When on: one `to_string` per frame (already
  parsed `Value`) and a bounded deque; no channel traffic.

### 2.2 UI

New `monocode-gpui/src/events_pane.rs` (`EventsPane` entity): holds the session's handle, a
filter (All / Not shown / Hooks), expanded row index, and a 250 ms timer that runs **only while
the Events tab is visible**, re-reads the deque when `revision` changed and notifies.
Rows: time (tabular, `ink .45`), summary, right-aligned "not shown" in `--warning` when
`!shown`. Expanded row: pretty JSON in the code-block frame (monospace 12/20) with Copy. Header
actions: filter segmented control, Save .jsonl (`cx.prompt_for_new_path`, writes the kept frames,
one per line). Uniform-height list (`uniform_list`) for the 2,000 rows.

Menu: `shell/session_groups.rs:522` `session_menu_items` adds "Show raw events" when the setting
is on; it sets `events_open = true`, pushes session tabs and selects `Events`, opening the panel.

Setting: `settings` gains a Diagnostics group (open question 1) with
`keep_raw_events: bool` (default false) in the GPUI preferences; turning it off drops every
handle (frees memory) and closes open Events tabs.

## 3. Agents tab (M2)

New `monocode-gpui/src/agents_pane.rs` (`AgentsPane`), rendered by `RightPanel` for
`RightTab::Agents`. It reads the in-view session's agents through the contract in §4 and
reuses transcript rendering:

- List: `transcript/tasks.rs:358` `agent()` row in a panel variant (full panel width, second line
  for current step / report, timer). Groups per R2.2.
- Agent view: header (‹, mascot, name, timer, Stop), brief, then `agent_trail` (:656) with
  nested agents as rows; live updates come from the same transcript revision the chat uses.
- Open from transcript: the transcript agent row gets a hover "Open" button emitting
  `TranscriptEvent::OpenAgent(tool_use_id)`; the shell sets `SessionPanelState.agent`, selects
  Agents and opens the panel.
- Sidebar child rows: `shell/project_tree/render.rs:955` `tree_session_row` renders up to 5
  running/finished agents of a running session beneath it (mascot 12, name, timer or check),
  "+N more" after that; clicking one does the same as Open. Data via the same contract,
  read from the session's live summary the tree already observes (the rails use
  `Wait::Subtasks`, `session_mark.rs:116`).
- Stop: `AgentsPane` emits `StopAgent(task_id)`; the conversation forwards it to the provider
  as Claude `control_request` `{"subtype":"stop_task","task_id": …}` (same request as
  `provider/lifecycle.rs:268`, one task). Hidden for providers without it.

## 4. Contract needed from `12-04-overhaul-agents`

This task does not build the subagent model. It needs, per agent in a session, readable from the
GPUI side without parsing frames again:

| Field | Type | Meaning |
|---|---|---|
| `key` | `String` | Stable id: the Task tool call's `tool_use_id` (also the `AgentRun.ids[0]` provider id when known). |
| `parent` | `Option<String>` | `key` of the parent agent for nested subagents; `None` under the main thread. |
| `kind` | `Subagent \| Teammate` | Teammate = Agent Team member (`in_process_teammate`). |
| `name`, `agent_type`, `model` | `Option<String>` | As on `AgentRun` (`tool/tasks.rs:100`). |
| `state` | `Running \| NeedsInput \| Completed \| Failed \| Cancelled` | NeedsInput when the agent waits on an approval/question. |
| `started_at`, `finished_at` | `u64` ms, `Option<u64>` | For the timer and durations. |
| `steps`, `failed_steps` | `usize` | The "66 steps, 7 failed" meta. |
| `current` | `Option<String>` | One line: the running step's text, else the latest prose line. |
| `report` | `Option<String>` | The final result text (first line shown in the list). |
| `brief` | `String` | Already on `AgentRun`. |
| `trail` | `&AgentRun` | Full steps for the agent view (existing `AgentRun.steps`). |
| `unread` | `usize` | Teammates only: messages since last viewed. |

Where: on `AgentRun` (extend `tool/tasks.rs:100`) so it persists with the tool call, plus a
session-level accessor `fn agents(&self) -> Vec<AgentSummary>` on the conversation (or
`TranscriptView`) that walks rows with `Panel::Agent`. Update signal: the existing transcript
revision / `cx.notify` on the conversation is enough; no new event type. Teammate messages (M3)
need a transcript row kind for "teammate message" (from, to, text) — request it from
`overhaul-agents` too, or add it in M3 if that task does not.

If the agents task lands a different shape, M2 adapts its reader; the fields above are the
minimum the boards show.

### 4.1 Reconciled with `overhaul-agents` (2026-12-05)

The agreed contract is `AgentSummary` in `12-04-overhaul-agents/design.md` §5 and §5.1. M2 reads
those names: `tool_id` (key), `parent_tool_id` (nesting, added there for this panel), `ended_at`,
`current_step` (render to one line), `elapsed_ms`, and the `AgentRun` trail through the row index
from `TranscriptView::agent_runs(now)`. Liveness comes from `TranscriptView::is_live_agent`.

Derived here, not in core: **needs input** (a pending approval or question owned by that run;
`ToolState` has no such variant, `tool.rs:14`) and teammate **unread** counts (panel view state).
M3 adds `kind: Subagent | Teammate` to `AgentSummary` (serde-default `Subagent`) and the teammate
message row kind, after capturing a real teammate frame.

## 5. Agent Team (M3)

- Core: classify `in_process_teammate` as `TaskKind::Teammate` (`provider.rs:163`); keep
  `BackgroundTask` for the composer roster; add `status`, `doing`, `unread` to the roster entry
  (or read them from the §4 summary by id).
- Composer: `conversation/background_tasks.rs:34` `background_shelf` renders teammates first with
  coloured status text and `live_clock` (:172); clicking opens the Agents tab on the teammate.
- Transcript: teammate messages as `interjection` dividers with a mascot and "A → B".
- Teammate view: a compact composer at the bottom (`composer_box.rs`, no access pill) that sends
  to the teammate. The send path depends on how Claude exposes teammate messaging; if the CLI has
  no input for it, ship M3 without the input and record the gap (risk §9).

## 6. Diff comments (M4)

- `diff_view.rs:279` `Comment` stays the open editor; add
  `pending: Vec<PendingComment { id, path, line: Line, text, sent: bool }>` on `DiffView`.
  `add_comment` (:961) pushes to `pending` instead of emitting `DiffEvent::Comment`.
- Rendering: a pending comment draws under its line (inset card, `ink .06` fill, 12px text,
  "not sent" / "sent" label, Edit and Delete for unsent).
- `ReviewPane` (`review.rs`) shows the send bar when any visible `DiffView` has unsent comments:
  "N comments not sent · Send to Claude" (provider label of the owning session). Send joins
  `diff::format_comment` (`monocode-core/src/diff.rs:159`) for each, in file then line order,
  separated by a blank line, and emits the existing `ReviewEvent::Comment(text)` once; then
  marks them `sent`. `shell.rs:2725` (`add_to_chat`) and `monos/changes.rs:447` stay unchanged.
  Decide in implementation whether Send should also submit (the board says "send"): default
  **insert into the composer and submit**, through the same path as a typed message.
- Pending comments live in the `ReviewPane` entity (per review), dropped when it closes, with a
  confirm dialog (`modal.rs`) if unsent ones exist.

## 7. External sessions (M5, split task)

Recorded for the split task, not built here: scan every Claude config dir
(`accounts.rs:114` `CLAUDE_CONFIG_DIR` per account, plus the default) `projects/*/*.jsonl`
read-only; map dir names back to cwd via `cloud_sessions::claude_project_dir_name`; exclude ids
present as `Session.provider_id` (`store.rs:105`); titles from the first user message or
`summary` entries; a background indexer feeding `search::messages`-style hits with a cancel
flag; Codex via app-server `thread/list`. Import = create a Session with `provider_id` and a
transcript converted from the jsonl (no converter exists today).

## 8. Persistence

| State | Where | Persisted |
|---|---|---|
| Session tabs, selected session tab, agent in view | `Shell.panel_sessions` | No |
| Raw frames | `RawLogHandle` per session | No (memory, 2,000 cap) |
| Diagnostics toggle | GPUI preferences | Yes |
| Pending diff comments | `ReviewPane` | No |
| Agent data | `AgentRun` on the tool call | Yes (owned by overhaul-agents) |

## 9. Risks

- Teammate messaging input (M3) may have no CLI entry point; ship read-only if so.
- Raw frame JSON can contain file contents and secrets; it stays in memory and is only written
  when the user saves it. Save dialog default name `<session>-events.jsonl`.
- Tab strip width: the corner reserves width for project tabs; adding the session segment can
  push the diff stat. Test at panel width `WIDTH_MIN` (220).
- `RightPanel` is cached in the corner (`shell.rs:5868`): session tab changes must `notify` the
  `ProjectTabs` entity, not only the panel.

## 10. Rollback

Each milestone is one PR and reverts on its own. M1's enum variants are never persisted, so a
revert leaves no stale state.
