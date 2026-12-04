# Design: Native UI kit

How the kit is built and kept faithful. Requirements and decisions are in `prd.md`; the inventory is in `research/inventory.md`.

## 1. Where it lives

```
.artideck/artifacts/artboard/native-ui/
  canvas.json                 pages: tokens, components, screens (later: one page per feature design)
  pages/
    tokens.css                generated CSS variables for dark and light (see §3)
    kit/theme.js              palette generator: parameters → CSS variables (port of theme.rs)
    kit/kit.css               component styles, one section per component, each citing its source file
    kit/kit.js                markup helpers: frame, sidebar, tabs, transcript rows, composer, menus, modal, settings widgets
    kit/icons/                SVGs copied from crates/monocode-gpui/assets (hugeicons, top-level, providers) and the inline icon bodies of assets.rs written out as files
    kit/sprites.js            8×8 sprites copied from mascot.rs, project_settings.rs and monos/sprites.json
    tokens/*.html             token sheets
    components/*.html         one board per component family
    screens/*.html            one board per screen state
    captures/*.png            live captures the screens are checked against (fictional-content sessions only)
  tools/
    capture.ps1               start/drive Native Dev through UI Automation and save PrintWindow captures
    preview.sh                serve pages/ and render a board with headless Edge (standalone mode, see §4)
```

`.artideck/.gitignore` adds `!artifacts/artboard/`, `artifacts/artboard/*`, `!artifacts/artboard/native-ui/` and `artifacts/artboard/native-ui/comments.json` so only this artboard is tracked; `.state/` already lives outside it.

Feature designs later add a page and boards that link `../kit/kit.css` and `../kit/kit.js`; they never copy kit files.

## 2. Icons and sprites are the app's own

The earlier mockups used Lucide, which is close but not the app's set. The kit uses the real SVGs from `assets/` (Hugeicons and the inline Lucide-style bodies of `assets.rs`), referenced by the same names the Rust code uses (`icon("sidebar-right", 14.)` ↔ `kit.icon("sidebar-right", 14)`). Lucide stays only as a fallback for names the app does not have, and those are listed on the icon sheet.

## 3. Tokens and parameters

`theme.js` ports the palette maths of `theme.rs::configure_project` and `settings/palettes.rs`:

- inputs: mode (dark / light), palette id (11), accent (default, 6 presets, custom hex), hue, saturation, dark lightness, sidebar opacity, glass on/off;
- outputs: the CSS variables the kit uses (`--ink`, `--shell`, `--pane`, `--chrome`, `--rail`, status colours, diff colours, accent and its derived tints), so `content(a)` stays `rgba(var(--ink), a)`.

Each board declares the shared controls with `data-ryugi-tweaks` (mode, palette, accent, hue, lightness, redlines, sources). Defaults are the default dark theme the live app shows. `tokens.css` holds the computed defaults so boards render before the script runs.

The token sheet board shows each variable with its value in both modes and the `theme.rs` line it comes from.

## 4. Fidelity loop

1. **Capture** (`tools/capture.ps1`):
   - Start Native Dev with isolated data and fixtures: `npm run native:dev -- --detach --chat-fixture --visual-fixture`, building with `CARGO_TARGET_DIR` pointed at the main checkout's target (memory: windows-build-env).
   - Find elements by UIA name, invoke them, wait for idle, PrintWindow the window, crop.
   - Screens UIA cannot reach go on a short list for the user to open in the real app; those captures stay local because they show real data.
2. **Draw** the board from the capture plus code metrics (GPUI file, then the React `.tsx` / Tailwind for anything ambiguous).
3. **Compare**: render the board with headless Edge at the capture's logical size (`tools/preview.sh`) and view both images side by side. Fix every visible difference or note it in the board caption.
4. **Record**: screens page uses verify groups (design | actual, `columns: 2`) with the real capture time, so the user can pass or reject each pair in the viewer.

`kit.js` keeps the standalone mode from the session-overhaul boards (props from the URL, Lucide fallback for `<ryugi-icon>`), so step 3 works without the Artideck viewer, which agent-browser cannot open on this machine.

## 5. Content

Fictional, realistic: projects monoptah, dino-rogue, line-lab; sessions such as "Fix Windows checkpoint tests", "Spec index refresh"; code and paths from this repo. The chat fixture's own text is fine. No private project or session names.

## 6. Annotations

Two board parameters, off by default:

- **Redlines** overlay sizes, radii, gaps and token names on the component.
- **Sources** show `file:line` chips next to each part.

Both are drawn by `kit.js` from `data-spec` attributes on the markup, so they cannot drift from the drawing.

## 7. Risks

- UIA may not expose menus and popovers (separate windows or custom-drawn). Fallback: keyboard shortcuts via SendKeys, then the user's list.
- Building Native Dev on this machine needs disk space (see memory); check free space before building.
- Interface scale differs between captures (150%) and boards (1×): compare at logical size.
- Glass / translucency is drawn with CSS `backdrop-filter` (user decision 2026-12-04), driven by the sidebar-opacity and glass parameters; boards that need a backdrop put the chat background or a wallpaper behind the window.

## 8. Rollback

Nothing in product code changes. Rolling back is deleting the artboard directory and reverting the `.gitignore` lines.
