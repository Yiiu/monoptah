# Right panel integration

## Goal

Give the right panel two session-scoped tabs (Agents, Events) beside the existing project tabs,
show Agent Team teammates where background tasks already show, let diff comments be collected
and sent as one message, and make sessions started in a terminal findable in global search, as
approved on design page "6 右侧面板整合" (Artideck `native-ui`, page `overhaul-panel`, boards
`panel-*`, source `.artideck/artifacts/artboard/native-ui/pages/overhaul/panel.html`).

Parent: `12-04-session-overhaul`. Code map: `research/code-map.md`.

## Principle (board panel-anatomy)

The right panel stays a project tool. Only two new tabs belong there, both session-scoped:
Agents and Events. Everything else goes into existing places: diff comments into the review
pane's Changes, external sessions into global search, plan cards and hook details stay in the
transcript.

## Milestones (each its own PR, in this order)

| # | Milestone | Boards | Depends on |
|---|---|---|---|
| M1 | Session tab segment + Events tab | panel-anatomy, panel-events | — |
| M2 | Agents tab (list, one subagent, sidebar child rows, Open from transcript) | panel-agents, panel-agent | M1; `12-04-overhaul-agents` data contract (design.md §4) |
| M3 | Agent Team roster and teammate conversations | panel-team | M2 |
| M4 | Diff comments collected and sent in one message | panel-review | — (can run in parallel with M1–M3) |
| M5 | Sessions started in a terminal, in global search | panel-import | — → **split into its own child task** `overhaul-session-import` (see Decisions) |

## Requirements

### M1 · Session tab segment (panel-anatomy)

- R1.1 The tab strip shows the project tabs (Explorer, History, Terminal when docked) as today,
  then a 1px vertical divider, then the session tabs of the session in view. The divider and the
  session segment are absent when the session has no session tab.
- R1.2 Session tabs follow the session: switching sessions keeps the project tabs and replaces
  the session segment. If the selected tab is a session tab the new session lacks, the panel
  selects Explorer.
- R1.3 Session tabs are never part of the saved tab order and never saved as the panel's tab
  (same rule as Codespace). Only the selected tab unfolds its label (existing rule).
- R1.4 The diff stat (`+61 −27`) and panel toggle keep their place and behaviour.

### M1 · Events tab (panel-events)

- R1.5 Setting "Keep raw provider events" in a Diagnostics group of Settings, default off.
  While off, no frames are kept and the menu item is hidden.
- R1.6 Session context menu → "Show raw events" opens a temporary Events tab for that session
  (session segment, with ×). Closing it removes the tab; it is not restored after restart.
- R1.7 Per session, the last 2,000 provider frames (both directions where available) are kept in
  memory, each with time, a one-line summary, and whether the transcript showed it. Frames that
  produced nothing visible are labelled "not shown" in warning colour.
- R1.8 Filters: All, Not shown, Hooks. Clicking a row expands its full JSON (pretty-printed,
  monospace). Actions: Copy (row JSON), Save .jsonl (all kept frames of the session).
- R1.9 The list follows new frames while scrolled to the bottom and stays put otherwise.

### M2 · Agents tab (panel-agents, panel-agent)

- R2.1 When the session has at least one subagent or teammate, an Agents tab appears in the
  session segment. Its badge shows the number running; the badge turns warning-coloured when
  any agent needs the user.
- R2.2 The list groups agents: Running, Needs you, Done, Failed (empty groups hidden). With an
  Agent Team present, two sections first: Teammates, Subagents.
- R2.3 Each row reuses the transcript subagent row (mascot, name, right-aligned model and step
  count) plus a second line with the current step (running) or the report's first line (done);
  running rows show an elapsed timer in `--running` colour; failed rows use the fail colour.
- R2.4 Clicking a row opens that agent: header with ‹ (back to list), mascot, name, timer and a
  Stop button (running only); the brief; every step and intermediate text streaming live;
  nested subagents as nested subagent rows; footer "Subagents are read-only. Reply in the main
  chat."
- R2.5 The transcript subagent row gains an Open action on hover that opens the panel on that
  agent (opening the panel if closed).
- R2.6 Stop stops only that subagent (Claude `stop_task`); the row then settles as cancelled.
- R2.7 The sidebar tree lists a running session's subagents under it (mascot, name, timer,
  check when done) instead of only "Waiting on N subtasks"; clicking one opens the Agents tab
  on it.
- R2.8 Switching to a session without agents while on Agents selects Explorer (R1.2).

### M3 · Agent Team (panel-team)

- R3.1 Teammates (`in_process_teammate`) are recognised as their own task kind, not `Other`.
- R3.2 The composer's background-tasks block lists teammates with name, coloured status text
  (Working / Needs you / Idle), what they are doing, a timer and an unread count, in the
  existing "N background tasks" style.
- R3.3 Messages between teammates and the lead appear in the lead's transcript as divider
  rows ("<from> → <to>" with the message), so coordination is visible.
- R3.4 Clicking a teammate opens it in the Agents tab (Teammates section). A teammate view has
  a message input at the bottom (subagents do not), which sends to that teammate.

### M4 · Diff comments (panel-review)

- R4.1 Adding a line comment in the review pane's diff keeps it on that line, labelled
  "not sent", instead of inserting it into the composer. It can be edited and deleted.
- R4.2 While any comment is unsent, a bar at the bottom of the review pane reads
  "N comments not sent · Send to <provider>". Send delivers all of them as one message, each
  with file and line, in diff order.
- R4.3 After sending, comments stay on their lines labelled "sent" (read-only) until the review
  pane closes, so the user can check each one against the agent's changes.
- R4.4 Unsent comments survive closing and reopening the review pane within the app run; they
  are dropped with a confirmation if the user closes the session's review with unsent comments.

### M5 · External sessions (panel-import) → own child task

Requirements are recorded here so the split task starts from them:

- R5.1 Global search (Ctrl+K) gets a group "Started in a terminal" after Conversations: Claude
  Code sessions from every configured Claude config dir (`projects/*/*.jsonl`) and Codex
  sessions, excluding any whose session id is already a Monoptah session.
- R5.2 Titles and branch are searchable immediately; message text is indexed in the background
  with visible progress; hits highlight the matching snippet.
- R5.3 A session whose file changed in the last 60 s is marked "Running in a terminal" and
  cannot be opened (avoid two writers).
- R5.4 Enter imports it as a normal session and opens it; Ctrl+C copies its resume command.
  Imported sessions appear only in Conversations afterwards.
- R5.5 External files are read-only: Monoptah never writes, moves or deletes them.

## Acceptance criteria

- [ ] M1: tab strip matches panel-anatomy in its four states (project only; with session tabs;
      Agents selected; after switching to a session without agents → Explorer). Session tabs never
      appear in `workspace.right_panel_tabs` or `workspace.right_panel_tab` after a restart.
- [ ] M1: with the Diagnostics setting on, Events matches panel-events: 2,000-frame cap, Not shown
      and Hooks filters, expandable JSON, Copy and Save .jsonl; with it off, no frames are kept.
- [ ] M2: Agents list and agent view match panel-agents / panel-agent; Open from a transcript row
      and from a sidebar child row land on the same agent; Stop ends only that subagent.
- [ ] M3: a session with an Agent Team shows the roster in the composer and teammate messages as
      dividers; a teammate can be messaged from its Agents view.
- [ ] M4: three comments on two files are sent as one message in diff order, then show "sent";
      no comment reaches the composer before Send.
- [ ] Every milestone: GPUI tests for the new behaviour pass on Linux CI; Native Dev screenshots
      compared with the boards are attached to its PR.

## Decisions

- Milestones M1–M4 stay in this task, one PR each, in the order above. M4 has no dependency and
  may be built in parallel by another agent.
- M5 becomes its own child task (`overhaul-session-import`): it needs a Claude-jsonl and Codex
  rollout → transcript importer, multi-account config-dir scanning and a background index, which
  is a separate body of core work with its own risks (privacy, file locking, performance).

## Decisions (user, 2026-12-05: "都按你推荐")

- M5 (external sessions in global search) is its own child task `12-05-overhaul-session-import`; it is out of this task.
- Diff comments are built in the review pane's diff (`review.rs` / `diff_view.rs`), not in the right panel's Changes list (open question 3).
- All other open questions below take their recommended default.

## Open questions (recommended default in bold)

1. Where does the Events setting live? Page 1's settings board puts raw events under a
   Diagnostics group. **Add a "Diagnostics" group at the end of Settings › General with the one
   toggle "Keep raw provider events"; `overhaul-hooks` does not add it.**
2. Do raw frames include what Monoptah writes to the agent (stdin)? **Yes for Claude stream-json
   user/control frames, labelled "sent"; Codex requests are summarised only.**
3. Review comments: the board draws them in the right panel's Changes, but hunks and line
   comments live in the review pane beside the chat. **Build it in the review pane's diff
   (`review.rs` / `diff_view.rs`); the right panel's Changes list stays as is.**
4. Unsent comments after an app restart: **not kept** (in-memory per review pane).
5. Agents tab for Codex sessions (Codex collab agents produce `Panel::Agent` too):
   **show them the same way; Stop only where the provider supports it (Claude).**

## Out of scope

- Building the subagent data model (running timer, current step, counts, report): owned by
  `12-04-overhaul-agents`; this task consumes it (design.md §4).
- New panels other than Agents and Events; History stays Git history.
- The Tauri app.
