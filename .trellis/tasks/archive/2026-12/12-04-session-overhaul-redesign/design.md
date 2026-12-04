# Design: Session overhaul on the Native UI kit

Requirements are in `prd.md`. Kit structure and fidelity loop: `12-04-native-ui-kit/design.md`
(archived with that task; also on `main` in history).

## 1. Where it lives

```
.artideck/artifacts/artboard/native-ui/
  canvas.json                    + pages "1 Hook 可见性" … "6 右侧面板整合" (ids overhaul-hooks, …)
  pages/
    overhaul/
      overhaul.css               shared overhaul marks: "new" outline, caption column, before/after
      overhaul.js                shared helpers: board scaffold (window + caption), new-mark,
                                 hook receipt row, settings sub-row — built on kit.c.chat / kit.c.shell
      hooks.html                 page 1 boards (prop `state`)
      …                          later pages: fold.html, scroll.html, agents.html, features.html, panel.html
```

One folder `pages/overhaul/` instead of six, so the shared helpers sit next to the boards that use
them and the kit folders stay a record of the current app.

## 2. Board shape

Each board is a component sheet like the kit's Components page (user, 2026-12-04: full windows
made the boards far too big): `kit-surface` + `kit-sheet`, a short title with a 现状 / 改后 tag,
and `C.cell(C.column(rows))` for the transcript (832 column, board w 960, height from content),
plus a composer cell only when the composer changes. A whole window is drawn only when placement
in the shell is itself the question.

- Notes: one Artideck sticky beside each board (each board is its own group, sticky `beside` it),
  carrying the old captions in Chinese and the source lines. Nothing explanatory inside the board.
- New elements carry a `data-new` attribute; `overhaul.css` draws a thin accent outline and a
  small "NEW" tag, toggled by a board parameter `marks` (default on) so the clean look can be
  checked too.

## 3. Page 1 mapping (pilot)

| Old board | New board | Kit parts used | New helper |
|-----------|-----------|----------------|------------|
| (none) | `hooks-today`: how a failed hook shows now | `interjection` ("Hook" divider), user bubble, prose | — |
| hook-running | `hooks-running` | `tile` (spinner), `rail`, `statusStrip` in composer | `hookGroup`, `hookLine` |
| hook-done | `hooks-done` | `tile`, `interjection` for systemMessage, `workLine` fold, prose | `hookGroup` |
| hook-expanded | `hooks-expanded` | `rail`, `codeBlock` frame for added context, copy button | `hookOutput` |
| hook-fail | `hooks-fail` | `tool` rows in a group rail, right-aligned coloured meta, `interjection` | `toolHookMeta`, `hookOutput` (warn/fail) |
| hook-settings | `hooks-settings` | kit settings window, Providers page | `settingsSubRow` (indented toggle, disabled when parent off) |

Rules taken from the real app (memory `native-mockup-style`): status is coloured text, not pills;
meta is right-aligned grey; no bordered cards around rows; the systemMessage uses the existing
"Hook" interjection divider.

## 4. Fidelity

- Every kit part is already capture-checked; the pilot checks only composition and the new
  helpers. Render with `tools/preview.sh` (headless Edge, standalone) and compare against the
  kit's `screen-tree-rounded` and `screen-running` captures for spacing and density.
- New helpers cite the GPUI code they extend (`transcript.rs` tool / group rows,
  `provider.rs:1277` hook interjection, `settings/pages/providers.rs:134-135`).

## 5. Risks

- `screens.frame` defaults (Explorer on the right, fixture tabs) may crowd a design board: pass
  `right: false` / fewer tabs where the panel is irrelevant.
- Kit helpers may not expose an option the overhaul needs (e.g. a meta slot on `tool`). Prefer a
  wrapper in `overhaul.js`; change a kit helper only if the change is a real-app fact, and then
  re-render the kit boards that use it.

## 6. Rollback

Delete `pages/overhaul/` and the overhaul pages and boards from `canvas.json`. No product code.
