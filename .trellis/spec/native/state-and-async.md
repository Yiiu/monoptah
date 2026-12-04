# State and Async

> Where state lives in the native app, how it is saved, and how work leaves the UI thread.

## Startup wiring (`src/main.rs`)

`main()` parses flags, opens the `Store` (`monocode_core::store::Store::open_monocode`),
reads the saved UI state (`db.ui_state()`), restores `workspace::Workspace::restore(..)`,
wraps the store as `Arc<Mutex<Store>>`, then in `gpui::Application::run`:

1. installs process-wide services (`ui_store_saves::install`, `image_memory::init`,
   `frame_log::start`, ...),
2. calls every module's `bind(cx)` for keybindings,
3. sets `cx.set_prompt_builder(modal::prompt_builder)`,
4. opens one window whose root is `cx.new(|cx| shell::Shell::new_with_metadata(db, ..))`.

Heavy work that is not needed for the first frame is deferred with `window.on_next_frame` and
run on the background executor (the thread-dir sweep in `main.rs`). Do not add blocking work
to the startup path: "The shell does not query thousands of saved agents on the UI thread".

Development data is isolated: debug builds use `data_dir()` (`Monoptah Development`, or
`MONOCODE_NATIVE_DATA_DIR`), and `main.rs` refuses fixtures (`--fixture`, `--chat-fixture`)
against the real desktop database.

## Where state lives

| State | Holder | Example |
| --- | --- | --- |
| The window and everything in it | `Shell` entity (`shell.rs`), with child `Entity<..>` fields | `sessions: HashMap<i64, Entity<Conversation>>`, `settings: Option<Entity<SettingsView>>` |
| Tabs, panes, projects, docks, preferences (persisted) | `Workspace` (`workspace.rs`), a `#[serde(default)]` struct stored on `Shell` as `self.workspace` | `workspace.preferences: settings::Preferences` |
| App-wide preferences | `settings::Preferences` (`settings/preferences.rs`), `#[serde(default)]` + `impl Default` with the React app's defaults | `p.sounds`, `p.terminal_placement` |
| Process-wide services | GPUI globals: `struct Shared(..); impl Global for Shared {}` with `install(cx)` / `get(cx)` | `accounts.rs` (`Shared(Entity<Accounts>)`), `ui_store_saves.rs`, `notifications/updater.rs`, `settings/cloud_env.rs` |
| Database | `runtime::Database = Arc<Mutex<Store>>`, locked with `runtime::locked(&store)` | returns `Result<MutexGuard<Store>, String>`; never `.lock().unwrap()` in app code |
| Theme tokens | thread-locals in `theme.rs`, set by `configure_project` | read via `content()`, `accent_color()` |

Globals are for genuinely process-wide services. A global install is idempotent
(`accounts::install` returns early when `get(cx)` is `Some`), and per-`App` state such as
`main.rs` `QuitGate` lives on the `App` rather than in a `static` so separate test Apps do
not interfere.

## Persisting state

- **Workspace and preferences** are one JSON blob. `Shell::persist` normalizes the workspace
  and calls `Shell::save_state` (`shell.rs`), which serializes `self.workspace`, stores it in
  `latest_state` (used by quit), and writes it with `store.save_ui_state` on the background
  executor. A monotonically increasing `generation` makes stale writes skip; a failure lands
  on the entity as `this.error = Some("Could not save workspace: ..")`.
- A preference change flows: page widget → `SettingsView::update(cx, |p| ..)` (emits
  `SettingsEvent::Changed(Box<Preferences>)`) → `shell/settings.rs` assigns
  `workspace.preferences`, calls `apply_preferences` (pushes values into core, e.g.
  `monocode_core::cli::initialize`, and re-applies keybindings) and `persist`.
- **Adding a preference:** add the field to `Preferences` with its default in
  `impl Default for Preferences`. Because both structs are `#[serde(default)]`, old saved
  blobs still load. Migrations of renamed or reshaped fields go in `Workspace::restore`
  (it inspects the raw `serde_json::Value`, e.g. `empty_session_games` → `empty_session`).
  Saved entries that name an unknown provider are dropped, not fatal
  (`known_surfaces` in `settings/preferences.rs`).
- **Single latest-value settings saved off-thread** use `ui_store_saves::UiStoreSaves`
  (`save_latest(value)` returns a `SaveTicket`; `drain()` waits for the accepted value).
  `main.rs` `quit_after_saving` drains it before stopping processes and keeps the app open if
  the drain fails.
- Do not rename `monocode.*` storage keys or desktop-preference keys
  (`workspace.rs` `restore_project_rail_metadata` reads `monocode.railMonosPinned`); see the
  "Never rename these" table in `CLAUDE.md`.

## Background work

The standard shape (used by `Shell::save_state`, `SettingsView::refresh` in
`settings/mod.rs`, and ~200 other call sites):

```rust
let work = cx.background_executor().spawn(async move { data::discover(&cwd) });
self.discovery_task = Some(cx.spawn(async move |this, cx| {
    let data = work.await;
    let _ = this.update(cx, |this, cx| { this.discovery = data; cx.notify(); });
}));
```

- Blocking core calls (Store, git, file reads, CLI probes) go inside
  `background_executor().spawn`. The UI side never waits on them synchronously.
- `cx.spawn` gives a `WeakEntity`; `this.update(..)` fails once the view is gone, so ignore
  that error (`let _ =`) rather than unwrap.
- Keep the `Task` in an `Option<Task<()>>` field when a newer request should cancel the older
  one (replacing the field drops the old task); `.detach()` only fire-and-forget work whose
  result is still valid whenever it lands.
- Guard against stale results with a generation counter (`Shell::save_state`'s
  `generation`, `SettingsView::management_generation`, `Conversation`'s
  `submission_generation`).

## Editor Git baselines

1. **Scope.** An editor uses the checkout and file captured from its review tab, even if
   the shared `ProjectGit` entity switches to another checkout. Reopening an outside file
   from a checkout that contains it repairs the Git context without replacing the editor.
2. **Signatures.** `scm::editor_git_version(cwd, relative)` returns
   `Result<Option<EditorGitVersion>, std::io::Error>`. `scm::editor_file_diff(cwd, relative)`
   returns `Result<(FileDiff, bool), String>`, with `true` for the staged-only comparison.
3. **Contract.** Run metadata and Git reads off the UI thread. Coalesce refresh requests while
   a read is in flight, and apply results only to the matching editor path, checkout, and
   generation. Retain a metadata check even with a shared watch: that watch may absorb a change
   into its first snapshot. A linked worktree has its own HEAD and index; ordinary branch refs
   are resolved in the common directory.
4. **Results.** An unchanged local fingerprint skips a baseline read on a regular poll. A missing
   checkout is not a read error. On an error or if the fingerprint changes during the read,
   keep the last known baseline and retry. For a remote checkout, use the host's existing
   changed-file and per-file diff endpoints.
5. **Cases.** An unchanged checkout does no new Git work. External staging refreshes even without
   a watch event. Staged-only edits compare against HEAD; mixed staged/unstaged edits compare
   against the index. A staged deletion that leaves a new file on disk uses the working file.
   For symlinks, compare raw link text as well as the target's metadata.
6. **Tests.** `stable_editors_do_not_poll_git` checks baseline read counts and external staging;
   `editor_baseline_follows_the_literal_path_in_a_linked_worktree` checks path quoting, linked
   worktree scope, HEAD/index changes, and diff side selection.
7. **Use** `FileEditor::check_git` with a metadata gate before `editor_file_diff`; **do not** call
   `scm::diff_files` on each local editor's timer to determine whether one file is staged.

## Shared animation leases

`pulse::request` and `pulse::request_frame` share one lease per view. The first renewal after
an animation frame is delivered starts a new set of requests; subsequent renewals select that
cycle's fastest requested rate. This lets a loader return to `Half` after `Smooth` streaming
ends on the same view. `a_shared_lease_slows_when_the_fast_loop_ends` verifies two redraws over
four clock ticks with only the slower loop alive.

## Provider turns and processes

`conversation.rs` starts a turn by spawning `runtime::run_turn(summary, prompt, settings,
control_rx, store, cancel, tx)` on the background executor. The runner streams
`runtime::Update`s over a bounded `async_channel` (capacity 8); `runtime::publish` retries a
full channel and stops when `cancel` is set or the receiver is gone. On the UI side a
`cx.spawn` loop receives updates, waits for `pulse::beat(cx)` so streamed rows land on the
shared 30 Hz frame, and applies them to the transcript only if `submission_generation` still
matches. Stop/approval controls go back through a `std::sync::mpsc` `Control` channel.

Child processes are owned by core: quitting calls `monos::begin_quit` and then
`monocode_core::process::shutdown_all()` on the background executor (`main.rs`
`stop_processes`), and `process::guard` kills CLIs left by a crashed run. Do not spawn
long-lived processes directly from a view; go through the core service that owns them.

### Stop is bounded

- `Conversation::stop` sets the cancel flag and shows "Stopping…". The turn settles through
  the worker's final `Update { finished: true }`, as before.
- For a local turn (not remote, not cloud-mirrored) Stop also arms a `STOP_GRACE` (10 s)
  timer, guarded by `submission_generation`. When the worker has not finished by then,
  `force_stop` runs `monocode_core::provider::retire_session(id)` for the session's
  recorded processes (see the core Windows process policy). It then calls
  `runtime::supersede_turn`, bumps `submission_generation` and settles the turn as stopped
  with `FORCED_STOP_STATUS`. The worker's final update and the forced stop both go through
  `settle_turn`. Do not add a third settle path.
- Slow is not stuck: the worker calls `lease.mark_finishing()` once its provider phase is
  over (only the checkpoint finish, final save and receipt are left). At `STOP_GRACE` such a
  worker gets one more `STOP_FINISH_GRACE` (60 s) before the forced stop. A worker still in
  preparation is forced at `STOP_GRACE`.
- After a forced stop reconcile the visible turn with storage before releasing deferred
  sends. Persist the interrupted prompt and its attachments if the worker never saved
  them. Read back saved updates even when the row count is unchanged. Check the durable
  delivery marker of an in-flight follow-up before offering a retry. A failed read must
  keep the turn available for another recovery attempt.
- Only a launched turn (`launch_prompt`) holds `turn_lease`; `settle_turn` clears it. Stop
  arms the deadline only while it is set, so a `/compact` is never force-settled as a turn.
- Worker fencing: `launch_prompt` claims a `runtime::TurnLease` on the UI thread before it
  spawns the worker. Every store access in `run_leased_turn_using` goes through
  `lease.lock(&store)`, which refuses after the lock is held once the lease is superseded. The
  same applies to `PendingSave` (`fenced_by`), `save_turn_receipt` and the checkpoint
  begin and finish, which run inside a cancellable checkpoint operation. A superseded worker never sends its
  final update. A new store write in the worker must use `lease.lock`, never `locked`.
- Between preparation steps that can block, the worker calls `stop_requested(&cancel)?`.
  That happens after the prompt is accepted, around the checkpoint capture and before the
  provider runs, so a stopped turn never starts its provider. The prompt is saved before the
  first check, because a Stop before the worker runs keeps the optimistic message.
- Tests: `conversation::submission_tests` (`hold_turn_worker` keeps a turn's update channel
  instead of starting a worker, and `retired_sessions` records forced retires) and
  `runtime::stop_tests`.

### Local turn progress and diagnostics

#### Scope and signatures

Local Claude and Codex Chat share observations between the UI and the Windows
log. `TurnTrace::start_observed(session, kind, observer)` supplies a monotonic
`Instant` and typed `Record` to each call of `observer`. The observer runs on
the emitting thread and performs no I/O. The native log sink handles file I/O
off that thread.

`Conversation::turn_progress() -> Option<TurnProgress>` projects the current
`TurnLease`. Its snapshot has `phase: TurnPhase`, `reason: Option<WaitReason>`,
`since: Instant` and `diagnostics: bool`. Status surfaces render
`WaitReason::label()` and invoke `Conversation::copy_turn_diagnostics(cx)` for
the active or most recent failed turn. Mono, mirror and Host surfaces have
their own activity paths.

#### Contracts and validation

| Observation | Result |
| --- | --- |
| Local Claude stdin successfully flushes | Record `PromptWritten`. The status describes the local write. |
| Codex `turn/start` RPC succeeds and returns the matching turn ID | Record `CodexTurnAccepted`. Match Codex output against this accepted turn ID. |
| Initialization frame, unrelated turn output or rejected start | A waiting phase continues until current-turn evidence or a terminal event. |
| Correlated assistant output, question or approval | Record `FirstResponse`. The normal approval or question surface handles user input. |
| Current stage persists for 2 s, or first response takes 60 s | Expose a wait reason and diagnostic action. Stopping appears immediately. |
| Checkpoint gate timeout | Report the known holder operation and elapsed duration only when its acquisition preceded the missed deadline. Use `unknown` when attribution is unavailable. |
| Superseded lease or terminal phase | Prevent prior progress from advancing the replacement turn. |

The clipboard uses a bounded per-turn timeline of typed records. Include the
session, turn, provider, phase, outcome and durations. Exclude message bodies,
attachments, command arguments, raw errors, environment values and stderr.
See the [troubleshooting table](../../../docs/native/README.md#diagnosing-a-stalled-local-claude-or-codex-turn-on-windows).

#### Cases and required tests

- Normal stages clear without showing a wait reason. Test a short transition and
  an eligible stage at its threshold.
- A sustained checkpoint wait reports the same milestone in Chat and diagnostics.
  Test a blocked lookup or gate and ensure elapsed wait and execution remain distinct.
- A late or unrelated frame must leave the active send's wait intact. Test Codex
  same-thread interleaving, out-of-order current-turn output and lease supersession.
- Failed spawn or flush must not create a delivery milestone. Assert that the
  timeline remains payload-free.

Use an accepted `turn/start` result to correlate evidence for the submitted Codex
request. A `turn/started` notification can update parser state, and using that
parser state as the acceptance ID makes unrelated same-thread output appear
to answer the submitted request.

## Agent activity and turn receipts

- Read `Shell::agent_status(id)` for user-facing activity, counts, filters and mobile
  projections. `is_busy()` covers Running and BackgroundWait. Use
  `Activity::is_animating()` for spinners. NeedsYou takes precedence over both.
- A Claude `TurnActivity::Completed` can leave the provider connection open with a live shell.
  `Event::Done` ends the receive loop. The next top-level assistant output can resume activity
  on the same connection. Use Conversation transport flags when stopping a process, saving
  its final transcript, or deciding whether Mono can report a launched session as settled.
- `Shell::update_agent_status` combines provider progress, terminal hooks, remote activity and
  the persisted receipt. Provider-only progress refreshes this cache without re-running the
  broader `SessionChanged` effects. A clock marks Running stale after 30 minutes of silence.
- The ordered writer records `begin_session_turn(id, started_at)`,
  `finish_session_turn(id, started_at, TurnEnd)` and
  `see_session_turn(id, turn_ended_at, seen_at)`. The times are Unix milliseconds.
  Startup calls `restore_session_activity(now)`. The native sidecar keeps the receipt and
  acknowledges only the completion the user saw. A foreground visible pane needs input in
  the preceding three minutes to acknowledge it. Opening from a notification acknowledges it.
- Cover shell-only completion and wake in provider tests, old read records and interrupted
  turns in store tests, and visible-but-idle panes in shell tests. Mobile catalog and watch
  project the same status through the existing `busy` and `waiting` fields.

## Tree layout, progress, and Mono patrol

- Resolve Classic, Focused, and Tree through `Workspace::navigation_layout()`. Keep reading the
  saved `classic_layout` flag for old workspaces. `new_layout_boxy` is the frame style for
  Focused and Tree. Project order, groups, pins, session folders, filters, and worktree focus
  use the existing workspace data. Opening a Tree session applies its worktree focus before
  calling the usual session opener so tabs and the right pane use the same scope.
- The activity writer saves a completion and its fallback summary with
  `finish_session_turn_with_summary`. A model result goes through `update_progress_summary`
  with the exact completed turn timestamp. Tree and Mono read `Shell::progress_summary`.
- Automatic archiving in Tree needs evidence tied to the stored worktree path and an unchanged,
  settled session. Git inspection and writes run off the UI thread. Preserve drafts, recheck before
  applying the archive, and save the evidence so restoring a session keeps it visible after a repeat
  scan of the same worktree state.
- Pending Mono decisions use durable per-card identities. Record an answer before removing
  the request from shared activity. Heartbeat patrol compares scoped snapshots of the projects and
  sessions against the last acknowledged baseline. Advance the baseline after a successful report
  so failed dispatches can retry, and keep unchanged patrols quiet.

## Transcript updates and row caches

`TranscriptView::patch` applies contiguous updates using source row offsets.
Derived state keyed by those offsets must follow in-place edits, history
prepend or rebasing, and source replacement or eviction. Tool-role changes
and equal-length payload replacements invalidate panel classification too.
Keep classification metadata separate from tool inputs, outputs and steps.

The displayed row order can differ from source order when a subagent card
is moved next to the folded reply. Reuse the projected prefix only when the
same visible reply owns the entire display suffix and the fold target is
stable after advancing the reveal. Keep the wider rebuild for a changed
fold, moved or removed card, or an exiting row. A regression test should
compare the incremental keys and reading anchor against a full rebuild.

## Errors shown to the user

Core returns `Result<_, String>`. The GPUI side stores a display string on the entity
(`self.error = Some(..)` in `shell/actions.rs` `run_action`, `ActionDialog::error`) and calls
`cx.notify()`; startup failures print with `eprintln!` and exit (`main.rs`). Write the message
for a user ("Actions are not available on remote projects."), in English.
