# Collapse long content

## Goal

When a reader opens a long block in the transcript (a tool group, a "worked for" fold, a
subagent panel, a long tool output, a long user message) and scrolls into it, they can always
see which block they are in and close it without scrolling back to find its header. Closing
it leaves them at that block's header, not somewhere below it.

## Design

Approved boards: Artideck artboard `native-ui`, page "3 长内容收起" (`overhaul-scroll`),
source `.artideck/artifacts/artboard/native-ui/pages/overhaul/scroll.html`; sticky notes
`n-scroll-sticky`, `n-scroll-collapsed`, `n-scroll-keys` in `canvas.json`.
Parent: `12-04-session-overhaul`. Code facts: `research/code-map.md`.

## Requirements

### R1 Sticky header (board `scroll-sticky`)

- R1.1 When the first visible line of the transcript belongs to an open block whose header has
  scrolled above the viewport, a sticky row shows at the top of the transcript: the block's
  tile and title, for tool groups the position "· 6 of 14" (the first visible step / all
  steps), a "Collapse" button with an `Esc` keycap.
- R1.2 Blocks covered: tool groups, work folds, subagent panels and tool details (error output,
  command chains) inside a single tool row, expanded user messages. Nested open blocks show
  only the innermost one.
- R1.3 The sticky row disappears as soon as the block's real header is visible again or the
  block is closed. It never shows for a block that is still running in its bounded window
  (its header is always visible there).
- R1.4 Clicking the sticky title scrolls to the block's header; clicking Collapse closes the
  block (R2).
- R1.5 Not shown in document views (`TranscriptView.document`).

### R2 Collapse keeps the header in view (board `scroll-collapsed`)

- R2.1 Closing a block whose header is above the viewport (from the sticky row, Esc, or
  Collapse all) anchors the view to that header: when the closing motion ends, the header is
  the first row of the viewport.
- R2.2 The header gets a short highlight (running-accent tint, about 0.9 s fade) so the reader
  sees where they landed. With reduce motion the highlight shows without a fade and the
  collapse is instant.
- R2.3 General fix: whenever closing motion removes the row the viewport is anchored to, the
  view re-anchors to the nearest surviving row at or above it in the same turn (the same rule
  `rebuild` already uses), never to whatever row now holds the old index.
- R2.4 Clicking a visible header behaves as today (no scroll, no highlight).

### R3 Keys and Collapse all (board `scroll-keys`)

- R3.1 `Esc` closes the block shown in the sticky row. It sits in Escape's existing
  one-thing-per-keystroke chain after the transcript's selection, menus, pickers and visible
  approval, and before stopping the turn: with a sticky row visible during a running turn, the
  first Esc collapses, the next one stops.
- R3.2 `Shift+Esc` closes every open block in the focused conversation (tool groups, work
  folds, expanded messages, subagent and tool-detail parts) and keeps the reader in the turn
  they were reading.
- R3.3 The session context menu gets "Collapse all" (single session, loaded conversation
  only; disabled otherwise).
- R3.4 `Alt+↑` / `Alt+↓` jump to the previous / next user message of the focused
  conversation, also when the outline rail is hidden. The rail itself is unchanged
  (`transcript/outline.rs:188`).
- R3.5 A hint bar ("Esc Collapse this · Shift+Esc Collapse all · Alt+↑ Alt+↓ Previous / next
  message") appears once, the first time a sticky row appears, at the bottom of the transcript
  above the jump button; it hides after 6 s, on any of those keys, or on click, and never shows
  again (persisted).
- R3.6 All new commands are rebindable through `settings/keymap.rs`.

## Acceptance Criteria

- [ ] Scrolling into the middle of an open 14-step tool group shows the sticky row with
      "· N of 14" matching the first visible step; scrolling back above the header hides it.
- [ ] The sticky row appears for a tall subagent panel and a tall open tool error output when
      scrolled past their header line.
- [ ] Collapsing from inside a block taller than the viewport, with motion on and with reduce
      motion, ends with that block's header at the viewport top (±1 px) and highlighted.
- [ ] Removing the anchored row by any closing motion never moves the reader below the
      collapsed block (regression test for the motion loop).
- [ ] During a running turn with a sticky row visible: first Esc collapses (turn still
      running), second Esc stops the turn. Without a sticky row, Esc behaves as today.
- [ ] Shift+Esc and the context-menu "Collapse all" close every open block; the reader stays in
      the same turn.
- [ ] Alt+↑ / Alt+↓ move between user messages; at the first / last message they do nothing.
      Alt+↑ in the diff review and file editor still moves between hunks / changes.
- [ ] The hint bar shows once per install and not again after restart.
- [ ] No measurable scroll regression: the `transcript::perf_scroll` tests stay green and the
      sticky lookup does no per-frame work proportional to the transcript length.
- [ ] Native Dev screenshots of the three states match the boards (layout, copy, colours).
- [ ] GPUI tests are Linux-portable; CI green.

## Out of scope

- Splitting subagent panels into separate list rows (not needed, see design.md §2).
- Hook groups from `overhaul-hooks`: they become sticky blocks when that task lands, through
  the block-kind table in design.md §2.
- Changing the outline rail's look.

## Decisions (user, 2026-12-05: "都按你推荐")

- All open questions below take their recommended default.

## Open questions (recommended defaults are what the plan builds)

1. Nested open blocks (work fold containing an open tool group): show only the innermost
   block, or stack both rows? **Default: innermost only** (matches the board).
2. Should the composer strip's "Esc to stop" change while a sticky row is visible? **Default:
   no**; the sticky row carries its own Esc keycap, and the second Esc still stops.
3. When to show the hint: first sticky appearance, or first expand of any block taller than
   the viewport? **Default: first sticky appearance** (that is when the keys are useful).
