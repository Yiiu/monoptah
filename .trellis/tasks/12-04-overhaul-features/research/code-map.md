# Code map for page 5 (read 2026-12-05, main 467606a0)

Line numbers are from this commit; re-check before editing.

## Message actions

- `monocode-gpui/src/transcript.rs:1598` `prompt_actions`: hover strip under a user bubble.
  Copy message, then "Edit last message" only when `provider::supports_rewind(kind)`, not Mono,
  not a side question, not streaming, and the row is the latest user row. Cloud and return gates
  (`checkpoint::gate::gate_at`, `gate_returned`) disable it with a tooltip reason.
- `monocode-gpui/src/transcript.rs:2505` `response_actions`: reply strip (Copy response,
  Save as note, Handoff `:2623`, Second opinion). Events go out as
  `response_actions::Request` (`ResponseRequest`), handled in
  `monocode-gpui/src/conversation.rs:2460` (e.g. `EditLastTurn` `:2469`).
- `monocode-gpui/src/response_actions.rs:46` `button(...)`: the 22px action button.

## Edit last turn / rewind (today)

- `monocode-core/src/provider/rewind.rs:37` `supports_rewind`: Codex, Pi, Omp, OpenCode. **Not
  Claude.**
- `rewind.rs:44` `rewind_last_turn(request, before_turn)`: Codex `thread/resume` then
  `thread/turns/list` (finds the last user turn) then `thread/revert {beforeTurnId}`; Pi
  `get_fork_messages` + `fork {entryId}`; OpenCode `opencode::rewind` (`opencode.rs:774`).
  `parked::discard_session` first so a warm process never resumes stale context.
  `RewindError.provider_may_have_changed` marks a destructive call that may have landed.
- `monocode-gpui/src/conversation/edit_last_turn.rs`: recall into the composer first, rewind
  only on resubmit; `store.prepare_edit_last_turn` / `validate_edit_last_turn` /
  `finish_edit_last_turn` (`monocode-core/src/store/edit.rs:84,177,209`) keep local rows and
  the provider in step, with a recovery guard (`edit_recovery_reason`, `:72`).
- `monocode-core/src/checkpoint/gate.rs:20` `Operation::{EditLastTurn, Fork, RestoreFiles}` and
  the cloud/return gating rules (`Fork` already exists as an operation, unused by UI).

## Files (checkpoints)

- `monocode-core/src/checkpoint.rs:1-7`: app checkpoints are git-backed recordings of the
  **session's outstanding work** (the latest recording covers everything since the last keep).
  There is no per-turn history to restore an arbitrary earlier turn.
- `checkpoint.rs:556` `status`, `:599` `file_diff`, `:610` `undo(session, cwd, relative)`,
  `:630` `keep`. `CheckpointFile { additions, deletions, undoable }` (`:35`) already gives the
  per-file +/− the rewind dialog lists; `undoable == false` means restoring could overwrite a
  change made outside the session.
- Claude's own per-message file history lives in `<CLAUDE_CONFIG_DIR>/file-history/<id>/`
  (`monocode-core/src/accounts/transfer.rs:27-53`).

## Claude sessions on disk

- Transcript: `<CLAUDE_CONFIG_DIR>/projects/<cwd-slug>/<id>.jsonl`, subagents and large tool
  results in `projects/<slug>/<id>/` (`accounts/transfer.rs:27`). Slug:
  `cloud_sessions/convert.rs:263 claude_project_dir_name`.
- `cloud_sessions/transcript_sync.rs:87 fork(jsonl, new_id)` rewrites every `sessionId`; used to
  fork a diverged cloud transcript. Reusable for an app-side fork.
- Chat launch: `monocode-core/src/provider.rs:1916-2016` (`--permission-mode plan` when
  `settings.plan`, `--resume <id>` or `--session-id <id>`). TUI launch:
  `monocode-core/src/tui_launch.rs:75-110` (`--resume`/`--session-id`).
- Account: `monocode-core/src/accounts.rs:114,144` sets `CLAUDE_CONFIG_DIR` per account; a resume
  command for a non-default account must carry it.
- Stored rows carry no provider message ids (`monocode-core/src/transcript.rs:47 Row`).

## Plan mode

- `monocode-core/src/provider.rs:1385`: when `settings.plan` (or ReadOnly), **every** approval is
  answered `Deny` before the UI sees it, including Claude's `ExitPlanMode` can_use_tool request.
- Claude approvals: `provider.rs:1307` routes `can_use_tool` (AskUserQuestion → `question`,
  else `approval`); `respond` `provider.rs:1425` writes
  `{"behavior":"allow","updatedInput":…}` or `{"behavior":"deny","message":…}` and passes
  `permission_suggestions` as `updatedPermissions` for "Session" (`:1494`).
- No `set_permission_mode` control request is sent anywhere today; the only control request the
  app sends is `interrupt` (`provider/lifecycle.rs:273`).
- `monocode-core/src/agent.rs:349 Approval`, `:362 Decision` (`Allow`, `Session`, `Deny`,
  `DenyWith(String)`, …).
- Approval takeover UI: `monocode-gpui/src/conversation/approvals.rs` (`approval_shelf :145`,
  `decide :316`, key handling `:343`, buttons `:542`).
- `monocode-gpui/src/conversation.rs:1438-1460, 1882`: `settings.plan` toggled by `/plan`.
- Existing plan card for host plans: `monocode-gpui/src/transcript/remote_plans.rs` (bordered
  card with Build), not used for Claude ExitPlanMode.

## Session menu

- `monocode-gpui/src/shell/session_groups.rs:522 session_menu_items`; "Copy session ID" submenu
  `:546` (Harness / Monoptah / Desktop database ID); handler `:813` writes to the clipboard.
- Surface (Chat vs TUI) is fixed per session: `monocode-core/src/surface.rs:7`, read with
  `Store::session_surface`, created with `create_with_surface` (`store.rs:839`); no setter.
  `store.rs:885 set_terminal_conversation(id, provider_id)` binds a TUI session to a provider id.
  `tui_caps(Kind::Claude).resume == true`; Codex has no TUI resume wiring (`surface.rs:52`).

## Transcript density and fold

- Preference `fold_finished_work` (`monocode-gpui/src/settings/preferences.rs:83`, default true
  `:194`), row in `settings/pages/chat.rs:64-77` with copy "Fold a finished reply's tool calls
  under \"worked for\"…" (inaccurate: it also folds intermediate prose).
- Applied in `TranscriptView` (`transcript.rs:2940-2965` sync, `:4297` `row.work = …`,
  `:3848`, `:6113`).

## Context

- `monocode-gpui/src/context_meter.rs:5 ring(ratio)`, drawn in `conversation.rs:4281` and
  `conversation/mono.rs:1519`.
- `monocode-core/src/context.rs:7 Usage { used, window, current, observed_at_ms }`; saved with
  `store.save_context_usage` (`store.rs:477`). Claude counts from stream usage
  (`provider.rs:464 claude_context_used`, compact boundary resets). No per-category data
  anywhere today.
