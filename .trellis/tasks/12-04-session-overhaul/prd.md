# Session overhaul (Native)

## Goal

Build the six session-overhaul designs approved on 2026-12-04 in Monoptah Native (GPUI). The
designs live in the Artideck artboard `native-ui`, pages `overhaul-*`
(`.artideck/artifacts/artboard/native-ui/pages/overhaul/`, PR #47). Each board's sticky note says
what changes and which code the current behaviour comes from.

## Task map

| Child | Design page | Boards |
|---|---|---|
| `12-04-overhaul-hooks` | 1 Hook 可见性 (`overhaul-hooks`) | hooks-today, -running, -done, -expanded, -fail, -settings |
| `12-04-overhaul-fold` | 2 折叠与可观测性 (`overhaul-fold`) | fold-before, -after, -retry, -silent, -user |
| `12-04-overhaul-scroll` | 3 长内容收起 (`overhaul-scroll`) | scroll-sticky, -collapsed, -keys |
| `12-04-overhaul-agents` | 4 Subagent 与 Agent Team (`overhaul-agents`) | agents-running, -settled |
| `12-04-overhaul-features` | 5 功能补齐 (`overhaul-features`) | features-rewind-hover, -rewind-dialog, -plan, -menu, -density, -context |
| `12-04-overhaul-panel` | 6 右侧面板整合 (`overhaul-panel`) | panel-anatomy, -agents, -agent, -team, -events, -review (not -import) |
| `12-05-overhaul-session-import` | 6 右侧面板整合 (`overhaul-panel`) | panel-import (split from overhaul-panel M5, 2026-12-05) |

Each child is planned, built, reviewed and merged on its own (its own PR).

## Ordering

- No order is fixed yet (user, 2026-12-04: build the task tree, plan later).
- `overhaul-panel` (Agents tab, Agent Team) reuses the subagent data that `overhaul-agents` adds:
  plan `overhaul-agents` first or include that data in the panel task.
- `overhaul-features` (density setting) and `overhaul-hooks` (hook settings sub-toggle) both add
  settings rows; whichever lands second rebases on the first.

## Cross-child acceptance

- Each child's UI matches its approved boards, checked against Native Dev screenshots.
- Settings added by any child keep the existing settings page structure (Providers › Advanced,
  Chat › Transcript).
- No child changes saved-session formats without a migration note in its design.

## Out of scope

- The Tauri app.
- Redesigning beyond the approved boards; new design questions go back to the artboard first.
