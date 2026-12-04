# Implement: Right panel integration

Requirements `prd.md`, design `design.md`, code map `research/code-map.md`. One PR per milestone,
in order M1 → M2 → M3; M4 can go in parallel. Each PR: branch from up-to-date `origin/main`,
title in `feat(native): …` form, PR template filled, Native Dev screenshots next to the board.

Before the first edit of each milestone: read `.trellis/spec/native/index.md`,
`component-guidelines.md`, `state-and-async.md`, `testing.md` (the jsonl manifests list them).

## Machine setup (this Windows machine)

```bash
# from the milestone's worktree; share the main checkout's build cache (no room to copy it)
export CARGO_TARGET_DIR=C:/dev/monoptah/crates/monocode-gpui/target
export RUSTUP_TOOLCHAIN=1.98.1      # default stable 1.93 cannot build gpui-pre
```

No `cargo nextest` here. Old clippy may report `nonminimal_bool` in untouched files; CI is the
judge for those.

## M1 · Session tab segment + Events tab

1. `crates/monocode-gpui/src/right_panel.rs`
   - `RightTab::{Agents, Events}`, `session_scoped()`, labels "Agents" / "Events", icons
     (`bot` / `list-bullet`; check `assets.rs` names). `normalize` drops them.
   - `SessionTabs`, `AgentsBadge`, `set_session_tabs`, `session_tabs()`; divider + session tabs
     in `tab_strip`; Events close ×; drag ignores session tabs; width helpers count them.
   - `Render`: `RightTab::Events` → `EventsPane`; `RightTab::Agents` → placeholder until M2
     (not reachable in M1 because `agents` stays `None`).
2. `crates/monocode-gpui/src/shell.rs`
   - `PanelEvent::Tab` guard (≈:2487): skip saving when `tab.session_scoped()`.
   - `panel_sessions: HashMap<i64, SessionPanelState>`; push `SessionTabs` on session switch
     and when the Events tab opens/closes; fall back to `Files` per design §1.3.
   - Corner width (`panel_toggle` ≈:5868, `project_tabs_width`) includes the session segment.
3. `crates/monocode-core/src/provider/raw_log.rs` (new) + `provider.rs`
   - `RawFrame`, `RawLog`, `RawLogHandle`; `raw_log: Option<RawLogHandle>` on the run request;
     push after `protocol.frame` (≈:2283); `shown` and `hook` classification; Claude sent
     frames at `write_json`.
4. `crates/monocode-gpui/src/events_pane.rs` (new): list, filters, expand, Copy, Save .jsonl,
   250 ms refresh only while visible.
5. `crates/monocode-gpui/src/shell/session_groups.rs` (≈:522): "Show raw events" when the
   setting is on.
6. Settings: Diagnostics group with "Keep raw provider events" (open question 1 default:
   Settings › General, last group). Preference field + wiring that creates/drops handles.
7. Tests
   - core `raw_log`: cap at 2,000 drops oldest; truncation marker over 64 KiB; `shown` false for
     a frame producing only usage/status; `hook` true for `system/hook_response`.
   - core: no frames kept when `raw_log` is `None`.
   - GPUI `right_panel`: session tabs never enter `tabs()` order or `normalize`; selecting a
     session tab emits `Tab` but the shell does not save it (shell test); removing the selected
     session tab selects `Files`; strip width at `WIDTH_MIN` keeps the diff stat visible.
   - GPUI `events_pane`: filters (All / Not shown / Hooks) count rows correctly; expand shows JSON.
   - GPUI shell: switching from a session with Events open to one without → Explorer; back →
     Events again (state kept per session).
8. Validate once:
   ```bash
   M=crates/monocode-gpui/Cargo.toml
   cargo fmt --manifest-path $M --all
   cargo clippy --locked --manifest-path $M -p monocode-core -p monocode-gpui --all-targets --profile native-dev -- -D warnings
   cargo test --locked --manifest-path $M -p monocode-core --profile native-dev --lib -- raw_log
   cargo test --locked --manifest-path $M -p monocode-gpui --profile native-dev right_panel -- --test-threads=1
   cargo test --locked --manifest-path $M -p monocode-gpui --profile native-dev events_pane -- --test-threads=1
   ```
9. Native Dev: `npm run native:dev -- --detach`; turn the setting on, run a Claude turn with a
   hook, open Show raw events; screenshot the strip and the pane; compare with `panel-anatomy`
   and `panel-events` (open the boards in Artideck, page `overhaul-panel`).

## M2 · Agents tab

Prerequisite: `12-04-overhaul-agents` merged, or its §4 contract fields available. If not, stop
and reconcile with that task's design before coding.

1. `crates/monocode-gpui/src/agents_pane.rs` (new): list grouped per R2.2 (Teammates /
   Subagents sections only when teammates exist), agent view per R2.4, reading the contract
   accessor.
2. `crates/monocode-gpui/src/transcript/tasks.rs` (≈:358 `agent`, :656 `agent_trail`): factor
   the row and trail so the pane reuses them at panel width; hover "Open" on the transcript row
   emitting `OpenAgent(key)`.
3. `crates/monocode-gpui/src/right_panel.rs`: `RightTab::Agents` renders `AgentsPane`; badge.
4. `crates/monocode-gpui/src/shell.rs`: compute `AgentsBadge` from the in-view conversation;
   handle `OpenAgent` (select Agents, set `SessionPanelState.agent`, open the panel).
5. `crates/monocode-gpui/src/shell/project_tree/render.rs` (≈:955): child rows under a running
   session (max 5 + "+N more"); click → OpenAgent.
6. Stop: `AgentsPane` → conversation → provider control `stop_task` for one task id
   (`crates/monocode-core/src/provider/lifecycle.rs` ≈:268 shows the request shape); add a
   core function for a single task and a test that it writes exactly one `stop_task`.
7. Tests (GPUI unless noted): list grouping and badge counts from a fixture transcript with
   running / needs-input / completed / failed agents; OpenAgent from transcript and from the
   tree lands on the same agent; switching to a session without agents → Explorer; core
   single-task stop request.
8. Validate once: fmt, clippy (as M1), `cargo test … -p monocode-gpui … agents_pane`,
   `… transcript::tasks`, `… project_tree`, core `… -- stop_task`.
9. Native Dev: a Claude turn that starts 3 parallel subagents (e.g. "research three topics in
   parallel with subagents"); screenshot list, agent view, sidebar rows; compare with
   `panel-agents` / `panel-agent`.

## M3 · Agent Team

1. `crates/monocode-core/src/provider.rs` (`TaskKind` ≈:163) + `provider/tasks.rs`: classify
   `in_process_teammate` as `Teammate`; tests with a recorded frame.
2. `crates/monocode-gpui/src/conversation/background_tasks.rs` (:34, :117, :172): teammate rows
   with status text, doing, timer, unread; click → OpenAgent.
3. Transcript teammate message dividers (use the row kind from overhaul-agents, else add one in
   `monocode-core/src/transcript.rs` + render via `interjection`).
4. `agents_pane.rs`: teammate view with bottom input, if a send path exists (design §5, risk).
5. Tests: classification; roster rendering order and status colours; divider text.
6. Validate once as above with filters `background_tasks`, `agents_pane`, core `teammate`.
7. Native Dev with an Agent Team session (needs Claude's agent teams feature enabled); compare
   with `panel-team`.

## M4 · Diff comments (parallel)

1. `crates/monocode-gpui/src/diff_view.rs` (:279 `Comment`, :961 `add_comment`):
   `pending: Vec<PendingComment>`; render under the line; edit / delete; no immediate emit.
2. `crates/monocode-gpui/src/review.rs`: send bar; Send joins
   `monocode_core::diff::format_comment` outputs in file/line order and emits one
   `ReviewEvent::Comment`, then marks sent; confirm on close with unsent comments (`modal.rs`).
3. Keep `shell.rs:2725` and `monos/changes.rs:447` unchanged (one event, one message).
4. Tests: three comments on two files → one `ReviewEvent::Comment` in diff order; none emitted
   before Send; sent comments stay visible and read-only; closing with unsent asks first.
   Update `review.rs:2424` test if its expectation of an immediate comment changes.
5. Validate once with filters `diff_view`, `review`.
6. Native Dev: edit two files, open the review, add three comments, Send; compare with
   `panel-review`.

## M5

Not in this task. Create child `overhaul-session-import` under `12-04-session-overhaul` with
`prd.md` R5.1–R5.5 and design §7 as its starting point.

## Review gate (each milestone)

Implementer hands the reviewer a checklist mapping each requirement (R1.x …) to `file:line` and
its test, per CLAUDE.md "Review once per request". CI (`native.yml`) must be green.

## Rollback points

After each milestone PR; reverting one PR removes that milestone only (design §10).
