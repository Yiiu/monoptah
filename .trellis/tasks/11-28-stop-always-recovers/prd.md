# Stop always recovers a stuck turn

Parent: `11-28-windows-stuck-turns` (evidence and research live there). Ships first, alone.

## Problem

Pressing Stop on a running local turn sets the cancel flag and shows "Stopping…", then waits
for the turn worker's final update. If the worker is blocked (seen on Windows 0.59.0: the
prompt never reached Claude, Stop did nothing for 8 minutes), the conversation stays in
"Stopping…" forever: it cannot send, queued follow-ups never go, and only an app restart
helps.

## Requirements

1. After Stop, if the worker's final update has not arrived within a fixed grace
   (`STOP_GRACE`, 10 s: above the Codex stop settle bound of 3 s + 5 s), the app forces the
   stop:
   - ends every agent process of this session (running child with its process tree, warm
     idle processes, a cancelled one still settling) through the existing
     `monocode_core::provider::retire_session`; on Windows this is `taskkill /T /F`, which
     also kills background programs the agent started (accepted by the user);
   - ends the turn in the conversation as stopped, exactly as a normal stopped turn ends
     (busy and stopping cleared, approvals and questions cleared, follow-ups paused as today,
     history actions and follow-up pump run);
   - shows a status that says the agent did not respond and its processes were ended.
2. After a forced stop the user can send immediately. The next turn starts a fresh provider
   process and resumes the provider conversation as a normal turn after Stop does.
3. A worker that was forced out must not write anything once superseded: no transcript
   flush, turn receipt, handoff, checkpoint finish or UI update may land after the forced
   stop, so it can never overwrite or interleave with the next turn's rows.
4. A worker blocked in turn preparation must not start a provider after it unblocks: the
   cancel flag is checked after each preparation step that can block (Store load, restored
   context, checkpoint begin) and before the provider is spawned.
5. The Windows `Drop for Wire` never blocks the turn worker without a bound: the
   `taskkill` it runs is bounded (5 s), after which the direct child is killed as today.
6. A normal Stop (worker answers within the grace) behaves exactly as today. Remote and
   cloud-mirrored sessions keep their current Stop behaviour (out of scope: their worker
   talks to a Host, not a local process).

## Acceptance criteria

- [ ] With a persistent blocking Git filter, Stop releases the capture and the following
      local send reaches a Claude stream-json transport, returns a reply and saves both prompts.
      A starting capture that exceeds 30 s can skip undo for that turn.
- [ ] On Windows, stop a launcher that parents both a session CLI and a shared reclaude
      daemon. The existing peer receives another reply over its open connection, and the
      replacement session receives a reply.
- [ ] Recovery preserves the visible prompt and attachments, same-length stored updates
      and durable follow-up acceptance. Reopening an interrupted turn shows cancelled tools.

- [ ] GPUI test: a local turn whose worker never sends `finished` ends as stopped
      `STOP_GRACE` after Stop; `busy` and `stopping` are false; a new message can be sent and
      starts a new turn.
- [ ] GPUI test: a forced stop calls `retire_session` for that session id only.
- [ ] Test: a late `Update` (including `finished: true`) from the forced-out worker changes
      nothing in the conversation.
- [ ] Runtime test: a superseded worker's final flush writes no rows (the transcript in the
      Store is unchanged), and a fresh turn's rows are not overwritten by it.
- [ ] Runtime/core test: a turn cancelled during preparation returns without spawning a
      provider.
- [ ] Normal Stop tests (Claude, Codex `StopTimedOut`) still pass unchanged.
- [ ] `cargo fmt`, clippy `-D warnings` for touched crates, and the related tests pass on
      this Windows machine; CI `native.yml` green.

## Out of scope

Ending a turn when the provider exits (child 2), silence hints (child 3), Windows logging
(child 4), Job Objects.
