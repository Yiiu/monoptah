# Implementation plan: Stop always recovers

## Setup

- Worktree from the latest `origin/main` (fetch over HTTPS:
  `git fetch https://github.com/Yiiu/monoptah.git main:refs/remotes/origin/main`; SSH is
  broken on this machine). Branch `fix/native-stop-always-recovers`.
- The local `main` checkout has an unrelated uncommitted change in
  `crates/monocode-core/src/provider.rs`: do not touch it.
- Build cache: set `CARGO_TARGET_DIR=C:\dev\monoptah\crates\monocode-gpui\target` (C: is short
  on space; do not copy the 85 GB target). Check free disk first.

## Steps (all edits first, then one test pass)

1. `runtime.rs`: add the turn lease registry (`claim`, `current`, `supersede_turn`), claim at
   the top of `run_turn_using`, and list every Store write and the final `send_blocking` in
   `run_turn_using`; gate each on `lease.current()`.
2. `runtime.rs`: cancel checks after the transcript load, `restored_context` and the
   checkpoint begin.
3. `conversation.rs`: extract `settle_turn` from the `finished` block without changing
   behaviour; add the `STOP_GRACE` timer in `stop()` for local sessions and `force_stop`.
4. `process.rs`: bound the Windows `taskkill` in `terminate` to 5 s.
5. Tests:
   - GPUI: forced stop after the grace with a worker that never finishes; `busy`/`stopping`
     cleared; next send starts a new turn; `retire_session` called with this id (add a
     `#[cfg(test)]` recorder if no seam exists); late updates ignored.
   - Runtime: superseded worker writes nothing; a turn cancelled during preparation spawns
     no provider.
   - Keep tests Linux-portable (`secondary-` keystrokes, no Windows-only paths).
6. Spec: add the Stop contract (bounded, forced stop, lease fencing) to
   `.trellis/spec/native/` or `.trellis/spec/core/processes-and-platforms.md`, whichever owns
   turn lifecycle.

## Validation (one pass, after all edits)

```bash
cargo fmt --manifest-path crates/monocode-gpui/Cargo.toml --all -- --check
cargo clippy --manifest-path crates/monocode-gpui/Cargo.toml --profile native-dev -p monocode-core -p monocode-gpui --all-targets -- -D warnings
cargo test --manifest-path crates/monocode-gpui/Cargo.toml --profile native-dev -p monocode-core --lib -- process provider::parked
cargo test --manifest-path crates/monocode-gpui/Cargo.toml --profile native-dev -p monocode-gpui -- conversation::stop runtime
```

Read exit codes directly, never through a pipe. The old local clippy (1.93) reports about 6
`nonminimal_bool` hits in untouched files: ignore those, CI uses the latest stable.

## Review gate

One review after the implementation: the reviewer gets the PRD, the checklist mapping each
requirement to `file:line` and its test, then reads the diff.

## Ship

PR titled `fix(native): make Stop always recover a stuck turn`, body per
`.github/pull_request_template.md`, squash merge, then a patch release of Native.
