# Missing session features

## Goal

Build the six features on design page "5 功能补齐" in Monoptah Native: fork and rewind from any
message, a rewind confirmation, the ExitPlanMode plan card with an approval takeover, Copy resume
command and Continue in terminal / chat view in the session menu, a tool-call density setting,
and a context breakdown. They ship as separate milestones (one PR each), in the order in
`implement.md`.

## Design source

Artideck artboard `native-ui`, page "5 功能补齐" (`overhaul-features`), boards
`features-rewind-hover`, `features-rewind-dialog`, `features-plan`, `features-menu`,
`features-density`, `features-context` (`.artideck/artifacts/artboard/native-ui/pages/overhaul/features.html`,
notes `n-features-*` in `canvas.json`). Parent: `12-04-session-overhaul`. Code map:
`research/code-map.md`.

## Decisions

- Milestones are independent PRs; each can be reviewed and merged alone (user, 2026-12-05: plan
  every child fully so other agents can build them).
- Fork and rewind are one milestone family but two PRs: fork first (never destroys anything),
  rewind second.
- Recommended split (not done here; the parent owner decides): rewind with file restore (M6) is
  large and destructive enough to be its own child task if it grows past one PR.

## Requirements

### R1 Tool-call density (board `features-density`)

- R1.1 Settings › Chat › Transcript gets "Tool calls in chat", a segmented control: Show all
  (today's behaviour, default) / Hide successful / Answers only.
- R1.2 Hide successful hides tool rows and tool groups whose every call succeeded; a group with a
  failed call shows only its failed calls.
- R1.3 Answers only shows user messages and each turn's final answer; it hides work lines, tool
  groups, reasoning and intermediate prose.
- R1.4 Whatever the level, these always show: approvals and questions (takeover cards and their
  transcript rows), errors and failed tools, interjections (including hook messages addressed to
  the user), subagent rows, goal rows, provider switches, and milestones (compaction).
- R1.5 The "Fold finished work" description is corrected to say it folds intermediate text as
  well as tool calls.
- R1.6 The preference persists like the other Chat preferences and applies to open transcripts
  immediately.

### R2 Copy resume command (board `features-menu`)

- R2.1 The session context menu gets "Copy resume command" directly after "Copy session ID", for
  a single selected session that has a provider session id; otherwise it is disabled.
- R2.2 The copied text changes to the session's working directory, then resumes: Claude
  `claude --resume <id>`, Codex `codex resume <id>`. Other providers: item hidden.
- R2.3 The command uses the CLI the app launches (Settings › Providers command override if set,
  else the provider's default name), and carries the account's config-dir environment variable
  when the session uses a non-default account, so pasting it resumes the same conversation.
- R2.4 Shell syntax follows the OS: PowerShell on Windows, POSIX sh on macOS and Linux; paths and
  ids are quoted.
- R2.5 After copying, a toast shows the full command (kit `settingsToast` style, as on the
  board).

### R3 Continue in terminal view / chat view (board `features-menu`)

- R3.1 A Claude Chat session offers "Continue in terminal view"; a Claude TUI session offers
  "Continue in chat view". Hidden for other providers and while a turn is running.
- R3.2 Switching keeps the same session row, title, project and provider session id; the session
  reopens in the other surface and resumes the same Claude conversation.
- R3.3 Nothing is lost: chat rows stay in the store; a TUI session switched to chat shows the
  conversation loaded from the Claude transcript.

### R4 ExitPlanMode plan card (board `features-plan`)

- R4.1 In plan mode, Claude's `ExitPlanMode` request is no longer auto-denied; every other
  approval in plan mode keeps today's auto-deny.
- R4.2 The plan renders in the transcript as a plan block: the code-block frame with a "Plan"
  header (step count when the plan is a list), the full markdown, Maximize and Copy.
- R4.3 The composer shows an approval takeover "Approve this plan?" with: Keep planning (Esc),
  a permission dropdown (Ask / Accept edits / Full access, default from the session's access
  setting, shown as "then run with …"), and Approve (Enter).
- R4.4 Approve allows the tool, leaves plan mode and continues with the chosen permission;
  Keep planning denies and stays in plan mode; typing in the composer and sending denies with
  that text as feedback.
- R4.5 The plan block stays in the transcript after the decision, with its outcome
  (Approved · Accept edits / Kept planning) as grey meta.
- R4.6 Codex: unchanged (its plan mode has no ExitPlanMode); the plan block is Claude-only.

### R5 Fork (board `features-rewind-hover`)

- R5.1 Hovering a user message shows Copy, Edit (existing, last turn only), Rewind to here,
  Fork from here. Hovering a reply adds "Fork from this reply" after Second opinion.
- R5.2 Fork from here creates a new session with the conversation before that message and puts
  the message text (and attachments) into the new session's composer, unsent. Fork from this
  reply creates a new session with the conversation up to and including that reply, empty
  composer.
- R5.3 The original session is not changed in any way.
- R5.4 Supported for Claude, Codex, Pi, Omp and OpenCode. Disabled with a reason where the
  provider or the cloud/return gate does not allow it (`checkpoint::gate`, `Operation::Fork`).
- R5.5 The new session is titled "<original title> (fork)", sits in the same project and
  folder, and opens in a new tab.

### R6 Rewind (boards `features-rewind-hover`, `features-rewind-dialog`)

- R6.1 Rewind to here (any user message, not only the last) opens a confirmation dialog.
- R6.2 The dialog offers "Conversation and files" and "Conversation only". When file restore is
  possible it is the default and lists each file it restores with +/− line counts; otherwise
  only "Conversation only" is offered, with the reason.
- R6.3 Files the user changed after that point outside the session are not touched
  (`CheckpointFile.undoable == false` files are listed as kept).
- R6.4 The rewound part of the conversation is not deleted: the full session is first kept as
  an archived copy titled "<title> (before rewind)" (see Open questions).
- R6.5 After rewinding, the message goes back into the composer, editable, unsent (same as Edit
  last message).
- R6.6 Supported for Claude and Codex at minimum; Pi/Omp/OpenCode at least for the last turn
  (today's behaviour). A failure after the provider may have changed leaves the session blocked
  with the existing recovery guard, never silently inconsistent.

### R7 Context breakdown (board `features-context`, priority P3)

- R7.1 Clicking the context ring opens a popover with the total ("41.2k of 200k · 21%") and a
  per-category breakdown when the provider supplies one: messages, tool results, system prompt
  and tools, memory files, MCP tools, hook-injected context.
- R7.2 The footer shows the auto-compact threshold and a "Compact now" button that runs the
  existing `/compact`.
- R7.3 Providers without a breakdown show only the total and Compact now.

## Acceptance Criteria

- [ ] R1: each density level verified in Native Dev on a fixture session with successful and
      failed tools, an approval, a hook message and a subagent; matches `features-density`.
- [ ] R2: the copied command, pasted into PowerShell (Windows) and zsh (macOS), resumes the same
      conversation, including for a second Claude account.
- [ ] R3: a Claude chat session switched to terminal view and back keeps its conversation.
- [ ] R4: a `/plan` turn ends with the plan block and takeover; Approve continues with the chosen
      permission; Keep planning and feedback both keep plan mode; other plan-mode approvals are
      still denied.
- [ ] R5: fork from a user message and from a reply, for Claude and Codex, leave the original
      session byte-identical (rows and provider transcript).
- [ ] R6: rewind to a middle message for Claude and Codex restores the conversation, optionally
      files, keeps the archived copy, and recovers cleanly when the provider call fails.
- [ ] R7: the popover shows the breakdown for Claude (or the total only, if the protocol spike
      finds no structured source) and Compact now works.
- [ ] Each milestone's UI matches its board in a Native Dev screenshot; tests listed in
      `implement.md` pass; CI green.

## Decisions (user, 2026-12-05: "都按你推荐")

- Rewind saves an archived copy of the whole session before it changes anything (open question 1).
- If rewind (milestone 6) does not fit in one PR, split it into its own child task under `12-04-session-overhaul` before starting it.
- All other open questions below take their recommended default.

## Open questions (recommended default in bold)

1. Where does the rewound conversation go? **Keep an archived copy of the whole session before
   rewinding** (visible under Archived), rather than a hidden history store.
2. Fork placement: **new tab, same project folder, title "<title> (fork)"**.
3. Rewind for Pi/Omp/OpenCode beyond the last turn: **only if their fork APIs support an entry id
   (Pi does via `get_fork_messages`); otherwise disable with a reason**.
4. Density default: **Show all**, so nothing changes for current users.
5. Context breakdown source for Claude: **a structured control request if the CLI has one (spike
   in M6), else parse `/context` output, else total only**.

## Out of scope

- Hook rows themselves (child `12-04-overhaul-hooks`); this task only keeps them visible in the
  density levels.
- Codex TUI resume (`tui_caps` has no Codex resume).
- The Tauri app.
