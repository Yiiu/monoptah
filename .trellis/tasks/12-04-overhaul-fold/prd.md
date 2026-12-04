# Folding and observability

## Goal

A background wake (task-notification) starts its own turn with a separator line, so "Fold finished work" no longer hides its replies; API retries, slash-command output and long silence get visible rows; long user messages show in full up to a threshold.

## Design

Approved boards: Artideck artboard `native-ui`, page "2 折叠与可观测性" (`overhaul-fold`), source
`.artideck/artifacts/artboard/native-ui/pages/overhaul/`. Each board's sticky note lists the
behaviour change and the code the current behaviour comes from.

Parent task: `12-04-session-overhaul` (task map, ordering, cross-child acceptance).

## Status

Not planned yet (user, 2026-12-04). Requirements, acceptance criteria and the design are written
when this task is picked up.
