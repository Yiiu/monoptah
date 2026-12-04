# Hook visibility in the transcript

## Goal

Show Claude hooks in the transcript: a running SessionStart group with per-command timers, a one-line receipt for successful hooks, an expandable view of what each hook added to Claude's context, hook results on tool rows with blocks and failures expanded, systemMessage shown as a Hook divider, and a "Show hook output in chat" sub-toggle under Providers › Advanced.

## Design

Approved boards: Artideck artboard `native-ui`, page "1 Hook 可见性" (`overhaul-hooks`), source
`.artideck/artifacts/artboard/native-ui/pages/overhaul/`. Each board's sticky note lists the
behaviour change and the code the current behaviour comes from.

Parent task: `12-04-session-overhaul` (task map, ordering, cross-child acceptance).

## Status

Not planned yet (user, 2026-12-04). Requirements, acceptance criteria and the design are written
when this task is picked up.
