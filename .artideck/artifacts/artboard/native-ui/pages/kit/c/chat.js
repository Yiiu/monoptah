/*
 * kit/c/chat.js: the chat family. Render helpers for the transcript (user bubbles, Markdown,
 * activity, rows) and the composer (box, toolbar, send morph, dock sections, takeover cards,
 * completion popover). Load after ../kit/kit.js; styles are in kit/c/chat.css.
 *
 *   kit.c.chat.userBubble({ text, ... })   every helper returns an HTML string
 *
 * Each helper's root carries data-src (path relative to crates/monocode-gpui/src) and, where
 * useful, data-spec, so the Redlines and Sources parameters annotate it. Colours come from
 * tokens (rgba(var(--ink), a) is the app's content(a)); the only literal colours are the ones
 * the Rust code hardcodes, each cited where it is used.
 *
 * Helpers that the shared runtime may want later ("promote to kit"): fileIcon (Material file
 * icons, a subset copied from assets/material-icons.json), spinner (session_mark.rs wave grid),
 * keycap (search.rs:516), tooltip (popover surface), chromeButton (theme.rs:608), stage/state
 * board helpers (cell + state label + "from code" tag).
 */
(function () {
  "use strict";
  const kit = window.kit;
  if (!kit) throw new Error("chat.js needs kit.js first");
  kit.c = kit.c || {};
  const esc = kit.esc;
  const icon = (name, size, extra) => kit.icon(name, size, extra);
  const attr = (k, v) => (v == null || v === false ? "" : ` ${k}="${esc(v)}"`);
  const src = (s, spec) => attr("data-src", s) + attr("data-spec", spec);
  const when = (c, html) => (c ? (typeof html === "function" ? html() : html) : "");
  const join = (list) => (list || []).filter(Boolean).join("");

  // ---------------------------------------------------------------- file icons
  // Material file icons, copied verbatim from crates/monocode-gpui/assets/material-icons.json
  // (svgs, exts, files subsets). Lookup follows file_icons.rs:23 file_icon_name.
  // prettier-ignore
  const FILE_ICONS = /*@file-icons*/{"svgs":{"rust":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\"><path fill=\"#ff7043\" d=\"m30 12-4-2V6h-4l-2-4-4 2-4-2-2 4H6v4l-4 2 2 4-2 4 4 2v4h4l2 4 4-2 4 2 2-4h4v-4l4-2-2-4ZM6 16a9.9 9.9 0 0 1 .842-4H10v8H6.842A9.9 9.9 0 0 1 6 16m10 10a9.98 9.98 0 0 1-7.978-4H16v-2h-2v-2h4c.819.819.297 2.308 1.179 3.37a1.89 1.89 0 0 0 1.46.63h3.34A9.98 9.98 0 0 1 16 26m-2-12v-2h4a1 1 0 0 1 0 2Zm11.158 6H24a2.006 2.006 0 0 1-2-2 2 2 0 0 0-2-2 3 3 0 0 0 3-3q0-.08-.004-.161A3.115 3.115 0 0 0 19.83 10H8.022a9.986 9.986 0 0 1 17.136 10\"/></svg>","typescript":"<svg xmlns=\"http://www.w3.org/2000/svg\" xml:space=\"preserve\" viewBox=\"0 0 16 16\"><path fill=\"#0288d1\" d=\"M2 2v12h12V2zm4 6h3v1H8v4H7V9H6zm5 0h2v1h-2v1h1a1.003 1.003 0 0 1 1 1v1a1.003 1.003 0 0 1-1 1h-2v-1h2v-1h-1a1.003 1.003 0 0 1-1-1V9a1.003 1.003 0 0 1 1-1\"/></svg>","react_ts":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\"><path fill=\"#0288d1\" d=\"M16 12c7.444 0 12 2.59 12 4s-4.556 4-12 4-12-2.59-12-4 4.556-4 12-4m0-2c-7.732 0-14 2.686-14 6s6.268 6 14 6 14-2.686 14-6-6.268-6-14-6\"/><path fill=\"#0288d1\" d=\"M16 14a2 2 0 1 0 2 2 2 2 0 0 0-2-2\"/><path fill=\"#0288d1\" d=\"M10.458 5.507c2.017 0 5.937 3.177 9.006 8.493 3.722 6.447 3.757 11.687 2.536 12.392a.9.9 0 0 1-.457.1c-2.017 0-5.938-3.176-9.007-8.492C8.814 11.553 8.779 6.313 10 5.608a.9.9 0 0 1 .458-.1m-.001-2A2.87 2.87 0 0 0 9 3.875C6.13 5.532 6.938 12.304 10.804 19c3.284 5.69 7.72 9.493 10.74 9.493A2.87 2.87 0 0 0 23 28.124c2.87-1.656 2.062-8.428-1.804-15.124-3.284-5.69-7.72-9.493-10.74-9.493Z\"/><path fill=\"#0288d1\" d=\"M21.543 5.507a.9.9 0 0 1 .457.1c1.221.706 1.186 5.946-2.536 12.393-3.07 5.316-6.99 8.493-9.007 8.493a.9.9 0 0 1-.457-.1C8.779 25.686 8.814 20.446 12.536 14c3.07-5.316 6.99-8.493 9.007-8.493m0-2c-3.02 0-7.455 3.804-10.74 9.493C6.939 19.696 6.13 26.468 9 28.124a2.87 2.87 0 0 0 1.457.369c3.02 0 7.455-3.804 10.74-9.493C25.061 12.304 25.87 5.532 23 3.876a2.87 2.87 0 0 0-1.457-.369\"/></svg>","json":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 -960 960 960\"><path fill=\"#f9a825\" d=\"M560-160v-80h120q17 0 28.5-11.5T720-280v-80q0-38 22-69t58-44v-14q-36-13-58-44t-22-69v-80q0-17-11.5-28.5T680-720H560v-80h120q50 0 85 35t35 85v80q0 17 11.5 28.5T840-560h40v160h-40q-17 0-28.5 11.5T800-360v80q0 50-35 85t-85 35zm-280 0q-50 0-85-35t-35-85v-80q0-17-11.5-28.5T120-400H80v-160h40q17 0 28.5-11.5T160-600v-80q0-50 35-85t85-35h120v80H280q-17 0-28.5 11.5T240-680v80q0 38-22 69t-58 44v14q36 13 58 44t22 69v80q0 17 11.5 28.5T280-240h120v80z\"/></svg>","markdown":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\"><path fill=\"#42a5f5\" d=\"m14 10-4 3.5L6 10H4v12h4v-6l2 2 2-2v6h4V10zm12 6v-6h-4v6h-4l6 8 6-8z\"/></svg>","toml":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\"><path fill=\"#cfd8dc\" d=\"M4 6V4h8v2H9v7H7V6z\"/><path fill=\"#ef5350\" d=\"M4 1v1H2v12h2v1H1V1zm8 0v1h2v12h-2v1h3V1z\"/></svg>","yaml":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path fill=\"#ff5252\" d=\"M13 9h5.5L13 3.5zM6 2h8l6 6v12c0 1.1-.9 2-2 2H6c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2m12 16v-2H9v2zm-4-4v-2H6v2z\"/></svg>","console":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path fill=\"#ff7043\" d=\"M20 19V7H4v12zm0-16a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zm-7 14v-2h5v2zm-3.42-4L5.57 9H8.4l3.3 3.3c.39.39.39 1.03 0 1.42L8.42 17H5.59z\"/></svg>","lock":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\"><path fill=\"#ffd54f\" d=\"M25 12h-3V8a6 6 0 0 0-12 0v4H7a1 1 0 0 0-1 1v16a1 1 0 0 0 1 1h18a1 1 0 0 0 1-1V13a1 1 0 0 0-1-1M14 8a2 2 0 0 1 4 0v4h-4Zm2 17a4 4 0 1 1 4-4 4 4 0 0 1-4 4\"/></svg>","css":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\"><path fill=\"#7e57c2\" d=\"M20 18h-2v-2h-2v2c0 .193 0 .703 1.254 1.033A3.345 3.345 0 0 1 20 22h2v2h2v-2c0-.388-.562-.851-1.254-1.034C20.356 20.34 20 18.84 20 18m-3.254 2.966C14.356 20.34 14 18.84 14 18h-2v-2h-2v8h2v-2h4v2h2v-2c0-.388-.562-.851-1.254-1.034\"/><path fill=\"#7e57c2\" d=\"M24 4H4v20a4 4 0 0 0 4 4h16.16A3.84 3.84 0 0 0 28 24.16V8a4 4 0 0 0-4-4m2 14h-2v-2h-2v2c0 .193 0 .703 1.254 1.033A3.345 3.345 0 0 1 26 22v2a2 2 0 0 1-2 2h-2a2 2 0 0 1-2-2 2 2 0 0 1-2 2h-2a2 2 0 0 1-2-2 2 2 0 0 1-2 2h-2a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2h2a2 2 0 0 1 2 2 2 2 0 0 1 2-2h2a2 2 0 0 1 2 2 2 2 0 0 1 2-2h2a2 2 0 0 1 2 2Z\"/></svg>","html":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\"><path fill=\"#e65100\" d=\"m4 4 2 22 10 2 10-2 2-22Zm19.72 7H11.28l.29 3h11.86l-.802 9.335L15.99 25l-6.635-1.646L8.93 19h3.02l.19 2 3.86.77 3.84-.77.29-4H8.84L8 8h16Z\"/></svg>","nodejs":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\"><path fill=\"#8bc34a\" d=\"M16 20.003v2h4a2 2 0 0 0 2-2v-2a2 2 0 0 0-2-2h-2v-2h4v-2h-4a2 2 0 0 0-2 2v2a2 2 0 0 0 2 2h2v2Z\"/><path fill=\"#8bc34a\" d=\"m16 3.003-12 7v14l4 2h6v-13.5a.5.5 0 0 0-.5-.5h-1a.5.5 0 0 0-.5.5v11.5H8l-2-1.034V11.15l10-5.833 10 5.833v11.703l-10 5.833-1.745-1.022L13 29.253l3 1.75 12-7v-14Z\"/></svg>","file":"<svg viewBox=\"0 0 16 16\" xmlns=\"http://www.w3.org/2000/svg\"><path d=\"m8.668 6h3.6641l-3.6641-3.668v3.668m-4.668-4.668h5.332l4 4v8c0 0.73828-0.59375 1.3359-1.332 1.3359h-8c-0.73828 0-1.332-0.59766-1.332-1.3359v-10.664c0-0.74219 0.59375-1.3359 1.332-1.3359m3.332 1.3359h-3.332v10.664h8v-6h-4.668z\" fill=\"#90a4ae\" /></svg>","folder":"<svg viewBox=\"0 0 16 16\" xmlns=\"http://www.w3.org/2000/svg\"><path d=\"m6.922 3.768-.644-.536A1 1 0 0 0 5.638 3H2a1 1 0 0 0-1 1v8a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V5a1 1 0 0 0-1-1H7.562a1 1 0 0 1-.64-.232\" fill=\"#90a4ae\" /></svg>","folder-open":"<svg viewBox=\"0 0 16 16\" xmlns=\"http://www.w3.org/2000/svg\"><path d=\"M14.483 6H4.721a1 1 0 0 0-.949.684L2 12V5h12a1 1 0 0 0-1-1H7.562a1 1 0 0 1-.64-.232l-.644-.536A1 1 0 0 0 5.638 3H2a1 1 0 0 0-1 1v8a1 1 0 0 0 1 1h11l2.403-5.606A1 1 0 0 0 14.483 6\" fill=\"#90a4ae\" /></svg>","javascript":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\"><path fill=\"#ffca28\" d=\"M2 2v12h12V2zm6 6h1v4a1.003 1.003 0 0 1-1 1H7a1.003 1.003 0 0 1-1-1v-1h1v1h1zm3 0h2v1h-2v1h1a1.003 1.003 0 0 1 1 1v1a1.003 1.003 0 0 1-1 1h-2v-1h2v-1h-1a1.003 1.003 0 0 1-1-1V9a1.003 1.003 0 0 1 1-1\"/></svg>","python":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path fill=\"#0288d1\" d=\"M9.86 2A2.86 2.86 0 0 0 7 4.86v1.68h4.29c.39 0 .71.57.71.96H4.86A2.86 2.86 0 0 0 2 10.36v3.781a2.86 2.86 0 0 0 2.86 2.86h1.18v-2.68a2.85 2.85 0 0 1 2.85-2.86h5.25c1.58 0 2.86-1.271 2.86-2.851V4.86A2.86 2.86 0 0 0 14.14 2zm-.72 1.61c.4 0 .72.12.72.71s-.32.891-.72.891c-.39 0-.71-.3-.71-.89s.32-.711.71-.711\"/><path fill=\"#fdd835\" d=\"M17.959 7v2.68a2.85 2.85 0 0 1-2.85 2.859H9.86A2.85 2.85 0 0 0 7 15.389v3.75a2.86 2.86 0 0 0 2.86 2.86h4.28A2.86 2.86 0 0 0 17 19.14v-1.68h-4.291c-.39 0-.709-.57-.709-.96h7.14A2.86 2.86 0 0 0 22 13.64V9.86A2.86 2.86 0 0 0 19.14 7zM8.32 11.513l-.004.004.038-.004zm6.54 7.276c.39 0 .71.3.71.89a.71.71 0 0 1-.71.71c-.4 0-.72-.12-.72-.71s.32-.89.72-.89\"/></svg>","image":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\"><path fill=\"#26a69a\" d=\"M8.5 6h4l-4-4zM3.875 1H9.5l4 4v8.6c0 .773-.616 1.4-1.375 1.4h-8.25c-.76 0-1.375-.627-1.375-1.4V2.4c0-.777.612-1.4 1.375-1.4M4 13.6h8V8l-2.625 2.8L8 9.4zm1.25-7.7c-.76 0-1.375.627-1.375 1.4s.616 1.4 1.375 1.4c.76 0 1.375-.627 1.375-1.4S6.009 5.9 5.25 5.9\"/></svg>","git":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\"><path fill=\"#e64a19\" d=\"M13.172 2.828 11.78 4.22l1.91 1.91 2 2A2.986 2.986 0 0 1 20 10.81a3.25 3.25 0 0 1-.31 1.31l2.06 2a2.68 2.68 0 0 1 3.37.57 2.86 2.86 0 0 1 .88 2.117 3.02 3.02 0 0 1-.856 2.109A2.9 2.9 0 0 1 23 19.81a2.93 2.93 0 0 1-2.13-.87 2.694 2.694 0 0 1-.56-3.38l-2-2.06a3 3 0 0 1-.31.12V20a3 3 0 0 1 1.44 1.09 2.92 2.92 0 0 1 .56 1.72 2.88 2.88 0 0 1-.878 2.128 2.98 2.98 0 0 1-2.048.871 2.981 2.981 0 0 1-2.514-4.719A3 3 0 0 1 16 20v-6.38a2.96 2.96 0 0 1-1.44-1.09 2.9 2.9 0 0 1-.56-1.72 2.9 2.9 0 0 1 .31-1.31l-3.9-3.9-7.579 7.572a4 4 0 0 0-.001 5.658l10.342 10.342a4 4 0 0 0 5.656 0l10.344-10.344a4 4 0 0 0 0-5.656L18.828 2.828a4 4 0 0 0-5.656 0\"/></svg>"},"exts":{"rs":"rust","ts":"typescript","tsx":"react_ts","json":"json","md":"markdown","toml":"toml","yaml":"yaml","yml":"yaml","sh":"console","lock":"lock","css":"css","html":"html","js":"javascript","py":"python","png":"image"},"files":{"package.json":"nodejs","cargo.lock":"lock"}}/*@end*/;
  function fileIconName(name) {
    const key = String(name).toLowerCase();
    if (FILE_ICONS.files[key]) return FILE_ICONS.files[key];
    const parts = key.split(".");
    const start = parts[0] === "" ? 1 : 0;
    for (let i = start + 1; i < parts.length; i++) {
      const hit = FILE_ICONS.exts[parts.slice(i).join(".")];
      if (hit) return hit;
    }
    return "file";
  }
  // file_icons.rs:62 file_type_icon: a coloured image at `side`.
  function fileIcon(name, side, opts) {
    const o = opts || {};
    const which = o.dir ? (o.open ? "folder-open" : "folder") : fileIconName(String(name).split(/[\\/]/).pop());
    const svg = FILE_ICONS.svgs[which] || FILE_ICONS.svgs.file;
    return `<span class="cc-file-icon" style="width:${side}px;height:${side}px" aria-hidden="true">${svg}</span>`;
  }

  // ---------------------------------------------------------------- small shared pieces
  // session_mark.rs:26 spinner_at: TerminalSpinner's 12px 3x3 grid, drawn at one phase of its wave.
  const SPINNER_ROWS = ["111, 132, 163", "232, 181, 131", "228, 127, 166"]; // session_mark.rs:15 0x6f84a3, 0xe8b583, 0xe47fa6
  function spinner(fraction) {
    const f = fraction == null ? 0.42 : fraction;
    const phase = f * Math.PI * 2;
    let dots = "";
    for (let row = 0; row < 3; row++) {
      for (let col = 0; col < 3; col++) {
        const wave = Math.pow(0.5 - 0.5 * Math.cos(phase - (col + row) * 0.9), 3.52);
        const peak = 0.93 * (1 - (0.65 * Math.abs(col - row)) / 2);
        const alpha = 0.07 + peak * wave;
        const d = 2.5 * (0.89 + 0.11 * peak * wave);
        dots += `<i style="width:${d.toFixed(2)}px;height:${d.toFixed(2)}px;background:rgba(${SPINNER_ROWS[row]},${alpha.toFixed(3)})"></i>`;
      }
    }
    return `<span class="cc-spinner" role="img" aria-label="Working"${src("session_mark.rs:26", "12 · 3×3 · 4px cells")}>${dots}</span>`;
  }
  // search.rs:516 keycap
  function keycap(text, cls) {
    return `<span class="cc-keycap${cls ? " " + cls : ""}"${src("search.rs:516", "h 18 · r 5 · 10.5px")}>${esc(text)}</span>`;
  }
  // theme.rs:608 chrome_button (icon_button): 24px, r 6, icon 14 at ink .5.
  function chromeButton(name, label, opts) {
    const o = opts || {};
    return `<span class="cc-chrome-btn${o.hover ? " is-hover" : ""}${o.disabled ? " is-disabled" : ""}" role="button" aria-label="${esc(label)}"${src("theme.rs:608", "24 · r 6 · icon 14")}>${icon(name, 14)}</span>`;
  }
  // popover.rs:545 paint_glass + :587 shadow, the tooltip popovers of transcript.rs:2766.
  function tooltip(headline, detail, opts) {
    const o = opts || {};
    return `<div class="cc-tooltip${o.arrowless ? "" : ""}"${src(o.src || "transcript.rs:2766", "padding 8 · r 12 · 12/16")}><div>${esc(headline)}</div>${when(detail, `<div class="cc-tooltip-detail">${esc(detail)}</div>`)}</div>`;
  }

  // ---------------------------------------------------------------- tiles
  // tab_tile.rs:482 ACTIVITY_TILE 22×18 r5; faces from tab_tile.rs:493 activity_face and
  // theme.rs:501 provider_tile (the literal hexes are the Rust code's).
  const FACES = {
    terminal: ["#3A3A3C", "#1C1C1E", "prompt.svg"],
    "pencil-line": ["#F6B44B", "#E08A12", "pencil-line"],
    search: ["#6AAEFF", "#2F6FE4", "search"],
    bot: ["#A98BF5", "#7246E0", "bot"],
  };
  const PROVIDER_TILES = {
    claude: ["#E3876A", "#D06A49"],
    omp: ["#C45BE0", "#8A5CF2"],
    cursor: ["#343434", "#161616"],
    grok: ["#343434", "#161616"],
    pi: ["#343434", "#161616"],
    fx: ["#343434", "#161616"],
    opencode: ["#3B3636", "#1F1C1C"],
    hermes: ["#3A3A3E", "#1E1E22"],
    devin: ["#3A3A3E", "#1E1E22"],
    codex: ["#7A8CFF", "#4048FF"],
  };
  // theme.rs:518 provider_glyph: the mark in white on its tile.
  const PROVIDER_GLYPH = {
    codex: ["codex-glyph.svg", 1],
    claude: ["claude.svg", 1],
    cursor: ["cursor.svg", 1],
    grok: ["grok.svg", 1],
    opencode: ["opencode.svg", 1],
    pi: ["pi.svg", 1],
    omp: ["omp.svg", 1],
    fx: ["fx.svg", 1],
    hermes: ["hermes.svg", 0.72],
    devin: ["devin.svg", 0.88],
    antigravity: ["antigravity.svg", 1],
  };
  // theme.rs:551 provider_icon: brand colours for claude, codex, antigravity, omp; the rest follow ink.
  const PROVIDER_ICON = {
    claude: ["claude.svg", false, 1],
    cursor: ["cursor.svg", true, 1],
    grok: ["grok.svg", true, 1],
    opencode: ["opencode.svg", true, 1],
    antigravity: ["antigravity.svg", false, 1],
    pi: ["pi.svg", true, 1],
    omp: ["omp.svg", false, 1],
    fx: ["fx.svg", true, 1],
    hermes: ["hermes.svg", true, 0.72],
    devin: ["devin.svg", true, 0.88],
    codex: ["codex.svg", false, 1],
  };
  function providerIcon(provider, side) {
    const [path, mono, scale] = PROVIDER_ICON[provider] || PROVIDER_ICON.codex;
    const inner = Math.round(side * scale * 100) / 100;
    return `<span class="cc-provider-icon${mono ? " is-mono" : ""}" style="width:${side}px;height:${side}px"${src("theme.rs:551")}>${icon(path, inner)}</span>`;
  }
  /*
   * tile({ kind | provider, spinning, chevron, open })
   *   kind      terminal | pencil-line | search | bot | monocode | <any icon> (neutral)
   *   provider  claude | codex | ... (brand tile, phase_tile.rs Mark::Provider)
   *   spinning  neutral face with the wave spinner (phase_tile.rs render)
   *   chevron   the expand chevron in place of the mark (hover, or an open fold); open turns it 90°
   */
  function tile(o) {
    o = o || {};
    let face, mark;
    if (o.spinning) {
      face = "neutral";
      mark = spinner(o.fraction);
    } else if (o.provider) {
      const t = PROVIDER_TILES[o.provider];
      face = t ? `fill" style="--t:${t[0]};--b:${t[1]}` : "neutral";
      const [path, scale] = PROVIDER_GLYPH[o.provider] || PROVIDER_GLYPH.codex;
      mark = `<span class="cc-glyph ${t ? "is-white" : "is-ink"}">${icon(path, 12 * scale)}</span>`;
    } else if (FACES[o.kind]) {
      const [top, bottom, path] = FACES[o.kind];
      face = `fill" style="--t:${top};--b:${bottom}`;
      mark = `<span class="cc-glyph is-white">${icon(path, 12)}</span>`;
    } else if (o.kind === "monocode") {
      face = "neutral";
      mark = `<span class="cc-glyph">${icon("monocode.png", 12)}</span>`;
    } else {
      face = "neutral";
      mark = `<span class="cc-glyph is-ink-stroke">${icon(o.kind || "terminal", 12)}</span>`;
    }
    if (o.chevron && !o.spinning) {
      mark = `<span class="cc-glyph ${face === "neutral" ? "is-ink-stroke" : "is-white-stroke"}" style="transform:rotate(${o.open ? 90 : 0}deg)">${icon("chevron-right", 14)}</span>`;
    }
    return `<span class="cc-tile cc-tile--${face}"${src("tab_tile.rs:482", "22×18 · r 5")}>${mark}</span>`;
  }

  // ---------------------------------------------------------------- column and rows
  // theme.rs:8 COLUMN 832, :12 COLUMN_PAD 23; transcript.rs:236 TOP_INSET 20, :239 BOTTOM_INSET 40.
  function column(inner, o) {
    o = o || {};
    return `<div class="cc-column${o.inset ? " is-inset" : ""}"${src("transcript.rs:6190", "max 832 · px 23 · 14/24")}>${inner}</div>`;
  }

  // ---------------------------------------------------------------- user bubble
  /*
   * userBubble({ text, multiline, clamp, expanded, attachments: [{name, image}], git, hover,
   *   time, canEdit, status: {label, pending}, chat: true })
   * transcript.rs:5890 (bubble), :1598 prompt_actions, :6264 delivery status.
   */
  const GIT_ICON = { stage: "plus", commit: "git-commit", "commit-push": "cloud-upload", push: "cloud-upload" }; // git_actions.rs:76
  function userBubble(o) {
    o = o || {};
    const files = o.attachments || [];
    const pill = !o.multiline && !files.length && !o.clamp && !o.expanded;
    const chips = files.length
      ? `<div class="cc-sent-files"${src("transcript/attachments.rs:283", "gap 6 · chip r 6 · 11px")}>${files
          .map((f) =>
            f.image
              ? `<span class="cc-sent-image" style="${f.fill ? `background:${f.fill}` : ""}" aria-label="${esc(f.name)}"></span>`
              : `<span class="cc-sent-file">${fileIcon(f.name, 16, { dir: f.dir })}<span>${esc(f.name)}</span></span>`,
          )
          .join("")}</div>`
      : "";
    const text = o.text
      ? o.git
        ? `<div class="cc-bubble-git">${icon(GIT_ICON[o.git] || "git-commit", 14)}<span>${esc(o.text)}</span></div>`
        : `<div class="cc-bubble-text${o.clamp && !o.expanded ? " is-clamped" : ""}">${o.html || esc(o.text)}</div>`
      : "";
    const more = o.clamp || o.expanded
      ? `<div class="cc-more-row"><span class="cc-show-more${o.moreHover ? " is-hover" : ""}" role="button"${src("transcript.rs:5994", "px 4 · py 2 · r 4 · 12/16")}>${o.expanded ? "Show less" : "Show more"}</span></div>`
      : "";
    const actions = o.hover
      ? `<div class="cc-prompt-actions"${src("transcript.rs:1598", "pt 4 · px 12 · gap 4")}>${responseButton(o.copied ? "check" : "response-copy", o.copied ? "Copied" : "Copy message")}${when(o.canEdit, responseButton("pencil", "Edit last message"))}${when(o.time, `<span class="cc-sent-at">${esc(o.time)}</span>`)}</div>`
      : "";
    const status = o.status
      ? `<div class="cc-delivery"${src("transcript.rs:6264", "pt 4 · pr 6 · 12/16 · ink .55")} role="status">${o.status.pending ? `<span class="cc-loader">${icon("loader", 12)}</span>` : icon("check", 12)}<span>${esc(o.status.label)}</span></div>`
      : "";
    return `<div class="cc-prompt-row${o.chat === false ? " is-full" : ""}"${src("transcript.rs:6206", "pl 56 · justify end")}>
      <div class="cc-bubble-wrap"><div class="cc-bubble${pill ? " is-pill" : ""}"${src("transcript.rs:5890", pill ? "h 36 · r 18 · px 12 · 14/20 · --user-bubble" : "max 576 · r 12 · px 12 · py 8 · --user-bubble")}>${chips}${text}${more}</div>${actions}</div>${status}</div>`;
  }
  // transcript/drafts.rs:75 saved_draft_row: dashed 3/3 edge, Remove and Send.
  function draftBubble(o) {
    o = o || {};
    return `<div class="cc-draft-row"${src("transcript/drafts.rs:89", "px 32 · pt 12 · pb 20")}><div class="cc-draft"${src("transcript/drafts.rs:107", "max 576 · r 12 · dashed 3/3 · --draft-bubble")}>
      <svg class="cc-dash" aria-hidden="true"><rect x=".5" y=".5" rx="11.5" ry="11.5"></rect></svg>
      ${(o.attachments || []).map((n) => `<div class="cc-draft-file">${icon("file", 14)}<span>${esc(n)}</span></div>`).join("")}
      <div>${esc(o.text || "")}</div>
      <div class="cc-draft-foot"><svg class="cc-dash-line" aria-hidden="true"><line x1="0" y1=".5" x2="100%" y2=".5"></line></svg>
        <span class="cc-draft-label">${icon("circle-dashed-hi", 14)}Draft</span>
        <span class="cc-draft-actions"><span class="cc-draft-btn is-remove" role="button">${icon("trash", 14)}Remove</span><span class="cc-draft-btn is-send" role="button">Send${icon("send", 14)}</span></span>
      </div></div></div>`;
  }
  // transcript.rs:2263 pending_row: a Mono message that was not sent.
  function pendingFailed(o) {
    o = o || {};
    return `<div class="cc-prompt-row"${src("transcript.rs:2306", "pl 56 · pb 20")}><div class="cc-bubble-wrap"><div class="cc-bubble${o.multiline ? "" : " is-pill"}"><div class="cc-bubble-text">${esc(o.text || "")}</div></div></div>
      <div class="cc-not-sent"${src("transcript.rs:2349", "px 12 · pt 4 · 12/16 · ink .5")}><span role="alert">Not sent · ${esc(o.error || "Connection lost")}</span><span class="cc-text-btn" role="button">Retry</span><span class="cc-text-btn" role="button">Discard</span></div></div>`;
  }

  // ---------------------------------------------------------------- Markdown
  // markdown.rs:999 body_selected 14/24; Tone (markdown.rs:156): prose .78/.65/.48, strong 1/.8/.62.
  // Row gaps (markdown.rs:323-410): paragraph 16, heading 24, first list item 8 then 4, code 16,
  // table 16, rule 24. transcript.rs:5838: the first prose row of a message has pt 12 (4 under
  // a receipt or inside work), work rows cap the gap at 12, quotes ml 4 · pl 16 · border-l 4.
  function mdRow(inner, o) {
    o = o || {};
    const indent = o.indent || 0;
    const style = [`padding-top:${o.gap == null ? 16 : o.gap}px`, indent > 1 ? `padding-left:${(indent - 1) * 24}px` : ""].filter(Boolean).join(";");
    return `<div class="cc-md-row${o.quote ? " is-quote" : ""}${o.tone ? " tone-" + o.tone : ""}" style="${style}"${src(o.src || "transcript.rs:5838", o.spec)}>${indent > 0 ? `<span class="cc-md-marker">${esc(o.marker || "•")}</span>` : ""}<div class="cc-md-body">${inner}</div></div>`;
  }
  const md = {
    p: (html, o) => mdRow(`<p class="cc-p">${html}</p>`, { gap: 16, ...(o || {}) }),
    h: (level, text, o) => mdRow(`<div class="cc-h${level}">${text}</div>`, { gap: 24, src: "markdown.rs:1026", spec: level === 1 ? "22/30 · 600" : level === 2 ? "18/27 · 600" : "16/27 · 600", ...(o || {}) }),
    list: (items, o) => {
      o = o || {};
      return items
        .map((it, ix) => {
          const item = typeof it === "string" ? { html: it } : it;
          const marker = o.ordered ? `${(o.start || 1) + ix}.` : "•";
          return mdRow(`<p class="cc-p">${item.html}</p>`, { gap: ix === 0 ? 8 : 4, indent: item.indent || 1, marker, src: "markdown.rs:351", spec: ix === 0 ? "marker 24 · gap 8" : "gap 4", tone: o.tone });
        })
        .join("");
    },
    quote: (html, o) => mdRow(`<p class="cc-p">${html}</p>`, { quote: true, src: "transcript.rs:5853", spec: "ml 4 · pl 16 · border-l 4 · ink .2", ...(o || {}) }),
    hr: (o) => mdRow(`<div class="cc-hr"></div>`, { gap: 24, src: "markdown.rs:1055", spec: "py 8 · 1px · ink .1", ...(o || {}) }),
    code: (text) => `<code class="cc-icode"${src("markdown.rs:660", "min-h 24 · px 6 · r 6 · 11.2px")}>${esc(text)}</code>`,
    file: (path, o) => `<span class="cc-icode cc-file-chip${o && o.hover ? " is-hover" : ""}" role="link"${src("markdown.rs:686", "file chip · icon 14 · gap 4")}>${fileIcon(path, 14)}<code>${esc(path)}</code></span>`,
    link: (text) => `<a class="cc-link" href="#"${src("markdown.rs:522")}>${esc(text)}</a>`,
    b: (text) => `<strong>${esc(text)}</strong>`,
    i: (text) => `<em>${esc(text)}</em>`,
  };
  // transcript.rs:5078 code_block + markdown.rs:1177 code_lines_selected.
  // lines: array of strings or of [[cls, text], ...] spans with cls a syntax key (keyword, string...).
  function codeBlock(o) {
    o = o || {};
    const lines = o.lines || [];
    const start = o.startLine || 1;
    const label = o.label || "";
    const line = (l, ix) => {
      const html = typeof l === "string" ? esc(l) || " " : l.map(([cls, t]) => (cls ? `<span class="syn-${cls}">${esc(t)}</span>` : esc(t))).join("") || " ";
      return `<div class="cc-code-line">${o.numbered ? `<span class="cc-code-num">${ix + start}</span>` : ""}<span class="cc-code-text">${html}</span></div>`;
    };
    const extension = { rust: "rs", javascript: "js", typescript: "ts", python: "py", bash: "sh", shell: "sh", markdown: "md" }[o.language] || o.language || "txt";
    const iconFile = label.includes(".") ? label : `code.${extension}`;
    const head = label
      ? `<div class="cc-code-head"${src("transcript.rs:5114", "min-h 36 · px 10 · 12px · ink .65")}>${fileIcon(iconFile, 16)}<span class="cc-code-label${o.linkHover ? " is-hover" : ""}">${esc(label)}</span>${chromeButton(o.copied ? "check" : "copy", o.copied ? "Copied" : "Copy code", { hover: o.copyHover })}</div>`
      : `<div class="cc-code-float">${chromeButton(o.copied ? "check" : "copy", o.copied ? "Copied" : "Copy code", { hover: o.copyHover })}</div>`;
    return mdRow(
      `<div class="cc-code${label ? " has-label" : ""}"${src("transcript.rs:5101", "r 10 · border .1 · bg .06")}>${head}<div class="cc-code-body${o.numbered ? " is-numbered" : ""}"${src("markdown.rs:1229", "py 10 · 12/20 mono" + (o.numbered ? " · num 24 · 10px" : " · pl 10"))}>${lines.map(line).join("")}</div></div>`,
      { gap: o.gap == null ? 16 : o.gap, src: "markdown.rs:333" },
    );
  }
  // markdown.rs:1096 Part::Table
  function table(o) {
    o = o || {};
    const cols = o.header.length;
    const align = o.align || [];
    const cell = (c, ix, head) => `<div class="cc-td${head ? " is-head" : ""}${align[ix] ? " is-" + align[ix] : ""}">${c}</div>`;
    const rows = [o.header, ...o.rows]
      .map((r, rx) => `<div class="cc-tr${rx > 0 ? " has-rule" : ""}">${r.map((c, ix) => cell(c, ix, rx === 0)).join("")}</div>`)
      .join("");
    return mdRow(`<div class="cc-table" style="--cols:${cols}"${src("markdown.rs:1096", "r 10 · border .1 · bg .06 · cell px 10 py 8 · 12/18")}>${rows}</div>`, { gap: 16, src: "markdown.rs:372" });
  }

  // ---------------------------------------------------------------- activity
  // transcript.rs:111 work_title
  function workTitle(model, ms, live) {
    const verb = live ? (model ? "working" : "Working") : model ? "worked" : "Worked";
    const title = model ? `${model} ${verb}` : verb;
    if (ms == null) return live ? `${title}…` : title;
    const s = Math.max(1, Math.floor((ms + 500) / 1000));
    const d = s < 60 ? `${s}s` : s % 60 === 0 ? `${s / 60}m` : `${Math.floor(s / 60)}m ${s % 60}s`;
    return `${title} for ${d}`;
  }
  function shimmer(text, center) {
    return `<span class="cc-shimmer" style="--c:${center == null ? 0.42 : center}"${src("activity.rs:11", "ink .4 → 1.0 sweep · 2/7 wide")}>${esc(text)}</span>`;
  }
  /*
   * workLine({ provider, model, ms, live, open, expandable, hover })
   * transcript.rs:5497 Body::WorkLine; the tile is a PhaseTile with Mark::Provider.
   */
  function workLine(o) {
    o = o || {};
    const title = o.title || workTitle(o.model, o.ms, o.live);
    const expandable = o.expandable !== false;
    const chevron = expandable && (o.open || o.hover);
    return `<div class="cc-fold${o.hover ? " is-hover" : ""}" role="${expandable ? "button" : "note"}" aria-expanded="${!!o.open}"${src("transcript.rs:5562", "gap 8 · py 4 · 14/20 · ink .5 (hover .8)")}>${tile({ provider: o.provider || "claude", chevron, open: o.open })}<span class="cc-fold-title">${o.live ? shimmer(title, o.center) : esc(title)}</span></div>`;
  }
  /*
   * phaseHeader({ title, kind, active, open, hover })  transcript.rs:5637 Body::Phase
   */
  function phaseHeader(o) {
    o = o || {};
    const chevron = !o.active && (o.open || o.hover);
    return `<div class="cc-fold${o.hover ? " is-hover" : ""}" role="button" aria-expanded="${!!o.open}"${src("transcript.rs:5672", "gap 8 · py 4 · 14/20 · ink .5")}>${tile({ kind: o.kind || "terminal", spinning: o.active, chevron, open: o.open })}<span class="cc-fold-title">${o.active ? shimmer(o.title, o.center) : esc(o.title)}</span></div>`;
  }
  /*
   * rail(inner, { tail, branch, connector }) wraps a row hung from a tile:
   * activity.rs:383 rail_from at TILE_RAIL_X (10.5), pl TILE_RAIL_INDENT (30), 1px --rail,
   * the tool-branch curve 9×9 at top 6; a tail stops the spine at 7px.
   */
  function rail(inner, o) {
    o = o || {};
    const x = o.x == null ? 10.5 : o.x;
    const indent = o.indent == null ? 30 : o.indent;
    const branch = o.branch !== false;
    return `<div class="cc-rail-row" style="padding-left:${indent}px"${src("activity.rs:383", `rail x ${x} · indent ${indent}`)}><span class="cc-rail" style="left:${x}px"><i class="${o.tail ? "is-tail" : ""}"></i>${branch ? `<span class="cc-branch">${icon("tool-branch", 9)}</span>` : ""}</span>${inner}</div>`;
  }
  // transcript.rs:6230 receipt connector: from under the header tile down its centre.
  function connector(inner) {
    return `<div class="cc-connected">${inner}<span class="cc-connector"${src("transcript.rs:6237", "x 10.5 · top 22 · bottom -4")}></span></div>`;
  }
  /*
   * tool({ action, target, file, mono, visual, failed, error, errorOpen, chain: {description,
   *   chips: [{action, label}], more, open, steps: [[op, cmd]]}, patterns: [...], more,
   *   tiled: {kind}, running, hoverTarget })
   * transcript/tools.rs:71 tool_line, transcript.rs:5713 Body::Tool (a lone step leads with a tile).
   */
  function tool(o) {
    o = o || {};
    const failed = !!o.failed;
    const chain = o.chain;
    const isFile = ["Read", "Edit", "Write", "List"].includes(o.action);
    const isSearch = o.action === "Search";
    let target = "";
    if (isSearch) {
      const pats = o.patterns || [];
      target =
        pats
          .slice(0, 2)
          .map((p) => `<span class="cc-pill"${src("transcript/tools.rs:34", "h 24 · px 8 · r 6 · bg .06")}>${esc(p)}</span>`)
          .join("") + (pats.length > 2 ? `<span class="cc-pill is-more">+${pats.length - 2}</span>` : "");
    } else if (chain) {
      const chips = chain.chips || [];
      target =
        `<span class="cc-chain-desc">${esc(chain.description || "")}</span>` +
        chips
          .slice(0, 3)
          .map((c) => {
            const lead = c.action === "Read" ? fileIcon(c.label, 14) : c.action === "List" ? fileIcon(c.label, 14, { dir: true }) : c.action === "Find" ? `<span class="cc-chip-find">${icon("search", 12)}</span>` : "";
            return `<span class="cc-pill cc-chip"${src("transcript/tools.rs:355", "h 24 · px 6 · max 200 · mono 12")}>${lead}<span>${esc(c.label)}</span></span>`;
          })
          .join("") +
        (chips.length > 3 ? `<span class="cc-pill cc-chip is-more">+${chips.length - 3}</span>` : "");
    } else if (isFile) {
      target = `<span class="cc-file-pill${o.hoverTarget ? " is-hover" : ""}"${src("transcript/tools.rs:298", "r 4 · px 4 · bg .06 · icon 16 · mono 12")}>${o.action === "List" ? icon("folder", 16) : fileIcon(o.target, 16)}<span>${esc(o.target)}</span></span>`;
    } else {
      target = `<span class="cc-tool-target${o.visual ? " is-prose" : ""}">${esc(o.target || "")}</span>`;
    }
    const hasError = failed && o.error;
    const detail = hasError || chain;
    const open = hasError ? o.errorOpen : chain && chain.open;
    const summary = `<div class="cc-tool${failed ? " is-failed" : ""}"${src("transcript/tools.rs:232", "gap 6 · py 4 · 20 line")}>${when(o.visual && !o.tiled, `<span class="cc-mono-logo">${icon("monocode.png", 14)}</span>`)}${when(o.action !== "Run", `<span class="cc-tool-action">${esc(o.action === "Search" ? "Search" : o.action)}</span>`)}<span class="cc-tool-main${chain || o.visual ? " is-prose" : ""}">${target}</span>${when(failed, `<span class="cc-tool-x">${icon("close", 14)}</span>`)}${when(detail, `<span class="cc-tool-toggle${hasError ? " is-error" : ""}" role="button">${icon(open ? "chevron-down" : "chevron-right", 14)}</span>`)}</div>`;
    const steps = chain && chain.open
      ? `<div class="cc-tool-steps"${src("transcript/tools.rs:478", "mono 12/20 · op 16 ink .3 · cmd ink .6")}>${(chain.steps || []).map(([op, cmd]) => `<div><span class="cc-step-op">${esc(op || "")}</span><span class="cc-step-cmd">${esc(cmd)}</span></div>`).join("")}</div>`
      : "";
    const error = hasError && o.errorOpen ? `<div class="cc-tool-error"${src("transcript/tools.rs:531", "mono 12/20 · #f87171")}>${esc(o.error)}</div>` : "";
    const body = `<div class="cc-tool-wrap">${summary}${steps}${error}</div>`;
    if (!o.tiled) return body;
    const lead = o.running ? tile({ spinning: true, fraction: o.fraction }) : tile({ kind: o.tiled.kind || "terminal" });
    return `<div class="cc-tool-lone"${src("transcript.rs:5733", "lead h 28 · gap 8")}><span class="cc-tool-lead">${lead}</span>${body}</div>`;
  }
  // transcript/tools.rs:82 milestone (compaction): check / close / spinner + label.
  function milestone(o) {
    o = o || {};
    const lead = o.state === "running" ? `<span class="cc-ms-spin">${spinner(o.fraction)}</span>` : icon(o.state === "failed" ? "close" : o.state === "cancelled" ? "minus" : "check", 14);
    return `<div class="cc-milestone${o.state === "failed" ? " is-failed" : ""}"${src("transcript/tools.rs:82", "gap 8 · py 4 · ink .55")}>${lead}<span>${o.state === "running" ? shimmer(o.label, o.center) : esc(o.label)}</span></div>`;
  }
  // transcript.rs:5768 Body::Reasoning: a minus, the first line (or "Thinking…"); open reads "Thinking".
  function reasoning(o) {
    o = o || {};
    const head = `<div class="cc-thinking${o.hover ? " is-hover" : ""}" role="button" aria-expanded="${!!o.open}"${src("transcript.rs:5786", "gap 6 · py 4 · 14/20 · ink .5")}>${when(!o.nested, icon("minus", 14))}<span class="cc-fold-title">${o.live ? shimmer(o.summary || "Thinking…", o.center) : esc(o.open ? "Thinking" : o.summary || "Thinking…")}</span></div>`;
    return head + (o.open && o.text ? o.text.map((t, ix) => mdRow(`<p class="cc-p">${t}</p>`, { gap: ix === 0 ? 4 : 16, tone: "reasoning", src: "markdown.rs:160", spec: "Tone::Reasoning · .48 / .62" })).join("") : "");
  }

  // ---------------------------------------------------------------- rows
  // transcript.rs:5404 Body::Interjection
  function interjection(o) {
    o = o || {};
    const sev = o.severity ? { blocker: ["Blocker", "is-blocker"], concern: ["Concern", "is-concern"], nit: ["Nit", ""] }[o.severity] : null;
    return `<div class="cc-interject"${src("transcript.rs:5413", "py 16 · gap 8 · rules ink .12")}><div class="cc-interject-head"><i></i><span class="cc-interject-label">${esc(o.label || "Hook")}</span>${when(sev, () => `<span class="cc-sev ${sev[1]}">${sev[0]}</span>`)}<i></i></div>${when(o.text, `<div class="cc-interject-text${o.open ? " is-open" : ""}"${src("transcript.rs:5455", "12.5/20 · ink .7 · max-h 80")}>${o.text}</div>`)}${when(o.long, `<span class="cc-interject-more" role="button">${o.open ? "Show less" : "Show more"}</span>`)}</div>`;
  }
  /*
   * subagent({ name, model, status, state: running|completed|failed, active, open, hover, talk,
   *   detail, phases: [{ kind, title, open, live, steps: [tool opts] }], report })
   * transcript/tasks.rs:358 agent, :656 agent_trail; transcript/mascot.rs:97 subagent_mascot.
   */
  function subagent(o) {
    o = o || {};
    const failed = o.state === "failed" || o.state === "cancelled";
    const color = failed ? "var(--fail)" : o.state === "running" ? "rgba(var(--ink),.7)" : "rgba(var(--ink),.45)";
    const mascot = `<span class="cc-mascot"${src("transcript/mascot.rs:97", "slot 14 · sprite 12")}>${kit.sprite("mascot", o.name || "explorer", color, 12, o.talk ? "talk" : "rest")}</span>`;
    const hasDetail = o.detail !== false;
    const meta = [o.model, o.status].filter(Boolean);
    const head = `<div class="cc-agent${o.open && hasDetail ? " is-open" : ""}${o.hover ? " is-hover" : ""}${failed ? " is-failed" : ""}" role="${hasDetail ? "button" : "note"}"${src("transcript/tasks.rs:419", "mx -6 · px 6 · py 4 · r 6 · gap 8 · 14/20")}>${mascot}<span class="cc-agent-main"><span class="cc-agent-name">${o.active ? shimmer(o.name, o.center) : esc(o.name)}</span>${when(meta.length, `<span class="cc-agent-meta">${meta.map((m) => `<span>${esc(m)}</span>`).join("")}</span>`)}</span>${hasDetail ? `<span class="cc-agent-chev" style="transform:rotate(${o.open ? 90 : 0}deg)">${icon("chevron-right", 14)}</span>` : `<span style="width:14px"></span>`}</div>`;
    if (!o.open || !o.phases) return `<div class="cc-agent-wrap">${head}</div>`;
    const PHASE_ICON = { edit: "pencil-line", run: "terminal", agent: "bot", research: "search", other: "wrench" }; // tasks.rs:633
    const trail = o.phases
      .map((ph) => {
        const glyph = PHASE_ICON[ph.kind] || "minus";
        const header = `<div class="cc-agent-phase${ph.hover ? " is-hover" : ""}"${src("transcript/tasks.rs:757", "gap 6 · py 4 · 14/20 · ink .5")}><span class="cc-agent-phase-icon">${ph.kind !== "think" ? icon(ph.hover ? "chevron-right" : glyph, 14) : ""}</span><span class="cc-fold-title">${ph.live ? shimmer(ph.title, ph.center) : esc(ph.title)}</span></div>`;
        const steps = ph.open && ph.steps ? ph.steps.map((s, ix) => rail(tool(s), { x: 6, indent: 20, tail: ix + 1 === ph.steps.length })).join("") : "";
        return `<div class="cc-agent-group">${header}${steps}</div>`;
      })
      .join("");
    const report = o.report ? rail(`<div class="cc-agent-report${failed ? " is-failed" : ""}">${o.report}</div>`, { x: 6, indent: 20, tail: true }) : "";
    return `<div class="cc-agent-wrap">${head}<div class="cc-agent-trail"${src("transcript/tasks.rs:664", "gap 4 · steps pl 20 · rail x 6")}>${trail}${report}</div></div>`;
  }
  // transcript/goal.rs:6 goal_row
  function goal(o) {
    o = o || {};
    if (o.phase === "checkin") return `<div class="cc-goal-checkin"${src("transcript/goal.rs:16", "py 3 · dot 4 accent · 11px ink .4")}><i></i><span>${esc(o.text)}</span></div>`;
    const P = { achieved: ["Goal achieved", "var(--success)"], error: ["Goal error", "var(--danger)"], paused: ["Goal paused", "var(--warning)"], cleared: ["Goal cleared", "rgba(var(--ink),.55)"], set: ["Goal set", "rgba(var(--ink),.55)"] };
    const [label, color] = P[o.phase] || P.set;
    return `<div class="cc-interject cc-goal"${src("transcript/goal.rs:51", "py 16 · gap 12 · 12px")}><div class="cc-interject-head"><i></i><span class="cc-goal-label"><span style="color:${color}">${label}</span>${when(o.detail, `<span class="cc-goal-detail">${esc(o.detail)}</span>`)}</span><i></i></div></div>`;
  }
  // transcript/provider_switch.rs:21
  function providerSwitch(provider) {
    return `<div class="cc-provider-switch" role="note" aria-label="Continued with ${esc(provider)}"${src("transcript/provider_switch.rs:45", "pt 20 · pb 12 · gap 12 · rule ink .12")}><i></i>${providerIcon(provider, 14)}<i></i></div>`;
  }
  // transcript/dates.rs:38 separator (Mono chats)
  function dateDivider(label) {
    return `<div class="cc-date"${src("transcript/dates.rs:38", "pt 24 · pb 12 · pill px 12 py 4 · 12/16 · 600")}><span>${esc(label)}</span></div>`;
  }
  // response_actions.rs:46 button: 22, p 4, r 6, icon 14 at ink .4.
  function responseButton(glyph, label, o) {
    o = o || {};
    return `<span class="cc-resp-btn${o.active ? " is-active" : ""}${o.hover ? " is-hover" : ""}" role="button" aria-label="${esc(label)}"${src("response_actions.rs:46", "22 · p 4 · r 6 · icon 14")}${o.style ? ` style="${o.style}"` : ""}>${icon(glyph, 14)}</span>`;
  }
  /*
   * responseActions({ copied, saved, metrics, time, hover: 'copy'|'note'|'handoff'|'opinion'|'metrics',
   *   active: 'handoff'|'opinion', sideQuestion, empty })  transcript.rs:2505
   */
  function responseActions(o) {
    o = o || {};
    const btns = [];
    if (o.empty) btns.push(`<span class="cc-resp-check">${icon("check", 14)}</span>`);
    else {
      btns.push(responseButton(o.copied ? "check" : "response-copy", o.copied ? "Copied" : "Copy response", { hover: o.hover === "copy", style: "margin-left:-4px" }));
      btns.push(responseButton(o.saved ? "check" : "response-note", o.saved ? "Saved to Notes" : "Save as note", { hover: o.hover === "note" }));
    }
    if (!o.sideQuestion) {
      btns.push(responseButton("response-handoff", "Handoff", { hover: o.hover === "handoff", active: o.active === "handoff" }));
      btns.push(responseButton("response-opinion", "Second opinion", { hover: o.hover === "opinion", active: o.active === "opinion" }));
    }
    if (o.metrics) btns.push(responseButton("response-metrics", "Turn metrics", { hover: o.hover === "metrics", style: "margin-left:3px" }));
    const tips = { copy: [o.copied ? "Copied" : "Copy response"], note: [o.saved ? "Saved to Notes" : "Save as note"], handoff: ["Handoff"], opinion: ["Second opinion"], metrics: [o.metricsHeadline || "Cache hit 92% · Output 61 tok/s", o.metricsDetail || "18.4k input · 2.1k output · 412k cached"] };
    const tip = o.hover && tips[o.hover] ? `<div class="cc-resp-tip cc-tip-${o.hover}">${tooltip(tips[o.hover][0], tips[o.hover][1])}</div>` : "";
    return `<div class="cc-resp"${src("transcript.rs:2690", "gap 10 · pt 4 · pb 12 · 12/16 · ink .4")}><span class="cc-resp-strip"${src("transcript.rs:2527", "gap 4")}>${btns.join("")}</span>${when(o.time, `<i class="cc-resp-dot"></i><span class="cc-resp-time">${esc(o.time)}</span>`)}${tip}</div>`;
  }
  /*
   * outlineRail({ count, active, hover, preview: {title, reply, detail} })  transcript/outline.rs:188
   * Bars 2px high, 11 wide (24 lifted, ripple over 2 neighbours), 10px gap, ink .15 / lit .85.
   */
  function outlineRail(o) {
    o = o || {};
    const n = o.count || 6;
    let bars = "";
    for (let i = 0; i < n; i++) {
      const dist = o.hover == null ? 99 : Math.abs(i - o.hover);
      const lift = dist > 2 ? 0 : (3 - dist) / 3;
      const w = 11 + 13 * lift;
      const lit = o.hover != null ? i === o.hover : i === o.active;
      bars += `<span class="cc-bar"><i style="width:${w.toFixed(2)}px;background:rgba(var(--ink),${lit ? 0.85 : 0.15})"></i></span>`;
    }
    const pv = o.preview && o.hover != null
      ? `<div class="cc-outline-preview" style="top:${o.hover * 12 - 30}px"${src("transcript/outline.rs:323", "w 288 · p 12 · 14/19.25 · clamp 2")}><div class="cc-ol-title">${esc(o.preview.title)}</div>${when(o.preview.reply, `<div class="cc-ol-reply">${esc(o.preview.reply)}</div>`)}${when(o.preview.detail, `<div class="cc-ol-detail">${esc(o.preview.detail)}</div>`)}</div>`
      : "";
    return `<div class="cc-outline" role="toolbar" aria-label="Prompts"${src("transcript/outline.rs:220", "w 24 · bar h 2 · w 11/24 · gap 10")}>${bars}${pv}</div>`;
  }
  // transcript/visuals.rs: one placed chart, drawn to match the live capture (ref-chat-charts-top):
  // 3px cells, ordered dithering that thins toward the baseline, accent fill, mono axis labels.
  function ditheredBars(o) {
    o = o || {};
    const values = o.values || [43, 48, 44, 55, 51, 57, 53, 64, 52, 61, 68, 74];
    const max = 80, W = o.width || 786, H = 200, plotTop = 12, plotH = 165, left = 30;
    const step = (W - left) / values.length, bw = 36, cell = 3;
    const bayer = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
    let rects = "";
    values.forEach((v, i) => {
      const x0 = Math.round(left + i * step + (step - bw) / 2);
      const h = Math.round((v / max) * plotH / cell) * cell;
      const y0 = plotTop + plotH - h;
      const rows = h / cell;
      for (let r = 0; r < rows; r++) {
        const t = r / Math.max(1, rows - 1); // 0 at top, 1 at baseline
        const density = r < 2 ? 1 : 0.92 - 0.72 * t;
        for (let c = 0; c < bw / cell; c++) {
          if (bayer[(r % 4) * 4 + (c % 4)] / 16 < density) rects += `<rect x="${x0 + c * cell}" y="${y0 + r * cell}" width="${cell}" height="${cell}"/>`;
        }
      }
    });
    const grid = [0, 20, 40, 60, 80].map((g) => {
      const y = plotTop + plotH - (g / max) * plotH;
      return `<line x1="${left - 4}" x2="${W}" y1="${y + 0.5}" y2="${y + 0.5}"/><text x="${left - 14}" y="${y + 3}" text-anchor="end">${g}</text>`;
    }).join("");
    const labels = values.map((_, i) => (i % 2 === 0 ? `<text x="${left + i * step + step / 2}" y="${plotTop + plotH + 17}" text-anchor="middle">W${i + 1}</text>` : "")).join("");
    const top = `<text x="${left + (values.length - 1) * step + step / 2}" y="${plotTop + plotH - (values[values.length - 1] / max) * plotH - 6}" text-anchor="middle">${values[values.length - 1]}</text>`;
    return `<figure class="cc-chart"${src("transcript/visuals.rs:1", "drawn from capture · cell 3 · accent")}><svg width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" shape-rendering="crispEdges"><g class="cc-chart-grid">${grid}</g><g class="cc-chart-bars">${rects}</g><g class="cc-chart-axis">${labels}${top}</g></svg><figcaption>${esc(o.caption || "Deploys per week, last 12 weeks")}</figcaption></figure>`;
  }

  // ---------------------------------------------------------------- composer
  const ACCESS = {
    "read-only": ["Read-only", "square-lock", "rgba(var(--ink),.6)"],
    own: ["Agent's own settings", "settings", "var(--perm-own)"],
    supervised: ["Supervised", "hand", "var(--perm-ask)"],
    "accept-edits": ["Auto-accept edits", "pencil-line", "var(--perm-accept-edits)"],
    auto: ["Auto", "shield-check", "var(--perm-auto)"],
    full: ["Full access", "shield-off", "var(--perm-full)"],
  }; // theme.rs:348 permission_color, :359 permission_icon, :371 access_icon; agent.rs AccessMode::label
  // conversation.rs:5033 tool_pill: h 26 · px 6 · r 6 · gap 4 · bg ink .1 (hover .15, open .2)
  function toolPill(inner, o) {
    o = o || {};
    return `<span class="cc-tool-pill${o.hover ? " is-hover" : ""}${o.open ? " is-open" : ""}${o.square ? " is-square" : ""}${o.cls ? " " + o.cls : ""}" role="button"${attr("aria-label", o.label)}${src(o.src || "conversation.rs:5033", o.spec || "h 26 · px 6 · r 6 · gap 4 · ink .1")}>${inner}</span>`;
  }
  function addPill(o) {
    return toolPill(`<span class="cc-plus">${icon("plus", 14)}</span>`, { ...(o || {}), square: true, label: "Add files or choose a mode", src: "conversation.rs:3986", spec: "26×26 · plus 14 ink .5" });
  }
  function modelPill(o) {
    o = o || {};
    return toolPill(`${providerIcon(o.provider || "claude", 16)}<span class="cc-pill-label">${esc(o.model || "Opus 5.5")}</span>${when(o.effort, `<span class="cc-pill-effort">${esc(o.effort)}</span>`)}${when(o.fast, `<span class="cc-fast">${icon("zap", 11)}</span>`)}<span class="cc-pill-chev">${icon("chevron-down", 12)}</span>`, { ...o, cls: "cc-model-pill", label: `${o.providerLabel || "Claude"}, ${o.model || "Opus 5.5"}${o.effort ? ", effort " + o.effort : ""}`, src: "conversation.rs:4015", spec: "max 220 · icon 16 · 11px · effort ink .5" });
  }
  function accessPill(o) {
    o = o || {};
    const [label, glyph, color] = ACCESS[o.access || "supervised"];
    return toolPill(`<span class="cc-access-icon" style="color:${color}">${icon(glyph, 14)}</span>${when(!o.iconsOnly, `<span class="cc-pill-label">${esc(label)}</span><span class="cc-pill-chev">${icon("chevron-down", 12)}</span>`)}`, { ...o, label: `Access, ${label}`, src: "conversation.rs:4071", spec: "icon 14 · permission_color · 11px" });
  }
  /*
   * sendButton({ face: send|stop|queue|steer|draft|resume, label, glyph, expanded, enabled, hover })
   * send_morph.rs: h 26, r 7, square 26, glyph 14, label 12 medium, pad right 10; palette() is the
   * inverse of the surface (or the picked accent, theme.rs:277 primary_action).
   */
  function sendButton(o) {
    o = o || {};
    const stop = o.face === "stop";
    const label = o.label || (stop ? "Stop" : "Send");
    const glyph = o.glyph || "send";
    const enabled = o.enabled !== false;
    const expanded = !!o.expanded && !stop;
    return `<span class="cc-send${enabled ? "" : " is-off"}${expanded ? " is-open" : ""}${o.hover ? " is-hover" : ""}" role="button" aria-label="${esc(label)}"${src("send_morph.rs:310", expanded ? "h 26 · r 7 · glyph 14 · 12px 500 · pr 10" : "26×26 · r 7 · ring 1px")}><span class="cc-send-line">${stop ? `<i class="cc-stop"></i>` : `<span class="cc-send-glyph">${icon(glyph, 14)}</span>`}${expanded ? `<span class="cc-send-label">${esc(label)}</span>` : ""}</span></span>`;
  }
  // conversation/composer_dock.rs:33 send_hint: "Ctrl Enter queue".
  function sendHint(action, held) {
    return `<span class="cc-send-hint"${src("conversation/composer_dock.rs:33", "11px · ink .42 · keycaps")}>${when(!held, keycap("Ctrl"))}${keycap("Enter")}<span>${esc(action.toLowerCase())}</span></span>`;
  }
  // conversation.rs:5125 bar_trigger and :4110 workspace_bar.
  function workspaceBar(o) {
    o = o || {};
    const ws = o.workspace || "Current checkout";
    const wsIcon = ws === "Current checkout" ? "folder" : ws === "Codespace" ? "cloud-upload" : "folder-tree";
    const started = o.started;
    const trig = (glyph, label, hover, extra) => `<span class="cc-bar-trigger${hover ? " is-hover" : ""}${extra || ""}" role="button"${src("conversation.rs:5125", "h 24 · ml -6 · px 6 · r 6 · gap 6 · 12px ink .55")}>${icon(glyph, 14)}<span>${esc(label)}</span></span>`;
    const ring = o.context == null && !o.draft ? "" : contextRing(o.context || 0);
    return `<div class="cc-under"${src("conversation.rs:4207", "pt 6 · px 15 · gap 10")}>${started ? `<span class="cc-bar-trigger is-static">${icon(wsIcon, 14)}<span>${esc(ws)}</span></span>` : trig(wsIcon, ws, o.hover === "workspace")}${when(o.branch !== false, trig("git-branch", o.branch || "main", o.hover === "branch"))}<span class="cc-under-end">${when(o.cancelEdit, `<span class="cc-cancel-edit">Cancel edit</span>`)}${ring}</span></div>`;
  }
  // context_meter.rs:5 ring: 14px, r 6, stroke 2; track 25%; ≥75% amber, ≥90% red.
  function contextRing(ratio) {
    const color = ratio >= 0.9 ? "#f87171" : ratio >= 0.75 ? "#fbbf24" : "rgba(var(--ink),.45)";
    const c = 2 * Math.PI * 6;
    return `<span class="cc-ring" role="img" aria-label="${ratio ? Math.round(ratio * 100) + "% context used" : "No context used yet"}"${src("context_meter.rs:5", "14 · r 6 · stroke 2")}><svg width="14" height="14" viewBox="0 0 14 14"><circle cx="7" cy="7" r="6" fill="none" stroke="${color}" stroke-opacity=".25" stroke-width="2"/>${ratio > 0 ? `<circle cx="7" cy="7" r="6" fill="none" stroke="${color}" stroke-width="2" stroke-dasharray="${(c * ratio).toFixed(2)} ${c.toFixed(2)}" transform="rotate(-90 7 7)"/>` : ""}</svg></span>`;
  }
  // attachment_tray.rs:60 tray: px 12 · pt 12 · gap 6; file chip px 8 py 4 r 6 11px; image 36.
  function attachmentTray(o) {
    o = o || {};
    const items = (o.files || [])
      .map((f) =>
        f.image
          ? `<span class="cc-tray-image" style="${f.fill ? `background:${f.fill}` : ""}"><span class="cc-tray-x is-image" role="button" aria-label="Remove ${esc(f.name)}">${icon("close", 12)}</span></span>`
          : `<span class="cc-tray-file"${src("attachment_tray.rs:135", "px 8 · py 4 · r 6 · bg .06 · 11px")}>${fileIcon(f.name, 14)}<span class="cc-tray-name">${esc(f.name)}</span><span class="cc-tray-x" role="button" aria-label="Remove ${esc(f.name)}">${icon("close", 10)}</span></span>`,
      )
      .join("");
    return `<div class="cc-tray"${src("attachment_tray.rs:64", "px 12 · pt 12 · gap 6")}>${items}${when(o.attaching, `<span class="cc-tray-note">Attaching…</span>`)}${when(o.error, `<span class="cc-tray-error">${esc(o.error)}</span>`)}</div>`;
  }
  /*
   * composer({ text, command, placeholder, focused, drag, caret, provider, model, effort, access, send,
   *   hint, docks: [html], tray, under: workspaceBar opts | false, width, iconsOnly })
   * conversation.rs:3797 composer: r 12 box, border composer_border, field px 12 pt 10 pb 14
   * (14px / 22), toolbar px 8 pb 10 gap 4.
   */
  function composer(o) {
    o = o || {};
    const prefix = o.command && COMMAND_ICON[o.command];
    const command = prefix
      ? `<span class="cc-field-command cc-cmd-icon" style="--dark:${prefix[1]};--light:${prefix[2] || prefix[1]}"${src("input/command.rs:6", "icon slot 1.5em · tinted command name")}>${icon(prefix[0], 14)}${esc(o.command)}</span> `
      : "";
    const value = o.text || command
      ? `${command}<span class="cc-field-text">${o.textHtml || esc(o.text || "")}${o.caret ? `<i class="cc-caret"></i>` : ""}</span>`
      : `<span class="cc-placeholder">${o.caret ? `<i class="cc-caret"></i>` : ""}${esc(o.placeholder || "Ask, build, or describe a change…")}</span>`;
    const send = sendButton(o.send || { enabled: !!o.text, expanded: !!o.text });
    const box = `<div class="cc-composer${o.focused ? " is-focused" : ""}${o.drag ? " is-drag" : ""}"${src("conversation.rs:3906", "r 12 · border ink .1 (focus .2) · --composer-fill · blur 24")}>${join(o.docks)}${o.tray || ""}<div class="cc-field"${src("conversation.rs:3936", "px 12 · pt 10 · pb 14 · 14/22")}>${value}</div><div class="cc-toolbar"${src("conversation.rs:3944", "px 8 · pb 10 · gap 4")}>${addPill({ open: o.addOpen, hover: o.addHover })}<span class="cc-toolbar-mid">${modelPill({ provider: o.provider, model: o.model, effort: o.effort === undefined ? "High" : o.effort, providerLabel: o.providerLabel, open: o.modelOpen, hover: o.modelHover, fast: o.fast })}${accessPill({ access: o.access, iconsOnly: o.iconsOnly, open: o.accessOpen, hover: o.accessHover })}</span><span class="cc-action">${o.hint ? sendHint(o.hint) : ""}${send}</span></div>${when(o.drag, `<div class="cc-drop"${src("attachment_tray.rs:175", "accent .08 · 12px ink .7")}>Drop files to attach</div>`)}</div>`;
    const under = o.under === false ? "" : workspaceBar(o.under || {});
    return `<div class="cc-composer-dock"${o.width ? ` style="width:${o.width}px"` : ""}>${o.above || ""}${box}${under}</div>`;
  }
  // conversation.rs:4434 empty: title 18/28 · mb 16 · px 10 over the composer.
  function emptyState(o) {
    o = o || {};
    return `<div class="cc-empty"${src("conversation.rs:4489", "max 832 · px 10")}><div class="cc-empty-title"${src("conversation.rs:4499", "18/28 · ink 1 · mb 16 · px 10")}>What should we work on in ${esc(o.project || "monoptah")}?</div>${composer({ ...o, under: { draft: true, ...(o.under || {}) } })}</div>`;
  }

  // ---------------------------------------------------------------- dock sections
  // conversation/composer_dock.rs:358 dock_row: border-b ink .08 · px 12 · gap 8 · 12px ink .7.
  // Heights (composer_dock/fold.rs:3): status 30, alert 32, goal 32, header 28, queue row 32,
  // background row 38, "+N more" 20.
  function statusStrip(o) {
    o = o || {};
    return `<div class="cc-dock-row" style="height:30px"${src("conversation/composer_dock.rs:509", "h 30 · spinner · phase · elapsed ink .55 · step ink .48")}>${when(o.busy !== false, spinner(o.fraction))}<span class="cc-status-phase"><span>${esc(o.phase || "Working")}</span>${when(o.elapsed, `<span class="cc-tabular cc-ink-55">${esc(o.elapsed)}</span>`)}</span><span class="cc-status-step">${o.step ? "· " + esc(o.step) : ""}</span>${when(o.diagnostics, chromeButton("copy", "Copy turn diagnostics"))}${when(o.background, toolPill(`${o.background} background`, { src: "conversation/composer_dock.rs:566", spec: "h 22", cls: "is-22" }))}${when(o.busy !== false && !o.stopping, `<span class="cc-esc">Esc to stop</span>`)}</div>`;
  }
  function dockHeader(kind, label, expanded, extra, o) {
    o = o || {};
    return `<div class="cc-dock-row cc-dock-head${o.hover ? " is-hover" : ""}" style="height:28px" role="button" aria-expanded="${expanded}"${src("conversation/composer_dock.rs:392", "h 28 · chevron 12 · icon 14 · 500")}>${icon(expanded ? "chevron-down" : "chevron-right", 12)}${icon(kind === "queue" ? "queue-list" : "layers", 14)}<span class="cc-dock-label">${esc(label)}</span>${extra || ""}</div>`;
  }
  // conversation/follow_up.rs:1241 queue_button: 24 · r 6 · ink .5.
  function queueButton(glyph, label, text, o) {
    o = o || {};
    return `<span class="cc-queue-btn${text ? " has-text" : ""}${o.dim ? " is-dim" : ""}${o.hover ? " is-hover" : ""}" role="button" aria-label="${esc(label)}"${src("conversation/follow_up.rs:1241", "24 · r 6 · ink .5")}>${icon(glyph, 14)}${text ? `<span>${esc(text)}</span>` : ""}</span>`;
  }
  /*
   * queue({ messages: [{ text, error, status, unconfirmed, retry, steer, sending, editing }],
   *   fold: expanded|next|header, clear, movable })  conversation/follow_up.rs:796 message_queue
   */
  function queue(o) {
    o = o || {};
    const msgs = o.messages || [];
    const fold = o.fold || "expanded";
    const row = (m) => {
      const lead = o.movable && fold === "expanded" ? `<span class="cc-grip">${icon("grip-vertical", 14)}</span>` : `<span class="cc-queue-lead">${icon("queue-list", 14)}</span>`;
      if (m.editing) {
        return `<div class="cc-queue-row"${src("conversation/follow_up.rs:880", "min-h 32 · px 12 · gap 10")}>${lead}<span class="cc-queue-edit">${esc(m.text)}<i class="cc-caret"></i></span>${queueButton("check", "Save queued message")}${queueButton("close", "Cancel queued message edit")}</div>`;
      }
      const buttons = [
        when(m.retry && !m.sending, queueButton("queue-play", "Retry this message", "Retry")),
        when(m.unconfirmed, queueButton("copy", "Copy unconfirmed message")),
        when(m.steer, queueButton("queue-steer", "Steer queued message", "Steer", { dim: m.sending, hover: m.hoverSteer })),
        when(!m.unconfirmed, queueButton("pencil-edit", "Edit queued message", null, { dim: m.sending })),
        when(!m.unconfirmed, queueButton("trash", "Remove queued message", null, { dim: m.sending })),
      ].join("");
      return `<div class="cc-queue-row"${src("conversation/follow_up.rs:840", "min-h 32 · px 12 · gap 10 · border-b .08")}>${lead}<span class="cc-queue-text"><span class="cc-queue-label">${esc(m.text)}</span>${when(m.error, `<span class="cc-queue-error" role="alert">${esc(m.error)}</span>`)}${when(m.sending, `<span class="cc-queue-status">Waiting for agent confirmation…</span>`)}${when(m.waiting, `<span class="cc-queue-status">Waiting to send…</span>`)}</span>${buttons}</div>`;
    };
    const clear = o.clear ? `<span class="cc-queue-clear">${toolPill("Clear all", { src: "conversation/follow_up.rs:1072", spec: "h 22 · 11px", cls: "is-22" })}</span>` : "";
    let body = "";
    if (fold === "expanded") body = msgs.map(row).join("");
    else if (fold === "next") body = (msgs[0] ? row(msgs[0]) : "") + (msgs.length > 1 ? `<div class="cc-dock-row cc-more" style="height:20px"${src("conversation/follow_up.rs:1103", "h 20 · 11px · ink .48")}>+${msgs.length - 1} more</div>` : "");
    return `<div class="cc-queue" role="group" aria-label="Queued messages"${src("conversation/follow_up.rs:1060", "12px")}><div class="cc-queue-headwrap">${dockHeader("queue", `${msgs.length} queued`, fold === "expanded")}${clear}</div>${body}</div>`;
  }
  // conversation/background_tasks.rs:34 background_shelf, :117 background_row, :172 live_clock.
  function liveClock(text, breath) {
    const b = breath == null ? 0.5 : breath;
    return `<span class="cc-clock"${src("conversation/background_tasks.rs:172", "11px ink .45 · dot 6 in 12 halo · --success")}><span class="cc-tabular">${esc(text)}</span><span class="cc-breath" style="background:color-mix(in srgb, var(--success) ${(25 * (1 - b)).toFixed(1)}%, transparent)"><i style="opacity:${(0.65 + 0.35 * b).toFixed(2)}"></i></span></span>`;
  }
  function background(o) {
    o = o || {};
    const tasks = o.tasks || [];
    const label = tasks.length === 1 ? "1 background task" : `${tasks.length} background tasks`;
    const summary = o.expanded ? "" : `<span class="cc-bg-summary">${esc(tasks.map((t) => t.description).join(", "))}</span>${liveClock(tasks[0] ? tasks[0].elapsed : "0s", o.breath)}`;
    const rows = o.expanded
      ? tasks
          .map(
            (t) =>
              `<div class="cc-bg-row"${src("conversation/background_tasks.rs:117", "h 38 · px 12 · gap 10")}><span class="cc-bg-icon">${icon(t.agent ? "bot" : "terminal", 13)}</span><span class="cc-bg-text"><span class="cc-bg-desc">${esc(t.description)}</span>${when(t.command, `<span class="cc-bg-cmd">$ ${esc(t.command)}</span>`)}</span>${liveClock(t.elapsed, t.breath == null ? o.breath : t.breath)}</div>`,
          )
          .join("")
      : "";
    return `<div class="cc-bg" role="group" aria-label="Background tasks">${dockHeader("background", label, !!o.expanded, summary)}${rows}</div>`;
  }
  function alertRow(o) {
    o = o || {};
    return `<div class="cc-dock-row" style="height:32px" role="alert"${src("conversation/composer_dock.rs:373", "h 32 · alert")}>${o.iconHtml || icon(o.icon || "circle-alert", 14)}<span class="cc-alert-text">${esc(o.text)}</span>${when(o.action, toolPill(esc(o.action)))}</div>`;
  }
  function goalShelf(o) {
    const label = o.paused ? "Paused goal" : "Active goal";
    const condition = esc(o.condition);
    const summary = esc(o.condition.replace(/\s+/g, " "));
    const details = o.open
      ? `<div class="cc-popover cc-goal-condition"${src("conversation.rs:1649", "w 380 · p 12 · 12.5/20 · max-h 200")}>${condition}</div>`
      : "";
    return `<div class="cc-dock-row cc-dock-goal"${src("conversation.rs:1564", "h 32 · summary 28 · gap 8")}>${details}<span class="cc-dock-goal-summary" role="button" aria-expanded="${!!o.open}"><span class="${o.paused ? "is-paused" : ""}">${icon("circle-dot", 14)}</span><strong>${label}</strong><span class="cc-dock-goal-text">${summary}</span></span>${when(o.canEdit !== false, chromeButton("pencil-edit", "Edit goal"))}${chromeButton("trash", o.busy ? "Clear after this turn" : "Clear goal")}${chromeButton("maximize", "View full goal")}</div>`;
  }
  // conversation/changes_shelf.rs:72 changes_pill (diffstat squares) and session_review.rs:315 card.
  function changesPill(o) {
    o = o || {};
    const add = o.additions || 0, del = o.deletions || 0;
    const total = add + del;
    let a = total ? Math.max(Math.round((add / total) * 5), add > 0 ? 1 : 0) : 0;
    let d = total ? Math.max(Math.round((del / total) * 5), del > 0 ? 1 : 0) : 0;
    while (a + d > 5) a >= d ? a-- : d--;
    const sq = Array.from({ length: 5 }, (_, i) => `<i class="${i < a ? "is-add" : i < a + d ? "is-del" : ""}"></i>`).join("");
    return `<span class="cc-changes-pill${o.open ? " is-open" : ""}${o.hover ? " is-hover" : ""}" role="button" aria-expanded="${!!o.open}"${src("conversation/changes_shelf.rs:80", "h 30 · r full · p 3 · border .1 · squares 6 r 1.5")}><span class="cc-changes-in"><span class="cc-counts cc-tabular"><span class="is-add">+${add.toLocaleString("en-US")}</span><span class="is-del">-${del.toLocaleString("en-US")}</span></span><span class="cc-squares">${sq}</span>${icon(o.open ? "chevron-up" : "chevron-down", 14)}</span></span>`;
  }
  function changesShelf(o) {
    o = o || {};
    const files = o.files || [];
    const rows = files
      .map((f) => `<div class="cc-review-file${f.hover ? " is-hover" : ""}"${src("session_review.rs:467", "h 32 · px 12 · gap 8 · mono 12")}>${fileIcon(f.path, 15)}<span class="cc-review-path">${esc(f.path)}</span><span class="cc-counts cc-tabular" style="gap:8px"><span class="is-add">+${f.additions}</span><span class="is-del">-${f.deletions}</span></span></div>`)
      .join("");
    const add = files.reduce((s, f) => s + f.additions, 0), del = files.reduce((s, f) => s + f.deletions, 0);
    return `<div class="cc-shelf"${src("conversation/changes_shelf.rs:152", "px 8 · panel r 10 · border .08 · bg .03")}><div class="cc-review"><div class="cc-review-head"${src("session_review.rs:366", "px 12 · py 10 · gap 10")}><span class="cc-review-icon">${icon("file-diff", 16)}</span><span class="cc-review-title"><span>Changed ${files.length} ${files.length === 1 ? "file" : "files"}</span><span class="cc-counts cc-tabular"><span class="is-add">+${add}</span><span class="is-del">-${del}</span></span></span><span class="cc-review-actions"><span class="cc-text-btn">Undo</span><span class="cc-text-btn">Keep</span><span class="cc-review-open">Review</span></span></div>${rows}</div></div>`;
  }

  // ---------------------------------------------------------------- takeover cards
  /*
   * approval({ title, detail, ordinal, total, note, noteText, canRemember, canAllowOnce, focus })
   * conversation/approvals.rs:373 ApprovalCard inside questions.rs:677 takeover_frame.
   */
  function approval(o) {
    o = o || {};
    const hasNote = !!(o.noteText && o.noteText.trim());
    const note = o.note
      ? `<div class="cc-appr-note"${src("conversation/approvals.rs:466", "mx 12 · mt 8 · px 8 · py 4 · r 6 · border .1")}>${hasNote ? `<span class="cc-field-text">${esc(o.noteText)}<i class="cc-caret"></i></span>` : `<span class="cc-placeholder">Denial explanation</span>`}</div>`
      : "";
    return `<div class="cc-takeover"${src("questions.rs:677", "r 12 · border .2 · shadow 0 8 24 -6 .18 · composer surface")}><div class="cc-appr-top"${src("conversation/approvals.rs:410", "px 12 · pt 12 · gap 8")}><div class="cc-appr-title">${`<span style="color:var(--warning)">${icon("square-lock", 14)}</span>`}<span class="cc-appr-name">${esc(o.title || "Run command")}</span>${when(o.total > 1, `<span class="cc-appr-pos cc-tabular">${o.ordinal || 1} of ${o.total}</span>`)}</div>${when(o.detail, `<div class="cc-appr-detail"${src("conversation/approvals.rs:446", "max-h 180 · r 6 · bg .06 · px 8 · py 4 · mono 12/18 · ink .68")}>${esc(o.detail)}</div>`)}</div>${note}<div class="cc-appr-actions"${src("conversation/approvals.rs:479", "p 12 · gap 4 · buttons h 26 px 10 r 6 12px")}><span class="cc-appr-btn${o.focus === "deny" ? " is-focus" : ""}">${hasNote ? "Deny with note" : "Deny"}${keycap(hasNote ? "Enter" : "Esc")}</span>${when(o.canRemember !== false, `<span class="cc-appr-btn">Allow for this session</span>`)}${when(o.canAllowOnce !== false, `<span class="cc-appr-btn is-primary${o.guard ? " is-guard" : ""}">Allow once${when(!hasNote, keycap("Enter", "is-on-primary"))}</span>`)}</div></div>`;
  }
  /*
   * question({ prompt, multiple, options: [{label, description}], selected: [ix], highlighted,
   *   step, total, countdown, custom, typing, typed, inline, proceed, last })
   * questions.rs:293 page, :417 header_controls, :477 footer.
   */
  function question(o) {
    o = o || {};
    const sel = o.selected || [];
    const total = o.total || 1;
    const opts = (o.options || [])
      .map((op, oi) => {
        const selected = sel.includes(oi);
        const badge = `<span class="cc-q-badge${selected ? " is-filled" : ""}"${src("questions.rs:554", "22 · r 6 · 11px")}>${selected && o.multiple ? icon("check", 12) : oi + 1}</span>`;
        return `${oi > 0 ? `<div class="cc-q-sep"></div>` : ""}<div class="cc-q-option${selected ? " is-selected" : ""}${o.highlighted === oi && !selected ? " is-highlighted" : ""}" role="${o.multiple ? "checkbox" : "radio"}"${src("questions.rs:316", "gap 12 · px 10 · py 9 · r 8")}>${badge}<span class="cc-q-text"><span class="cc-q-label">${esc(op.label)}</span>${when(op.description, `<span class="cc-q-desc">${esc(op.description)}</span>`)}</span>${when(selected && !o.multiple, `<span class="cc-q-check">${icon("check", 14)}</span>`)}</div>`;
      })
      .join("");
    const controls = `<div class="cc-q-controls"${src("questions.rs:428", "top 10 · right 10 · 12px ink .45")}>${when(o.countdown, `<span class="cc-q-countdown">${esc(o.countdown)}</span>`)}${total > 1 ? `${chromeButton("chevron-left", "Previous question", { disabled: !(o.step > 0) })}<span class="cc-q-step">${(o.step || 0) + 1} of ${total}</span>${chromeButton("chevron-right", "Next question", { disabled: !o.reached })}` : ""}<span style="margin-left:4px">${chromeButton("close", "Dismiss question")}</span></div>`;
    const custom = o.custom !== false;
    const field = custom
      ? `<span class="cc-q-badge">${icon("pencil-line", 12)}</span><span class="cc-q-field">${o.typed ? `<span class="cc-field-text">${esc(o.typed)}<i class="cc-caret"></i></span>` : `<span class="cc-placeholder is-35">${esc(o.multiple ? "Something else" : (o.options || []).length ? "Other" : "Type your answer")}</span>`}</span>`
      : `<span class="cc-q-hint">${(o.options || []).length > 1 ? `Press 1–${Math.min(9, o.options.length)} to choose` : "Choose an option"}</span>`;
    const footer = `<div class="cc-q-footer${o.typing ? " is-typing" : ""}"${src("questions.rs:487", "m 6 · pl 10 · pr 6 · py 6 · r 9 · bg .04 (typing .06)")}>${field}${when(!o.inline, `<span class="cc-q-btn">Skip</span>`)}${when(o.proceed, `<span class="cc-q-btn is-primary">${o.last === false ? "Next" : "Submit"}</span>`)}${when(o.inline && !o.proceed, `<span class="cc-q-btn is-primary" style="opacity:.4">Submit</span>`)}</div>`;
    return `<div class="cc-takeover cc-question"${src("questions.rs:606", "takeover_frame r 12")}><div class="cc-q-head" style="padding-right:${total > 1 ? 128 : 48}px"${src("questions.rs:374", "pl 16 · pt 14 · pb 8 · 14/20 ink .95")}><div class="cc-q-prompt">${esc(o.prompt || "")}</div>${when(o.multiple, `<div class="cc-q-sub">Select all that apply</div>`)}</div>${controls}${opts ? `<div class="cc-q-options"${src("questions.rs:405", "px 6 · max-h 280")}>${opts}</div>` : ""}${footer}</div>`;
  }

  // ---------------------------------------------------------------- completion popover
  /*
   * completion({ title, rows: [{ label, detail, icon, color, file }], active, empty, footer })
   * composer_completion.rs:1484 rows, :1600 popover.
   */
  const COMMAND_ICON = {
    draft: ["circle-dashed-hi", "rgba(var(--ink),.6)"],
    orchestrator: ["share", "rgba(246, 207, 255, .9)", "#a800b7"],
    operator: ["cursor-magic", "rgba(184, 230, 254, .9)", "#0069a8"],
    plan: ["ai-idea", "rgba(255, 240, 133, .9)", "#a65f00"],
    btw: ["command-btw", "rgba(153, 246, 228, .9)", "#0f766e"],
    compact: ["command-compact", "rgba(196, 181, 253, .9)", "#6d28d9"],
    goal: ["circle-dot", "var(--accent)"],
    visualize: ["command-visualize", "var(--accent)"],
    commit: ["git-commit", "rgba(254, 215, 170, .9)", "#c2410c"],
    stage: ["plus", "rgba(187, 247, 208, .9)", "#15803d"],
    skill: ["sparkles", "var(--accent)"],
  }; // input/command.rs:46 color, composer_completion.rs:75 icon (dark rgba, light hex)
  function completion(o) {
    o = o || {};
    const rows = (o.rows || [])
      .map((r, ix) => {
        const c = COMMAND_ICON[r.command] || COMMAND_ICON.skill;
        const lead = r.file ? fileIcon(r.label, 16) : `<span class="cc-cmd-icon" style="--dark:${c[1]};--light:${c[2] || c[1]}">${icon(c[0], 16)}</span>`;
        return `<div class="cc-comp-row${ix === (o.active || 0) ? " is-active" : ""}"${src("composer_completion.rs:1484", "px 12 · py 6 · r 6 · gap 8 · active ink .1")}><span class="cc-comp-icon"${src("composer_completion.rs:1501", "30 · r 6 · bg .05 · icon 16")}>${lead}</span><span class="cc-comp-text"><span class="cc-comp-label">${esc(r.label)}</span><span class="cc-comp-detail">${esc(r.detail || "")}</span></span></div>`;
      })
      .join("");
    return `<div class="cc-popover cc-completion"${o.width ? ` style="width:${o.width}px"` : ""}${src("composer_completion.rs:1600", "popover r 12 · p 8 · rows max-h 320")}><div class="cc-comp-title"${src("composer_completion.rs:1622", "px 8 · py 4 · 10px · ink .4")}>${esc(o.title || "SKILLS & COMMANDS")}</div><div class="cc-comp-rows" style="${o.maxHeight ? `max-height:${o.maxHeight}px` : ""}">${rows}${when(o.empty, `<div class="cc-comp-empty">${esc(o.empty)}</div>`)}</div><div class="cc-comp-foot"${src("composer_completion.rs:1660", "mt 4 · px 8 · pt 6 · pb 4 · border-t .07 · 10px ink .35")}>↑ ↓ navigate&nbsp;&nbsp;&nbsp;&nbsp;↵ / Tab select&nbsp;&nbsp;&nbsp;&nbsp;Esc dismiss</div></div>`;
  }

  // ---------------------------------------------------------------- board helpers
  // A labelled cell: the component on the pane surface, the state name under it, and an optional
  // "from code, no capture yet" tag (component-brief.md, fidelity loop step 4).
  function cell(inner, state, o) {
    o = o || {};
    const tags = [o.nocap ? `<span class="cc-nocap">from code, no capture yet</span>` : "", o.cap ? `<span class="cc-cap">${esc(o.cap)}</span>` : ""].join("");
    return `<figure class="cc-cell${o.cls ? " " + o.cls : ""}"${o.style ? ` style="${o.style}"` : ""}><div class="cc-stage${o.pad === false ? " is-flush" : ""}"${o.stage ? ` style="${o.stage}"` : ""}>${inner}</div><figcaption class="cc-state"><span>${esc(state)}</span>${tags}</figcaption></figure>`;
  }
  function section(title, note, body) {
    return `<section class="cc-section"><h2 class="kit-h2">${title}</h2>${note ? `<p class="cc-note">${note}</p>` : ""}${body}</section>`;
  }

  kit.c.chat = {
    fileIcon, fileIconName, spinner, keycap, chromeButton, tooltip, tile, providerIcon,
    column, userBubble, draftBubble, pendingFailed,
    md, mdRow, codeBlock, table,
    workTitle, shimmer, workLine, phaseHeader, rail, connector, tool, milestone, reasoning,
    interjection, subagent, goal, providerSwitch, dateDivider, responseButton, responseActions, outlineRail, ditheredBars,
    toolPill, addPill, modelPill, accessPill, sendButton, sendHint, workspaceBar, contextRing, attachmentTray, composer, emptyState,
    statusStrip, dockHeader, queueButton, queue, liveClock, background, alertRow, goalShelf, changesPill, changesShelf,
    approval, question, completion,
    cell, section, ACCESS,
  };
})();
