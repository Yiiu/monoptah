# Processes and Platforms

> How `monocode-core` starts external programs (git, gh, sbx, provider CLIs) and handles
> macOS, Linux and Windows differences.

---

## Every child goes through `src/process.rs`

`src/process.rs` is the single child policy (header: "Child policy extracted from
src-tauri/src/background_work.rs"). Pick the right entry point; do not hand-roll flags:

| Function | Use for | What it does |
|----------|---------|--------------|
| `process::configure_child(&mut cmd)` | Short helpers: git, gh, sbx | Resets the signal mask (Unix), lowers CPU/IO priority, and on Windows sets `CREATE_NO_WINDOW` |
| `process::isolate(&mut cmd)` | Long-lived provider/sign-in CLIs | `configure_child` + own process group (`process_group(0)` / `CREATE_NEW_PROCESS_GROUP`) + `MONOCODE_HARNESS_PARENT` env |
| `process::guard::arm(&child, &cmd)` | Right after spawning an isolated child that must die with the app | Unix watchdog in the child's group plus a record file swept on next start; Windows job object with kill-on-close |
| `process::retire(child)` | Stopping a provider | Close stdin, SIGTERM the leader, grace, then SIGKILL the group, on a background thread |
| `process::shutdown_all()` | App quit | SIGTERM leaders first, then kill what is left; afterwards nothing may be parked |

Why it matters:

- **Windows console windows.** The native app is a GUI-subsystem process; "a GUI-subsystem
  parent gives every console child (git, gh) its own visible console window unless asked not to"
  (`configure_child`). A spawn that skips `configure_child`/`isolate` flashes a console on
  Windows. A few legacy sites set `creation_flags(0x0800_0000)` by hand
  (`src/checkpoint.rs::git_command`); new code calls `configure_child`.
- **Signal mask.** GUI executor threads may block signals and exec keeps the mask, so
  Tokio-based children never get SIGCHLD (`reset_signal_mask`). The `pre_exec` closures do
  "only system calls here: the post-fork child must not allocate or lock". Keep it that way.
- **OAuth token rotation.** Killing Claude Code's whole group while it saves a rotated refresh
  token signs the account out (`retire` doc comment). Stop providers through `retire`, never
  with a bare `child.kill()`.
- `guard::arm` writes argv to a record file: "Do not use it for a command whose argv carries a
  secret."

Children that belong to a session are registered (`process::track`, `owned_by`, session
epochs) so archive and quit can find them. Provider spawns call `process::begin_turn()` before
anything is spawned (`src/provider.rs`, "Before the cancel check and any spawn").

## Finding binaries and the GUI environment

A Finder-launched app inherits launchd's bare PATH. Never rely on the inherited `PATH`:

- Resolve with `crate::scm::resolve_gui_binary(name)` (login-shell PATH first, inherited PATH,
  then fixed dirs like `~/.local/bin`, `/opt/homebrew/bin`, `AppData/Roaming/npm`,
  `C:\Program Files\Git\cmd`; `src/scm/shell.rs::gui_search_path_from`).
- Apply `crate::scm::shell::apply_gui_env(&mut cmd)` so the child gets that PATH, HOME/USER/SHELL
  and a UTF-8 `LANG`. The login-shell PATH is read once with `$SHELL -lic` and cached; on Windows
  it is just `PATH` (`load_login_shell_env`). `cached_gui_search_path` never starts the shell;
  use it on paths that must not block.
- On Windows a name without extension resolves to `.exe`, `.cmd`, `.bat` or `.com`
  (`existing_binary`, and the same list in `src/provider.rs`).
- A missing binary is a normal, user-visible error, not a panic: `sandboxes::spawn_error` maps
  `ErrorKind::NotFound` to "Docker Sandboxes CLI (sbx) is not installed".

## The `sbx` runner: the pattern for CLI wrappers

`src/sandboxes.rs` is the reference implementation (`CLAUDE.md` names it as the shared runner to
fix at the root). Its rules carry over to `gh` (`codespaces::GhRunner` / `SystemGh`) and other
CLIs:

- **One injectable seam.** All calls go through `trait SbxRunner { fn run(&self, args,
  stdin) -> Result<SbxOutput, String>; fn run_as(...) }`. `SystemSbx` "is the only place an
  `sbx` process is spawned"; tests pass fakes. Add verbs as helpers that take
  `&dyn SbxRunner`, never by spawning `sbx` elsewhere.
- **Never wait for input.** Every call is `sbx --cloud --no-input ...` (`with_base_flags`), with
  `NO_COLOR=1` and `GIT_TERMINAL_PROMPT=0`; stdin is `Stdio::null()` unless data is passed.
- **Secrets travel over stdin or env, never argv.** Accounts inject `DOCKER_ACCESS_TOKEN` via
  `docker_accounts::apply_env`, applied after the GUI env "so an inherited DOCKER_ACCESS_TOKEN
  can not win over the account".
- **Bounded time.** `run_piped` reads stdout/stderr and writes stdin on separate threads (no pipe
  deadlock) and kills the child past `call_timeout` (20 s, 120 s for `create`/`rm`/`stop`), then
  returns an actionable message.
- **One retry on auth rejection** (`run_as_account`): invalidate the cached JWT, retry once, then
  report the account error. Never fall back to the machine login.
- **Billing safety.** "Background code must only ever `inspect` / `state` / `ttl` / `list`." Any
  `ssh`/`exec` into a stopped sandbox resumes it and starts billing.
- Failure text is `failure(out, what)`: stderr else stdout, passed through `redact`.

## git

`src/git.rs::git(cwd, args)` is the plain helper: it refuses remote projects
(`files::remote::is_remote`, paths starting `remote://`), sets `GIT_TERMINAL_PROMPT=0`, calls
`configure_child`, and returns trimmed stderr as the error. Read-only status helpers must never
take Git's index lock (`git::uncommitted` doc: "Never takes Git's index lock").

## Provider CLIs

`src/provider.rs` builds each provider command from `request.binary` with `apply_gui_env`, the
session's environment, the account (`settings.account.apply(kind, &mut command)?`), then
`process::isolate`. Provider-specific flags live in the `match request.kind` there and in
`provider/opencode.rs`, `provider/acp.rs`, `provider/rewind.rs`. Blocking provider work runs on a
worker thread, never in a GPUI render/input handler (`provider.rs` header).

### Native Codex control receipts and idle process retirement

- **Scope** — Local Codex Steer and Stop share a provider wire with turn output.
  A stalled child or a lost receipt can otherwise hold the conversation queue.
  The warm pool is shared by sessions, so a blocking destructor under its lock
  can also stall unrelated sessions.
- **Entry points** — `Protocol::steer` sends `turn/steer` with the current
  `expectedTurnId`, a per-attempt JSON-RPC ID, and the queue item's stable
  `clientUserMessageId`. `Protocol::settle_codex_stop` sends `turn/interrupt`
  on the old wire and waits for that wire's active turn to end.
- **Delivery contract** — A matching RPC success or a user-message echo with the
  matching message and turn identity produces `Event::FollowUp`. The runtime
  commits the receipt with the transcript rows before removing the queue item.
  `clientUserMessageId` correlates delivery evidence. The provider may still
  execute repeated requests that carry that ID.
- **Outcomes** — An explicit Steer rejection produces `Event::FollowUpFailed`.
  Missing evidence after 15 seconds produces `Event::FollowUpUnknown`. Keep
  the request for late evidence while the turn owns the wire and hold the
  queue item from automatic dispatch. Stop budgets 3 seconds for sending the
  interrupt and receiving its reply, then 5 seconds for the matching terminal
  event. At timeout, `Event::StopTimedOut` identifies the stage and the worker
  retires its own child.
- **Cases** — A successful interrupt reply leaves the wire in use until its
  matching terminal event. A terminal event for a different thread cannot
  settle it. An unconfirmed stop retires the wire before the session reopens.
- **Regression checks** — `provider::codex_stop_tests` covers both timeout
  stages, a late receipt and concurrent delivery in another session.
  `provider::parked::idle_entries_are_reaped_after_the_pool_is_unlocked` checks
  lock access during a blocked destructor.
- **Lock lifetime** — Removing an entry with `pool.retain(...)` drops it under
  the guard. Use `remove_idle_entries` to move out owned entries and release the
  shared locks before dropping them. On Windows the destructor waits for the
  child to end (`taskkill /T /F`), but not for its pipe threads.

### Windows pipe threads of a retired provider

- **Scope** — Windows passes every inheritable handle to a `CreateProcess`
  child. A process the provider started (a dev server, an app launched with
  `--detach`) inherits the provider's stdio pipes and keeps them open after
  the provider ends, so a reader never sees EOF.
- **Contract** — `impl Drop for Wire` on Windows terminates the child, then
  hands the writer and reader threads to `retire_pipe_threads` on a new thread.
  That waits `PIPE_EOF_GRACE`, then calls `CancelIoEx` on duplicates of the
  pipe handles taken at spawn (std waits for overlapped pipe I/O in an
  alertable sleep, which `CancelSynchronousIo` does not reach), and joins only
  finished threads. The dropping thread (a turn
  worker when no idle agent is kept, or the pool reaper) never waits for EOF.
- **Why** — With `idle_agents = 0` the turn worker drops the wire itself. A
  blocking join there kept the session busy until the inheriting process
  exited, and queued follow-ups were never sent.
- **Regression check** —
  `provider::parked::windows_tests::drop_does_not_wait_for_a_grandchild_holding_the_pipes`.
- **Known gap** — A provider that exits mid-turn while such a process holds its
  stdout is not detected: the turn loop waits for `Disconnected`. Child exit
  alone is not a safe signal, because some launchers exit while the real
  provider keeps the pipe.

## Native Git checkpoint admission

Use `Store::exclusive_in_checkout(kind, session, cwd, operation)` for review,
diff, Keep, and Undo scoped to one conversation and checkout. Use
`Store::finish_turn_with_budget` for finalization so Stop and supersession can
interrupt both reservation waits and Git subprocesses. A finalization timeout
permits queue progression only after the worker releases its Git reservations
and durably records the missing checkpoint for the exact turn.
`Store::begin_turn_with_budget` applies its deadline to repository discovery,
reservation, and the initial capture. Cross-repository cleanup and unknown scopes
use the global reservation.

- Resolve the physical worktree and Git common directory before taking an
  operation reservation. Same-session and overlapping worktree ranges serialize.
  Independent worktrees use their distinct private indexes and session-specific
  refs. Keep, Undo, and Forget serialize conflicts in the Git common directory.
- The in-process reservation table is held only while checking or changing
  admission. Git runs after that table is unlocked. A gate timeout identifies
  the conflicting operation only if its acquisition preceded the deadline.
- For instances using the same checkpoint data directory, Undo holds a scoped
  filesystem lease through restoration. Writer marker publication checks that
  lease under the disk admission lock. A timeout cannot bypass a live overlapping
  Undo by switching to a skipped baseline. Publication and Undo admission need
  the same disk gate so each side observes the other before editing.
- The per-session filesystem lock serializes checkpoint capture, finalization,
  review updates and cleanup across instances sharing the checkpoint directory.
  Mark another session's overlap at its exact turn ID with the existing
  `.shared` marker. Rewriting a peer's review can overwrite a newer baseline.
- Captured and skipped providers take a scoped writer lease before they can
  write and keep it through a terminal frame or process retirement. A captured
  writer also holds the session's writer lock, so a replacement or finalization
  cannot snapshot files while the previous provider still has access. Undo checks
  active writers even after a replacement changes the skipped-baseline marker.
  Expired capture attempts only try admission once before publishing a skipped
  baseline. If another process owns admission, the send stops with its input
  retained and can be retried after the conflict clears.

Verify independence with a blocked capture and a second real Git checkout. Its
baseline must complete before the first reservation releases. Repeat with two
linked worktrees, a same-checkout conflict, and a nested path. Use two processes
to verify that Undo blocks overlapping capture and skipped-baseline publication
while a disjoint path can proceed. A released file handle must become eligible
for stale-marker cleanup when the application next enters the registry.

## Platform differences you must handle

- Use `#[cfg(unix)]`, `#[cfg(windows)]`, `#[cfg(target_os = "macos")]` blocks inside one function
  and end with `let _ = command;` so the non-matching platform still compiles cleanly (pattern in
  `configure_child`, `isolate`). Every target must build: CI runs clippy and tests on Linux and
  Windows; macOS-only code is checked locally (`npm run native:check:mac`).
- Process trees: Unix signals the process group (`libc::kill(-pid, ...)`); Windows uses
  `taskkill /PID <pid> /T /F` with `CREATE_NO_WINDOW` through `process::kill_tree`, which
  waits at most 5 s (`TASKKILL_LIMIT`, then the `taskkill` is killed). A provider worker that
  Stop waits for runs it in `terminate` (Windows `Drop for Wire`), so it must stay bounded.
  A Windows `reclaude.exe` launcher can parent both a per-session `claude.exe` and the
  proxy used by other sessions. Retire the launcher and the identified Claude branch while
  preserving the shared proxy. Capture process identities before the asynchronous cleanup
  so a replacement turn can start while the old one is being reaped.
- A checkpoint Git command can run repository filters. A stopped turn must release the
  checkpoint lock even when a filter is still waiting. A local chat gives the complete
  starting capture 30 s, including time spent waiting for that lock. On expiry it can send
  without an undo baseline for the turn. Keep the earlier baseline ineligible for undo and
  retain protection for any overlapping edits in the same checkout. Exercise this with a
  real blocked filter that remains configured for the next send.
- Data dirs: macOS `~/Library/Application Support`, Windows `%APPDATA%` (WebView2 data under
  `%LOCALAPPDATA%`), Linux `$XDG_DATA_HOME` or `~/.local/share`
  (`store/monocode_import.rs::monocode_database`, `credential_guard.rs`).
- File permissions (`0o600`) are Unix-only `#[cfg(unix)]` steps; Windows relies on the profile ACL.
- Keychain: `keyring` with `apple-native`, `windows-native` or `linux-native-sync-persistent`
  per target (`Cargo.toml`).
- Paths handed to JS/TS-shaped data use forward slashes on Windows
  (`scm::shell::path_to_js`); `~` is expanded with `scm::shell::expand_home`.
