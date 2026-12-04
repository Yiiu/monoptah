# Design: Folding and observability

Requirements: `prd.md`. Code facts and wire shapes with line numbers: `research/code-map.md`.
Defaults for Q1–Q5 in `prd.md` are assumed here.

## 1. Overview

| Requirement | Core (`monocode-core`) | Runtime (`monocode-gpui/src/runtime.rs`) | GPUI view |
|---|---|---|---|
| R1 wake turns | `Event::Wake(Wake)` from the Claude protocol | wake row (interjection with `wake` field), receipt split per run | turn boundary `Row::starts_turn()`, `Body::Wake` divider |
| R2 API retry | `Event::Retrying(Retry)` | forwarded in the update, not saved | live tail notice + warning status strip |
| R3 slash output | `Event::CommandOutput(String)` | row role `command-output` | `Body::CommandOutput` in the code-block frame |
| R4 silence | — | — | quiet timer in `ConversationView`, live tail notice + strip |
| R5 user bubble | `paste::looks_like_log` (pure fn) | — | clamp rule 12 lines / 2 KB → 8 lines + "Show all N lines", monospace |

## 2. Wake turns (R1)

### 2.1 Detecting a wake (core)

The wire order is `result` → `system/task_notification` → `system/init` → assistant output →
`result{origin.kind: "task-notification"}` (code-map §1). There is no user frame.

1. **Collect.** In `provider/tasks.rs` (terminal branch, ~:479-496), when a root task's
   `task_notification` arrives **after a result** (`self.claude_result_seen`), push a
   `WakeTask` onto a new `Protocol` field `claude_pending_wake: Vec<WakeTask>`. Take the task
   kind from the `remove_claude_task(id)` return value *before* it is dropped
   (`Some(TaskKind::Shell)` → shell, `Some(_)` → agent/monitor/workflow/other, `None` → other).
   Ignore `ambient` tasks (already returned early). A notification before the result is part of
   the running run and is not collected.
2. **Emit.** In `provider.rs` at the run-start branch (`starts_message && self.claude_result_seen`,
   ~:621-631), before `set_claude_turn_activity(Running)`:
   - if `steer_started` → clear `claude_pending_wake` (Q3: the user message is the boundary);
   - else if `claude_pending_wake` is non-empty → push
     `Event::Wake(Wake { tasks: take(&mut self.claude_pending_wake) })` into `activity_events`
     first, so the wake precedes every row of the run.
3. **Clear** `claude_pending_wake` when the protocol finishes (`Done`), on Stop, and when a
   replayed notification result (`num_turns == 0`) is seen, so nothing leaks into the next
   request. A fresh `Protocol` per request already resets it.

Types (core, next to `TurnActivity` in `provider.rs`):

```rust
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WakeTask {
    pub summary: String,           // verbatim; fallback: format!("Task \"{description}\" {status}")
    pub kind: WakeKind,            // Agent | Shell | Other  (serde lowercase)
    pub task_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
}
pub struct Wake { pub tasks: Vec<WakeTask> }
```

`Event::Wake` is Claude-only. Codex/ACP/Pi never emit it.

### 2.2 Persisting (runtime)

On `Event::Wake(wake)` in the event loop (`runtime.rs`, next to `Event::Interjection` ~:1369):

1. **Close the previous run's receipt.** Track `run_yielded_at: Option<u64>`: set it to `now_ms()`
   on the first `Event::TurnActivity(Yielded | Completed)` after a `Running`, clear it on
   `Running`. Finalize the current `turn_receipt` with
   `duration_ms = run_yielded_at.unwrap_or(now) - started_at`, `duration_known = true`,
   `completed_at`, and save it (`pending.save_turn_receipt`).
2. **Write the separator row.** `transcript.begin("interjection")`, `sent_at = now_ms()`, text =
   JSON of `Interjection { text: <label>, custom_type: "wake", severity: None, wake: Some(wake) }`
   where `<label>` is the first summary (plus ` and N more`). `start = start.min(at)`,
   `pending.changed(at)`, `boundary = true`.
3. **Open the wake run.** `transcript.begin("assistant")` (paints the live WorkLine, as the steer
   path does at ~:1216), then a new receipt keyed at the row after the separator
   (`rposition(Row::starts_turn) + 1`): copy `provider`, `model`, `model_id`,
   `provider_turn_id` from the closed receipt, `started_at = now`, no `joined_turn`. Replace
   `turn_receipt` with it. Later `Event::Metrics` and steers attach to the wake run.
4. **Request end** (~:1735): finalize the last receipt with
   `run_yielded_at.unwrap_or(completed)` instead of `completed`, so a run's "worked for" never
   includes background waiting. This also changes non-wake turns that yielded: their duration
   now ends at the yield (intended, R1.4).

Use `Row::starts_turn()` instead of `Row::is_prompt()` for the receipt keys at ~:529-533 and
~:1217-1221.

### 2.3 Data shape and compatibility

`Interjection` (core `transcript.rs:8`) gains:

```rust
#[serde(default, skip_serializing_if = "Option::is_none")]
pub wake: Option<Wake>,
```

and `Interjection::label()` returns `""` for `custom_type == "wake"` (the new view draws its own
label). `Row` gains:

```rust
pub fn is_wake(&self) -> bool {
    self.role == "interjection" && self.text.contains("\"custom_type\":\"wake\"")
}
pub fn starts_turn(&self) -> bool { self.is_prompt() || self.is_wake() }
```

(substring test, no JSON parse, because segmentation scans rows repeatedly; the serializer always
writes `"custom_type":"wake"` without spaces.)

Compatibility:

- **Older builds** deserialize the row as a plain `Interjection` (no `deny_unknown_fields`), show
  a divider labelled `wake` with the summary text, and keep the wake run inside the previous turn
  (today's behaviour). No crash, no raw JSON.
- **Sessions saved before this change** have no wake rows and render exactly as today. No
  migration.
- **Receipts** keyed at wake turns are extra `TurnInfo` entries; older builds never look them up.
- **`command-output` rows** (R3) render as plain text in older builds (the raw output), which is
  acceptable.
- **Storage**: `native_chunks/reader.rs` keeps any lowercase role; `interjection` is already
  `MaybeUser`. History paging still splits at prompts only (wake rows are not page boundaries).
- **Mobile link** (`mobile/transcript.rs:322`) renders the row as an interjection; no change.

### 2.4 GPUI transcript

1. **Turn segmentation.** Replace `is_prompt` with `starts_turn` where the question is "where does
   this run's output start":
   - `transcript.rs` ~:3815-3830 (`turn`, `turn_end`, `awaiting_answer`, `final_answer`,
     `has_work`, `fold_targets`, `git_card` range),
   - the WorkLine placement test ~:3905-3912 (`…find(..).is_some_and(Row::is_prompt)`),
   - `transcript/phases.rs` ~:35-38 and ~:116 (phase grouping must not cross a wake),
   - runtime receipt keys (§2.2).
   Keep `is_prompt` where the question is "is this the user's message": bubble rendering, prompt
   actions, edit-last-message, `expanded_prompts`/clamp, drafts, dates, history paging, mobile,
   `mono-system` handling. The implementer lists every `is_prompt` site in `transcript.rs`,
   `transcript/*.rs` and `runtime.rs` with its classification in the PR description.
2. **Rendering.** In the rebuild (`role == "interjection"` branch ~:3980), when `note.wake` is
   `Some`, push `Body::Wake { tasks, at: row.sent_at }` instead of `Body::Interjection`. Draw it
   with the interjection divider layout (`Body::Interjection` render near ~:5404: rules either
   side, 12 px label at ink .55): leading 14 px slot with the subagent mascot
   (`transcript/mascot.rs:97`, rest frame, ink .55) for agent/other or `icon("terminal", 12.)`
   for shell; the summary; then the local time `HH:MM` from `sent_at` at ink .4. The summary is a
   button when its `tool_use_id` resolves to a tool row in `self.source`: click scrolls to that
   row (reuse the transcript's existing reveal/scroll-to-row helper used by search/outline).
   `and N more` shows the other summaries in the shared tooltip.
3. **WorkLine for the wake run** comes for free from segmentation + the receipt keyed after the
   wake row (`self.turns.get(&turn)`).
4. **Streaming.** No change: `conversation.rs` `woke` (~:2005) already restarts streaming on
   Completed → Running; a wake during `Yielded` keeps streaming.

### 2.5 Sidebar unread (R1.8)

No code change expected (code-map §5): a wake after `Completed` re-enters the active span and its
end records a new `TurnEnd`. Add the AC7 test; if it fails, record a `TurnEnd` when the wake run
ends in `shell/agent_activity.rs` the same way an active span ends.

## 3. API retry and slash output (R2, R3)

- Core, Claude `system` frames in `provider.rs` next to `hook_response` (~:1277), root frames only
  (`parent_tool_use_id` null):
  - `api_retry` → `Event::Retrying(Retry { attempt, max_retries, delay_ms, status: Option<u16>, error: String })`.
  - `local_command_output` → `Event::CommandOutput(content)`; trim, bound with
    `crate::tool::tasks::bound(&mut text, 64 * 1024)`.
- Runtime: `Retrying` sets `status` (`Retrying…`) and a new update field `retry: Option<Retry>`;
  any other provider event in a later batch sends `retry: None` (clear). `CommandOutput` →
  `transcript.begin("command-output")` + raw text, `boundary = true`.
- GPUI:
  - `ConversationView` keeps `retry: Option<(Retry, Instant)>`; the transcript gets a live tail
    notice (§4.1) `Retry { reason, attempt, max, retry_at }`. Reason text: `error_status` 529 →
    `Anthropic API overloaded (529)`, 429 → `Rate limited (429)`, 5xx → `Anthropic API error (5xx)`,
    otherwise the `error` string. Countdown from `retry_at`, clamped at 0 (`Retrying 3 of 10 now`).
  - Composer strip: phase `Retrying` in `--warning`, step `API overloaded (529) · 3 of 10 in 8s`.
  - `Body::CommandOutput(text)`: the code-block frame (`transcript.rs` code_block ~:5078 style:
    r 10, border ink .1, bg ink .06), header = the command name taken from the preceding user
    bubble (`/context`), copy button, mono 12/20 body.

## 4. Live tail notices and silence (R2, R4)

### 4.1 One mechanism for both

`TranscriptView::set_tail_notice(Option<TailNotice>, cx)` with

```rust
pub(crate) enum TailNotice {
    Retry { reason: SharedString, attempt: u32, max: u32, retry_at: Instant },
    Quiet { since: Instant, step: Option<SharedString>, agent: SharedString },
}
```

Rendered as the last row while the turn streams (never saved): 14 px leading glyph (spinner for
Retry, `clock` icon for Quiet), 14/20 text in `--warning`, the secondary clause at ink .6, the
command in mono 12. Re-render once a second while a notice is shown (one `cx.spawn` timer owned by
the view; dropped with the notice).

### 4.2 Silence timer

- `SILENCE_HINT: Duration = 3 min` (11-28 R1), defined in `runtime/turn_progress.rs` next to
  `FIRST_REPLY_DELAY`. The clock is the existing last-provider-event time (`agent_event_at`,
  `conversation.rs:1996`), the same observation the pre-reply reason uses; no second source.
- `ConversationView` arms a timer whenever a provider event arrives in the Responding phase; when
  it fires and the view is still Responding, with no approvals/questions, not stopping, and
  `now - agent_event_at >= SILENCE_HINT`, set `TailNotice::Quiet`. Any provider event, turn end,
  approval, question or Stop clears it.
- `step`: the last running tool in the live turn (its command for `Run`, else its action and
  target), via the same helper the status strip already uses for the current step.
- Status strip: phase `Quiet for` in `--warning`, elapsed `3m 10s`, step `cargo ntest is still
  running` or the last step.
- Debug builds only: `MONOCODE_SILENCE_HINT_SECS` overrides `SILENCE_HINT` so Native Dev can show
  the state in seconds (read once at startup; ignored in release).

## 5. User message folding (R5)

- Core: `monocode_core::transcript::paste::looks_like_log(text: &str) -> bool` (new module), rule
  from Q4, unit-tested.
- GPUI:
  - Collapsed when `text_rows.len() > 1` (more than one 2 KB chunk) or the wrapped line count
    (`prompt_lines`, ~:6460, measured on the full text) is greater than 12.
  - Collapsed shows `line_clamp(8)` (was 4; ~:5987) and only the first chunk (~:4262, unchanged).
  - Button text `Show all N lines` / `Show less` (~:6051), N = wrapped lines of the full text.
    Cache the count per `(message_start, bubble width)` so scrolling does not reshape text.
  - When `looks_like_log`, the bubble text uses the mono font at 12/19 and keeps leading
    whitespace (the board's `.fd-log`); clamp rules are the same.

## 6. Interaction with the merged turn-lifecycle work

- Stop (#39/#40/#42): Stop during a wake run settles that run like any other; the receipt being
  finalized is the wake run's, with `stopped = true`; earlier runs were already finalized at their
  wake. Pending wake tasks are cleared on Stop.
- Agent process exit ends the turn (#42): unchanged; the last receipt is finalized as in §2.2.4.
- Steers: `Event::FollowUp` joins `turn_receipt`, which is now the current run; a steer during a
  wake run belongs to that run.
- `turn_progress` phases are unchanged; R4 adds only the Responding silence reason.

## 7. Edge cases

| Case | Behaviour |
|---|---|
| Several wakes in one request | One separator + one receipt per wake run (AC4/AC5). |
| Two notifications before one run | One separator, `and 1 more` (Q2, AC3). |
| Queued user message starts the run | No separator (Q3, AC2). |
| Notification during the root run (before its result) | No separator; Claude reads it inside the run. |
| Notification arrives, CLI never starts a run (Stop, process exit) | Pending tasks cleared; no separator. |
| Resume replay (`num_turns == 0`) | No separator (AC2). |
| Nested subagent's own tasks (`parent_tool_use_id` set) | Not collected; only root inventory tasks count. |
| Missing `summary` | Fallback `Task "<description>" <status>`. |
| User typing or a draft in the composer during a wake | Unaffected; wakes only add transcript rows. |
| Codex / other providers | No wake, retry or command-output events. |
| Old build opens a new session | Interjection labelled `wake`; `command-output` as plain text (§2.3). |

## 8. Rollback

Each part is isolated: revert the core event emission to drop wakes/retries/output again; saved
wake rows keep rendering as interjections in any build. The clamp change and the silence notice
are view-only.
