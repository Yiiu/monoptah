# Windows stuck turns: always recoverable, visible and logged

## Source request

The user (Windows 11, Monoptah Native 0.59.0) keeps hitting sessions that freeze with no
reason and no message: one conversation spins forever with no reply, the window stays usable,
**Stop does nothing**, and new messages in that conversation cannot be sent. Other
conversations keep working. The only way out is restarting the app.

The user asked for every recommended fix, with the Stop fix first in its own release, and
accepted that a forced Stop on Windows kills the whole process tree of that session's agent,
including background programs the agent started (dev servers and the like).

## Evidence (2026-11-28, session "Add 3D pixel style", cwd `C:\dev\dino-rogue`, Claude)

- 16:28:42 the previous turn ended normally (Claude transcript and turn checkpoint written).
- 16:30:24 the user sent a follow-up. Claude's own transcript has **no entry after 16:28:42**:
  the prompt never reached the agent. The assistant row stayed empty for 8 minutes.
- `session_activity` recorded `interrupted` / "Stopped before finishing" at 16:38:06; the app
  was restarted at 16:38:19.
- Context was 856k / 1M tokens; the provider transcript is 43 MB (base64 images).
- The Claude binary is `reclaude.exe`, a launcher whose child is the real `claude.exe`.
- No "application hang" event for the app in the Windows event log: the UI thread was fine.
- Installed 0.59.0 = `80e72bb7`, which already contains PR #28 (Windows wire drop no longer
  joins pipe threads on the caller).

## Root cause as far as established

1. **The UI cannot leave "Stopping…" without the worker.** `Conversation::stop`
   (`crates/monocode-gpui/src/conversation.rs`) sets the cancel flag and waits for the worker's
   final `Update { finished: true }`. There is no deadline and no fallback. If the worker is
   blocked anywhere, the conversation stays stopping forever and every follow-up is deferred
   behind it. This matches every symptom.
2. **Where the worker was blocked is not proven.** Candidates, with no cancel check and no
   bound: turn preparation before the provider starts (Store lock while loading a 43 MB
   transcript, the app-wide checkpoint mutex and its git commands; the same capture measured
   about 8 s on this repo), and the Windows `Drop for Wire` running `taskkill` synchronously.
   There is no Native log on Windows, so nothing recorded it.
3. **A turn only ends on stdout EOF.** `provider.rs::run_operation` never checks whether the
   provider process exited and has no silence bound. On Windows a grandchild that inherited
   the pipes keeps EOF from ever arriving (the gap documented in PR #28).

## How other clients handle this (read 2026-11-28)

- **t3code** (`pingdotgg/t3code@7f694ec9`): 10 min with no frame fails a Claude turn
  (interrupt, then close); Stop that is not confirmed shows "Agent not responding" with a
  Force stop that kills the process tree; events go to a rotating log.
- **Orca** (`stablyai/orca@f802ab9d`): the child's exit event ends the session, then at most
  1–2 s of output drain "so inherited pipes cannot hold close open"; Stop interrupts with a
  3 s grace and then always kills the tree; the last 8 KiB of stderr goes into the error.
- **vibe-kanban** (`BloopAI/vibe-kanban@f1e02193`): run end is decided by the exit status
  (polled every 250 ms), never by EOF; Stop marks the run stopped first, interrupts with 5 s,
  then kills the Job Object.

## Child tasks

| Order | Task | Delivers | Status |
|---|---|---|---|
| 1 (ships alone first) | `11-28-stop-always-recovers` | Stop ends the turn in the UI within a bounded time, killing the session's processes when the worker does not finish | Shipped in #39, archived |
| 2 | `11-28-turn-ends-on-agent-exit` | A turn ends with an error shortly after its provider process exits, even if a grandchild holds stdout | Shipped in #42, archived |
| 3 | `11-28-silent-turn-hint` | A running turn with no provider output for a few minutes says so and offers Stop | Before the reply: shipped in #40. After the reply started: open |
| 4 | `11-28-windows-turn-log` | Native file log on Windows with turn phases and how each provider process ended | Shipped in #39 and #40, archived |
| – | `11-29-claude-session-stalls` | Investigation of the 2026-11-29 stalls | Not reproduced in 206 logged turns, archived |
| – | `11-30-native-turn-lifecycle` | Send phases, Stop evidence and per-checkout Git checkpoints for local Claude and Codex | Shipped in #40, archived |
| – | `12-04-turn-lifecycle-followups` | Validation and known gaps left after #40 | Open |

Each child is its own PR. Child 1 is released before the others.

## Cross-child acceptance criteria

- [ ] On Windows, no reachable state leaves a conversation unable to send after the user
      presses Stop, short of the app itself hanging.
- [ ] A stuck turn never corrupts the transcript of the turn the user sends next.
- [ ] Nothing kills an agent's processes without an explicit Stop, except a provider process
      that has already exited (child 2).
- [ ] After child 4, a repeat of the 16:30 incident leaves a log line naming the phase the
      turn was in.
- [ ] No regression on macOS or Linux (CI `native.yml` green).

## Out of scope

- Windows Job Objects for agent processes (killing deliberately detached programs at turn end).
- Changing Claude's context or compaction behaviour for very large sessions.
- The macOS UI hang watchdog (`hang_watchdog.rs`) on Windows.
