# Design: Stop always recovers

Code references are to `origin/main` at `dbcb0a4a`.

## Current flow

- `Conversation::stop` (`crates/monocode-gpui/src/conversation.rs:3404`) sets `stopping`,
  clears `busy`, stores the cancel flag, pauses follow-ups and shows "Stopping…".
- The receiver task (`conversation.rs:1813-2120`) ignores non-final updates while stopping and
  only `update.finished` runs the settle block (`:2031-2112`), which clears `stopping`.
- The worker `run_turn_using` (`crates/monocode-gpui/src/runtime.rs:210`) prepares (Store
  load at `:280`, restored context `:259`, checkpoint begin `:697`), runs the provider, then
  finishes the checkpoint (`:1342`), flushes `PendingSave`, saves the turn receipt and sends
  the final `Update` with `send_blocking` (`:1420`).
- `monocode_core::provider::retire_session(session)` (`crates/monocode-core/src/provider.rs:52`)
  bumps the session epoch, snapshots its registered pids, and on a background thread retires
  warm and settling processes and kills the running child's tree (`taskkill /T /F` on
  Windows). It never blocks the caller.

## Changes

### 1. UI deadline (`conversation.rs`)

- In `stop()`, for local sessions only (`!self.is_remote()` and not cloud-mirrored), capture
  `generation = self.submission_generation` and spawn a task that waits `STOP_GRACE` (10 s)
  on the background executor timer, then updates the view: if `self.stopping` and
  `self.submission_generation == generation`, call `force_stop(cx)`.
- Extract the `finished` settle block into
  `fn settle_turn(&mut self, outcome: SettledTurn, cx)` so the receiver and `force_stop`
  share one path. `SettledTurn` carries `stopped: bool`, `status`, `usage_limit`, and the
  final rows (none for a forced stop). Behaviour of the existing path must not change.
- `force_stop`:
  1. `monocode_core::provider::retire_session(self.summary.id)`;
  2. `supersede_turn(self.summary.id)` (see 2), so the old worker's writes are dropped;
  3. bump `submission_generation`, so the receiver task ignores every late update, including
     `finished`;
  4. `settle_turn` as a stopped turn with the status
     "Stopped: the agent did not respond, so its processes were ended";
  5. mark the active transcript turn stopped, like the normal path.
- `STOP_GRACE` is a `const` with a `#[cfg(test)]` override so tests run fast.

### 2. Fencing the old worker (`runtime.rs`)

- A process-wide registry `TURN_LEASES: Mutex<HashMap<i64, u64>>` with
  `claim(session) -> TurnLease` (called at the top of `run_turn_using`),
  `TurnLease::current(&self) -> bool`, and `supersede_turn(session)` (bumps the session's
  value). A new turn's `claim` takes the next value, so only the newest worker is current.
- Every Store write made by the worker checks `lease.current()` and skips the write when
  superseded: `PendingSave::flush` (all calls, mid-turn and final), `save_turn_receipt`, the
  handoff save, the checkpoint finish, and any other write found in `run_turn_using`
  (implementation lists them). A superseded worker also skips `tx.send_blocking` of the
  final update (the UI already ignores it; skipping avoids waiting on a full channel).
- The check is made while holding the Store lock where the write takes it, so a supersede
  that happens while the worker waits for the lock is still seen.

### 3. Cancel checks during preparation (`runtime.rs`)

After the transcript load, after `restored_context`, and after the checkpoint begin block,
return `Err("Stopped")` (the existing cancelled path) when the cancel flag is set. The
provider spawn already checks cancel (`provider.rs:1886`).

### 4. Bounded taskkill (`crates/monocode-core/src/process.rs`)

`terminate` on Windows spawns `taskkill` and waits at most 5 s (poll `try_wait`), killing the
`taskkill` process when it overruns; then `child.kill()` and `child.wait()` as today.

## Data and compatibility

- No schema or settings change. The forced-stopped turn keeps whatever rows the worker had
  already flushed before the supersede; the user's message row exists in the view. On reload
  the turn shows as it was last saved (possibly only the user's message), never duplicated.
- `retire_session` is already used for archive and delete, so its behaviour on all platforms
  is known; Linux and macOS get the same forced stop (SIGTERM, then SIGKILL of the group).

## Risks

- **Killing too early.** A Codex settle that takes up to 8 s finishes before the 10 s grace.
  A Claude interrupt normally acknowledges in under 2 s.
- **A missed write site** lets a superseded worker write. Mitigated by listing every Store
  write in `run_turn_using` in the checklist and a test that a superseded worker's final
  flush leaves the Store unchanged.
- **Processes the agent started on purpose** (dev servers) die on a forced stop on Windows.
  Accepted by the user; only on a forced stop, not on a normal one.

## Rollback

Revert the PR. No stored data depends on it.
