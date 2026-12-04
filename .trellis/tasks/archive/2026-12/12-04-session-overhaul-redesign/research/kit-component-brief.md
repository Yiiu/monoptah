# Component boards: shared brief (step C)

Work only in the worktree C:\dev\monoptah\.claude\worktrees\native-ui-kit. Artboard A = .artideck/artifacts/artboard/native-ui. No commits, no product code.

## Read first
- prd.md, design.md, research/inventory.md, research/captures.md (this task dir).
- A/pages/kit/{kit.js,kit.css,theme.js,sprites.js,tweaks.json}, A/pages/tokens/*.html (follow their structure), A/tools/{preview.sh,sync-tweaks.mjs}.
- Artideck writing guide: `node <adeck skill>/app/adeck.cjs start --project-dir <checkout> --artifact artboard/native-ui --help`.

## Module convention (so three agents never touch the same file)
- Each family owns `A/pages/kit/c/<family>.css` and `A/pages/kit/c/<family>.js`. The JS registers render helpers on `window.kit.c.<family>` (e.g. `kit.c.chat.userBubble({...})`) returning HTML strings built only from tokens (CSS variables) and `kit.icon` / `kit.sprite`. No hardcoded colours except values the Rust code hardcodes (cite them).
- Every helper's root element carries `data-src="file.rs:line"` and, where useful, `data-spec="h 26 · r 6 · --composer-fill"` so the Redlines/Sources parameters work.
- Boards: `A/pages/components/<family>-<topic>.html`; each links ../tokens.css, ../kit/kit.css, ../kit/theme.js, ../kit/sprites.js, ../kit/kit.js, then the c/ modules it needs; includes the shared tweaks via tools/sync-tweaks.mjs; shows every variant and state of the component in a labelled grid (state name under each), at 1x size, with a Chinese caption at the end (what it is, source files, which capture it matches).
- Do NOT edit canvas.json, kit.js, kit.css, theme.js, tokens.css or another family's files. If the shared runtime lacks something, put a small helper in your own module and list it in your report as a "promote to kit" candidate.
- Content is fictional but realistic (projects monoptah, dino-rogue, line-lab; sessions like "Fix Windows checkpoint tests"). Never copy real account names/emails or private project names from captures.

## Fidelity loop (required for every board)
1. Look at the reference captures in %TEMP%\mono-shots\kit\ref-*.png (Read tool; `*-crop.png` are close-ups) listed in captures.md for your components. Captures are 1920×1200 at 100% scale, so 1 capture px = 1 CSS px.
2. Read the GPUI source for exact metrics (and the React .tsx under src/features/ + src/styles/index.css when GPUI is ambiguous).
3. Render: `bash A/tools/preview.sh components/<file>.html "" <w> auto <name>` (also `mode=light`) and Read the PNG. Crop/compare against the capture at the same scale (PowerShell System.Drawing can crop/sample pixels). Fix every visible difference: size, spacing, colour, radius, weight, icon, alignment. Iterate until they match; note anything you cannot match and why.
4. States with no capture (running, queue, approval, question, code block, reasoning, long bubble, outline rail, notifications, tooltips beyond "Copy response", macOS chrome): draw from code, and label them on the board "from code, no capture yet".

## Report (concise)
Files written; a list of boards to add to canvas.json as JSON entries `{id: {file, page:"components", w, h, title}}` with measured heights; per board the capture it was compared with and remaining differences; "promote to kit" candidates; PNG paths to look at.

## Gate 2 evidence decision

The user chose the existing Native captures and current source for this review. The Components page has 19 boards across shell, chat, and overlays/settings. Source-only examples, including live turn controls, queued messages, approvals, agent questions, reasoning, the prompt rail, and session activity marks, are labelled on the boards. Keep those labels until a corresponding Native capture is available.

The user approved Gate 2 in chat. Phase 1 screen comparisons use the same captured build and source-only evidence labels.
