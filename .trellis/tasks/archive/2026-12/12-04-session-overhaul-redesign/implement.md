# Implement: Session overhaul on the Native UI kit

## A. Pilot: page 1 Hook 可见性

1. In worktree `.worktrees/session-overhaul-redesign` (branch `docs/session-overhaul-redesign`,
   from `origin/main` `769c208a`): read the kit helpers used (`kit/c/chat.js` tile, rail, tool,
   interjection, workLine, composer/statusStrip; `kit/screens.js` frame; settings-window Providers).
2. Write `pages/overhaul/overhaul.css` and `overhaul.js` (board scaffold, new-mark, hook helpers —
   design §2–3).
3. Write `pages/overhaul/hooks.html` with states today, running, done, expanded, fail; settings
   board via the kit settings window plus `settingsSubRow`.
4. Add page "1 Hook 可见性" and its boards to `canvas.json`.
5. Render each board standalone with `tools/preview.sh`; compare against kit captures
   `screen-tree-rounded` / `screen-running`; fix.
6. Artideck Check on the artboard (exit 0).

**Gate (pilot):** user reviews page 1 in Artideck. Fix and repeat until approved. Record the
conventions the user approved in this file before step B.

## B. Pages 2–6

7. One page at a time, same loop (helpers → boards → canvas → render → check), in the order 2, 3,
   4, 5, 6. Page 6 reuses the kit right-panel components.
8. Gate per page (or per two pages if the user prefers).

Status 2026-12-04: pilot approved by the user ("没问题，接下来全部画出来吧"). Approved conventions:
component-sized sheets (w ≤ 960, kit helpers only, `C.cell` + `C.column`), notes as stickies beside
one-board groups, `data-new` dashed marks. Pages 2–6 drawn (fold.html, scroll.html, agents.html,
features.html, panel.html; 23 boards) and added to the canvas; each board previewed once in headless
Edge. Awaiting the user's review in Artideck and a browser-backed Check.

## C. Land

9. `git diff --stat origin/main` shows only `.artideck/artifacts/artboard/native-ui/` and this task.
10. Commit `docs(design): redraw the session overhaul on the native UI kit`, PR with the template,
    squash-merge after review.

## Validation commands

- Standalone render: `bash .artideck/artifacts/artboard/native-ui/tools/preview.sh <board> <state> <w> <h>`.
- Artideck: `node <adeck skill>/app/adeck.cjs check --project-dir <worktree> --artifact artboard/native-ui`
  (exit 0 required).
- No product code changes, so no cargo / npm gates.

## Rollback points

After each gate the artboard is consistent. Abandoning: delete `pages/overhaul/` and the overhaul
pages from `canvas.json`.
