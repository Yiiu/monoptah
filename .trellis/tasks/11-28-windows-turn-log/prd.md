# Windows Native log with turn phases

Parent: `11-28-windows-stuck-turns`. Independent of the other children.
`design.md` and `implement.md` are written before `task.py start`.

## Problem

`native_log` (`crates/monocode-gpui/src/native_log.rs`) is compiled only on macOS, so on
Windows nothing records why a turn stalled. The 16:30 incident could not be pinned to a code
path because no log existed.

## Requirements

1. The Native file log runs on Windows and Linux too, at the same place relative to the
   database (`%APPDATA%\com.monoptah.desktop\gpui-hangs\native.log` on Windows), with the
   same rotation and rate limit.
2. Each local turn records its phases with timestamps and durations: start (session id,
   provider kind, warm or cold process, pid), preparation steps (Store load, restored
   context, checkpoint begin) when one takes longer than 2 s, prompt written, first provider
   frame, end (outcome, duration).
3. Record the Claude CLI PID and process disposition when observed, plus the exit code when
   available. Stderr can contain user content or credentials. Only metadata about it may be
   written to the diagnostic file.
4. Stop and forced stop (child 1) are recorded with the time since Stop was pressed.
5. Privacy: no prompt text, reply text, file contents, tokens or credentials are logged; paths
   only as the session's cwd.
6. Logging never blocks a turn: a failed or slow write drops the record.

## Acceptance criteria

- [ ] Unit tests for the record format and the privacy rule (a record built from a turn with
      a prompt contains no prompt text).
- [ ] On this Windows machine, a turn in the dev build writes start and end records to the
      log; a Stop writes a stop record.
- [ ] macOS behaviour unchanged (existing `native_log` tests pass).
- [ ] While a Git capture or a response is still blocked, reading the live log identifies
      the outstanding phase. A successful write to Claude's stdin, a protocol frame, and the
      first assistant output are distinguishable.
