# Stop always recovers a stuck turn

Parent: `11-28-windows-stuck-turns` (evidence and research live there). Ships first, alone.

## Problem

Pressing Stop on a running local turn sets the cancel flag and shows "Stopping…", then waits
for the turn worker's final update. If the worker is blocked (seen on Windows 0.59.0: the
prompt never reached Claude, Stop did nothing for 8 minutes), the conversation stays in
"Stopping…" forever: it cannot send, queued follow-ups never go, and only an app restart
helps.

## Requirements

1. Stop gives the worker 10 seconds (`STOP_GRACE`) to confirm. A worker already finishing
   gets one additional 60 seconds (`STOP_FINISH_GRACE`). When its deadline expires, the app
   - retires the running and parked processes for this session. On Windows the session CLI
     and its children can be terminated together while the shared reclaude daemon stays up;
   - ends the turn in the conversation as stopped, exactly as a normal stopped turn ends
     (busy and stopping cleared, approvals and questions cleared, follow-ups paused as today,
     history actions and follow-up pump run);
   - shows that the turn stopped after the agent did not respond.
2. After a forced stop the user can submit the next message immediately. Sending waits for
   history recovery, then resumes the provider conversation.
3. Once superseded, an old worker cannot acquire the store for a new write or publish a
   late UI update. Recovery reads after any write already holding the store lock, so the
   next turn appends to the recovered rows.
4. A worker blocked in turn preparation must not start a provider after it unblocks: the
   cancel flag is checked after each preparation step that can block (Store load, restored
   context, checkpoint begin) and before the provider is spawned.
5. The Windows `Drop for Wire` never blocks the turn worker without a bound: the
   `taskkill` it runs is bounded (5 s), after which the direct child is killed as today.
6. A normal Stop (worker answers within the grace) behaves exactly as today. Remote and
   cloud-mirrored sessions keep their current Stop behaviour (out of scope: their worker
   talks to a Host, not a local process).

## Acceptance criteria

- [x] With a persistent blocking Git filter, Stop releases the capture and the following
      local send reaches a Claude stream-json transport, returns a reply and saves both prompts.
      A starting capture that exceeds 30 s can skip undo for that turn.
- [x] On Windows, stop a launcher that parents both a session CLI and a shared reclaude
      daemon. The existing peer receives another reply over its open connection, and the
      replacement session receives a reply.
- [x] Recovery preserves the visible prompt and attachments, same-length stored updates
      and durable follow-up acceptance. Reopening an interrupted turn shows cancelled tools.

- [x] A local worker that never sends `finished` is stopped at 10 seconds, or at 70 seconds
      if already finishing at the first deadline. The next send starts after history recovery.
- [x] GPUI test: a forced stop calls `retire_session` for that session id only.
- [x] Test: a late `Update` (including `finished: true`) from the forced-out worker changes
      nothing in the conversation.
- [x] Runtime test: a superseded worker's final flush writes no rows (the transcript in the
      Store is unchanged), and a fresh turn's rows are not overwritten by it.
- [x] Runtime/core test: a turn cancelled during preparation returns without spawning a
      provider.
- [ ] Normal Stop tests (Claude, Codex `StopTimedOut`) still pass unchanged.
- [ ] `cargo fmt`, clippy `-D warnings` for touched crates, and the related tests pass on
      this Windows machine; CI `native.yml` green.

## Out of scope

Ending a turn when the provider exits (child 2), silence hints (child 3), Windows logging
(child 4), Job Objects.
