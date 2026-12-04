# Hook visibility in the transcript

## Goal

Make Claude Code hooks visible in Monoptah Native: what ran, how long it took, what it added to
Claude's context, what it said to the user, and when it blocked or failed. Today only a failed
`hook_response` shows, as a "Hook" interjection (`crates/monocode-core/src/provider.rs:1275`).

## Design source

Approved boards (PR #47): Artideck artboard `native-ui`, page "1 Hook 可见性" (`overhaul-hooks`),
source `.artideck/artifacts/artboard/native-ui/pages/overhaul/hooks.html`, notes `n-hooks-*` in
`canvas.json`. Board ids below are those boards. Parent: `12-04-session-overhaul`.

Research and code map: `research/hook-frames-and-code-paths.md`.

## Scope

Claude sessions in the Native chat surface (Claude stream-json transport). Codex, Pi, OpenCode,
ACP providers and Claude TUI sessions (`tui_session.rs`) are out of scope: they have no hook frames
on this wire. The Tauri app is out of scope except that it must still open sessions Native saved.

## Requirements

### R1 Running SessionStart group (board `hooks-running`)

- R1.1 On the first `hook_started` of an event, a hook group row appears in the turn: a neutral tile
  with the spinner, the title "Running SessionStart hooks" with the work-line shimmer, and
  right-aligned grey meta "<source> · <done> of <total> done" (source = the part after `:` in
  `hook_name`, e.g. `startup`, `resume`, `compact`).
- R1.2 Each command is one line under the group on the rail: a spinner while running, a check when
  it succeeded, its name (R6), and right-aligned meta: a live timer while running, then
  `exit N · 0.41s`. The timer turns `--warning` colour at 10 s.
- R1.3 While any hook of the turn runs and Claude has not started answering, the composer status
  strip reads phase "Running <Event> hook" with the elapsed time and step
  "<command name> · Claude starts when it finishes"; Esc stops the turn as today.

### R2 Finished receipt and systemMessage (board `hooks-done`)

- R2.1 When every command of the event has a `hook_response` with `outcome: success`, the group
  collapses to one receipt line: tile with the `zap` icon, "Ran N <Event> hooks" ("Ran <Event> hook"
  for one), meta `exit 0 · <total duration> · +<size> context` (size of what the hooks added to
  Claude's context, R7; omitted when zero).
- R2.2 A hook `systemMessage` (R7) shows as the existing "Hook" interjection divider, never folded,
  with the source after the label: "Hook  <Event> · <command name>". It carries no severity.
- R2.3 UserPromptSubmit hooks get the same receipt line, placed after the user message and before
  the turn's work line.
- R2.4 Receipt lines and systemMessages are saved with the session and reappear on reload.
- R2.5 Receipt lines are not part of the "Fold finished work" fold: they stay visible above the
  work line, like the board.

### R3 Expanded receipt (board `hooks-expanded`)

- R3.1 Clicking a receipt line toggles a list of its commands (R1.2 style, finished).
- R3.2 Clicking a command toggles its output frame: code-block border, header "Added to Claude's
  context" with size and line count and a copy button, the first 6 lines, "Show all N lines" to
  expand, and a footer with "stderr empty" or the stderr first line, and the settings file the hook
  came from (R6).
- R3.3 Hovering a command shows the full command line and matcher in a tooltip when R6 resolved
  them.

### R4 Tool hooks, blocks and failures (board `hooks-fail`)

- R4.1 PreToolUse / PostToolUse hooks never get their own row. Their result is right-aligned meta on
  the tool row: "N hooks ✓" when all succeeded; "Blocked by PreToolUse" in `--warning` colour when
  a PreToolUse hook blocked the call; "PreToolUse ✓ · PostToolUse failed" with the failed part in
  `--fail` colour.
- R4.2 A blocked or failed tool hook expands automatically under the tool row: an output frame in
  the warning or fail tone with hook name, `exit N · duration`, and the reason (block reason, or
  stderr, or stdout).
- R4.3 A Stop hook that makes Claude continue shows as the "Hook" interjection with source
  "Stop · <command name>" and its reason text; its severity tag reads "Asked Claude to continue"
  in `--warning` colour.
- R4.4 A failed SessionStart or UserPromptSubmit hook shows its receipt line in the fail state and
  auto-expands the failed command (replacing today's concern interjection for new turns).

### R5 Setting (board `hooks-settings`)

- R5.1 Settings › Providers › Advanced gets an indented sub-toggle "Show hook output in chat"
  directly under "Claude Code hooks", default on, with the description from the board.
- R5.2 Off hides receipt lines (R2.1, R2.3, R3) and the "N hooks ✓" meta. systemMessages, blocks,
  failures and Stop continuations still show. The change applies immediately to open transcripts,
  including saved history (it is a display filter, not a capture switch).
- R5.3 When "Claude Code hooks" is off the sub-toggle is drawn disabled and cannot be changed.
- R5.4 The sub-toggle is findable in settings search ("hook output", "hooks chat").

### R6 Command names

- R6.1 A command line shows the script name (file name of the first path-like token of the
  configured command, e.g. `session-start.py`). The name comes from the hook configuration Claude
  loaded for the session (user, project and local settings files), matched by event, matcher and
  start order.
- R6.2 When the configuration cannot be matched (count mismatch, unreadable file, plugin hooks),
  the line reads "<Event> hook <n>" and no settings-file footer is shown.

### R7 Context and messages from hook output

- R7.1 For each `hook_response`, parse `stdout` (then `output`) as JSON when it is a JSON object:
  `systemMessage` → R2.2; `hookSpecificOutput.additionalContext` → "Added to Claude's context";
  PreToolUse `permissionDecision: "deny"` + `permissionDecisionReason`, or top-level
  `decision: "block"` + `reason` → a block (R4); Stop `decision: "block"` + `reason` → R4.3.
- R7.2 Plain (non-JSON) stdout of a SessionStart or UserPromptSubmit hook that exited 0 counts as
  added context. Exit code 2 is a block with stderr as the reason.
- R7.3 Stored output is bounded (see design) and marked as truncated when cut.

### R8 Compatibility

- R8.1 Sessions saved before this change render as before (existing "Hook" concern interjections
  stay).
- R8.2 Sessions saved by this change open in older Native builds and in the Tauri app without
  errors; the receipt degrades to a one-line system text there.
- R8.3 Claude CLIs that do not support `--include-hook-events` keep working: Native still shows
  SessionStart (which needs no flag) and never passes an unknown flag.

## Acceptance Criteria

- [ ] `hooks-running`: with a SessionStart hook that sleeps 12 s, the group shows the spinner, both
      command lines with a live timer turning yellow after 10 s, the status strip reads
      "Running SessionStart hook 12s · <name> · Claude starts when it finishes".
- [ ] `hooks-done`: after it finishes, one receipt line "Ran 2 SessionStart hooks" with
      `exit 0 · <duration> · +<size> context`; a hook printing `{"systemMessage": …}` shows the
      Hook divider with its source; a UserPromptSubmit hook adds its own receipt line; the receipt
      survives an app restart and stays visible when "Fold finished work" folds the turn.
- [ ] `hooks-expanded`: receipt → commands → output frame with 6 lines, Show all, copy, stderr and
      settings-file footer.
- [ ] `hooks-fail`: a PreToolUse hook exiting 2 shows "Blocked by PreToolUse" and the reason under
      the tool row; a failing PostToolUse shows the split meta and the stderr frame; a successful
      pair shows "2 hooks ✓"; a Stop hook that blocks shows the Hook divider with
      "Asked Claude to continue".
- [ ] `hooks-settings`: the sub-toggle sits indented under "Claude Code hooks", defaults on, hides
      only success receipts and meta when off, is disabled while hooks are off, and is found by
      settings search.
- [ ] A session saved by this build opens in the previous Native build and in the Tauri app.
- [ ] With a Claude CLI that lacks `--include-hook-events`, sessions start and SessionStart
      receipts still appear.
- [ ] Core and GPUI tests listed in `implement.md` pass; `cargo fmt`, clippy `-D warnings` and CI
      are green.

## Out of scope

- Hooks for providers other than Claude; Claude TUI sessions.
- Editing hook configuration from Monoptah.
- A raw hook event log (belongs to page 2's Diagnostics/Events work, `12-04-overhaul-fold` /
  `12-04-overhaul-panel`).
