# Tell the user when a turn goes silent after the reply started

> **Absorbed by `12-04-overhaul-fold`** (user, 2026-12-05). Build the long-silence notice there, from its approved board `fold-silent`; archive this task in that PR.

Parent: `11-28-windows-stuck-turns`. `design.md` and `implement.md` are written before
`task.py start`.

## Already delivered (PR #40)

`crates/monocode-gpui/src/runtime/turn_progress.rs` shows a wait reason in the composer status
row for every phase before the reply starts: preparing, Git checkpoint, starting or resuming the
agent, sending, and "No reply from {Agent} yet" after 60 s (`FIRST_REPLY_DELAY`). The reason
clears when the phase changes, and the status row already offers Stop and copyable diagnostics.

What is left is the `Responding` phase, which has no wait threshold: once the first reply
arrives, a turn that then stops producing output (a hung tool, a stalled stream) looks the same
as one that is working.

## Problem

In the 16:30 incident the user waited 8 minutes with no sign that nothing was happening. Since
PR #40 that is true only after the reply has started.

## Requirements

1. While a local turn is in `Responding` and no provider event has arrived for `SILENCE_HINT`
   (3 minutes), the composer status row shows a reason, through the same mechanism as the
   pre-reply reasons:
   - nothing running: "No output from {Agent} for N min"
   - a tool is running: "{Tool} has been running for N min with no output"
   The minutes count up while the silence lasts.
2. Stop in the status row is the existing Stop (forced-stop guarantee from #39).
3. The reason disappears as soon as any provider event arrives, and when the turn ends.
4. No reason while the turn waits for the user (approval, question) or while stopping.
5. Nothing is killed or failed automatically: a long build is a legitimate silence.
6. Copy follows the existing writing rules; Chinese strings are added if the app's i18n covers
   this area.

## Acceptance criteria

- [ ] GPUI test: in `Responding` with no provider event for `SILENCE_HINT`, the reason
      appears; an event clears it; turn end clears it.
- [ ] GPUI test: no reason while an approval or question is pending, or while stopping.
- [ ] GPUI test: the tool variant names the running tool.
- [ ] Screenshot of the reason in the dev build, light and dark.
