# Design: Missing session features

Requirements: `prd.md`. File and line references: `research/code-map.md`. Every line number
must be re-checked when the milestone starts; the code moves.

Specs that apply to all milestones: `.trellis/spec/native/index.md` (then
component-guidelines, state-and-async, testing), `.trellis/spec/core/index.md` (then
persistence-and-compat, processes-and-platforms, error-handling, testing). Logic that is not
drawing goes in `monocode-core`; GPUI only renders and dispatches.

---

## M1 Tool-call density (R1)

**State.** New preference `tool_density: String` in `monocode-gpui/src/settings/preferences.rs`
next to `fold_finished_work` (`"all" | "failed" | "answers"`, default `"all"`, serde default so
old saved preferences load). Unknown stored values read as `"all"`.

**Settings row.** `settings/pages/chat.rs` Transcript group: insert a `self.segmented(...)` row
"Tool calls in chat" after "Fold finished work" with the description from the board ("Approvals,
questions, errors, hooks addressed to you and subagent cards always show."). Fix the
"Fold finished work" description to: "Fold a finished reply's work — tool calls and the text
between them — under \"worked for\". Turn off to keep everything inline."

**Transcript.** `TranscriptView` keeps `density` beside `fold_work` and syncs it in the same
preference sync (`transcript.rs:2940-2965`; add it to the early-return comparison, clear
measurements on change). Filtering happens where rows are built (`rebuild_rows`, around
`transcript.rs:4270-4310`), by skipping rows, never by deleting source rows:

| Body kind | all | failed | answers |
|---|---|---|---|
| user prompt | show | show | show |
| final answer prose of a turn | show | show | show |
| intermediate prose | show | show | hide |
| WorkLine / Phase header | show | show only if the turn shows any tool | hide |
| Tool, succeeded | show | hide | hide |
| Tool, failed or cancelled | show | show | show |
| Reasoning | show | show | hide |
| Interjection, Goal, ProviderSwitch, Milestone, subagent rows, approval/question rows | show | show | show |

Put the decision in a pure function `fn density_keeps(body: &Body, ctx: DensityCtx) -> bool` in
a new `monocode-gpui/src/transcript/density.rs` so it is unit-testable without a window. A tool's
failure comes from the row JSON `state` (`"failed"`/`"error"`/`"cancelled"`), the same field
`Row::cancel_running_tool` reads. A streaming turn's in-progress tool row always shows (the user
must see that something runs); filtering applies to settled rows.

Interaction with fold: density filters first; fold then folds what is left. With `answers`, fold
has nothing to fold.

**Risks.** Row keys and measurements: skipping rows must keep `row.key` stable per source row so
scroll anchoring does not jump; re-run the measurement clear like the fold toggle does.

---

## M2 Copy resume command (R2)

**Core.** New `monocode-core/src/resume_command.rs`:

```rust
pub struct ResumeInput<'a> { kind: Kind, provider_id: &'a str, cwd: &'a str,
    binary: &'a str, account_env: Option<(&'a str, &'a str)>, windows: bool }
pub fn resume_command(input: ResumeInput) -> Option<String>
```

- Claude: `<binary> --resume <id>`; Codex: `<binary> resume <id>`; others `None`.
- Windows: `Set-Location -LiteralPath '<cwd>'; [$env:CLAUDE_CONFIG_DIR='<dir>';] & '<binary>' --resume '<id>'`
  (single quotes, `'` doubled). POSIX: `cd '<cwd>' && [CLAUDE_CONFIG_DIR='<dir>' ]'<binary>' --resume '<id>'`
  (single quotes, `'` → `'\''`). Plain names (`claude`, `codex`) stay unquoted for readability.
- Reject an id that starts with `-` (same rule as `tui_launch.rs:99`).
- Binary: the command the app would launch (`crate::cli::launch(kind)` / the Providers command
  override); the account env comes from the account `apply` path (`accounts.rs:114,144`) — expose
  a helper that returns the `(var, dir)` pair instead of mutating a `Command`.

**GPUI.** `shell/session_groups.rs`: add `MenuAction::new("copy-resume-command", "Copy resume
command")` after the "Copy session ID" submenu (`:546`), disabled when `summary.provider_id` is
`None`, hidden for providers `resume_command` returns `None` for. Handler next to `:813`: build,
copy, show a toast with the command (reuse the existing toast/notice path the shell uses for
"Copied"; if none fits, the settings toast style from the kit `O.settingsToast`).

**Risks.** Quoting (paths with spaces, `'`, non-ASCII). Covered by core unit tests on both
syntaxes. Remote/cloud sessions: their cwd is not local; hide the item when the session's
location is not Local.

---

## M3 Continue in terminal view / chat view (R3)

**Core.** `Store::set_session_surface(id, Surface) -> Result<(), String>` writing the same
`agent:<id>` `$.surface` setting that `create_with_surface` writes (native db) and the shared
db's surface field (`store/shared.rs:769` path). Refuse when `!surface_supported()`.
When switching Chat → TUI also call `set_terminal_conversation(id, provider_id)`.

**GPUI.** Menu item per R3.1 in `session_groups.rs`. The handler: refuse while the session
streams (status check the shell already uses for "running"); close the open tab for the session;
write the surface; reopen the session (the shell's normal open path picks the view by surface).
TUI → Chat: the chat view loads the conversation from the Claude transcript the same way a
terminal session's history is imported today (find the existing import used for TUI sessions in
`shell/tui_sessions`); if no import exists, the chat view shows the stored rows (empty for a TUI
session) plus resumes the provider id, and the transcript import becomes a follow-up (note it in
the PR).

**Risks.** A TUI process still running must be stopped first (the PTY owns the Claude process);
the menu item stays disabled while the terminal process is alive, with the reason "Close the
terminal first".

**Split option.** If the TUI → Chat history import is missing, ship Chat → TUI only in this PR and
record TUI → Chat as a follow-up.

---

## M4 ExitPlanMode plan card (R4)

**Protocol (Claude, stream-json, `--permission-prompt-tool stdio`).**

- ExitPlanMode arrives as `control_request { subtype: "can_use_tool", tool_name: "ExitPlanMode",
  input: { plan: "<markdown>" } }`.
- Approve = `control_response` `{"behavior":"allow","updatedInput": input}` plus switching the
  mode. Two ways; the spike in implement.md M4.0 picks one against the installed CLI:
  1. `updatedPermissions: [{"type":"setMode","mode":"<acceptEdits|default|bypassPermissions>","destination":"session"}]`
     in the allow response (the CLI's own ExitPlanMode suggestions use this shape — check the
     request's `permission_suggestions`).
  2. A separate `control_request { subtype: "set_permission_mode", mode }` right after the allow.
- Keep planning = `{"behavior":"deny","message":"The user wants to keep planning."}`.
- Feedback = `Decision::DenyWith(text)` (already supported, `agent.rs:362`).

**Core.** In `provider.rs` approval routing (`:1307`), before the plan-mode auto-deny at `:1385`:
when `kind == Claude && tool_name == "ExitPlanMode"` emit a new `Event::PlanReview(PlanReview {
id, plan: String })` instead of `Event::Approval`, and store the request in `self.approvals` as
today. Add `Decision::ApprovePlan { mode: AccessMode }` (or reuse `Allow` plus a separate
`Event`/control for the mode; prefer the explicit variant). `respond` handles it per the spike's
choice. After approval set `self.request.settings.plan = false` and the chosen access so later
approvals follow the new mode, and emit an event the conversation uses to clear its `/plan` state.

**Persistence.** The plan block is a transcript row: role `"plan"` already exists in search
(`search.rs:300`) and remote plans (`remote/attachments.rs:184`). Store the ExitPlanMode tool row
as today and render it specially; store the outcome in the tool row JSON (`"planOutcome":
"approved:acceptEdits" | "kept" | "feedback"`). Older builds then still see a normal tool row.

**GPUI.**
- Transcript: render a tool row whose name is `ExitPlanMode` as the plan block: code-block frame
  (`transcript.rs:5078 code_block` look), header "Plan · N steps", markdown body via the existing
  markdown renderer, Maximize (open in the existing review/file pane or a modal reader) and Copy.
  Put it in `monocode-gpui/src/transcript/plan_block.rs`.
- Takeover: extend `conversation/approvals.rs` with a plan variant of the shelf: title
  "Approve this plan?", "then run with <mode>" meta, buttons Keep planning (Esc) / mode dropdown
  (shared `popover.rs` choice select) / Approve (Enter). Reuse `approval_button` and the key
  handling; Esc = Keep planning, Enter = Approve.
- On approve: `conversation.rs` clears `settings.plan`, sets the chosen access in the session
  settings (same path as the access pill), so the composer pills update.

**Provider differences.** Codex plan mode (`collaborationMode: plan`, `provider.rs:882`) has no
ExitPlanMode; unchanged. ACP/OpenCode plan modes unchanged.

**Risks.** Approving must not leave `settings.plan` true (or every later approval is auto-denied).
Test that path explicitly. Keep the auto-deny for all other tools in plan mode.

---

## M5 Fork (R5)

Fork never changes the original. It creates a new session whose stored rows are a prefix of the
original's and whose provider binding is a copy of the provider conversation cut at the same
point.

**Core: row prefix.** `Store::fork_session(id, upto_row: usize, title) -> Result<i64, String>`:
create a session with the same provider, cwd, project/folder, model settings; copy rows
`[0, upto_row)` (and their attachments, notes untouched); no provider id yet. Persisted in one
transaction. Lives in `monocode-core/src/store/fork.rs`.

**Core: provider cut** (`monocode-core/src/provider/fork.rs`, `pub fn fork_provider(request,
cut: Cut) -> Result<Option<String>, RewindError>` returning the new provider id; `Cut::BeforeUser
(n)` or `Cut::AfterReply(n)` where `n` is the ordinal of the user turn counted from the start of
the provider conversation):

- **Claude (app-side copy).** Read `<CLAUDE_CONFIG_DIR>/projects/<slug>/<id>.jsonl`, walk the
  main chain (entries without `isSidechain`, following `parentUuid`), count real user prompts
  (type `user`, not tool results, not `isMeta`, not `origin.kind == "task-notification"`), cut
  before the n-th prompt (BeforeUser) or after the last assistant entry before the (n+1)-th
  prompt (AfterReply). Write the kept lines with `transcript_sync::fork(jsonl, new_id)` to
  `<slug>/<new_id>.jsonl` (copy durable, transcript last, like `accounts/transfer.rs`). Verify:
  the n-th prompt's text must equal the stored row's text; otherwise refuse ("This conversation's
  history does not match the saved transcript") — never fork on a guess.
  Alternative to evaluate in the M5.0 spike: `claude --resume <id> --fork-session
  --resume-session-at <uuid>`; keep the app-side copy if the flags are missing or unstable.
- **Codex.** Use the app-server's fork method if the targeted protocol has one (look for
  `thread/fork` in the adapter's protocol version; spike M5.0). Without it, Codex fork is
  disabled with the reason "Codex cannot fork a conversation yet"; do not replay history into a
  new thread.
- **Pi/Omp.** `get_fork_messages` + `fork {entryId}` (`rewind.rs:93-100`) already returns a new
  session id; select the entry for the cut instead of the last one.
- **OpenCode.** Mirror `opencode::rewind` with its fork endpoint if it has one, else disable.

**GPUI.**
- `transcript.rs prompt_actions`: add Rewind to here and Fork from here buttons (icons `undo`,
  `git-branch`; App has no fork/rewind icons) for any user row `>= base`, gated by
  `gate_at(.., Operation::Fork, ..)` / `gate_returned`, disabled while streaming. Emit
  `ResponseRequest::Fork { row, cut }`.
- `response_actions`: add "Fork from this reply" after Second opinion.
- `conversation.rs` handles `Fork`: run core fork on the background executor, then ask the shell
  to open the new session in a new tab and (BeforeUser) prefill its composer with the message and
  attachments (the restored-prompt path `enqueue_restored_prompt` / `install_transfer`).

**Risks.** Mapping a row to a provider turn is the hard part: the app's rows may include
app-only rows (Mono, side questions, notices) and the provider transcript may include compaction
boundaries. Count only rows the provider also has (`role == "user"` with `first`), and refuse on
mismatch. Compacted Claude conversations: cutting before a compact boundary loses the summary
context; refuse forks before the last `compact_boundary` with a reason.

---

## M6 Rewind (R6)

Rewind = archive copy + provider rewind to the cut + local truncation + optional file restore +
recall into the composer.

**Order of operations (data-loss safe):**

1. Reserve the conversation (the edit path's reservation, `edit_last_turn.rs` State).
2. **Archive copy first:** `Store::fork_session(id, all_rows, "<title> (before rewind)")` with
   the provider cut "everything" (copy of the provider transcript), then archive it. If this
   fails, stop; nothing changed.
3. Provider rewind to the cut:
   - Claude: rewrite is not needed — fork to a new provider id at the cut (M5 Claude copy) and
     rebind this session to it (`provider_id` swap). The original JSONL stays untouched (it now
     belongs to the archived copy).
   - Codex: `thread/revert {beforeTurnId}` with the turn id found by ordinal from
     `thread/turns/list` (extend `rewind_last_turn` to take a target ordinal).
   - Pi/Omp: fork at the selected entry and rebind. OpenCode: existing last-turn rewind only.
4. Local truncation: `prepare_edit_last_turn`-style snapshot generalised to any row
   (`store/edit.rs` → `prepare_rewind(id, row)` / `finish_rewind`), with the same recovery flag if
   the provider step may have changed (`RewindError.provider_may_have_changed`).
5. Files (only when chosen):
   - Rewinding to the **latest** user message: app checkpoint `undo` (`checkpoint.rs:610`) for the
     files listed; `undoable == false` files are skipped and listed as kept.
   - Rewinding further back: Claude only, via Claude's file history (SDK file checkpointing:
     `rewind_files` control request with the user message uuid, needs file checkpointing enabled
     at launch). Spike M6.0 confirms; if unavailable, "Conversation and files" is offered only for
     the latest message, with the reason for others ("File history for earlier messages is not
     available for this provider").
6. Put the message back into the composer (existing recall path).

**Dialog.** `monocode-gpui/src/conversation/rewind_dialog.rs` on the shared modal
(`modal.rs:135` card at w 440, radio options `modal.rs:244`), file list with +/− from
`CheckpointFile` and the right panel's diff-stat style (`right_panel.rs:204`).

**Risks.** This is the only destructive feature: every step after 2 must be recoverable from the
archived copy, and a failure after step 3 sets the recovery guard (as edit-last-turn does) so the
next send cannot append to an inconsistent context. Tests must cover: failure at each step, the
archived copy being complete, `undoable == false` files untouched.

---

## M7 Context breakdown (R7, P3)

**Spike first (M7.0).** Find a structured source for Claude: a `control_request` subtype for
context usage in the installed CLI (search the CLI's stream-json control subtypes), else the
`/context` command's output in stream-json (`local_command_output`/system frame) parsed into
categories. Codex: `thread/tokenUsage` style events only give totals → total only.

**Core.** `monocode-core/src/context.rs`: `pub struct Breakdown { categories: Vec<(Category,
u64)>, auto_compact_at: Option<u64> }`, `Category::{Messages, ToolResults, SystemAndTools,
Memory, Mcp, Hooks, Free}`; parser for the spike's source; `Event::ContextBreakdown`. Hooks bytes
come from child `12-04-overhaul-hooks` (additionalContext sizes) when it has landed; until then
the Hooks category is omitted.

**GPUI.** Make the ring (`conversation.rs:4281`) a button that opens a popover (`popover.rs`)
with the bars from the board, total, threshold and "Compact now" (sends `/compact` through the
existing command path).

**Risk.** Requesting the breakdown must not disturb a running turn: only request when idle, or
show the last known value.

---

## Cross-cutting

- Gating: every history-rewriting action (fork, rewind) uses `checkpoint::gate` with the right
  `Operation`; disabled controls keep the tooltip pattern of "Edit last message (unavailable)".
- Remote (host) sessions: fork/rewind/resume-command/surface switch are hidden for sessions whose
  location is not Local until the host protocol supports them.
- Strings: English UI copy as on the boards; no new hard-coded colours (use theme tokens).

## Rollback

Each milestone is its own PR and can be reverted alone. M1 and M2 add a preference / menu item
only. M4 changes plan-mode approval routing: reverting restores auto-deny. M5/M6 add new store
functions and files; existing sessions are untouched except by an explicit user action.
