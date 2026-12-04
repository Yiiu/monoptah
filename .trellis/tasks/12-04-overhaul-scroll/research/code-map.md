# Code map: transcript scrolling, blocks and Escape (read 2026-12-05, main 9628662e)

All paths under `crates/monocode-gpui/src/`.

## The list

- `TranscriptView.list: ListState` (`transcript.rs:940`), rendered with GPUI `list(...)` at
  `transcript.rs:6622` inside the transcript root; the list has `.pt(px(TOP_INSET))` (20px,
  `transcript.rs:236`). Item `rows.len()` is the footer (`footer_ix`, `transcript.rs:2027`).
- Rows are flattened `UiRow { key: (usize, usize), body: Body, message, work, work_tail,
  thought_phase }` (`transcript.rs:210`). Every expandable block that spans several rows is a
  header row plus child rows; virtualization is per row.
- Scroll events already notify the view: `set_scroll_handler` in render (`transcript.rs:6526`)
  calls `cx.notify()`, so render runs on every scroll. `self.list.logical_scroll_top()` is read
  at the top of render (`transcript.rs:6494`) and gives `ListOffset { item_ix, offset_in_item }`.
- Overlays drawn after the list, absolutely positioned in the same root: trailing `canvas`
  probe calling `update_jump` / `update_outline` (`transcript.rs:6636`), `self.outline(..)`
  (outline rail), selection menu, link overlays, work item card, and the jump-to-bottom button
  (`transcript.rs:6650-6700`, bottom 8px, centered in the column or at its right end).
- `jump_to_bottom` (`transcript.rs:6437`), `update_jump` (`transcript.rs:6419`).

## Expandable blocks and their open state

| Block | Rows | Open state | Toggle |
|---|---|---|---|
| Work fold ("Opus 5.5 worked for 4m") | `Body::WorkLine { turn, expandable }` + rows with `work == true` | `work_folds: HashMap<turn, bool>` (`transcript.rs:902`) | click handler `transcript.rs:5624-5628` (`work_folds.insert(turn, !open); pause_following_tail(); rebuild(turn)`) |
| Tool group ("Ran 14 commands") | `Body::Phase { group, .. }` + `Body::Tool { group: Some(g) }` rows (and reasoning rows with `thought_phase`) | `phases: HashMap<group, bool>`, default `phase_opens(active)` (`transcript.rs:6478`) | `toggle_phase(group, open)` (`transcript.rs:6482`) |
| Assistant message fold | message rows by start | `expanded: HashSet<start>` | `toggle(start)` (`transcript.rs:6444`) |
| Long user message | one prompt row | `expanded_prompts: HashSet<start>` | `toggle_prompt(start)` (`transcript.rs:6452`) |
| Tool detail (error output, command chain) and subagent panel parts | inside ONE `Body::Tool` row | `agent_panels: tasks::AgentPanels` parts keyed by string (`transcript/tasks.rs:172`), `part_open(key, default)` | `toggle_agent_part(key, open, start)` (`transcript/tasks.rs:288`); error toggle at `transcript/tools.rs:446-470` |
| Running tool group | Phase rows shown in a bounded inner scroll window | `phase_scrolls`, `windowed_phases` (`transcript.rs:899-900`, built at `transcript.rs:4542-4566`) | n/a (header always visible) |

## Collapse and scroll anchoring

- `rebuild` restores the scroll after a splice (`transcript.rs:4583-4630`): keeps the top row by
  key; if that row is gone, falls back to the nearest surviving row of the same turn at or
  above it (`anchor_turn`).
- Closing animations: collapsing marks rows with closing `motions`; each frame
  (`transcript.rs:4918-4952`) remeasures them and, when a motion finishes, removes the row and
  splices the list. The anchor there is only the top row's key (`transcript.rs:4920-4923`); if
  that row is one of the removed rows, `position(..)` fails and **no re-anchor happens**, so
  GPUI's splice leaves the scroll on whatever now holds the old index: the viewport lands
  below the collapsed block with its header off screen. This is the bug on board
  `scroll-collapsed`.
- `closing_shrink` (`transcript.rs:2006`) only adjusts the follow-tail glide (list following
  the bottom). It is not the cause when the reader has scrolled up, but must keep working.
- Existing tests to keep green and to copy from: `closing_a_phase_keeps_its_header_and_final_frame_in_place`
  (`transcript.rs:7454`), follow tests `closing_work_above_the_answer_moves_it_one_way`
  (`transcript/follow_tests.rs:2016`), `the_line_being_read_never_moves_back_down_as_work_folds`
  (`:2101`), `a_line_being_read_that_folds_into_the_work_line_keeps_the_reader_in_its_turn`
  (`:2199`). Test window helpers: `chat`/`chat_mode` (`transcript/follow_tests.rs:13-40`),
  `row(role, text)`.

## Escape today

- Workspace binds `escape` → `shell::DismissMenu` (`shell.rs:290`, context `Workspace`).
- `shell/escape.rs`: dismisses one overlay per keystroke, then `stop_escape_target`
  (`shell/escape.rs:88-106`) calls `Conversation::dismiss_transient` and, if that closed
  nothing, `stop_if_busy` (stops the running turn).
- `Conversation::dismiss_transient` (`conversation.rs:3619-3640`): transcript selection →
  response menu → git/cloud picker → menu → visible approval.
- The composer status strip shows "Esc to stop" while busy.

## Keys

- Workspace bindings: `shell.rs:265-345`; `modifier` is `cmd` on macOS, `ctrl` elsewhere.
  `secondary-alt-up/down` are taken (FocusPaneUp/Down, `shell.rs:336-337`).
- Plain `alt-up` / `alt-down` are bound only in deeper contexts: `DiffReview`
  (`diff_view.rs:41-42`) and `FileEditor` (`file_editor.rs:78-79`). Nothing binds them in the
  composer (`input.rs`) or Workspace. `shift-escape` is unbound everywhere.
- User keymap overrides: `settings/keymap.rs` (`apply_keybindings`); a new bindable command
  needs a `command()` mapping to appear there (component-guidelines.md, "Actions and
  keybindings").

## Prompt outline (for Alt+↑ / Alt+↓)

- `transcript/outline.rs`: `outline.prompts` is kept up to date by `patched` (`:67`) whether
  or not the rail is visible; `measure_active` (`:102`) finds the prompt in view;
  `jump_to_prompt(prompt)` (`:164`) scrolls to it. The rail renders at `:188` and only when
  `outline_visible_at` (`:181`: not Mono, not document, ≥ MIN_PROMPTS, wide enough).

## Session context menu

- Built in `shell/session_groups.rs:537-560` (Pin, Rename, Copy session ID ▸, Link GitHub
  issue or PR…, …), handled by id at `shell/session_groups.rs:~800-835` (`"pin"`,
  `"copy-session-id"` …). `Conversation.transcript: Entity<TranscriptView>` is
  `pub(crate)` (`conversation.rs:233`).

## Preferences

- `settings/preferences.rs:26` `Preferences` (serde struct of bools such as
  `collapse_tool_groups`, `fold_finished_work`). A one-time hint flag belongs here.
