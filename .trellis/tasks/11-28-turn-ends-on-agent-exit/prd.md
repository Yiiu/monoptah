# End the turn when the agent process exits

Parent: `11-28-windows-stuck-turns`. Started after `11-28-stop-always-recovers` shipped (#39).
`design.md` and `implement.md` are written before `task.py start`.

## Problem

`provider.rs::run_operation` ends a turn only when the provider's stdout reaches EOF
(`RecvTimeoutError::Disconnected`) or the protocol reports done. It never checks whether the
provider process exited. On Windows a process the agent started (dev server, detached app,
Artideck daemon) inherits the pipe handles, so after the provider dies EOF never arrives and
the turn spins until the user stops it. This is the "known gap" left open by PR #28.

## Requirements

1. Each loop tick, the turn checks whether its direct provider child has exited
   (`child.try_wait()`).
2. After the child has exited, the turn keeps reading output; it ends once no frame has
   arrived for `EXIT_DRAIN` (2 s), so output written just before exit is not lost.
3. How it ends:
   - Claude with `TurnActivity::Completed` already seen: end normally, as the Disconnected
     path does today.
   - Otherwise: an error row "{Agent} exited before finishing the reply (exit code N)."
     followed by the last part of stderr (the existing 8 KiB tail, trimmed for display).
4. Launchers: the direct child may be a launcher (`reclaude.exe` spawns `claude.exe` and
   waits for it, verified on this machine). A launcher that exits early while the real agent
   keeps streaming must not end the turn: frames arriving after the exit keep resetting the
   drain timer, so the turn ends only when the child has exited **and** output has stopped.
5. The exited wire is never parked for reuse.
6. Behaviour on macOS and Linux is the same (exit is a valid signal everywhere).

## Acceptance criteria

- [x] Core test (Windows and Unix): a provider that exits mid-turn while a grandchild holds
      its stdout ends the turn within `EXIT_DRAIN` + 1 s with the exit error.
- [x] Core test: output written right before exit is still delivered.
- [x] Core test: a launcher that exits while its child keeps writing frames does not end the
      turn early.
- [ ] Existing provider and parked tests pass. (Windows: pass except 3 `turn_log_tests` that also fail on unmodified origin/main here because the app's GUI PATH hides the fixture's Python; Linux/macOS via CI.)
