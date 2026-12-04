# Session overhaul designs on the Native UI kit

## Goal

Redraw the six session-overhaul design pages inside the approved Native UI kit artboard
(`.artideck/artifacts/artboard/native-ui/`), built only from kit components and shown in the
user's own layout (Tree sidebar + Rounded workspace), so the overhaul designs look like the real
app and can be approved page by page before any product work starts.

## Background

- The session-overhaul artboard (6 pages, 28 boards) was drawn before the kit existed, with its own
  `kit.js` / `app.css`. Two rounds were rejected as "not high-fidelity, many strange designs".
- The Native UI kit (task `12-04-native-ui-kit`, PR #46, `769c208a`) now records the real app:
  tokens, components and 32 capture-backed screens. Its decision Q21: move the overhaul pages into
  the kit artboard and redraw them with kit components; the old artboard stays as a local archive.
- The old artboard is untracked and lives only in the main checkout
  (`C:\dev\monoptah\.artideck\artifacts\artboard\session-overhaul`). Its boards and captions are
  the source of the design intent.

## Decisions

- **Pilot first** (user, 2026-12-04): page 1 "Hook 可见性" is migrated and approved before the
  other five pages are drawn. The pilot fixes the drawing conventions the rest follow.
- **Tracked as this Trellis task** (user, 2026-12-04).
- **Layout**: Tree sidebar + Rounded workspace, as kit decision "Feature designs for the user use
  their own layout (Rounded + Tree)" and the approved screen `screen-tree-rounded`.
- **Archive**: the old `session-overhaul` artboard is not edited, moved or committed.

## Page inventory

| # | Page | Old boards | New boards (pilot defines the pattern) |
|---|------|-----------|-----------------------------------------|
| 1 | Hook 可见性 | hook-running, hook-done, hook-expanded, hook-fail, hook-settings | **pilot** |
| 2 | 折叠与可观测性 | wake-before, wake-after, obs-retry, obs-silent, obs-user | later |
| 3 | 长内容收起 | scroll-sticky, scroll-collapsed, scroll-keys | later |
| 4 | Subagent 与 Agent Team | agent-running, agent-settled | later |
| 5 | 功能补齐 | rewind-hover, rewind-dialog, plan-card, sess-menu, density, context | later |
| 6 | 右侧面板整合 | panel-anatomy, panel-agents, agent-panel, team, raw-events, review, sess-import | later |

## Requirements

- R1 Each overhaul page is a new page in the `native-ui` canvas; its boards link `../kit/*` and
  `../tokens.css` and never copy kit files. New pieces that the kit lacks (e.g. a hook receipt row)
  are added as overhaul-specific helpers in the page's own script, built from kit primitives
  (`tile`, `rail`, `tool`, `interjection`, `statusStrip`, settings rows).
- R2 Every board shows the change in context: a full Tree + Rounded window (kit `screens.frame`)
  for the main state, and focused crops only where the window adds nothing.
- R3 Each board states what is **current** (backed by a kit capture or code, cited) and what is
  **new**. New elements are visibly marked; the caption explains the behaviour in Chinese,
  matching the old captions' content.
- R4 Content stays fictional (monoptah, dino-rogue, line-lab); no private project or session names.
- R5 Dark default theme, as the live app; light must still render.
- R6 Design intent of the old boards is kept unless it conflicts with the real app; any change of
  intent is listed for the user rather than made silently.

## Acceptance Criteria

Pilot (page 1):

- [x] Page "1 Hook 可见性" in `native-ui` has boards for: SessionStart running, finished receipt +
      systemMessage, expanded receipt, tool hooks blocked / failed, settings toggle.
- [ ] Each board renders standalone and in Artideck; Artideck Check passes for the artboard.
      (2026-12-04: no errors; pages 2–6 loaded in the browser, page 1 still waits for a browser load.)
- [x] A "today" reference board (or caption) shows how hooks appear in the app now (only failed
      hooks, as a "Hook" interjection, `provider.rs:1277`).
- [x] The user approves the pilot page, or the requested changes are made and re-approved.

Whole task:

- [x] Pages 2–6 migrated with the pilot's conventions, each approved by the user ("我觉得设计稿可以了", 2026-12-04).
- [ ] The artboard changes land through a `docs(design): …` PR, squash-merged.

## Out of scope

- Product code changes (they become the overhaul's own tasks after approval).
- Editing or deleting the old `session-overhaul` artboard.
- New live captures of overhaul states (they do not exist in the app yet); "current" references
  reuse the kit's existing captures.
