/*
 * kit/c/shell.js: markup helpers for the window shell family, registered on window.kit.c.shell.
 * Load after ../kit/kit.js; styles in kit/c/shell.css. Every helper returns an HTML string whose
 * root carries data-src (and data-spec where a size or token matters) for the Redlines and
 * Sources parameters. Paths in data-src are relative to crates/monocode-gpui/src.
 *
 * States: most helpers take st: "normal" | "hover" | "selected" | "disabled" | "open" so a board
 * can show a static hover or pressed look. Colours come from tokens (rgba(var(--ink), a) is the
 * app's content(a)); the only literals are the ones the Rust code hardcodes, cited inline.
 *
 * Shared-runtime gaps filled here (promote-to-kit candidates): mask() draws an app SVG as a tinted
 * mask, which is how GPUI's svg() paints every icon; fileIcon() reads the Material icons copied
 * into kit/c/shell-icons/.
 */
(function () {
  "use strict";
  const kit = window.kit;
  if (!kit) throw new Error("shell.js: load ../kit/kit.js first");
  kit.c = kit.c || {};
  const HERE = new URL(".", document.currentScript ? document.currentScript.src : location.href);
  const esc = kit.esc;
  const I = (name, size, color) => (color ? `<span style="display:inline-flex;color:${color}">${kit.icon(name, size)}</span>` : kit.icon(name, size));
  const S = (s) => (s ? s.split(/\s+/).map((x) => (x ? " is-" + x : "")).join("") : "");
  const src = (s) => ` data-src="${esc(s)}"`;
  const spec = (s) => (s ? ` data-spec="${esc(s)}"` : "");

  // ---------- icons ----------
  /** An app SVG as a tinted mask (GPUI svg().path(..).text_color(..)). */
  function mask(file, size, color, extra) {
    const url = new URL("icons/" + (file.endsWith(".svg") ? file : file + ".svg"), kit.KIT_URL).href;
    return `<span class="sh-mask" style="--m:url('${url}');width:${size}px;height:${size}px;${color ? "color:" + color + ";" : ""}${extra || ""}"></span>`;
  }
  /** file_icons.rs:62 file_type_icon: the Material icon as an image. */
  const MATERIAL = {
    files: { "cargo.toml": "toml", "cargo.lock": "lock", "readme.md": "readme", "changelog.md": "changelog", "package.json": "nodejs", "package-lock.json": "nodejs", "license": "license", ".gitignore": "git", ".gitattributes": "git", "tsconfig.json": "tsconfig", "contributing.md": "contributing", "code_of_conduct.md": "conduct", "notice": "file" },
    exts: { rs: "rust", md: "markdown", json: "json", jsonl: "json", html: "html", ts: "typescript", tsx: "react_ts", css: "css", yml: "yaml", yaml: "yaml", sh: "console", png: "image", toml: "toml", lock: "lock" },
    folders: { ".agents": "folder-robot", ".claude": "folder-claude", ".devcontainer": "folder-container", ".github": "folder-github", crates: "folder-lib", vendor: "folder-lib", docs: "folder-docs", mobile: "folder-mobile", output: "folder-dist", public: "folder-public", web: "folder-public", scripts: "folder-scripts", src: "folder-src", "src-tauri": "folder-src-tauri", tests: "folder-test", assets: "folder-resource", target: "folder-target" },
  };
  function fileIconName(name, isDir, open) {
    const key = name.toLowerCase();
    if (isDir) return (MATERIAL.folders[key] || "folder") + (open ? "-open" : "");
    if (MATERIAL.files[key]) return MATERIAL.files[key];
    const parts = key.split(".");
    for (let i = (parts[0] === "" ? 1 : 0) + 1; i < parts.length; i++) {
      const e = parts.slice(i).join(".");
      if (MATERIAL.exts[e]) return MATERIAL.exts[e];
    }
    return "file";
  }
  function fileIcon(name, isDir, open, size) {
    const n = fileIconName(name, isDir, open);
    return `<img class="sh-img" src="${new URL("shell-icons/" + n + ".svg", HERE).href}" width="${size || 16}" height="${size || 16}" alt="">`;
  }

  // ---------- providers · theme.rs:501-583 ----------
  const TILE = {
    claude: ["#e3876a", "#d06a49"],
    omp: ["#c45be0", "#8a5cf2"],
    cursor: ["#343434", "#161616"], grok: ["#343434", "#161616"], pi: ["#343434", "#161616"], fx: ["#343434", "#161616"],
    opencode: ["#3b3636", "#1f1c1c"],
    hermes: ["#3a3a3e", "#1e1e22"], devin: ["#3a3a3e", "#1e1e22"],
    codex: ["#7a8cff", "#4048ff"],
  };
  const GLYPH = { codex: ["codex-glyph.svg", 1], claude: ["claude.svg", 1], cursor: ["cursor.svg", 1], grok: ["grok.svg", 1], opencode: ["opencode.svg", 1], pi: ["pi.svg", 1], omp: ["omp.svg", 1], fx: ["fx.svg", 1], hermes: ["hermes.svg", 0.72], devin: ["devin.svg", 0.88], antigravity: ["antigravity.svg", 1] };
  const MONOCHROME = { cursor: 1, grok: 1, opencode: 1, pi: 1, fx: 1, hermes: 1, devin: 1 };
  const PROVIDER_LABEL = { claude: "Claude Code", codex: "Codex", cursor: "Cursor", grok: "Grok", opencode: "OpenCode", pi: "Pi", omp: "Oh My Pi", fx: "Fx", hermes: "Hermes", devin: "Devin", antigravity: "Antigravity" };
  /** theme.rs:551 provider_icon: brand logo (image) or a monochrome mark in ink. */
  function providerIcon(p, side) {
    const [file, scale] = GLYPH[p === "codex" ? "codex" : p] || GLYPH.codex;
    const f = p === "codex" || !GLYPH[p] ? "codex.svg" : file;
    const inner = MONOCHROME[p] ? mask(f, side * scale, "rgb(var(--ink))") : `<img class="sh-img" src="${new URL("icons/" + f, kit.KIT_URL).href}" width="${side}" height="${side}" alt="">`;
    return `<span style="width:${side}px;height:${side}px;display:inline-flex;align-items:center;justify-content:center;flex:none"${src("theme.rs:551")}>${inner}</span>`;
  }

  // ---------- tile · tab_tile.rs ----------
  const TAB_TILE = { w: 24, h: 20, r: 5 };
  const SIDEBAR_TILE = { w: 16, h: 14, r: 4 };
  /**
   * tile({size: "tab"|"sidebar", provider, face: "fill"|"neutral", flat, depth, mark, running, badge, edge})
   *   mark: HTML for the mark (defaults to the provider glyph, white on a fill face)
   *   running: phase 0..1 for the running outline (session_mark.rs:270), or null
   *   badge: {color, hollow} corner badge (session_mark.rs:236); edge: the plate colour behind it
   */
  function tile(o) {
    const size = o.size === "sidebar" ? SIDEBAR_TILE : TAB_TILE;
    const glyphSide = o.size === "sidebar" ? 10 : 14;
    const p = o.provider;
    let face = o.face || (p && TILE[p] ? "fill" : "neutral");
    const depth = o.depth || 0;
    const flat = o.flat || o.running != null;
    const w = size.w - depth * 2, h = size.h - depth * 2;
    let mark = o.mark;
    if (mark == null && p) {
      const [file, scale] = GLYPH[p] || GLYPH.codex;
      mark = p === "antigravity" ? mask(file, glyphSide, "currentColor") : mask(file, glyphSide * scale, "#fff");
    }
    const style = [`width:${w}px`, `height:${h}px`, `border-radius:${size.r}px`, `--d:${depth}`];
    if (face === "fill") {
      const [t, b] = TILE[p] || TILE.codex;
      style.push(`--sh-top:${t}`, `--sh-bottom:${b}`);
    }
    let ring = "";
    if (o.running != null) {
      const width = o.size === "sidebar" ? 1.25 : 1.5;
      const outset = 1 + width;
      const x = -outset + width / 2, rw = w + 2 * outset - width, rh = h + 2 * outset - width, rx = size.r + outset - width / 2;
      const rect = (extra) => `<rect x="${x}" y="${x}" width="${rw}" height="${rh}" rx="${rx}" fill="none" stroke-width="${width}" pathLength="1" ${extra}/>`;
      let segs = "";
      const STEPS = 18;
      for (let i = 0; i < STEPS; i++) {
        const blend = (i + 1) / STEPS;
        const t = o.running - (1 - blend) * 0.33;
        const sweep = 0.33 / STEPS;
        const start = (((t - sweep) % 1) + 1) % 1;
        const len = sweep * 1.12;
        const white = 0.48 * Math.pow(blend, 6);
        // agent_running_color() blended with white(0.48 * blend^6), at 0.87 * blend^2.
        segs += rect(`stroke="color-mix(in srgb, var(--running) ${(100 - white * 100).toFixed(1)}%, #fff)" stroke-opacity="${(0.87 * blend * blend).toFixed(3)}" stroke-dasharray="${len} ${1 - len}" stroke-dashoffset="${-start}"`);
      }
      ring = `<svg class="ring" width="${w}" height="${h}" style="left:0;top:0">${rect('stroke="var(--running)" stroke-opacity="0.24"')}${segs}</svg>`;
    }
    let badge = "";
    if (o.badge) {
      const side = o.size === "sidebar" ? 7 : 8, border = o.size === "sidebar" ? 1.5 : 2, outer = side + border * 2;
      const dot = o.badge.hollow ? `border:1px solid ${o.badge.color}` : `background:${o.badge.color}`;
      badge = `<span class="sh-badge" style="right:-2px;bottom:-2px;width:${outer}px;height:${outer}px;background:${o.edge || "var(--background-base)"}"><i style="width:${side}px;height:${side}px;${dot}"></i></span>`;
    }
    const cls = `sh-tile ${face}${flat ? " flat" : ""}${depth ? " back" : ""}`;
    return `<span class="${cls}" style="${style.join(";")}"${src(o.src || "tab_tile.rs:290")}${spec(o.spec === false ? "" : `${w}×${h} · r ${size.r} · ${face}${flat ? " flat" : ""}`)}><span class="lift"></span><span class="face"></span><span class="mark">${mark || ""}${ring}${badge}</span></span>`;
  }
  /** tab_tile.rs:327 tile_stack: a split tab's tiles, front first, each 4px further right and 2px smaller. */
  function tileStack(tiles) {
    const shown = tiles.slice(0, 3);
    const width = TAB_TILE.w + (shown.length - 1) * 4;
    const layers = shown
      .map((t, d) => ({ t, d }))
      .reverse()
      .map(({ t, d }) => `<span style="position:absolute;left:${d * 4 + d * 2}px;top:${d}px">${tile({ ...t, depth: d, spec: false })}</span>`)
      .join("");
    return `<span style="position:relative;display:inline-block;flex:none;width:${width + (shown.length - 1) * 2}px;height:${TAB_TILE.h}px"${src("tab_tile.rs:327")}${spec("stack · peek 4 · shrink 2")}>${layers}</span>`;
  }

  // ---------- session mark · session_mark.rs ----------
  const SPINNER_ROWS = ["111, 132, 163", "232, 181, 131", "228, 127, 166"]; // session_mark.rs:15 0x6f84a3, 0xe8b583, 0xe47fa6
  /** session_mark.rs:25 spinner_at(fraction): the 12px 3×3 wave. */
  function spinner(fraction) {
    const phase = (fraction || 0) * Math.PI * 2;
    let dots = "";
    for (let row = 0; row < 3; row++)
      for (let col = 0; col < 3; col++) {
        const wave = Math.pow(0.5 - 0.5 * Math.cos(phase - (col + row) * 0.9), 3.52);
        const peak = 0.93 * (1 - (0.65 * Math.abs(col - row)) / 2);
        const alpha = 0.07 + peak * wave;
        const size = 2.5 * (0.89 + 0.11 * peak * wave);
        dots += `<i><b style="width:${size.toFixed(2)}px;height:${size.toFixed(2)}px;background:rgba(${SPINNER_ROWS[row]},${alpha.toFixed(3)})"></b></i>`;
      }
    return `<span class="sh-spin" role="img" aria-label="Working"${src("session_mark.rs:25")}${spec("12 · 3×3 · 4px cells")}>${dots}</span>`;
  }
  /** session_mark.rs:390 mark_element. state: idle|working|waiting|stale|done|attention */
  function sessionMark(provider, state, side, phase) {
    side = side || 16;
    switch (state) {
      case "working": return spinner(phase == null ? 0.3 : phase);
      case "waiting": return I("queue-pause", side, "var(--accent)");
      case "stale": return I("clock", side, "rgba(var(--ink),0.55)");
      case "done": return I("check-circle-2", 14, "#2dd4bf"); // session_mark.rs:424 rgb(0x2dd4bf)
      case "attention": return I("alert-circle", 14, "#fbbf24"); // session_mark.rs:430 rgb(0xfbbf24)
      default: return providerIcon(provider, side);
    }
  }

  // ---------- primitives ----------
  /** theme.rs:615 chrome_button: 24px, rounded_md, icon 14 at ink .5; hover fill .1 + ink 1; disabled .25. */
  function chromeButton(o) {
    if (typeof o === "string") o = { icon: o };
    const st = o.disabled ? "disabled" : o.st;
    const size = o.size ? `width:${o.size}px;height:${o.size}px;` : "";
    return `<span class="sh-cb${S(st)}${o.on ? " is-on" : ""}" role="button" aria-label="${esc(o.label || o.icon)}" style="${size}${o.style || ""}"${src(o.src || "theme.rs:615")}${spec(o.spec === undefined ? `${o.size || 24} · r 6 · icon ${o.iconSize || 14}` : o.spec)}>${kit.icon(o.icon, o.iconSize || 14)}${o.dot ? '<i class="sh-dot"></i>' : ""}</span>`;
  }
  function keycap(text) {
    return `<span class="sh-key"${src("search.rs:516")}${spec("h 18 · r 5 · 10.5px")}>${esc(text)}</span>`;
  }
  function tooltip(text, small) {
    return `<span class="sh-tip${small ? " small" : ""}" role="tooltip"${src(small ? "cloud_mark.rs:98" : "popover.rs:288")}${spec(small ? "px 8 · py 4 · r 6 · 12px" : "h 34 · r 8 · 12px · border .1")}>${esc(text)}</span>`;
  }
  /** editor_scrollbar.rs + diff_view.rs:682: 18px track, 1px left rule .07, thumb inset 3, min 32, r 2. */
  function scrollbar(o) {
    const h = o.height || 200;
    const marks = (o.marks || []).map(([y, kind]) => `<i class="mk" style="top:${y}px;background:${kind === "del" ? "var(--diff-del)" : "var(--diff-add)"}"></i>`).join("");
    return `<span class="sh-scroll${o.active ? " is-active" : ""}" style="height:${h}px;display:block"${src("editor_scrollbar.rs:2")}${spec("w 18 · thumb inset 3 · min 32")}>${o.thumb === false ? "" : `<i class="th" style="top:${o.top || 0}px;height:${Math.max(32, o.thumb || 60)}px"></i>`}${marks}</span>`;
  }
  /** context_meter.rs:6 ring: 14px, 2px stroke, 25% track, clockwise from twelve. */
  function contextRing(ratio) {
    const color = ratio >= 0.9 ? "#f87171" : ratio >= 0.75 ? "#fbbf24" : "rgba(var(--ink),0.45)"; // context_meter.rs:8-11
    const r = 6, c = 2 * Math.PI * r;
    return `<svg class="sh-ring" viewBox="0 0 14 14"${src("context_meter.rs:6")}${spec("14 · stroke 2")}><circle cx="7" cy="7" r="${r}" fill="none" stroke="${color}" stroke-opacity="0.25" stroke-width="2"/>${ratio > 0 ? `<circle cx="7" cy="7" r="${r}" fill="none" stroke="${color}" stroke-width="2" stroke-linecap="round" stroke-dasharray="${c * ratio} ${c}" transform="rotate(-90 7 7)"/>` : ""}</svg>`;
  }

  // ---------- window controls · shell/window_chrome.rs ----------
  /** platform: "windows" | "linux" | "macos"; st: {min, max, close} per-button state. */
  function windowControls(o) {
    o = o || {};
    if (o.platform === "macos") {
      // traffic_lights.rs:16-18: 14pt buttons, 6pt apart, 12pt from the left; AppKit draws them.
      const c = o.inactive ? ["", "", ""] : ["#ff5f57", "#febc2e", "#28c840"];
      const bg = (x) => (x ? `background:${x}` : "background:rgba(var(--ink),0.18)");
      return `<span class="sh-tl"${src("traffic_lights.rs:16")}${spec("14 · gap 6 · left 12")}><i style="${bg(c[0])}"></i><i style="${bg(c[1])}"></i><i style="${bg(c[2])}"></i></span>`;
    }
    const win = o.platform !== "linux";
    const icons = win ? ["minus-sign", o.maximized ? "window-restore" : "window-maximize", "cancel-01"] : ["minus", o.maximized ? "copy" : "square", "close"];
    const st = o.st || {};
    return `<span class="sh-wc"${src("shell/window_chrome.rs:26")}${spec("106 · px 8 · 30×24 buttons")}>${["min", "max", "close"].map((k, i) => chromeButton({ icon: icons[i], st: st[k], label: k, src: "shell/window_chrome.rs:80", spec: "" })).join("")}</span>`;
  }

  // ---------- title tabs ----------
  /**
   * titleTab({title, provider, kind: "session"|"search"|"app"|"mono", icon, st, width, draft, close, closeHover,
   *           panes: [providers], running, badge, mark})
   */
  function titleTab(o) {
    const width = o.width || 224;
    const st = o.st || "normal";
    const selected = /selected/.test(st);
    let tileHtml;
    if (o.panes && o.panes.length > 1) tileHtml = tileStack(o.panes.map((p) => ({ provider: p })));
    else if (o.kind === "search" || o.kind === "app") tileHtml = tile({ face: "neutral", mark: kit.icon(o.icon || "search", 14) });
    else if (o.kind === "mono") tileHtml = tile({ face: "neutral", mark: o.mark || kit.sprite("mono", o.mono || "ghost", "#e8b583", 14) });
    else tileHtml = tile({ provider: o.provider || "codex", running: o.running, badge: o.badge, edge: `color-mix(in srgb, rgb(var(--ink)) ${selected ? 10 : /hover/.test(st) ? 7 : 4}%, var(--background-base))` });
    const closeShown = o.close !== false && (selected || /hover/.test(st) || o.panes);
    const hasClose = o.close !== false && width >= 72;
    const narrow = width < 40;
    const plateStyle = narrow ? `padding:0 ${Math.max(0, (width - 24) / 2)}px` : "";
    const label = narrow ? "" : `<span class="sh-tablabel${o.fade ? " fade" : ""}"${o.fade ? "" : ""}><span style="overflow:hidden;text-overflow:clip">${esc(o.title || "")}</span></span>`;
    const count = o.panes && o.panes.length > 1 ? `<span class="n"${/hover/.test(st) ? ' style="display:none"' : ""}>${o.panes.length}</span>` : "";
    const xIcon = closeShown && (!count || /hover/.test(st)) ? kit.icon("close", 12) : "";
    const close = hasClose ? `<span class="sh-tabclose${o.closeHover ? " is-hover" : ""}" aria-label="Close tab"${src(o.kind === "search" ? "shell/search.rs:107" : "shell.rs:9283")}${spec("20 · r 2 · icon 12")}>${count}${xIcon}</span>` : "";
    return `<span class="sh-tab${S(st)}${hasClose ? " has-close" : ""}" role="tab" style="width:${width}px"${src(o.kind === "search" ? "shell/search.rs:60" : "shell.rs:9218")}${spec(`w ${width} · plate h 27 · r 6 · ${selected ? "ink .1" : /hover/.test(st) ? "ink .07" : "ink .04"}`)}><span class="sh-plate" style="${plateStyle}">${tileHtml}${label}${o.draft ? '<span class="draft"></span>' : ""}</span>${close}${o.insert ? `<i class="sh-insert" style="left:${o.insert === "after" ? width : -2}px"></i>` : ""}</span>`;
  }
  function newTab(st) {
    return `<span class="sh-newtab${S(st)}" role="button" aria-label="New session tab"${src("shell.rs:9556")}${spec("27 · r 6 · ink .04 · opacity .65")}>${kit.icon("plus", 14)}</span>`;
  }
  /** shell/pinned_tabs.rs: up to 3 cards in a row (FAN_GAP 6), more stack; slot ends in a 16px hairline. */
  function pinnedDeck(o) {
    const cards = o.cards || [];
    const fan = o.fanned ? 1 : cards.length > 3 ? 0 : 1;
    const shown = Math.min(cards.length, 3);
    const deckW = 24 + (shown - 1) * 4;
    const rowW = cards.length * 24 + (cards.length - 1) * 6;
    const width = deckW + (rowW - deckW) * fan + 7;
    const sel = o.selected;
    const front = sel != null ? sel : 0;
    const order = cards.map((c, i) => i).sort((a, b) => (a === front ? 1 : b === front ? -1 : b - a));
    const html = order
      .map((i) => {
        const c = cards[i];
        const depth = fan ? 0 : Math.min(i === front ? 0 : 1 + order.indexOf(i), 2);
        const x = fan ? i * 30 : (i === front ? 0 : Math.min(order.length - 1 - order.indexOf(i), 2) * 4);
        const t = c.provider ? tile({ provider: c.provider, spec: false, depth: fan ? 0 : depth }) : tile({ face: "neutral", mark: kit.icon(c.icon || "search", 14), spec: false, depth: fan ? 0 : depth });
        const bar = i === sel ? `<i class="bar" style="left:7px;width:10px;background:var(--accent)"></i>` : i === o.hovered ? `<i class="bar" style="left:9px;width:6px;background:rgba(var(--ink),0.35)"></i>` : "";
        return `<span class="card" style="left:${3.5 + x}px">${t}${bar}</span>`;
      })
      .join("");
    const caption = o.caption ? `<span class="sh-pincaption" style="left:${6 + 3.5 + (o.hovered || 0) * 30}px">${esc(o.caption)}</span>` : "";
    return `<span class="sh-pinslot" style="width:${6 + width + 6}px"${src("shell/pinned_tabs.rs:358")}${spec("deck h 27 · cards 24×20 · gap 6 · rule 1×16")}><span class="sh-deck${sel != null ? " is-selected" : o.hovered != null ? " is-hover" : ""}" style="width:${width}px">${html}</span><i class="rule"></i>${caption}</span>`;
  }

  // ---------- title bar corner ----------
  /** project_tabs.rs:73 tab_button. tab: explorer|terminal|history|codespace */
  const CORNER = { explorer: ["Explorer", "file-script"], terminal: ["Terminal", "terminal"], history: ["History", "clock"], changes: ["Changes", "git-compare"], codespace: ["Codespace", "cloud"] };
  function cornerTab(tab, o) {
    o = o || {};
    const [label, glyph] = CORNER[tab];
    const sel = o.selected;
    return `<span class="sh-ctab${sel ? " is-selected" : ""}${S(o.st)}" role="tab"${src("project_tabs.rs:73")}${spec(sel ? "h 24 · r 6 · ink .1 · px 8" : "h 24 · 26 wide · opacity .65")}><span class="icn">${kit.icon(glyph, 14)}${o.dot ? '<i class="sh-dot"></i>' : ""}</span>${sel && o.label !== false ? `<span class="lbl">${esc(label)}</span>` : ""}</span>`;
  }
  function diffStat(add, del, st) {
    return `<span class="sh-diffstat${S(st)}" role="button" aria-label="Open Changes"${src("right_panel.rs:204")}${spec("h 24 · px 6 · 10px medium tnum")}><span class="a">+${esc(add)}</span><span class="d">-${esc(del)}</span></span>`;
  }
  /** layout.rs:109 panel_button / shell.rs:5916: sidebar-right 14 with a 6px accent dot at -2,-2. */
  function panelToggle(o) {
    o = o || {};
    const ink = o.disabled ? "rgba(var(--ink),0.25)" : o.st === "hover" || o.active ? "rgb(var(--ink))" : "rgba(var(--ink),0.5)";
    return `<span class="sh-cb${o.st === "hover" ? " is-hover" : ""}" role="button" aria-label="Toggle right sidebar"${src("shell/layout.rs:109")}${spec("24 · icon 14 · dot 6 accent")}><span style="position:relative;width:14px;height:14px;display:block;color:${ink}">${kit.icon("sidebar-right", 14)}${o.dot ? '<i style="position:absolute;top:-2px;right:-2px;width:6px;height:6px;border-radius:50%;background:var(--accent)"></i>' : ""}</span></span>`;
  }
  /**
   * corner({width, boxy, open, tab, stat:[add,del], dot, terminal, statSelected})
   * Boxy: layout.rs:578 classic_corner (pl 6, tabs gap 2 mr 6, flex, stat, search mx 4, toggle, pr 12+controls).
   * Rounded: shell.rs:5856 panel_toggle (pl 7 when tabs show, toggle ink 1 while open, the dot stays).
   */
  function corner(o) {
    o = o || {};
    const tabs = ["explorer"].concat(o.terminal ? ["terminal"] : [], ["history"]);
    const tabsHtml = o.open ? `<span style="display:flex;align-items:center;gap:2px;margin-right:6px">${tabs.map((t) => cornerTab(t, { selected: t === (o.tab || "explorer"), label: o.label })).join("")}</span><span style="flex:1"></span>` : `<span style="flex:1"></span>`;
    const stat = o.stat ? diffStat(o.stat[0], o.stat[1], o.statSelected ? "selected" : o.statHover ? "hover" : "") : "";
    const dot = o.boxy ? !o.open && o.dot : o.dot;
    const sep = !o.boxy && o.open ? `<i class="sh-sep" style="position:absolute;left:-0.5px;top:12px"${src("shell.rs:6045")}></i>` : "";
    return `<span class="sh-corner" style="position:relative;width:${o.width ? o.width + "px" : "auto"};padding-left:${!o.boxy && o.open ? 7 : 6}px;padding-right:${12 + (o.controls === false ? 0 : 106)}px"${src(o.boxy ? "shell/layout.rs:578" : "shell.rs:5856")}${spec(o.boxy ? "pl 6 · pr 12+106" : "pl 7 · pr 12+106")}>${sep}${tabsHtml}${stat}<span style="margin:0 4px;display:flex">${chromeButton({ icon: "search", label: "Search files (Ctrl+P)", src: "shell.rs:6086", spec: "" })}</span>${panelToggle({ dot, active: !o.boxy && o.open })}</span>`;
  }
  /** Navigation: traffic lights or a 10px lead, sidebar toggle, flex, back, forward (shell.rs:5533). */
  function navigation(o) {
    o = o || {};
    const lead = o.platform === "macos" ? 78 : 10;
    return `<span class="sh-nav" style="width:${o.width || 260}px;padding-right:${o.sidebar === false ? 0 : 6}px"${src("shell.rs:5533")}${spec(`w ${o.width || 260} · lead ${lead}`)}>${o.platform === "macos" ? windowControls({ platform: "macos" }) : `<span style="width:${lead}px;flex:none"></span>`}${chromeButton({ icon: "sidebar", label: "Toggle Sidebar (Ctrl+B)", st: o.toggleSt, src: "shell.rs:5592", spec: "" })}<span style="flex:1"></span>${chromeButton({ icon: "chevron-left", label: "Back", disabled: !o.back, st: o.backSt, src: "shell.rs:5560", spec: "" })}${chromeButton({ icon: "chevron-right", label: "Forward", disabled: !o.forward, st: o.forwardSt, src: "shell.rs:5577", spec: "" })}</span>`;
  }
  /** The session tab strip: pinned deck, tabs (gap 2, pl 6), the + button 4px on, then the drag area. */
  function tabStrip(o) {
    const tabs = (o.tabs || []).map((t) => titleTab(t)).join("");
    return `<span class="sh-tabs"${src("shell.rs:9540")}${spec("gap 2 · pl 6")}>${o.pinned ? pinnedDeck(o.pinned) : ""}${tabs}<span style="margin-left:4px;display:flex">${newTab(o.newSt)}</span><span style="flex:1"></span></span>`;
  }

  // ---------- Focused sidebar ----------
  function projectMark(path, side, color) {
    const S2 = window.KitSprites;
    return kit.sprite("project", path, color || S2.projectColor(path), side);
  }
  /** shell.rs:7887 header: 39px, px 12; project button h 28, 13px semibold, 20px icon tile; search + options. */
  function sidebarHeader(o) {
    o = o || {};
    const path = o.path || "C:/dev/" + (o.project || "monoptah");
    return `<div class="sh-sidehead"${src("shell.rs:7887")}${spec("h 39 · px 12")}><div style="flex:1;min-width:0;display:flex;align-items:center"><span class="sh-projbtn${S(o.st)}" role="button"${spec("h 28 · px 6 · 13px semibold")}><span class="pi">${projectMark(path, 10, o.color)}</span><span style="min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(o.project || "monoptah")}</span>${o.branch ? `<span style="font-weight:400;color:rgba(var(--ink),0.45);white-space:nowrap">${esc(o.branch)}</span>` : ""}<span class="chev">${kit.icon("chevron-down", 14)}</span></span></div>${o.search === false ? "" : chromeButton({ icon: "search", label: "Search", on: o.searchOn, src: "shell.rs:7975", spec: "" })}${chromeButton({ icon: "more-horizontal", label: "Sidebar options", on: o.optionsOn, src: "shell/sidebar_list.rs:654", spec: "" })}</div>`;
  }
  const NAV = { Today: "clock", New: "square-plus", Inbox: "inbox", Notes: "note", Automations: "zap", Contributors: "chart-square" };
  /** sidebar_list.rs:801 Focused nav row: h 32, px 8, gap 8, 14px medium, icon 16 at .35. */
  function navRow(label, o) {
    o = o || {};
    let tr = "";
    if (o.trailing === "dot") tr = `<span class="tr"><i class="sh-udot"></i></span>`;
    else if (o.trailing != null) tr = `<span class="tr${String(o.trailing).length > 2 ? " wide" : ""}">${esc(o.trailing)}</span>`;
    return `<div class="sh-navrow${S(o.st)}" role="button"${src("shell/sidebar_list.rs:801")}${spec(o.spec === false ? "" : "h 32 · px 8 · 14px medium · icon 16")}><span class="gl">${kit.icon(o.icon || NAV[label] || "clock", 16)}</span><span class="lbl">${esc(label)}</span>${tr}</div>`;
  }
  function sectionLabel(label, o) {
    o = o || {};
    const action = o.filter ? chromeButton({ icon: "filter", label: "Filter sessions", on: o.filterOn, src: "shell/sidebar_list.rs:1045", spec: "" }) : o.plus ? chromeButton({ icon: "plus", label: "New mono", size: 20, style: "margin-right:-3px", src: "monos/mod.rs:1622", spec: "" }) : "";
    return `<div class="sh-seclabel"${src("theme.rs:479")}${spec("h 28 · px 8 · 12px medium · ink .5")}><span class="lbl">${esc(label)}</span>${action}</div>`;
  }
  /**
   * sessionRow({title, provider, age, st, mark: idle|working|waiting|stale|done|attention, draft, compact (default true),
   *             nested, pinned, model, branch, folder, statusLabel, suffix})
   */
  function sessionRow(o) {
    const compact = o.compact !== false;
    const nested = !!o.nested;
    const side = nested || !compact ? 14 : 16;
    const hover = /hover/.test(o.st || "");
    let sfx;
    if (hover && o.archiveOnHover !== false) sfx = `<span class="sh-archive">${kit.icon("archive", 14)}</span>`;
    else if (o.suffix) sfx = o.suffix;
    else if (o.mark && o.mark !== "idle" && o.statusLabel) {
      const glyph = { working: null, waiting: ["clock", "var(--accent)"], stale: ["clock", "rgba(var(--ink),0.55)"], done: ["check", "var(--success)"], failed: ["circle-x", "var(--danger)"], attention: ["alert-circle", "var(--warning)"] }[o.mark];
      sfx = `<span class="sfx" style="color:${glyph ? glyph[1] : "var(--accent)"}">${glyph ? kit.icon(glyph[0], 14) : ""}${compact ? "" : esc(o.statusLabel)}</span>`;
    } else if (o.draft) sfx = `<span class="sfx">${kit.icon("circle-dashed-hi", 14)}${compact ? "" : "Draft"}</span>`;
    else sfx = `<span class="sfx">${esc(o.age || "")}</span>`;
    const mark = `<span class="mk">${sessionMark(o.provider, o.mark, side, o.phase)}</span>`;
    let body;
    if (compact) body = `<div class="body">${mark}<span class="ttl">${esc(o.title)}</span>${o.badges || ""}${sfx}</div>`;
    else
      body = `<div class="full-body"><div class="line">${o.pinned ? `<span style="color:rgba(var(--ink),0.45);display:flex">${kit.icon("pin", 12)}</span>` : ""}<span class="ttl">${esc(o.title)}</span>${sfx}</div><div class="line"><span class="meta">${kit.icon(o.branch ? "git-branch" : "folder", 12)}<span style="min-width:0;overflow:hidden;text-overflow:ellipsis">${esc(o.branch || o.folder || "monoptah")}</span></span><span class="model"><span style="min-width:0;overflow:hidden;text-overflow:ellipsis">${esc(o.model || "")}</span>${providerIcon(o.provider, 14)}</span></div></div>`;
    const h = compact ? (nested ? 28 : 32) : nested ? 56 : 60;
    return `<div class="sh-srow ${compact ? "compact" : "full"}${nested ? " nested" : ""}${S(o.st)}" role="button"${src("shell.rs:7008")}${spec(`h ${h} · px ${nested ? 7 : 9} · r 6 · ${compact ? (nested ? "13px" : "14px medium") : "13px semibold"}`)}>${body}${o.draft ? '<span class="draft"></span>' : ""}</div>`;
  }
  /** monos/mod.rs:1648 "New mono" row (no Monos yet) or a Mono row. */
  function monoRow(o) {
    if (!o || o.empty) return `<div class="sh-navrow${S(o && o.st)}" style="font-weight:400"${src("monos/mod.rs:1648")}${spec("h 32 · px 8 · 14px · ink .5")}><span style="display:flex">${kit.icon("plus", 16)}</span><span class="lbl">New mono</span></div>`;
    return `<div class="sh-navrow${S(o.st)}" style="font-weight:400;color:rgb(var(--ink))"${src("monos/mod.rs:1700")}${spec("h 32 · px 8")}><span style="display:flex">${kit.sprite("mono", o.mono || "ghost", o.color || "#e8b583", 16, "rest", o.status)}</span><span class="lbl">${esc(o.name)}</span>${o.unread ? '<span class="tr"><i class="sh-udot"></i></span>' : ""}</div>`;
  }
  /** shell.rs:8130 project_spaces: five equal spaces paged by chevrons, h 30. */
  function projectSpaces(o) {
    const items = (o.projects || ["C:/dev/monoptah"]).map((p, i) => `<span class="sh-space${i === (o.active || 0) ? " is-selected" : i === o.hover ? " is-hover" : ""}">${projectMark(p, 12)}</span>`).join("");
    return `<div class="sh-spaces"${src("shell.rs:8130")}${spec("h 30 · spaces h 20 · opacity .45")}>${chromeButton({ icon: "chevron-left", size: 20, disabled: true, spec: "" })}<div style="flex:1;min-width:0;display:flex;align-items:center;gap:4px">${items}</div>${chromeButton({ icon: "chevron-right", size: 20, disabled: (o.projects || []).length <= 5, spec: "" })}</div>`;
  }

  function focusedSidebar(o = {}) {
    const nav = o.nav || Object.keys(NAV).map((label) => ({ label }));
    const navHtml = nav.map(({ label, ...row }) => navRow(label, row)).join("");
    const monos = (o.monos || [{ empty: true }]).map(monoRow).join("");
    const sessions = (o.sessions || []).map(({ title, rows, filter, filterOn }) =>
      sectionLabel(title, { filter, filterOn }) + rows.map(sessionRow).join("")
    ).join("");
    return `<div class="sh-side sh-side-fill"${src("shell.rs:7832")}${spec("nav px 8 · gap 1 · h 32 per row")}>
      ${sidebarHeader(o.header)}
      <div class="sh-navlist">${navHtml}</div>
      <div class="sh-side-scroll">${sectionLabel("Monos")}${monos}<div class="sh-session-list">${sessions}</div></div>
      ${o.spaces === false ? "" : projectSpaces(o.spaces || {})}
    </div>`;
  }

  // ---------- Tree sidebar ----------
  function treeSearch(o) {
    o = o || {};
    return `<div class="sh-tsearch${S(o.st)}"${src("shell/sidebar_list.rs:900")}${spec("h 34 · r 6 · ink .04 · 14px medium")}><span class="gl" style="display:flex">${kit.icon("search", 16)}</span><span style="flex:1">Search</span><span class="k">${esc(o.shortcut || "Ctrl+K")}</span></div>`;
  }
  function treeNavStrip(o) {
    o = o || {};
    const items = ["Today", "New", "Inbox", "Notes", "Automations", "Contributors"].map((l) => chromeButton({ icon: NAV[l], label: l, size: 28, on: o.selected === l, st: o.hover === l ? "hover" : "", dot: (o.badges || []).includes(l), src: "shell/sidebar_list.rs:771", spec: "" })).join("");
    return `<div class="sh-tstrip"${src("shell/sidebar_list.rs:983")}${spec("buttons 28 · gap 4 · badge 6")}><div style="flex:1;display:flex;gap:4px">${items}</div>${o.pin ? chromeButton({ icon: "pin", label: "Keep sidebar open", size: 28, spec: "" }) : ""}${chromeButton({ icon: "more-horizontal", label: "Sidebar options", size: 28, spec: "" })}</div>`;
  }
  function treeHeading(name, actions) {
    return `<div class="sh-theading" style="padding-top:${actions === "monos" ? 0 : 12}px"${src("shell/project_tree/render.rs:1236")}${spec("min-h 26 · 10px semibold caps · ink .45")}><span class="t">${esc(name)}</span>${actions === "projects" ? chromeButton({ icon: "filter", spec: "" }) + chromeButton({ icon: "plus", spec: "" }) : actions === "monos" ? chromeButton({ icon: "plus", spec: "" }) : ""}</div>`;
  }
  function chevron(open, side) {
    return `<span class="sh-chev${open ? "" : " shut"}">${kit.icon("chevron-down", side)}</span>`;
  }
  /** counts_row render.rs:1320: needs-you / running / unread dots with counts. */
  function counts(c) {
    if (!c) return "";
    const parts = [[c.needsYou, "var(--warning)"], [c.running, "var(--running)"], [c.unread, "var(--unread)"]].filter(([n]) => n > 0);
    return parts.length ? `<span class="sh-counts">${parts.map(([n, col]) => `<span><i class="sh-tdot" style="background:${col}"></i><span class="sh-tcap" style="color:rgba(var(--ink),0.56)">${n}</span></span>`).join("")}</span>` : "";
  }
  /** render.rs:504 tree_project_row: h 30, px 6, gap 6, 13px medium .92, 22px avatar with a running ring. */
  function treeProject(o) {
    const hover = /hover/.test(o.st || "");
    const path = o.path || "C:/dev/" + o.name;
    return `<div class="sh-tproj${S(o.st)}" role="button"${src("shell/project_tree/render.rs:504")}${spec("h 30 · px 6 · gap 6 · 13px medium")}>${chevron(o.open !== false, 12)}<span class="av${o.counts && o.counts.running ? " running" : ""}">${projectMark(path, 16, o.color)}</span><span class="nm">${esc(o.name)}</span>${o.pinned && !hover ? `<span style="display:flex;color:rgba(var(--ink),0.35)">${kit.icon("pin", 12)}</span>` : ""}${counts(o.counts)}${hover ? chromeButton({ icon: "plus", label: "New session", spec: "" }) + chromeButton({ icon: "more-horizontal", label: "Project options", spec: "" }) : ""}</div>`;
  }
  /** render.rs:1279 tree_node (sections, folders, worktrees, Archived): h 25, px 5, gap 5, 12px .69. */
  function treeNode(o) {
    const caption = o.caption ? `<span class="sh-tcap" style="flex:none;color:rgba(var(--ink),0.35)">${esc(o.caption)}</span>` : "";
    const trail = (o.diff ? `<span class="sh-tcap" style="color:rgba(var(--ink),0.42)">${esc(o.diff)}</span>` : "") + (o.dot ? `<i class="sh-tdot" style="background:${o.dot}"></i>` : "") + (/hover/.test(o.st || "") && o.plus ? chromeButton({ icon: "plus", label: "New session", spec: "" }) : "");
    return `<div class="sh-tnode${S(o.st)}" style="${o.indent ? "margin-left:" + o.indent + "px" : ""}"${src(o.src || "shell/project_tree/render.rs:1279")}${spec("h 25 · px 5 · gap 5 · 12px · ink .69")}>${chevron(o.open, 10)}<span class="gl" style="display:flex">${kit.icon(o.icon || "git-branch", 12)}</span><span class="tt"><span style="min-width:0;overflow:hidden;text-overflow:ellipsis">${esc(o.title)}</span>${caption}</span>${trail}</div>`;
  }
  /** rails.rs:61 step: pl 20, py 2, a 1px rail at x 6 with a 9px branch (tool-branch) at y 8. */
  function railStep(last, inner, depth) {
    return `<div style="margin-left:${Math.max(0, (depth || 1) - 1) * 12}px"><div class="sh-step"${src("shell/rails.rs:61")}${spec("pl 20 · py 2 · rail x 6")}><span class="sh-rail${last ? " last" : ""}"><i></i><span class="br" style="width:9px;height:9px;display:block;color:var(--rail)">${kit.icon("tool-branch", 9)}</span></span>${inner}</div></div>`;
  }
  /**
   * treeSession({title, provider, st, activity: idle|running|waiting|needs|done|failed, unread, branch, ask, summary, children, last, depth, phase})
   * render.rs:955. Avatar: session_mark.rs provider_activity_icon on the 16×14 tile.
   */
  function treeSession(o) {
    const st = o.st || "";
    const active = /selected/.test(st), hover = /hover/.test(st);
    const plate = active ? "color-mix(in srgb, rgb(var(--ink)) 10%, var(--background-base))" : hover ? "color-mix(in srgb, rgb(var(--ink)) 5%, var(--background-base))" : "var(--background-base)";
    const a = o.activity || "idle";
    const unread = (a === "done" || a === "failed") && o.unread;
    const badge = a === "needs" ? { color: "var(--warning)" } : a === "waiting" ? { color: "var(--running)", hollow: true } : unread ? { color: "var(--unread)" } : null;
    const avatar = tile({ size: "sidebar", provider: o.provider, running: a === "running" ? (o.phase == null ? 0.35 : o.phase) : null, badge, edge: plate, spec: false, src: "session_mark.rs:168" });
    const ttlCls = a === "done" || a === "failed" ? (unread ? " unread" : " read") : "";
    let trailing = "";
    if (hover) trailing = `<span class="sh-archive" style="width:20px;height:20px">${kit.icon("archive", 14)}</span>`;
    else if (unread) trailing = `<i class="sh-tdot" style="background:var(--accent)"></i>`;
    else if (a === "needs") trailing = `<span class="sh-tcap" style="color:var(--warning)">Needs you</span>`;
    else if (a === "running") trailing = `<span class="sh-tcap" style="color:var(--accent)">${esc(o.label || "Working")}</span>`;
    else if (a === "waiting") trailing = `<span class="sh-tcap" style="color:var(--accent)">${esc(o.label || "Waiting")}</span>`;
    else if (o.reminder) trailing = `<span class="sh-tcap" style="color:var(--warning)">${esc(o.reminder)}</span>`;
    const kids = o.children ? `<span class="sh-kids sh-tsess-kids" style="display:flex;align-items:center;gap:1px;padding:0 4px;border-radius:6px;color:rgba(var(--ink),0.5)">${chevron(o.childrenOpen, 10)}<span class="sh-tcap" style="color:rgba(var(--ink),0.56)">${o.children}</span></span>` : "";
    const sub = a === "needs" ? o.ask || "Waiting for input" : unread ? o.summary : null;
    const row = `<div class="sh-tsess${S(st)}" role="button"${src("shell/project_tree/render.rs:955")}${spec("row h 26 · gap 5 · 12px · r 6")}><div class="row">${avatar}<span class="tt${ttlCls}">${esc(o.title)}</span><span style="flex:1"></span>${o.branch ? `<span class="sh-tcap" style="color:rgba(var(--ink),0.45)">${esc(o.branch)}</span>` : ""}${trailing}${kids}</div>${sub != null ? `<div class="sum${a === "needs" ? " ask" : ""}">${esc(sub)}</div>` : ""}</div>`;
    return railStep(!!o.last, row, o.depth);
  }
  function treeFooter() {
    return `<div class="sh-tfoot"${src("shell/project_tree/render.rs:111")}${spec("h 36 · pl 12")}>${chromeButton({ icon: "settings", label: "Settings", spec: "" })}</div>`;
  }
  function treeSidebar(o = {}) {
    return `<div class="sh-side sh-side-fill"${src("shell/project_tree/render.rs:18")}${spec("search inset 8 · tree rows inset 6 · footer h 36")}>
      <div class="sh-tree-search">${treeSearch(o.search)}${treeNavStrip(o.nav)}</div>
      <div class="sh-side-scroll sh-tree-list">
        ${treeHeading("Monos", "monos")}${(o.monos || []).map(monoRow).join("")}
        ${treeHeading("Projects", "projects")}${o.projects || ""}
      </div>
      ${treeFooter()}
    </div>`;
  }
  /** shell/session_preview.rs:11 in a 260px popover (shell.rs:8025). */
  function hoverCard(o) {
    const kv = (o.rows || [["Directory", "~/dev/monoptah"]]).map(([k, v]) => `<div class="kv"><span class="k">${esc(k)}</span><span class="v">${esc(v)}</span></div>`).join("");
    return `<div class="sh-pop" style="width:${o.width || 260}px"${src("shell/session_preview.rs:11")}${spec("w 260 · r 12 · px 12 · py 10")}><div class="in"><div class="sh-hcard"><div class="top"><span class="p">${providerIcon(o.provider, 14)}<span style="overflow:hidden;text-overflow:ellipsis">${esc(o.model || PROVIDER_LABEL[o.provider] || "")}</span></span><span style="max-width:65%;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;color:${o.labelColor || "rgba(var(--ink),0.55)"}">${esc(o.label || "")}</span></div><div class="ttl">${esc(o.title)}</div>${kv}</div></div></div>`;
  }

  // ---------- footer ----------
  /** usage_footer.rs:925 chip: provider 12, 32×4 bar (bar_color accounts/ui.rs:911), label. */
  function usageChip(o) {
    const pct = o.percent;
    const color = pct >= 90 ? "#f87171" : pct >= 80 ? "#fbbf24" : "rgba(var(--ink),0.45)"; // accounts/ui.rs:912-917
    const bar = pct != null ? `<span class="sh-ubar"><i style="width:${pct}%;background:${color}"></i></span>` : "";
    return `<span class="sh-uchip${S(o.st)}" role="button"${src("usage_footer.rs:925")}${spec("h 20 · gap 6 · 11px · bar 32×4")}>${providerIcon(o.provider || "codex", 12)}${bar}<span>${esc(o.label)}</span></span>`;
  }
  function usageRefresh(st) {
    return `<span class="sh-urefresh${S(st)}" role="button" aria-label="Refresh usage"${src("usage_footer.rs:975")}${spec("18 (boxy) / 20 (rounded) · icon 12")}>${kit.icon("refresh", 12)}</span>`;
  }
  /** shell/actions.rs:157 Actions split button. o: {name, icon, st: "hover"|"open", seg: "main"|"menu"} */
  function actionsSplit(o) {
    o = o || {};
    const open = o.st === "open";
    const frame = open ? " is-open" : o.st === "hover" ? " is-hover" : "";
    const main = `<span class="sh-seg${o.seg === "main" ? " is-hover" : ""}" style="padding:0 var(--sh-pad,4px)"><span class="gl" style="display:flex">${kit.icon(o.icon || "play", 12)}</span><span>${esc(o.name || "Actions")}</span></span>`;
    const menu = `<span class="sh-seg${o.seg === "menu" ? " is-hover" : ""}${open ? " is-open" : ""}" style="padding:0 3px"><span class="gl" style="display:flex">${kit.icon("chevron-down", 12)}</span></span>`;
    return `<span class="sh-split${frame}" role="group" aria-label="Actions"${src("shell/actions.rs:157")}${spec("h 20 · p 2 · gap 1 · r 6 (boxy) / 10")}>${main}${menu}</span>`;
  }
  function footerSep() {
    return `<i class="sh-fsep"${src("shell/terminal_dock.rs:1207")}${spec("1×12 · mx 3 · ink .12")}></i>`;
  }
  /** terminal_dock.rs:1076 Terminal footer button (theme.rs:684 footer_button). */
  function terminalButton(o) {
    o = o || {};
    if (o.running) return `<span class="sh-fbtn running${S(o.st)}" role="button"${src("shell/terminal_dock.rs:1124")}${spec("h 20 · mono 10px")}>${o.markHtml || spinner(0.3).replace('class="sh-spin"', 'class="sh-spin" style="transform:scale(0.83);transform-origin:left center"')}<span class="mono" style="font-family:var(--font-mono)">${esc(o.running)}</span></span>`;
    return `<span class="sh-fbtn${o.open ? " is-open" : ""}${S(o.st)}" role="button"${src("shell/terminal_dock.rs:1076")}${spec("h 20 · px 6 · gap 6 · 11px · icon 14")}>${kit.icon("terminal", 14)}<span>${esc(o.label || "Terminal")}</span></span>`;
  }
  /** resource_pressure.rs:682 "High usage" chip, AMBER rgb(0xfbbf24) resource_pressure.rs:16. */
  function pressureChip(o) {
    o = o || {};
    return `<span class="sh-fbtn pressure${o.open ? " is-open" : ""}${S(o.st)}" style="color:${o.open || o.st === "hover" ? "rgb(var(--ink))" : "rgba(var(--ink),0.55)"}${o.st === "hover" ? ";background:rgba(var(--ink),0.08)" : ""}"${src("resource_pressure.rs:682")}${spec("h 20 · px 6 · icon 14 amber")}><span style="display:flex;color:#fbbf24">${kit.icon("circle-alert", 14)}</span><span>High usage</span></span>`;
  }
  /** usage_footer/cloud_chip.rs:285 cloud chip: cloud 12 + "N running", warning tint when a workspace needs attention. */
  function cloudChip(o) {
    o = o || {};
    return `<span class="sh-fbtn${o.warn ? " warn" : ""}${S(o.st)}" style="${o.warn ? "" : "color:rgba(var(--ink),0.55)"}"${src("usage_footer/cloud_chip.rs:285")}${spec("footer_button · cloud 12")}>${kit.icon("cloud", 12)}<span>${esc(o.label || "1 running")}</span></span>`;
  }
  /**
   * footer({rounded, usage: {...}, refreshSt, actions: {...}|false, terminal: {...}, pressure, cloud})
   * Boxy: h 28, px 12, top rule ink .04 (layout.rs:520). Rounded: h 30 on the chrome wash (layout.rs:836).
   */
  function footer(o) {
    o = o || {};
    const usage = o.usage === false ? "" : `<span class="sh-usage">${usageChip(o.usage || { provider: "codex", percent: 10, label: "10% 6d 4h" })}${usageRefresh(o.refreshSt)}</span>`;
    const right = [];
    if (o.pressure) right.push(`<span style="margin-right:4px;display:flex">${pressureChip(o.pressure)}</span>`);
    const group = [];
    if (o.actions !== false) group.push(actionsSplit(o.actions));
    if (o.terminal !== false) {
      if (o.actions !== false) group.push(footerSep());
      group.push(terminalButton(o.terminal));
    }
    if (o.cloud) group.push(cloudChip(o.cloud));
    return `<div class="sh-footer${o.rounded ? " rounded" : ""}" style="${o.rounded ? "--sh-pad:6px" : "--sh-pad:4px"}${o.width ? ";width:" + o.width + "px" : ""}"${src(o.rounded ? "shell/layout.rs:836" : "shell/layout.rs:520")}${spec(o.rounded ? "h 30 · chrome wash" : "h 28 · px 12 · top rule .04")}>${usage || '<span style="flex:1"></span>'}${right.join("")}<span class="sh-fgroup">${group.join("")}</span></div>`;
  }

  // ---------- right panel ----------
  function paneHeader(inner, id) {
    return `<div class="sh-phead"${src("right_panel.rs:105")}${spec("h 36 · px 12 · gap 8 · 12px medium · rule .04")}>${inner}</div>`;
  }
  /** explorer.rs:1866 header: four header_icon buttons (h 24, flex 1, hover .05). */
  function explorerToolbar(hover) {
    const b = (icon, i) => `<span class="sh-xbtn${hover === i ? " is-hover" : ""}"${src("explorer.rs:1547")}>${kit.icon(icon, 14)}</span>`;
    return paneHeader(["file-add", "folder-add", "fold-vertical", "search"].map(b).join(""));
  }
  function explorerRoot(name, open) {
    return `<div class="sh-xroot"${src("explorer.rs:1966")}${spec("h 32 · pl 8 · 11px semibold caps")}><span style="width:16px;height:16px;display:flex;align-items:center;justify-content:center;color:rgba(var(--ink),0.5)">${kit.icon(open === false ? "chevron-right" : "chevron-down", 14)}</span><span class="n">${esc(name)}</span></div>`;
  }
  /** explorer.rs:1679 entry row: h 30, pl 8 + depth×12, gap 4, 13px; git colours AMBER_400/DIFF_ADD/DIFF_DEL (right_panel.rs:49-53). */
  const GIT = { modified: "#ffb900", added: "#6ee7b7", untracked: "#6ee7b7", deleted: "#fda4af" };
  function explorerRow(o) {
    const isDir = !!o.dir;
    const cv = isDir ? kit.icon(o.open ? "chevron-down" : "chevron-right", 14) : "";
    const color = o.git && !o.ignored ? `color:${GIT[o.git]}` : "";
    if (o.rename) return `<div class="sh-xrow rename" style="padding-left:${8 + (o.depth || 0) * 12}px;background:rgba(var(--ink),0.1)"${src("explorer.rs:1622")}${spec("rename · box h 20 · accent border")}><span class="cv">${cv}</span>${fileIcon(o.name, isDir, false, 16)}<span class="box">${esc(o.name)}<span style="display:inline-block;width:1px;height:14px;background:rgb(var(--ink));margin-left:1px"></span></span></div>`;
    return `<div class="sh-xrow${S(o.st)}${o.focus ? " is-focus" : ""}${o.cut ? " is-cut" : ""}" style="padding-left:${8 + (o.depth || 0) * 12}px"${src("explorer.rs:1679")}${spec(o.spec === false ? "" : "h 30 · pl 8+12/level · gap 4 · 13px")}><span class="cv">${cv}</span>${fileIcon(o.name, isDir, o.open, 16)}<span class="nm${o.ignored ? " ignored" : ""}" style="${color}">${esc(o.name)}</span></div>`;
  }
  function historyHeader(branch) {
    const act = (icon) => `<span class="sh-ha">${kit.icon(icon, 14)}</span>`;
    return paneHeader(`<span style="flex:1;min-width:0;display:flex;align-items:center;gap:6px"><span style="display:flex;color:rgba(var(--ink),0.45)">${kit.icon("git-branch-hi", 14)}</span><span>${esc(branch)}</span></span><span style="display:flex;gap:2px">${act("search")}${act("refresh")}</span>`);
  }
  /** history.rs:528 ref_pill. color: a lane colour (history.rs:766 soft()) or none for a neutral pill. */
  function refPill(name, o) {
    o = o || {};
    return `<span class="sh-ref${o.color ? " colored" : ""}" style="${o.color ? "background:" + o.color : ""}"${src("history.rs:528")}${spec("h 14 · px 6 · 10px · max 104")}>${o.local ? kit.icon("git-branch-2", 10) : ""}<span>${esc(name)}</span></span>`;
  }
  /**
   * historyRow({subject, author, date, sha, head, st, ref, lane: {color, first, last}})
   * history.rs:390: h 44, pl 4, pr 12; graph canvas 24 wide; text 12/16 and 10/14 (sha mono .3).
   */
  function historyRow(o) {
    const lane = o.lane || {};
    const color = lane.color || "#56a3f0";
    const cy = 22, r = o.head ? 5 : 4;
    const plate = /selected/.test(o.st || "") ? "color-mix(in srgb, rgb(var(--ink)) 10%, #171717)" : /hover/.test(o.st || "") ? "color-mix(in srgb, rgb(var(--ink)) 5%, #171717)" : "#171717";
    const line = `<line x1="12" x2="12" y1="${lane.first ? cy : 0}" y2="${lane.last ? cy : 44}" stroke="${color}" stroke-opacity="0.8" stroke-width="2"/>`;
    const dot = o.head ? `<circle cx="12" cy="${cy}" r="${r}" fill="${plate}" stroke="${color}" stroke-width="2"/>` : `<circle cx="12" cy="${cy}" r="${r + 1}" fill="${plate}"/><circle cx="12" cy="${cy}" r="${r}" fill="${color}"/>`;
    return `<div class="sh-hrow${S(o.st)}"${src("history.rs:390")}${spec("h 44 · pl 4 · pr 12 · 12px / 10px")}><svg width="24" height="44">${line}${dot}</svg><div class="tx"><div class="l1"><span class="sj${o.head ? " head" : ""}">${esc(o.subject)}</span>${o.ref ? refPill(o.ref.name, o.ref) : ""}</div><div class="l2"><span class="au">${esc(o.author || "Yu")}</span><span style="flex:none">${esc(o.date || "")}</span><span class="sha">${esc(o.sha || "")}</span></div></div></div>`;
  }
  function changesHeader(branch) {
    return paneHeader(`<span style="flex:1;min-width:0;display:flex;align-items:center;gap:6px;font-weight:400;color:rgb(var(--ink))"><span style="display:flex;color:rgba(var(--ink),0.5)">${kit.icon("git-branch-hi", 12)}</span><span>${esc(branch)}</span></span><span class="sh-ha">${kit.icon("more-horizontal", 14)}</span>`);
  }
  function commitBox(o) {
    o = o || {};
    return `<div class="sh-commit"${src("changes.rs:1205")}${spec("p 8 · field ink .1 r 6 · button h 28")}><div class="msg${o.message ? " typed" : ""}">${esc(o.message || "Message (Ctrl+↩ to commit)")}<span class="gen${o.canGenerate === false ? " off" : ""}">${kit.icon("wand", 12)}</span></div><div class="btns"><span class="go${o.canCommit ? " on" : ""}${o.st === "hover" ? " is-hover" : ""}">${kit.icon("check-2", 14)}<span>${o.amend ? "Amend Commit" : "Commit"}</span></span><span class="opt">${kit.icon("chevron-down-2", 14)}</span></div></div>`;
  }
  function changesSection(o) {
    const mode = o.tree ? "list-bullet" : "folder-tree";
    const actions = o.staged ? [mode, "file-diff", "minus-sign"] : [mode, "file-diff", "undo", "plus"];
    const acts = actions.map((i) => `<span class="sh-ia">${kit.icon(i, 14)}</span>`).join("");
    return `<div class="sh-csec"${src("changes.rs:1583")}${spec("h 28 · 10px semibold caps · count 8px on accent .8")}>${kit.icon(o.open === false ? "chevron-right" : "chevron-down", 14).replace("<kit-icon", '<kit-icon style="color:rgba(var(--ink),0.5)"')}<span class="t">${esc(o.title || "Changes")}</span><span class="n">${o.count}</span>${o.actions !== false ? `<span class="acts">${acts}</span>` : ""}</div>`;
  }
  /** changes.rs:1815 file row: h 28, pl 8, gap 4; status letter mono 11 semibold (status_color changes.rs:183). */
  const STATUS = { untracked: ["U", "#00bcff"], added: ["A", "#6ee7b7"], deleted: ["D", "#fda4af"], modified: ["M", "#ffb900"] }; // SKY_400, DIFF_ADD, DIFF_DEL, AMBER_400
  function changeRow(o) {
    const [letter, color] = STATUS[o.status || "modified"];
    const hover = /hover|selected/.test(o.st || "");
    const acts = hover ? `<span class="hv">${o.staged ? "" : `<span class="sh-ia">${kit.icon("undo", 14)}</span>`}<span class="sh-ia">${kit.icon(o.staged ? "minus-sign" : "plus", 14)}</span></span>` : "";
    return `<div class="sh-crow${S(o.st)}"${src("changes.rs:1815")}${spec("h 28 · 13px medium + 11px path · status mono 11")}><span class="op">${fileIcon(o.name, false, false, 16)}<span class="nmw"><span class="nm">${esc(o.name)}</span>${o.dir ? `<span class="dir">${esc(o.dir)}</span>` : ""}</span></span>${acts}<span class="st" style="color:${color}">${letter}</span></div>`;
  }
  /** Terminal tab strip, shared by the bottom dock and the right-hand pane. */
  function terminalDock(o) {
    o = o || {};
    const tabs = (o.tabs || ["monoptah"]).map((t, i) => {
      const active = i === (o.active || 0);
      const hover = i === o.hover;
      const state = active ? " is-selected" : hover ? " is-hover" : "";
      return `<span class="sh-ttab${state}">${tile({ face: "neutral", mark: kit.icon("prompt", 14), spec: false })}<span class="text">${esc(t)}</span>${active || hover ? `<span class="x">${kit.icon("close", 12)}</span>` : ""}</span>`;
    }).join("");
    const spacer = '<span style="flex:1"></span>';
    const controls = o.panel
      ? newTab(o.newSt) + spacer
      : spacer + chromeButton({ icon: "plus", spec: "" }) + chromeButton({ icon: "panel-bottom", spec: "" }) + chromeButton({ icon: "chevron-down", spec: "" });
    return `<div class="sh-tdock"${src("shell/terminal_dock.rs:805")}${spec("strip h 36 · tab plate 224×27")}>` +
      `<div class="strip">${tabs}${controls}</div><div class="scr">${esc(o.prompt || "PS C:\\dev\\monoptah>")}<span class="caret"></span>${o.lines ? "\n" + esc(o.lines) : ""}</div></div>`;
  }

  // ---------- window frame ----------
  /**
   * frame({layout: "focused"|"tree", style: "boxy"|"rounded", platform: "windows"|"macos"|"linux", w, h,
   *        sidebar: html|false, sidebarWidth (260), main: html, right: html|false, rightWidth (328), tabs: {...},
   *        corner: {...}, footer: {...}|false, maximized})
   * Boxy: shell/layout.rs:373 classic_body (navigation floats over the sidebar; the tab strip heads the
   * main column above a rule; the corner holds the window's top right). Rounded: layout.rs:239 layout_body
   * (a 40px title row and the sidebar on the chrome wash, the main pane an inset card, r 10).
   */
  function frame(o) {
    const boxy = o.style !== "rounded";
    const tree = o.layout === "tree";
    const sw = o.sidebar === false ? 0 : o.sidebarWidth || 260;
    const rw = o.right === false ? 0 : o.rightWidth || 328;
    const nav = navigation({ platform: o.platform, width: sw || (o.platform === "macos" ? 78 : 10) + 72, sidebar: sw > 0, back: o.back !== false, forward: o.forward, toggleSt: o.toggleSt });
    const strip = tabStrip(o.tabs || {});
    const ctrls = o.platform === "macos" ? "" : `<span style="position:absolute;top:0;right:0;z-index:3">${windowControls({ platform: o.platform, maximized: o.maximized, st: o.controlsSt })}</span>`;
    const footerHtml = o.footer === false ? "" : footer({ ...(o.footer || {}), rounded: !boxy });
    const right = rw ? `<div class="sh-rpanel" style="width:${rw}px"${src("shell.rs:5627")}${spec(`right panel w ${rw}`)}>${boxy ? '<div style="height:40px;flex:none"></div>' : ""}${o.right || ""}</div>` : "";
    const cornerOpts = { boxy, open: !!rw, controls: o.platform !== "macos", ...(o.corner || {}) };
    const winCls = `sh-win ${boxy ? "boxy" : "rounded"}${tree ? " tree" : ""}${o.platform === "macos" ? " mac" : ""} kit-window`;
    const size = `width:${o.w}px;height:${o.h}px`;
    if (boxy) {
      const cornerHtml = corner({ ...cornerOpts, width: rw || undefined });
      return `<div class="${winCls}" style="${size}"${src("shell/layout.rs:373")}${spec(`${o.w}×${o.h} · boxy · ${tree ? "tree" : "focused"}`)}><div class="sh-body">${sw ? `<div class="sh-sideframe" style="width:${sw}px"${spec(`sidebar w ${sw}${tree ? "" : " · rule .04"}`)}><div style="height:40px;flex:none"></div>${o.sidebar}</div>` : ""}<div class="sh-main"><div class="sh-titlebar boxy" style="${sw ? "" : `padding-left:${(o.platform === "macos" ? 78 : 10) + 72}px`}"${src("shell.rs:5823")}${spec("h 40 · rule .04")}>${strip}${rw ? "" : `<span style="width:${o.platform === "macos" ? 150 : 256}px;flex:none"></span>`}</div><div style="flex:1;min-height:0;display:flex;flex-direction:column">${o.main || ""}</div>${footerHtml}</div>${right}<div style="position:absolute;top:0;left:0;z-index:3">${nav}</div><div style="position:absolute;top:0;right:0;height:40px;z-index:3">${cornerHtml}</div>${ctrls}</div></div>`;
    }
    const gutter = tree ? 6 : sw ? 0 : 6;
    const cornerHtml = corner({ ...cornerOpts, width: rw ? rw + 7 : undefined });
    return `<div class="${winCls}" style="${size}"${src("shell/layout.rs:239")}${spec(`${o.w}×${o.h} · rounded · ${tree ? "tree" : "focused"}`)}><div class="sh-top sh-titlebar"${src("shell/layout.rs:293")}${spec("h 40 · chrome wash")}>${nav}${strip}${cornerHtml}${ctrls}</div><div class="sh-body">${sw ? `<div class="sh-sideframe" style="width:${sw}px"${spec(`sidebar w ${sw} · chrome wash`)}>${o.sidebar}</div>` : ""}<div class="sh-main" style="padding:0 6px 0 ${gutter}px"${src("shell/layout.rs:320")}${spec("pr 6 · pl gutter " + gutter)}><i class="sh-gutter" style="right:0;width:6px"></i>${gutter ? `<i class="sh-gutter" style="left:0;width:${gutter}px"></i>` : ""}<div class="sh-cardwrap"><div class="sh-card"${src("shell/layout.rs:272")}${spec(`card r 10${tree ? "" : " · border .08"} · inset pane`)}><div style="flex:1;min-width:0;display:flex;flex-direction:column">${o.main || ""}</div>${right}</div></div>${footerHtml}</div></div></div>`;
  }

  kit.c.shell = {
    mask, fileIcon, fileIconName, providerIcon, PROVIDER_LABEL,
    tile, tileStack, spinner, sessionMark,
    chromeButton, keycap, tooltip, scrollbar, contextRing, windowControls,
    titleTab, newTab, pinnedDeck, cornerTab, diffStat, panelToggle, corner, navigation, tabStrip,
    projectMark, sidebarHeader, navRow, sectionLabel, sessionRow, monoRow, projectSpaces, focusedSidebar,
    treeSearch, treeNavStrip, treeHeading, treeProject, treeNode, railStep, treeSession, treeFooter, treeSidebar, hoverCard, chevron, counts,
    usageChip, usageRefresh, actionsSplit, footerSep, terminalButton, pressureChip, cloudChip, footer,
    paneHeader, explorerToolbar, explorerRoot, explorerRow, historyHeader, refPill, historyRow, changesHeader, commitBox, changesSection, changeRow, terminalDock,
    frame,
  };
})();
