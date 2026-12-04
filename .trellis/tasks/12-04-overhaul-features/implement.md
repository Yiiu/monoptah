# Implement: Missing session features

Seven milestones, each its own branch and PR (`feat(native): …`), merged in this order. A
milestone starts from an up-to-date `origin/main` in its own worktree. Requirements: `prd.md`;
design per milestone: `design.md`; code map: `research/code-map.md` (re-check line numbers).

Order and why: M1 and M2 are small and safe; M3 reuses existing TUI machinery; M4 is high value
with one protocol spike; M5 (fork) is non-destructive groundwork for M6 (rewind, destructive);
M7 is P3 and depends on a protocol spike and on `12-04-overhaul-hooks` for the hook category.

## Shared setup and validation (this Windows machine)

Run from the worktree root in Git Bash. The main checkout's target dir is shared (85 GB, do not
copy it); toolchain 1.98.1 is required for GPUI.

```bash
export RUSTUP_TOOLCHAIN=1.98.1
export CARGO_TARGET_DIR=C:/dev/monoptah/crates/monocode-gpui/target
M=crates/monocode-gpui/Cargo.toml
# once per milestone, after all edits (no nextest on this machine):
cargo fmt --manifest-path $M --all -- --check
cargo clippy --manifest-path $M --profile native-dev -p monocode-core -p monocode-gpui --all-targets -- -D warnings
cargo test --manifest-path $M --profile native-dev -p monocode-core --lib -- <core filter>
cargo test --manifest-path $M --profile native-dev -p monocode-gpui --lib -- <gpui filter>
```

Read each exit status directly (`; echo $?`), never through a pipe. Tests must be
Linux-portable (`secondary-` keystrokes, no macOS paths). Fix and rerun only what failed.

Native Dev check against the board (once per milestone):

```bash
npm run native:dev -- --detach --chat-fixture --visual-fixture
```

Drive and capture with `.artideck/artifacts/artboard/native-ui/tools/capture.ps1`, then compare
with the milestone's board rendered by `tools/preview.sh overhaul/features.html "state=<state>"`.
Attach both images to the PR's Screenshots section. Close Native Dev when done.

PR body: fill every section of `.github/pull_request_template.md`; the How to test section lists
the commands above with their results.

---

## M1 Tool-call density (R1) — board `features-density`

1. `monocode-gpui/src/settings/preferences.rs`: add `tool_density: String` (serde default
   `"all"`), default in `Default`. Normalise unknown values to `"all"` where preferences load.
2. `monocode-gpui/src/settings/pages/chat.rs`: "Tool calls in chat" segmented row after
   "Fold finished work" (`[("all","Show all"),("failed","Hide successful"),("answers","Answers only")]`);
   update the Fold finished work description (design M1).
3. New `monocode-gpui/src/transcript/density.rs`: `enum Density`, `fn density_keeps(...)`
   implementing the design table; `mod density;` in `transcript.rs`.
4. `transcript.rs`: store `density` next to `fold_work`, include it in the preference sync and
   its early return, apply `density_keeps` in `rebuild_rows` when pushing display rows (keep
   source rows and `row.key` stable), keep in-progress tools visible while streaming.
5. Tests:
   - `transcript/density.rs` unit tests: every row in the table × 3 levels; failed tool in a
     successful group; always-visible kinds (interjection, approval, subagent, goal, milestone).
   - GPUI test in `transcript.rs` tests: a fixture transcript with success + failure + hook
     interjection + subagent, switching the preference updates visible rows without a restart.
   - Settings test: the row exists, writes `tool_density`.
6. Validation: filters `density`, `transcript::`, `settings::`.
7. Native Dev: Settings › Chat shows the row; the chat fixture at each level.

## M2 Copy resume command (R2) — board `features-menu`

1. New `monocode-core/src/resume_command.rs` (`pub mod` in `lib.rs`) per design M2; expose an
   account env helper from `monocode-core/src/accounts.rs` returning `(var, dir)` for a
   non-default account.
2. `monocode-gpui/src/shell/session_groups.rs`: menu item after "Copy session ID" (`:546`),
   disabled without provider id, hidden for unsupported providers and non-local sessions;
   handler near `:813` copies and shows a toast with the command.
3. Tests:
   - core unit tests: Claude/Codex × Windows/POSIX; paths with spaces, `'`, non-ASCII; custom
     binary path; non-default account env; id starting with `-` rejected; other providers `None`.
   - GPUI test (`shell` tests near the existing copy-session-id tests): the item is present,
     disabled without provider id, copies the expected text (fake clipboard in TestAppContext).
4. Validation: filters `resume_command`, `session_groups`.
5. Manual: paste the copied command into PowerShell; the conversation resumes. Ask the user to
   check zsh on the Mac (macOS is not on CI).

## M3 Continue in terminal / chat view (R3) — board `features-menu`

1. Core `Store::set_session_surface` (native + shared db paths), with tests in the store test
   module (round trip, refused when surfaces unsupported).
2. Find how TUI sessions open and whether their history is imported into chat (search
   `shell/tui_sessions`, `tui_session.rs`). Record the finding in this file before coding.
3. `session_groups.rs`: items "Continue in terminal view" / "Continue in chat view" (Claude
   only; disabled while running or while the terminal process is alive, with the reason).
4. Handler: close tab → `set_session_surface` (+ `set_terminal_conversation` for Chat → TUI) →
   reopen. If TUI → Chat history import is missing, ship Chat → TUI only and note the follow-up in
   the PR and in this file.
5. Tests: GPUI test switching a fixture Claude chat session to TUI reopens it as a terminal with
   `--resume <id>` in its launch args (assert on `tui_launch::build` input), and back.
6. Validation: filters `surface`, `tui_session`, `session_groups`.

## M4 ExitPlanMode plan card (R4) — board `features-plan`

0. **Spike (no code kept):** run the installed Claude CLI in stream-json with
   `--permission-mode plan --permission-prompt-tool stdio`, ask for a plan, capture the
   ExitPlanMode `can_use_tool` request (does it carry `permission_suggestions` with `setMode`?),
   try (a) allow + `updatedPermissions` setMode and (b) allow + `set_permission_mode` control
   request. Save the frames as a fixture under `monocode-core/tests/fixtures/` (or the module's
   test fixtures) and write the chosen approach here.
1. Core `provider.rs`: route ExitPlanMode before the plan-mode auto-deny (`:1385`), new
   `Event::PlanReview`, new `Decision::ApprovePlan { mode }`, `respond` per spike, update
   `request.settings.plan`/access after approval. Keep auto-deny for every other tool in plan mode.
2. GPUI: `transcript/plan_block.rs` (plan block render for ExitPlanMode tool rows, outcome
   meta), `conversation/approvals.rs` plan takeover variant (Keep planning / mode dropdown via
   `popover.rs` choice select / Approve; Esc and Enter), `conversation.rs` clears `/plan` and
   applies the chosen access on approve.
3. Tests:
   - core: frame tests with the spike fixture — ExitPlanMode in plan mode yields `PlanReview`
     (not an auto-deny); another tool in plan mode is still denied; `ApprovePlan` writes the
     expected response(s); `DenyWith` sends feedback; after approve, a later approval is no longer
     auto-denied.
   - GPUI: takeover renders for `PlanReview`; Esc → Keep planning, Enter → Approve with the
     selected mode; composer text + send → deny with message; plan block shows the outcome.
4. Validation: filters `provider::`, `approvals`, `plan_block`.
5. Native Dev with a real Claude account (costs a few cents; ask the user first): `/plan` a
   small task, approve with Accept edits, confirm the next edit is not prompted.

## M5 Fork (R5) — board `features-rewind-hover`

0. **Spike:** (a) Claude: does the installed CLI support `--fork-session` and
   `--resume-session-at`? Compare with the app-side JSONL copy on a fixture; keep the app-side
   copy unless the flags are clearly better. (b) Codex: does the targeted app-server protocol
   have `thread/fork`? (c) OpenCode fork endpoint. Record results here.
1. Core `store/fork.rs` `fork_session` (one transaction; rows, attachments, settings, folder).
2. Core `provider/fork.rs` `fork_provider` per design M5 (Claude JSONL cut + verify, Pi/Omp
   entry fork, Codex/OpenCode per spike). Refuse on prompt-text mismatch and before the last
   compact boundary.
3. GPUI: hover buttons in `transcript.rs prompt_actions` (Rewind to here added in M6; add only
   Fork from here now), "Fork from this reply" in `response_actions`, `ResponseRequest::Fork`,
   handler in `conversation.rs` (background executor → shell opens new tab → composer prefill).
4. Tests:
   - core: Claude JSONL fixture (with tool results, a sidechain, a task-notification, a compact
     boundary): cut before prompt n / after reply n produce the expected lines with the new
     sessionId; mismatch refuses; original file byte-identical afterwards.
   - core: `fork_session` copies exactly the prefix; original rows unchanged.
   - GPUI: buttons shown per gate (cloud/return disabled with reason), event emitted with the
     right row; new session opens with the prefilled composer.
5. Validation: filters `fork`, `store::`, `transcript::`.
6. Native Dev: fork a fixture Claude session from a middle message and from a reply; the
   original is unchanged; the fork resumes with `--resume <new id>` and answers with the right
   context (real account, ask first).

## M6 Rewind (R6) — boards `features-rewind-hover`, `features-rewind-dialog`

0. **Spike:** Claude file history for earlier messages (SDK file checkpointing / `rewind_files`
   control request, launch requirement). Record whether "Conversation and files" can be offered
   beyond the latest message.
1. Core: generalise `store/edit.rs` to `prepare_rewind(id, row)` / `validate` / `finish_rewind`
   keeping the recovery flag; generalise `provider/rewind.rs` to a target ordinal (Codex
   `thread/turns/list` by ordinal; Pi/Omp entry; OpenCode last turn only); Claude rewind = M5 fork
   at the cut + rebind provider id.
2. Core orchestration `rewind::run(...)` in the order of design M6 (archive copy → provider →
   local → files), each step's failure handled as designed.
3. GPUI: "Rewind to here" button in `prompt_actions` for any user row (gated);
   `conversation/rewind_dialog.rs` on `modal.rs` (radio options, file list with +/−, reasons);
   after success recall the message into the composer (existing edit recall path).
4. Tests:
   - core: failure injected at each step leaves either the untouched original or a recoverable
     state with the recovery flag; the archived copy has all rows and a provider transcript copy;
     `undoable == false` files untouched; Codex `thread/revert` called with the target turn id
     (fake app-server like the existing rewind tests).
   - GPUI: dialog defaults ("Conversation and files" only when files are restorable), reason text
     when not, Esc cancels with nothing changed, success puts the text in the composer.
5. Validation: filters `rewind`, `edit_last_turn`, `checkpoint::`, `store::`.
6. Native Dev: rewind a fixture session to a middle message, both options; check the archived
   copy under Archived.

## M7 Context breakdown (R7, P3) — board `features-context`

0. **Spike:** structured context usage from the installed Claude CLI (control request or
   `/context` output frames). If nothing structured exists, ship total + Compact now only.
1. Core `context.rs` `Breakdown` + parser + `Event::ContextBreakdown`; request only when idle.
2. GPUI: ring becomes a button with the popover (`popover.rs`), bars per category, threshold,
   Compact now → existing `/compact` path. Hooks category only after `12-04-overhaul-hooks` lands.
3. Tests: parser on captured fixtures; popover shows total-only for providers without breakdown;
   Compact now sends `/compact`.
4. Validation: filters `context`, `conversation::`.

---

## Review gate (per milestone)

One review per PR (CLAUDE.md "Review once per request"): the implementer hands the reviewer a
checklist mapping each requirement of the milestone (R-numbers in `prd.md`) to `file:line` and
its test. M4 and M6 get their own focused review of the destructive / permission paths.

## Dependencies on other children

- `12-04-overhaul-hooks` also edits `settings/preferences.rs` (hook output sub-toggle under
  Providers › Advanced): whichever lands second rebases; no shared row.
- M1 density must keep hook receipts' visibility rules from `overhaul-hooks` (systemMessage,
  failures, blocks always visible; successful receipts count as successful tool rows). If M1
  lands first, `overhaul-hooks` adds its row kinds to `density_keeps`.
- `12-04-overhaul-fold` makes background wakes their own turns; Answers only then shows each
  wake's final answer. No code dependency; test together once both land.
- `12-04-overhaul-agents`: subagent rows are always visible in every density level.
- M7's Hooks category needs `overhaul-hooks`' parsed additionalContext sizes.

## Rollback points

Each milestone PR reverts alone. M4 revert restores plan-mode auto-deny. M5/M6 revert removes
the buttons; sessions created by fork or archived by rewind stay as ordinary sessions.
