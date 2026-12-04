# Code map and wire shapes (researched 2026-12-05, main @ 467606a0)

Line numbers are from `main` at the time of writing; re-check before editing.

## 1. How a background wake arrives (Claude stream-json)

Recorded by t3code (`apps/server/src/orchestration-v2/testkit/fixtures/claude_background_task_wake/claude_transcript.ndjson`,
pingdotgg/t3code main). Order of inbound frames:

```
… assistant / stream_event …                  (root run)
{"type":"result","subtype":"success","num_turns":2}          ← root run ends
{"type":"system","subtype":"background_tasks_changed"}
{"type":"system","subtype":"task_updated", …}
{"type":"system","subtype":"task_notification","task_id":"bdqirlcyw",
  "tool_use_id":"toolu_…","status":"completed","output_file":"…",
  "summary":"Background command \"Background sleep test\" completed (exit code 0)"}
{"type":"system","subtype":"init", …}                         ← wake run starts
{"type":"system","subtype":"status"}
… stream_event / assistant …                                   (wake run)
{"type":"result","subtype":"success","num_turns":1,"origin":{"kind":"task-notification"}}
```

- There is **no `user` frame** for the wake in stream-json. The wake prompt the model sees is
  `<task-notification>…</task-notification>` (visible in Orca's hook fixture
  `src/shared/__fixtures__/claude-task-notification-hooks.jsonl`, and in Claude's on-disk
  transcript as a `user` record with `origin.kind == "task-notification"`), but stream-json only
  carries the `system/task_notification` frame and the `result.origin`.
- Agent summaries look like `Agent "Sleep 8 seconds" finished` (Orca fixture); shell summaries
  look like `Background command "…" completed (exit code 0)` (t3code fixture). Use `summary`
  verbatim.
- On resume, the CLI replays an old notification and answers it with
  `{"type":"result","num_turns":0,"origin":{"kind":"task-notification"}}` and no assistant
  output. That must not produce a wake row (`claude_turn_result`, provider.rs:296).

Precedent: t3code makes each wake its own run whose opening message is created by the agent with
the summary text (fixture `claude_background_task_wake/output.ts`, 3 runs: root, wake, user).
Orca decodes the wake as a system row with "provider turn start" presentation
(`src/main/native-chat/transcript-decoding/transcript-line-decoders-claude.ts:167-193`).

## 2. Where Monoptah handles it today

| What | Where |
|---|---|
| `user` frames: only `tool_result` blocks are read; anything else is dropped | `crates/monocode-core/src/provider.rs:1159-1196` |
| Replay / steer detection; `starts_message` after a result resets per-run state (`begun`, `text_key`, `emitted`) and sets `TurnActivity::Running` — **this is the wake start point** | `provider.rs:592-635` |
| `claude_turn_result`: ignores replayed notification results (`num_turns == 0`) | `provider.rs:294-299` |
| `system/task_*` frames: task inventory, `claude_task_wake_at` / `claude_drain_at` deadlines after a result, owner subagent tool gets `summary` as output | `crates/monocode-core/src/provider/tasks.rs:466-580` |
| Turn stays open while tasks remain: `Yielded { wake_tasks }` / `Completed` / `Done` | `crates/monocode-core/src/provider/lifecycle.rs:190-220`, enum `provider.rs:156` |
| Failed hooks → `Event::Interjection { custom_type: "hook" }` (pattern to copy) | `provider.rs:1277-1304` |
| No handling of `api_retry`, `local_command_output` | grep: no hits in `crates/` |

## 3. Runtime (events → persisted rows)

| What | Where |
|---|---|
| Turn receipt opened per request, keyed by the row after the last prompt (`rposition(Row::is_prompt)`) | `crates/monocode-gpui/src/runtime.rs:518-535` |
| Steer (`Event::FollowUp`) opens a `user` row and a joined receipt | `runtime.rs:1207-1246` |
| `Event::Interjection` → `transcript.begin("interjection")` + JSON | `runtime.rs:1369-1383` |
| `Event::TurnActivity` → status text (`Waiting for background tasks…`, `Ready`) | `runtime.rs:1423-1435` |
| Receipt duration finalized once, at request end (so today one "worked for" spans every wake) | `runtime.rs:1735-1745` |
| Receipt persistence | `crates/monocode-gpui/src/runtime/persistence.rs:312` |

## 4. GPUI transcript

| What | Where |
|---|---|
| Turn segmentation: `turn` / `turn_end` from `is_prompt()`; `final_answer`, `has_work`, `fold_targets` per turn | `crates/monocode-gpui/src/transcript.rs:3815-3846` |
| `folded` = fold_work && before the turn's final answer | `transcript.rs:3848-3860` |
| WorkLine pushed for the first non-prompt row after a prompt | `transcript.rs:3861-3910` |
| Interjection row → `Body::Interjection` | `transcript.rs:3980-3992`; render near `transcript.rs:5404` (`Body::Interjection`) |
| Unknown roles fall to the final `else` and render their text as plain rows (old builds would show raw JSON for a new role) | `transcript.rs:4229` |
| WorkLine title / duration from `self.turns[turn]` (TurnInfo) | `transcript.rs:5520-5560`, `work_title` `:111` |
| Phase grouping uses `is_prompt` as the turn start | `crates/monocode-gpui/src/transcript/phases.rs:31-40, 110-118` |
| `woke` (Completed → Running) restarts streaming | `crates/monocode-gpui/src/conversation.rs:2005-2036` |
| Activity → transcript streaming / yielded | `conversation.rs:2138-2160` |
| `Interjection` struct: no `deny_unknown_fields`, so a new optional field is ignored by old builds | `crates/monocode-core/src/transcript.rs:8-22` |
| `Row::is_prompt` = `user` \| `mono-system` (78 call sites in GPUI/core) | `crates/monocode-core/src/transcript.rs:56` |
| Saved blocks: any lowercase role is kept; `interjection` is `MaybeUser` | `crates/monocode-core/src/store/native_chunks/reader.rs:40-75` |
| Mobile link renders `interjection` too | `crates/monocode-gpui/src/mobile/transcript.rs:322` |

## 5. Sidebar unread

`shell/agent_activity.rs:225-262`: a turn ends (`TurnEnd`) when the session goes from active to
inactive; unread = `seen_at < last_turn.at`. A wake after `Completed` makes the session active
again (Running), so its end records a new `TurnEnd` and the session becomes unread again. A wake
during `Yielded` stays inside the same active span. Verify with a test rather than assume.

## 6. Composer wait reasons and silence

`crates/monocode-gpui/src/runtime/turn_progress.rs`: phases with thresholds (`FIRST_REPLY_DELAY`
60 s → "No reply from Claude yet"); `Responding` has no threshold. Task `11-28-silent-turn-hint`
(status planning) specifies the missing Responding silence reason (3 min). `agent_event_at` is
updated on every provider event (`conversation.rs:1996`).

## 7. User bubble clamp

`transcript.rs:4251-4262` (one chunk shown when clamped), `:5900-5912` (`overflows` when more
than 4 wrapped lines), `:5987` (`line_clamp(4)`), `:6051` ("Show more"/"Show less"),
`prompt_lines` `:6460`.

## 8. Other frames

- `api_retry` (t3code fixture `usage_limit`): `{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":526,"error_status":429,"error":"rate_limit"}`.
- `local_command_output`: `{"type":"system","subtype":"local_command_output","content":"…"}`
  (Orca `native-chat-provider-frame-summary.ts:13`: "its words ride the payload's `content`").
  Confirm with a live capture of `/context` before coding (step B0 in implement.md).
