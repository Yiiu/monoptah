# Code map: right panel, review comments, search, raw frames (2026-12-05)

Read-only survey for `12-04-overhaul-panel`. Paths are relative to `crates/`.

## Right panel and its tabs

- `monocode-gpui/src/right_panel.rs:64` `enum RightTab { Files, Changes, Graph, Terminal, Codespace }`.
  Labels at :76 (Files = "Explorer", Graph = "History"). `normalize` (:88) keeps only Files and
  Graph in the saved order: Changes has no tab (the title-bar diff stat opens it, :200
  `diff_stat`), Terminal and Codespace are never saved.
- `right_panel.rs:270` `struct RightPanel`: one per window, owns Explorer / Changes / History /
  Codespace entities, `tab`, `order`, `terminal_tab`, `codespace_title`, drag + reveal state.
- `right_panel.rs:391` `tabs()`: saved order, Terminal inserted at index 1 when it lives in the
  panel. `:436` `select()` emits `PanelEvent::Tab`. `:565` `tab_strip()` draws the strip with
  `project_tabs::tab_button` (`project_tabs.rs:73`); only the selected tab unfolds its label
  (`tab_label_width`, :35).
- `right_panel.rs:986` `Render`: `match self.tab` picks the pane; Terminal is painted by the
  shell over an empty pane.
- `shell.rs:2399` `ensure_right_panel`: builds the panel from `workspace.right_panel_tab` and
  `workspace.right_panel_tabs` (`workspace.rs:149-151`, normalised at :786).
- `shell.rs:2484-2496`: `PanelEvent::Tab` saves the tab to the workspace **except Codespace**
  ("belongs to a startup, not to the saved layout"). This is the pattern for temporary tabs.
- `shell/cloud_start.rs:500-520`: opening the Codespace tab remembers the previous tab and
  open state (`codespace_return`) to restore it later. Same pattern fits Events.
- `shell.rs:5868` `panel_toggle`: the Rounded corner renders `RightPanel.tabs` (the
  `ProjectTabs` entity, `right_panel.rs:252`) cached at `project_tabs_width`.

## Subagents and background tasks (data the Agents tab reads)

- `monocode-core/src/tool/tasks.rs:8` `enum Panel { Tasks(TaskList), Agent(AgentRun) }`;
  `:100` `AgentRun { ids, name, model, agent_type, brief, steps }`; `:116` `AgentStep`.
  A subagent lives on its Task tool call: `tool.panel = Some(Panel::Agent(..))`
  (`monocode-core/src/provider/tasks.rs:181`). Child frames are routed by
  `parent_tool_use_id` (`provider/tasks.rs:376`).
- `monocode-core/src/provider.rs:163` `enum TaskKind { Shell, Agent, Monitor, Workflow, Other }`,
  `:173` `BackgroundTask { id, description, kind, agent, command, started_at }`. Teammates
  (`in_process_teammate`) currently fall into `Other` (per the board note; no `teammate`
  string exists in core).
- `monocode-gpui/src/conversation/background_tasks.rs:34` `background_shelf`, `:117`
  `background_row`, `:172` `live_clock`: the composer's "N background tasks" block that the
  Team roster reuses.
- `monocode-gpui/src/transcript/tasks.rs:358` `agent()` row, `:656` `agent_trail()`,
  `:889` `agent_step()`: the transcript subagent row and its trail, reusable in the panel.
- `monocode-core/src/provider/lifecycle.rs:268`: Claude `control_request` `stop_task` is
  already sent for every background task on Stop. A single-task stop reuses the same request.
- Sidebar: `monocode-gpui/src/shell/project_tree/render.rs:955` `tree_session_row`; the
  "Waiting on N subtasks" reason is `Wait::Subtasks` (`session_mark.rs:116`).

## Diff comments

- `monocode-gpui/src/diff_view.rs:279` `struct Comment` (one open composer at a time),
  `:927` `open_comment`, `:961` `add_comment` → `DiffEvent::Comment(text)` immediately.
- Text format: `monocode-core/src/diff.rs:159` `format_comment(path, line, comment)`.
- `review.rs:142` `ReviewEvent::Comment`, forwarded at :1499-1540 ("a comment is not a write").
- `shell.rs:2725`: `ReviewEvent::Comment(text)` → `add_to_chat(owner, text)`: each comment goes
  into the composer of the session that owns the review pane, one by one.
- The diff with line comments is the **review pane** beside the chat (`review.rs`, holds Files /
  Changes / commit tabs), opened from the right panel's Changes list (`changes.rs`). The right
  panel itself shows the file list, not hunks.
- `monos/changes.rs:447` also consumes `ReviewEvent::Comment` (Mono chats).

## Global search

- `monocode-gpui/src/search.rs:1` `SearchView` (full page or floating panel); `Sources` (:31)
  holds `summaries: Vec<Session>`, `live` rows, projects, files.
- `monocode-core/src/search.rs:13` `Scope { All, Conversations, Files, Projects }`, `:35`
  `Target { Conversation, Message, File, Project }`, `:48` `Hit`, `:71` `grouped`, `:181`
  `titles`, `:375` `messages` (cancellable with `AtomicBool`), `:271` `snippet`.
- No code reads Claude's `projects/*.jsonl` into a transcript, and nothing calls Codex
  `thread/list`. Related helpers: `cloud_sessions::claude_project_dir_name` (used by
  `context/restore.rs:3`), `cloud_sessions/convert.rs` installs a jsonl so `claude --resume <id>`
  works. Claude config dirs are per account (`accounts.rs:114`, `CLAUDE_CONFIG_DIR`).
- `store.rs:100` `Session { provider, cwd, provider_id, surface, .. }`: `provider_id` is the
  Claude session id / Codex thread id, so "already imported" = a Session with that
  `provider_id`.

## Raw frames

- `monocode-core/src/provider.rs:2283` `let events = protocol.frame(value, &mut stdin);` in the
  read loop: the one place every decoded provider frame passes, with the events it produced.
  `:506` `Protocol::frame`. Codex frames are already summarised to stderr at :2269
  (`provider-frame method=...`), nothing is kept.
- Session context menu: `shell/session_groups.rs:522` `session_menu_items`.
- `frame_log.rs` is GPUI draw profiling, unrelated.
