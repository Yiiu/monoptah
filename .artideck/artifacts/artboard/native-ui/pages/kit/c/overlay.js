/*
 * kit/c/overlay.js: render helpers for the overlay family. Load after ../kit/kit.js and link
 * ../kit/c/overlay.css. Every helper returns an HTML string; roots carry data-src (and data-spec
 * where useful) so the Redlines and Sources parameters work. Paths are relative to
 * crates/monocode-gpui/src.
 *
 *   const O = kit.c.overlay;
 *   O.menu({ style: "explorer", items: [{ label: "Pin", state: "active" }, "sep", ...] })
 *   O.presets.titleTab({ hover: "delete" })      concrete menus as the app builds them
 *   O.modelList({ tab: "codex", rows: [...] })   the model flyout
 *   O.searchPanel({...}), O.searchPage({...}), O.quickOpen({...})
 *   O.card({...}), O.btn("danger", "Delete"), O.opt("check", true, false, "Label", ["note"])
 *   O.severity("error", "message"), O.harness({...}), O.reminders({...}), O.tooltip("Copy response")
 *   O.st.*   settings widgets (toggle, segmented, slider, select, group, row, nav, ...)
 *   O.input({...})   the text an Input draws (placeholder, value, caret, secret, selection)
 *
 * Menu item shape: "sep" | { head: "Text" } | { note: "Text" } | { search: "Placeholder", value, focused }
 *   | { label, desc, detail, shortcut, icon, iconColor, image, value, valueImage, badge, disabled,
 *       danger, checked, toggle (true/false = switch row), sub (opens a submenu or flyout),
 *       state: "active" (keyboard highlight) | "hover" | "open" }
 */
(function () {
  "use strict";
  const kit = window.kit;
  kit.c = kit.c || {};
  const esc = kit.esc;
  const I = (name, size, attrs) => kit.icon(name, size, attrs);
  const ink = (a) => `rgba(var(--ink), ${a})`;
  const attr = (o) =>
    Object.entries(o || {})
      .filter(([, v]) => v !== undefined && v !== null && v !== false)
      .map(([k, v]) => ` ${k}="${esc(v)}"`)
      .join("");
  const meta = (src, spec) => attr({ "data-src": src, "data-spec": spec });
  // Text that may carry <b> highlights: escape everything else.
  const rich = (t) => esc(t).replace(/&lt;(\/?)b&gt;/g, "<$1b>");

  // ---------- provider logos (theme.rs:551 provider_icon) ----------
  const PROVIDERS = {
    claude: ["claude.svg", 1], cursor: ["cursor.svg", 1], grok: ["grok.svg", 1], opencode: ["opencode.svg", 1],
    antigravity: ["antigravity.svg", 1], pi: ["pi.svg", 1], omp: ["omp.svg", 1], fx: ["fx.svg", 1],
    hermes: ["hermes.svg", 0.72], devin: ["devin.svg", 0.88], codex: ["codex.svg", 1],
  };
  function provider(id, side) {
    const [path, scale] = PROVIDERS[id] || PROVIDERS.codex;
    return `<span style="width:${side}px;height:${side}px;flex-shrink:0;display:inline-flex;align-items:center;justify-content:center;color:rgb(var(--ink))">${I(path, Math.round(side * scale))}</span>`;
  }

  // ---------- file-type icons (file_icons.rs:19, Material set from assets/material-icons.json) ----------
  const FILE_NAMES = { "readme.md": "readme", "skill.md": "skill", "package.json": "nodejs", "package-lock.json": "nodejs", "cargo.lock": "lock" };
  const FILE_EXTS = { md: "markdown", rs: "rust", yml: "yaml", yaml: "yaml", ts: "typescript", tsx: "react_ts", js: "javascript", mjs: "javascript", py: "python", toml: "toml", css: "css", json: "json", html: "html", png: "image", lock: "lock" };
  const ICON_DIR = new URL("c/overlay-icons/", kit.KIT_URL).href;
  function fileIcon(name, side) {
    const key = String(name).toLowerCase();
    const n = FILE_NAMES[key] || FILE_EXTS[key.split(".").pop()] || "file";
    return `<img src="${ICON_DIR}${n}.svg" alt="" width="${side}" height="${side}" style="flex-shrink:0;display:block">`;
  }

  // ---------- inputs (input.rs) ----------
  // An Input paints text, placeholder (content at its alpha) and a 1.5px caret; the caller frames it.
  function input(o) {
    o = o || {};
    const size = o.size || 14, lh = o.lh || (o.multi ? 22 : 20);
    const caret = o.focused ? `<i class="ov-caret"></i>` : "";
    let body;
    if (o.value) {
      const value = o.secret ? "*".repeat([...o.value].length) : o.value;
      let v = esc(value);
      if (o.sel) v = esc(value.slice(0, o.sel[0])) + `<span class="sel">${esc(value.slice(o.sel[0], o.sel[1]))}</span>` + esc(value.slice(o.sel[1]));
      body = `<span class="val"${o.mono ? ` style="font-family:var(--font-mono)"` : ""}>${v}</span>${caret}`;
    } else {
      body = `${caret}<span class="ph">${esc(o.placeholder || "")}</span>`;
    }
    const style = `font-size:${size}px;line-height:${lh}px;--lh:${lh}px;--ph-a:${o.phA == null ? 0.4 : o.phA};${o.h ? `height:${o.h}px;` : ""}${o.readOnly ? "color:" + ink(0.6) + ";" : ""}`;
    return `<span class="ov-input${o.multi ? " multi" : ""}" style="${style}"${meta(o.src || "input.rs:227", o.spec)}>${body}</span>`;
  }

  // ---------- popover (popover.rs:450) ----------
  function pop(inner, o) {
    o = o || {};
    const fit = !o.w && (o.max || o.min);
    const style = [
      o.w ? `width:${o.w}px` : "",
      fit && o.max ? `max-width:${o.max}px` : "",
      fit && o.min ? `min-width:${o.min}px` : "",
      o.h ? `height:${o.h}px` : "",
      o.maxH ? `max-height:${o.maxH}px` : "",
      o.style || "",
    ].filter(Boolean).join(";");
    const cls = ["ov-pop", "ov", fit ? "fit" : "", o.modal ? "modal" : "", o.cls || ""].filter(Boolean).join(" ");
    return `<div class="${cls}" style="${style}"${meta(o.src || "popover.rs:450", o.spec || `r ${o.modal ? 16 : 12} · 10% rule · ${o.modal ? "pane 55%" : "content 2%"} + blur 24`)}><div class="ov-pop-in" style="padding:${o.pad == null ? 0 : o.pad}px">${inner}</div></div>`;
  }

  // ---------- menu (popover.rs:1352 row, :1698 render) ----------
  const PAD = { group: 8, composer: 6 };
  const HIGHLIGHTS = new Set(["explorer", "access", "settings", "filter", "recent"]);
  function row(style, it, o) {
    o = o || {};
    const rich = style === "composer" || style === "access";
    const dim = it.disabled && (rich || style === "git");
    const state = it.state;
    const filled = !it.disabled && ((HIGHLIGHTS.has(style) && (state === "active" || state === "open")) || (style === "access" && it.checked) || (style === "switcher" && state === "open"));
    const hover = !it.disabled && !filled && (state === "hover" || state === "active" || state === "open");
    const danger = it.danger;
    const highlighted = filled;
    let color = "";
    if (it.disabled && !dim) color = ink(0.3);
    else if (danger) color = `rgba(255, 162, 162, ${highlighted ? 1 : 0.9})`; // RED_300 popover.rs:1061
    const iconSize = ["group", "access", "git", "filter"].includes(style) ? 14 : 16;
    const iconInk = it.iconColor || (style === "group" || style === "switcher" ? ink(0.55) : style === "access" ? ink(0.7) : "currentColor");
    const two = !!it.desc;
    const cls = ["ov-row", style, two ? "two" : "", o.tall ? "tall" : "", filled ? "is-filled" : "", hover ? "is-hover" : "", danger ? "danger" : "", dim ? "dim" : ""].filter(Boolean).join(" ");
    const leadIcon = it.icon ? I(it.icon, iconSize, { class: "lead", style: `color:${iconInk}` }) : "";
    const img = it.image ? provider(it.image, iconSize) : "";
    const title = `<div class="ov-title">${esc(it.label)}</div>`;
    const titleBox = it.badge ? `<div class="ov-titlebox">${title}<span class="ov-badge-v">${esc(it.badge)}</span></div>` : title;
    const text = `<div class="ov-text">${titleBox}${it.desc ? `<div class="ov-hint">${esc(it.desc)}</div>` : ""}${it.detail ? `<div class="ov-detail">${esc(it.detail)}</div>` : ""}</div>`;
    let value = "";
    if (it.value) {
      value = style === "settings"
        ? `<span class="ov-val settings${it.valueImage ? " img" : ""}">${it.valueImage ? provider(it.valueImage, 14) : ""}<span>${esc(it.value)}</span></span>`
        : `<span class="ov-val">${esc(it.value)}</span>`;
    }
    let trail = "";
    if (it.sub) {
      const a = style === "switcher" ? 0.4 : style === "settings" ? 0.45 : 0.5;
      trail = I("chevron-right", 14, { style: `color:${ink(a)}` });
    } else if (it.toggle !== undefined) {
      trail = `<span class="ov-mswitch${it.toggle ? " on" : ""}"></span>`;
    } else if (it.checked && style === "recent") {
      trail = I("check", 14, { style: `color:${ink(0.55)}` });
    } else if (it.checked && style !== "access") {
      trail = I(o.inSub || style === "explorer" ? "check" : "check-2", 14, { class: "ov-trail", style: `color:${it.iconColor || "currentColor"}` });
    } else if (it.shortcut) {
      trail = `<span class="ov-short">${esc(it.shortcut)}</span>`;
    }
    return `<div class="${cls}"${color ? ` style="color:${color}"` : ""}>${leadIcon}${img}${text}${value}${trail}</div>`;
  }
  function items(style, list, o) {
    return list
      .map((it) => {
        if (it === "sep") return `<div class="ov-msep ${style === "switcher" || style === "git" ? style : ""}"></div>`;
        if (it.head) return `<div class="ov-mhead">${esc(it.head)}</div>`;
        if (it.note) return `<div class="ov-mnote">${esc(it.note)}</div>`;
        if (it.search !== undefined)
          return `<div class="ov-msearch"${meta("popover.rs:1018", "h 44 · search 14")}>${I("search", 14, { style: `color:${ink(0.45)}` })}${input({ placeholder: it.search, value: it.value, focused: it.focused, size: 13, phA: 0.35 })}</div>`;
        return row(style, it, o);
      })
      .join("");
  }
  // menu({ style, items, width, sub: true (rows of a submenu are Explorer), parent }).
  function menu(o) {
    const style = o.style || "explorer";
    const width = o.width || 228;
    const custom = o.items.some((it) => it && it.search !== undefined);
    const fixed = custom || style === "filter" || o.fixed;
    const rowStyle = o.sub ? "explorer" : style;
    const pad = o.sub ? 4 : o.pad != null ? o.pad : PAD[style] || 4;
    const inner = `<div class="ov-menu" role="menu">${items(rowStyle, o.items, { inSub: !!o.sub, tall: o.sub && o.parent === "settings" })}</div>`;
    const sizing = o.sub
      ? o.width ? { w: o.width } : { max: 228, min: 160 }
      : fixed ? { w: width } : { max: width, min: Math.min(160, width) };
    return pop(inner, { ...sizing, pad, maxH: style === "filter" ? 480 : o.maxH, src: o.src || "popover.rs:1352", spec: o.spec || `${style} · pad ${pad}${fixed ? ` · w ${width}` : ` · fit ≤ ${o.sub ? 228 : width}`}` });
  }

  // ---------- concrete menus, as the app builds them ----------
  // conversation.rs:127 composer icon tints: Tailwind 300s at 80% / 65%.
  const YELLOW = "rgba(255, 223, 32, 0.8)", SKY = "rgba(116, 212, 255, 0.8)", FUCHSIA = "rgba(244, 168, 255, 0.65)";
  const state = (o, key) => (o && o.hover === key ? "hover" : o && o.active === key ? "active" : o && o.open === key ? "open" : undefined);
  const presets = {
    // conversation.rs:3405 ComposerMenu::Add (Composer style, max 250)
    composerAdd(o) {
      return menu({ style: "composer", width: 250, src: "conversation.rs:3405", items: [
        { head: "Add to message" },
        { label: "Upload file", icon: "file-add", desc: "Attach files or images", state: state(o, "upload") },
        { label: "Plan mode", icon: "ai-idea", iconColor: YELLOW, desc: "Review a plan before building", checked: o && o.plan, state: state(o, "plan") },
        { label: "Operator", icon: "cursor-magic", iconColor: SKY, desc: "Give this thread access to Monoptah", disabled: o && o.remote, state: state(o, "operator") },
        { label: "Orchestrator", icon: "share", iconColor: FUCHSIA, badge: "v1", desc: "Plan and coordinate agent work", disabled: o && o.remote, state: state(o, "orchestrator") },
        { label: "Draft", icon: "circle-dashed-hi", desc: "Save this message without starting the agent", disabled: o && o.busy, state: state(o, "draft") },
      ] });
    },
    // conversation/mono.rs:536 access options (Access style, 288)
    access(o) {
      o = o || {};
      const checked = o.checked || "supervised";
      const L = [
        ["read-only", "Read-only", "square-lock", ink(0.6), "Inspect without changing files."],
        ["own", "Agent's own settings", "settings", "var(--perm-own)", "Pass no permission setting. The agent uses its own configuration."],
        ["supervised", "Supervised", "hand", "var(--perm-ask)", "Ask before commands and file changes."],
        ["accept-edits", "Auto-accept edits", "pencil-line", "var(--perm-accept-edits)", "Auto-approve edits, ask before other actions."],
        ["auto", "Auto", "shield-check", "var(--perm-auto)", "An AI reviewer can approve or deny actions."],
        ["full", "Full access", "shield-off", "var(--perm-full)", "Allow commands, edits, and supported MCP confirmations in non-plan turns without prompts."],
      ];
      const list = L.map(([id, label, icon, color, desc]) => ({ label, icon, iconColor: color, desc, checked: id === checked, state: o.active === id ? "active" : o.hover === id ? "hover" : undefined }));
      if (o.busy) list.push({ note: "Changes apply to the next turn." });
      return menu({ style: "access", width: 288, src: "conversation/mono.rs:536", items: list });
    },
    // conversation.rs:3347 ComposerMenu::Workspace (Settings style, 240) + cloud_target.rs:600
    workspace(o) {
      return menu({ style: "settings", width: 240, src: "conversation.rs:3347", items: [
        { head: "Workspace" },
        { label: "Current checkout", icon: "folder", checked: true, state: state(o, "current") || "active" },
        { label: "New worktree", icon: "folder-tree", state: state(o, "new") },
        "sep",
        { label: "Existing worktrees", icon: "folder-tree", sub: true, state: state(o, "existing") },
        "sep",
        { head: "Run on cloud" },
        { label: "Codespace", icon: "cloud-upload", desc: "Billed to your GitHub account", state: state(o, "codespace") },
        { label: "Docker Sandbox", icon: "cloud-upload", desc: "Paid compute in your Docker account · Set up first", state: state(o, "docker") },
        { label: "Existing instance…", icon: "plus", state: state(o, "existing-instance") },
        "sep",
        { label: "Cloud settings for this project…", icon: "sliders", state: state(o, "cloud") },
      ] });
    },
    // shell/project_rail sessions: the sidebar session context menu (Explorer style)
    session(o) {
      return menu({ style: "explorer", width: 228, src: "shell.rs MenuTarget::Session", items: [
        { label: "Pin", state: state(o, "pin") || (o && o.hover ? undefined : "active") },
        { label: "Rename", shortcut: "F2", state: state(o, "rename") },
        { label: "Copy session ID", sub: true, state: state(o, "copy") },
        { label: "Link GitHub issue or PR…", state: state(o, "link") },
        { label: "Continue in cloud…", state: state(o, "cloud") },
        { label: "Remind me", sub: true, state: state(o, "remind") },
        "sep",
        { label: "New folder", state: state(o, "folder") },
        "sep",
        { label: "Archive", state: state(o, "archive") },
        { label: "Delete", danger: true, shortcut: "⌫", state: state(o, "delete") },
      ] });
    },
    remindSubmenu(o) {
      return menu({ sub: true, style: "explorer", src: "shell/notifications.rs reminders", items: [
        { label: "In 1 hour", shortcut: "12:23", state: state(o, "1h") },
        { label: "In 3 hours", shortcut: "14:23", state: state(o, "3h") },
        { label: "Tonight", shortcut: "20:00", state: state(o, "tonight") },
        { label: "Tomorrow", shortcut: "Fri 9:00", state: state(o, "tomorrow") },
        { label: "Next week", shortcut: "Mon 9:00", state: state(o, "week") },
      ] });
    },
    // title tab context menu (Explorer style)
    titleTab(o) {
      return menu({ style: "explorer", width: 228, src: "shell/title_tabs.rs", items: [
        { label: "Pin Tab", state: state(o, "pin") || (o && o.hover ? undefined : "active") },
        "sep",
        { label: "Close Tab", shortcut: "Ctrl+W", state: state(o, "close") },
        "sep",
        { label: "Close Other Tabs", state: state(o, "others") },
        { label: "Close Tabs to the Right", state: state(o, "right") },
        { label: "Close Tabs to the Left", state: state(o, "left") },
        { label: "Close All Tabs", shortcut: "Ctrl+Shift+W", state: state(o, "all") },
        "sep",
        { label: "Archive", state: state(o, "archive") },
        { label: "Delete", danger: true, state: state(o, "delete") },
      ] });
    },
    // explorer.rs file context menu (Explorer style)
    explorerFile(o) {
      return menu({ style: "explorer", width: 228, src: "explorer.rs context menu", items: [
        { label: "New File", state: state(o, "new-file") || (o && o.hover ? undefined : "active") },
        { label: "New Folder", state: state(o, "new-folder") },
        "sep",
        { label: "Cut", shortcut: "Ctrl+X", state: state(o, "cut") },
        { label: "Copy", shortcut: "Ctrl+C", state: state(o, "copy") },
        { label: "Paste", shortcut: "Ctrl+V", state: state(o, "paste") },
        { label: "Duplicate", state: state(o, "duplicate") },
        "sep",
        { label: "Copy Path", shortcut: "Ctrl+Shift+C", state: state(o, "path") },
        { label: "Copy Relative Path", state: state(o, "rel") },
        "sep",
        { label: "Rename", shortcut: "F2", state: state(o, "rename") },
        { label: "Delete", danger: true, shortcut: "⌫", state: state(o, "delete") },
        "sep",
        { label: "Reveal in File Explorer", state: state(o, "reveal") },
      ] });
    },
    // shell/session_filters.rs (Filter style, 228)
    sessionFilter(o) {
      return menu({ style: "filter", width: 228, src: "shell/session_filters.rs:9", items: [
        { label: "Archived", state: state(o, "archived") || (o && o.hover ? undefined : "active") },
        { head: "Status" },
        { label: "Working" }, { label: "Needs approval" }, { label: "Done" },
        { head: "Time" },
        { label: "All time", checked: true }, { label: "Today" }, { label: "Last 7 days" }, { label: "Last 30 days" },
        { head: "Provider" },
        { label: "Claude Code", image: "claude", checked: true },
        { label: "Codex", image: "codex", checked: true },
      ] });
    },
    // shell/sidebar_list.rs:585 sidebar options (Filter style, 184, switch rows)
    sidebarOptions(o) {
      const on = (o && o.off) || [];
      const r = (id, label, icon) => ({ label, icon, toggle: !on.includes(id), state: state(o, id) });
      return menu({ style: "filter", width: 184, src: "shell/sidebar_list.rs:585", items: [
        { ...r("search", "Search", "search"), state: state(o, "search") || (o && o.hover ? undefined : "active") },
        r("today", "Today", "clock"), r("notes", "Notes", "note"), r("automations", "Automations", "zap"), r("inbox", "Inbox", "inbox"),
        r("contributors", "Contributors", "chart-square"), r("monos", "Monos", "ghost"), r("activity", "Activity", "response-activity"),
        "sep",
        r("compact", "Compact view", "list-bullet"),
      ] });
    },
    // shell.rs:6524 project header menu (Switcher style, 240)
    project(o) {
      return menu({ style: "switcher", width: 240, src: "shell.rs:6524", items: [
        { label: "Switch worktree", icon: "folder-tree", value: "main", sub: true, state: state(o, "worktree") },
        "sep",
        { label: "Switch project", icon: "folder", sub: true, state: state(o, "project") },
        { label: "Project settings", icon: "sliders", sub: true, state: state(o, "settings") },
        { label: "Open folder on a machine…", icon: "globe", state: state(o, "remote") },
        { label: "New session in Codespace…", icon: "cloud-upload", state: state(o, "codespace") },
        { label: "Settings", icon: "settings", shortcut: "Ctrl+,", state: state(o, "app-settings") },
      ] });
    },
    // footer Actions split button menu (shell/actions.rs)
    footerActions(o) {
      return menu({ style: "explorer", width: 228, src: "shell/actions.rs", items: [{ label: "Add action", icon: "plus", state: state(o, "add") || "active" }] });
    },
  };

  // ---------- model picker (conversation.rs:3474 Model menu, pickers.rs ModelList) ----------
  function modelMenu(o) {
    o = o || {};
    return menu({ style: "settings", width: 250, src: "conversation.rs:3474", items: [
      { label: "Reasoning", value: o.effort || "Low", sub: true, state: o.open === "reasoning" ? "active" : undefined },
      { label: "Service Tier", value: o.tier || "Standard", sub: true, state: o.open === "tier" ? "active" : undefined },
      { label: "Model", valueImage: o.provider || "codex", value: o.model || "GPT-6.2-Sol", sub: true, state: o.open === "model" ? "active" : undefined },
    ] });
  }
  function choiceSubmenu(values, checked, o) {
    return menu({ sub: true, parent: "settings", style: "explorer", src: "popover.rs:1758 submenu", items: values.map((v) => ({ label: v, checked: v === checked, state: o && o.hover === v ? "active" : undefined })) });
  }
  const TABS = ["favorites", "claude", "codex", "omp"];
  function modelList(o) {
    o = o || {};
    const tab = o.tab || "codex";
    const tabs = (o.tabs || TABS)
      .map((t) => {
        const on = t === tab, hov = o.hoverTab === t;
        const glyph = t === "favorites" ? I(on ? "star-filled" : "star", 16, { style: `color:${on || hov ? "rgb(var(--ink))" : ink(0.45)}` }) : provider(t, 16);
        return `<div class="ov-ml-tab${on ? " on" : hov ? " hover" : ""}" role="tab">${glyph}</div>`;
      })
      .join("");
    const rows = (o.rows || [])
      .map((r) => {
        const cls = r.off ? " off" : r.on ? " on" : r.hover ? " hover" : "";
        const showStar = r.starred || r.hover || r.on && o.starOnActive;
        const star = `<span class="cell" style="opacity:${showStar ? 1 : 0}">${I(r.starred ? "star-filled" : "star", 14, { style: `color:${ink(r.starred ? 0.6 : 0.35)}` })}</span>`;
        const check = r.current ? `<span class="cell">${I("check-2", 14, { style: `color:${ink(0.55)}` })}</span>` : "";
        return `<div class="ov-ml-row${cls}"><span class="name" style="padding-left:10px">${rich(r.name)}</span>${star}${check}</div>`;
      })
      .join("");
    const empty = o.empty ? `<div class="ov-ml-note">${esc(o.empty)}</div>` : "";
    const loading = o.loading ? `<div class="ov-ml-note load">Loading models…</div>` : "";
    const error = o.error ? `<div class="ov-ml-note load">${esc(o.error)}<div style="padding:8px 0 0">Retry</div></div>` : "";
    const search = input({ placeholder: "Search models", value: o.query, focused: o.focused !== false, size: 13, phA: 0.4 });
    return `<div class="ov-ml"${meta("pickers.rs:947", "rail 44 · rows 32 r8")}>
      <div class="ov-ml-rail" role="tablist">${tabs}</div>
      <div class="ov-ml-main"><div class="ov-ml-search">${I("search", 14, { style: `color:${ink(0.5)}` })}${search}</div>
      <div class="ov-ml-list">${empty}${rows}${loading}${error}</div></div></div>`;
  }
  function modelFlyout(o) {
    return pop(modelList(o), { w: 310, h: 442, pad: 0, src: "conversation.rs:3497 Flyout", spec: "flyout 310 × 442" });
  }
  // pickers.rs:1204 render_quick (Quick Composer)
  function quickModels(o) {
    o = o || {};
    const tab = o.tab || "codex";
    const tabs = TABS.map((t) => `<div class="ov-qm-tab${t === tab ? " on" : ""}">${t === "favorites" ? I(t === tab ? "star-filled" : "star", 16) : provider(t, 16)}</div>`).join("");
    const rows = (o.rows || []).map((r) => `<div class="ov-qm-row${r.on ? " on" : ""}"><div class="opt">${tab === "favorites" ? provider(r.provider || "codex", 14) : ""}<span class="ov-trunc">${esc(r.name)}</span>${r.current ? `<span style="margin-left:auto;color:var(--accent);display:flex">${I("check-2", 14)}</span>` : ""}</div><div class="star">${I(r.starred ? "star-filled" : "star", 14)}</div></div>`).join("");
    return `<div class="ov" style="display:flex;flex-direction:column"${meta("pickers.rs:1204", "tabs 44 · search 40 · list 240")}><div class="ov-qm-tabs">${tabs}</div><div class="ov-qm-search">${I("search", 14, { style: `color:${ink(0.4)}` })}${input({ placeholder: "Search models…", value: o.query, focused: o.focused, size: 13 })}</div><div class="ov-qm-list">${rows || `<div style="padding:8px;font-size:12px;color:${ink(0.45)}">${esc(o.empty || "No models")}</div>`}</div></div>`;
  }
  // conversation.rs:3525 recent models (Recent style, 250)
  function recentModels(o) {
    o = o || {};
    return menu({ style: "recent", width: 250, src: "conversation.rs:3525", items: (o.rows || []).map((r, i) => ({ label: r.name, desc: r.harness, image: r.provider, checked: r.current, state: i === (o.active ?? 0) ? "active" : undefined })) });
  }

  // ---------- git picker (git_picker.rs) ----------
  function gitPicker(o) {
    o = o || {};
    const rows = (o.rows || []).map((r) => `<div class="ov-git-row${r.on ? " on" : ""}">${I(r.icon || "git-branch", 14, { style: `color:${ink(0.5)}` })}<div style="flex:1;min-width:0;display:flex;flex-direction:column"><div class="l">${esc(r.label)}</div>${r.detail ? `<div class="d">${esc(r.detail)}</div>` : ""}</div>${r.current ? I("check-2", 14) : ""}</div>`).join("");
    const inner = `<div class="ov-git-search">${I("search", 14, { style: `color:${ink(0.4)}` })}${input({ placeholder: o.placeholder || "Search branches…", value: o.query, focused: o.focused !== false, size: 13, phA: 0.35 })}</div><div class="ov-git-list">${rows}</div>${o.footer !== false ? `<div class="ov-git-foot">${esc(o.footer || "Type a new name to create a branch")}</div>` : ""}`;
    return pop(inner, { w: o.w || 300, pad: 0, src: "git_picker.rs:620", spec: "search 36 · rows ≥32 r6" });
  }

  // ---------- keycap (search.rs:516) ----------
  const key = (t) => `<span class="ov-key"${meta("search.rs:516", "min 18 · h 18 · r 5")}>${esc(t)}</span>`;

  // ---------- search panel (search.rs:1030, shell/search.rs:20) ----------
  const SCOPES = [["all", "All", "sparkles"], ["conversations", "Conversations", "message-square"], ["files", "Files", "file"], ["projects", "Projects", "folder"]];
  function hitMark(h, side, panel) {
    if (h.kind === "conv") return provider(h.provider || "codex", 14);
    if (h.kind === "msg") return I("message-square", 14, { style: `color:${ink(panel ? 0.6 : 0.55)}` });
    if (h.kind === "proj") return I("folder", 14, { style: `color:${ink(0.6)}` });
    return fileIcon(h.file || h.title.replace(/<\/?b>/g, ""), side);
  }
  function searchPanel(o) {
    o = o || {};
    const scope = o.scope || "all";
    const scopes = SCOPES.map(([id, label, glyph]) => `<div class="ov-sp-scope${id === scope ? " on" : o.hoverScope === id ? " hover" : ""}">${I(glyph, 12)}${label}</div>`).join("");
    let list = o.truncated ? `<div class="ov-sp-trunc">Showing the first matches</div>` : "";
    (o.sections || []).forEach((s, si) => {
      list += `<div class="ov-sp-sec${si === 0 ? " first" : ""}">${esc(s.title)}</div>`;
      list += s.rows.map((h) => `<div class="ov-sp-row${h.active ? " on" : ""}"${h.active ? meta("search.rs:667", "h 38 · r 8 · rail 2.5×18") : ""}>${h.active ? `<span class="rail"></span>` : ""}<span class="box">${hitMark(h, 15, true)}</span><span class="t">${rich(h.title)}</span><span class="m">${esc(h.meta || "")}</span>${h.active ? key("↵") : ""}</div>`).join("");
    });
    if (o.emptyMsg) list += `<div class="ov-sp-empty"><div class="tile">${I("search", 18)}</div><div class="msg">${esc(o.emptyMsg)}</div></div>`;
    const field = input({ placeholder: "Search conversations, files, projects…", value: o.query, focused: o.focused !== false, size: 17, lh: 24, phA: 0.38 });
    const spin = o.loading ? `<span class="ov-spin" style="display:flex;color:${ink(0.5)}">${I("loader", 14)}</span>` : "";
    const count = o.count ? `<span>${o.count} result${o.count === 1 ? "" : "s"}</span>` : "";
    const inner = `<div class="ov" style="display:flex;flex-direction:column">
      <div class="ov-sp-head"${meta("search.rs:1084", "h 56 · px 18")}>${I("search", 18, { style: `color:${ink(0.45)}` })}${field}${spin}${key("esc")}</div>
      <div class="ov-sp-scopes"${meta("search.rs:1104", "pills h 26 · gap 4")}>${scopes}</div>
      <div class="ov-sp-list">${list}</div>
      <div class="ov-sp-foot"${meta("search.rs:1206", "h 36")}><span class="ov-sp-hint">${key("↑")}${key("↓")}<span>Navigate</span></span><span class="ov-sp-hint">${key("↵")}<span>Open</span></span><span class="ov-sp-hint">${key("⇥")}<span>Switch scope</span></span><span style="flex:1"></span>${count}</div></div>`;
    return pop(inner, { w: o.w || 680, pad: 0, modal: true, src: "shell/search.rs:20", spec: "w 680 · modal surface · top 14%" });
  }
  // search.rs:412 empty_state: a 27×19 grid of 3px dots fading out from the centre.
  function dotArt() {
    let dots = "";
    for (let r = 0; r < 19; r++)
      for (let c = 0; c < 27; c++) {
        const x = (c - 13) * 10, y = (r - 9) * 10;
        const rad = Math.sqrt((x / 144) ** 2 + (y / 96) ** 2);
        const a = 0.14 * Math.min(1, Math.max(0, (0.76 - rad) / 0.58));
        if (a > 0) dots += `<rect x="${144 + x - 1.5}" y="${96 + y - 1.5}" width="3" height="3" rx="1.5" fill="rgba(var(--ink), ${a.toFixed(3)})"/>`;
      }
    return `<svg width="288" height="192" style="position:absolute;inset:0">${dots.replace(/rgba\(var\(--ink\), ([\d.]+)\)/g, "currentColor\" fill-opacity=\"$1")}</svg>`;
  }
  function searchPage(o) {
    o = o || {};
    const scope = o.scope || "all";
    const scopes = SCOPES.map(([id, label]) => `<span class="ov-pg-scope${id === scope ? " on" : o.hoverScope === id ? " hover" : ""}">${label}</span>`).join("");
    let body;
    if (!o.query) {
      body = `<div class="ov-pg-empty"${meta("search.rs:412", "art 288×192 · tile 56 r16")}><div class="col"><div class="art" style="color:rgb(var(--ink))">${dotArt()}<div class="tile">${I("search", 24)}</div></div><div class="msg">Find files, conversations, messages, and projects.</div></div></div>`;
    } else {
      const rows = (o.rows || []).map((h) => `<div class="ov-pg-row${h.active ? " on" : ""}"><span class="mk">${hitMark(h, 16)}</span><span class="t">${rich(h.title)}</span><span class="m">${esc(h.meta || "")}</span></div>`).join("");
      body = `<div class="ov-pg-list"${meta("search.rs:960", "rows 32 · p 6")}>${o.truncated ? `<div class="ov-pg-trunc">Results limited to the first matches</div>` : ""}${rows}${o.noResults ? `<div style="padding:6px 8px;font-size:12px;color:${ink(0.5)}">No results</div>` : ""}</div>`;
    }
    const spin = o.loading ? `<span style="display:flex;color:${ink(0.5)}">${I("loader", 14)}</span>` : "";
    return `<div class="ov-pg ov" style="height:100%"${meta("search.rs:789")}>
      <div class="ov-pg-head"${meta("search.rs:880", "h 40")}>${I("search", 14, { style: `color:${ink(0.5)}` })}${input({ placeholder: "Search", value: o.query, focused: o.focused !== false, size: 14 })}${spin}</div>
      <div class="ov-pg-scopes"${meta("search.rs:912", "h 36")}>${scopes}</div>${body}</div>`;
  }
  // quick_open.rs:181 inside a 560px modal popover (shell/quick_open.rs:88)
  function quickOpen(o) {
    o = o || {};
    const rows = (o.rows || []).map((r, i) => `<div class="ov-qo-row${i === (o.active ?? 0) ? " on" : o.hover === i ? " hover" : ""}">${r.command ? I("sparkles", 16) : fileIcon(r.label, 18)}<div class="tx"><div class="ov-trunc">${esc(r.label)}</div><div class="d">${esc(r.detail)}</div></div></div>`).join("");
    const empty = !rows ? `<div class="ov-qo-empty">${esc(o.empty || "No results")}</div>` : "";
    const inner = `<div class="ov" style="display:flex;flex-direction:column"><div class="ov-qo-head">${I("search", 16, { style: `color:${ink(0.5)}` })}${input({ placeholder: "Search files by name…  (> for commands)", value: o.query, focused: o.focused !== false, size: 14 })}</div><div class="ov-qo-list">${rows}${empty}</div><div class="ov-qo-foot">↑↓ navigate    ↵ open    Esc close    &gt; commands</div></div>`;
    return pop(inner, { w: o.w || 560, pad: 0, modal: true, src: "shell/quick_open.rs:88", spec: "w 560 · modal surface · top 16%" });
  }

  // ---------- modal (modal.rs) ----------
  const btn = (kind, label, st) => `<span class="ov-btn ${kind}${st ? " " + st : ""}"${meta("modal.rs:174", "h 32 · px 14 · r 9 · 13px")}>${esc(label)}</span>`;
  function opt(kind, on, disabled, label, notes) {
    return `<div class="ov-opt${disabled ? " disabled" : ""}"${meta("modal.rs:244", "mark 14 · 12/17")}><span class="ov-mark ${kind}${on ? " on" : ""}">${kind === "check" && on ? I("check", 10) : ""}</span><div class="lab">${esc(label)}${(notes || []).map((n) => `<div class="note">${esc(n)}</div>`).join("")}</div></div>`;
  }
  function card(o) {
    o = o || {};
    return `<div class="ov-card ov" style="${o.w ? `width:${o.w}px` : ""}"${meta("modal.rs:135", "w 360 · r 16 · p 20")}><div class="ov-card-body"><div class="ov-m-title">${esc(o.title)}</div>${o.body ? `<div class="ov-m-body" style="margin-top:6px">${esc(o.body)}</div>` : ""}${o.extra || ""}<div class="ov-m-actions">${(o.actions || []).join("")}</div></div></div>`;
  }
  // Resting drawer frame. The caller supplies the contents and handles its own scrolling.
  function drawer(content, width) {
    return `<div class="ov-drawer-layer"><div class="ov-scrim"></div>
      <div class="ov-card ov-drawer ov" style="--ov-drawer-width:${width}px"${meta("drawer.rs:207", "inset 8 · r 16 · viewport − 32 max")}>
        <div class="ov-drawer-inner">${content}</div></div></div>`;
  }
  // shell/project_removal.rs:631 the delete dialog: a modal-surface popover, w 400, p 16, gap 16.
  function deleteDialog(o) {
    o = o || {};
    const n = o.count || 1;
    const title = n === 1 ? "Delete session?" : `Delete ${n} sessions?`;
    const summary = n === 1 ? `“${o.title || "Fix Windows checkpoint tests"}” will be permanently deleted.` : `${n} sessions will be permanently deleted.`;
    const extra = (o.options || []).join("");
    const inner = `<div class="ov" style="padding:16px;display:flex;flex-direction:column;gap:16px"><div style="font-size:14px;font-weight:600">${esc(title)}</div><div style="font-size:12px">${esc(summary)}</div>${extra}<div style="display:flex;align-items:center;justify-content:flex-end;gap:8px">${btn("ghost", "Cancel", o.hover === "cancel" ? "hover" : "")}${btn("danger", n === 1 ? "Delete session" : `Delete ${n} sessions`, o.hover === "delete" ? "hover" : "")}</div></div>`;
    return pop(inner, { w: 400, pad: 0, modal: true, src: "shell/project_removal.rs:631", spec: "w 400 · p 16 · gap 16 · modal surface" });
  }

  // ---------- notifications ----------
  const chromeBtn = (glyph, st, size) => `<span class="ov-chrome-btn${st ? " " + st : ""}">${I(glyph, size || 14)}</span>`;
  // notifications/errors.rs:20 (rose #f43f5e / amber #f59e0b hardcoded)
  function severity(kind, message, o) {
    const err = kind !== "warning";
    const c = err ? "244, 63, 94" : "245, 158, 11";
    return `<div class="ov-glass toast ov" style="border-color:rgba(${c}, 0.3);background:rgba(${c}, 0.1);${o && o.w ? `width:${o.w}px` : "width:360px"}"${meta("notifications/errors.rs:20", "toast frame · rose/amber 30% rule · 10% tint")}><div class="ov-sev"><div class="h">${I(err ? "circle-alert" : "triangle-alert", 16, { style: `color:rgb(${c})` })}<span class="ti">${err ? "Error" : "Warning"}</span>${chromeBtn("close", o && o.hoverClose ? "hover" : "")}</div><div class="msg">${esc(message)}</div></div></div>`;
  }
  // notifications/harness_updates.rs:164
  function harness(o) {
    o = o || {};
    const ups = o.updates || [];
    const pending = ups.filter((u) => !u.state || u.state === "failed").length;
    const rows = ups.map((u) => {
      let right;
      if (u.state === "updated") right = `<span class="ok">✓ Updated to ${esc(u.latest)}</span>`;
      else right = `<span class="ver">${esc(u.installed)} → ${esc(u.latest)}</span><span class="ov-mini-btn fill${u.hover ? " hover" : ""}" style="${u.state === "updating" ? "opacity:.6" : ""}">${u.state === "updating" ? I("loader", 12) : ""}${u.state === "updating" ? "Updating" : u.state === "failed" ? "Retry" : "Update"}</span>`;
      return `<div class="ov-hu-row"><div class="ln">${provider(u.provider, 16)}<span class="nm">${esc(u.name)}</span>${right}</div>${u.state === "failed" ? `<div class="err">${esc(u.error || "npm exited with code 1")}</div>` : ""}</div>`;
    }).join("");
    const busy = ups.some((u) => u.state === "updating");
    const updated = ups.some((u) => u.state === "updated");
    return `<div class="ov-glass ov"${meta("notifications/harness_updates.rs:164", "glass frame 340")}><div style="position:relative"><div class="ov-hu-head"><span class="ti">${ups.length === 1 ? "Harness update available" : "Harness updates available"}</span>${pending > 1 ? `<span class="ov-mini-btn quiet">Update all</span>` : ""}<span class="ov-chrome-btn" style="color:${ink(busy ? 0.16 : 0.4)}">${I("x", 12)}</span></div>${rows}<div class="ov-hu-foot">${updated ? "Model picker refreshed with the new version’s models." : "New models often need the latest version."}</div></div></div>`;
  }
  // notifications/reminders.rs:123
  function reminders(o) {
    o = o || {};
    const list = o.rows || [];
    return `<div class="ov-rem ov" style="width:320px"${meta("notifications/reminders.rs:242", "w 320 · r 12 · 15% rule")}><div class="ov-rem-head">${I("clock", 14, { style: "color:#ffb900" })}<span class="ti">Due reminders</span><span class="n">${list.length || ""}</span></div>${list.map((r) => `<div class="ov-rem-row"><div class="ti">${esc(r.title)}</div><div class="sub">${esc(r.project)} · ${esc(r.time)}</div><div class="acts"><span class="b fill">Open session</span><span class="b snooze">Snooze</span><span style="flex:1"></span><span class="b dismiss">Dismiss</span></div></div>`).join("")}</div>`;
  }
  // notifications/layout_notice.rs:38
  function layoutNotice() {
    return `<div class="ov-glass ov"${meta("notifications/layout_notice.rs:38", "glass frame 340 · p 12")}><div style="position:relative;padding:12px"><div style="font-size:13px;font-weight:600">Try the Focused layout</div><div style="margin-top:4px;font-size:12px;line-height:19.5px;color:${ink(0.6)}">A project switcher, workspace tabs and a right panel. Switch back to Classic anytime in Settings → Appearance → Layout.</div><div style="margin-top:12px;display:flex;justify-content:flex-end;gap:8px"><span style="border-radius:6px;padding:6px 10px;font-size:12px;color:${ink(0.6)}">Not now</span><span style="border-radius:6px;padding:6px 10px;font-size:12px;font-weight:500;background:${ink(0.1)}">Try it</span></div></div></div>`;
  }
  // notifications/app_update.rs:59 (in the sidebar footer)
  function installedUpdate(o) {
    o = o || {};
    return `<div class="ov-upd ov"${meta("notifications/app_update.rs:59", "r 8 · content 12%")}><div class="open${o.hover ? " hover" : ""}"><span style="margin-top:2px;width:18px;height:18px;flex-shrink:0;display:flex;align-items:center;justify-content:center">${I("monocode.png", 16)}</span><div style="flex:1;min-width:0"><div style="font-size:12px;font-weight:500">Updated to ${esc(o.version || "0.61.0")}</div><div style="margin-top:2px;font-size:11px;color:${ink(0.5)}">What's new</div></div></div><span class="x${o.hoverX ? " hover" : ""}">${I("x", 14)}</span></div>`;
  }
  // settings/widgets.rs:1348
  function settingsToast(o) {
    o = o || {};
    return `<div class="ov-glass toast ov" style="width:380px"${meta("settings/widgets.rs:1348", "w 380 · toast frame")}><div style="position:relative;display:flex;align-items:flex-start;gap:10px;padding:10px 12px;font-size:12px;line-height:16px">${I(o.icon || "check-circle", 16, { style: "color:var(--accent)" })}<div style="flex:1;min-width:0">${esc(o.text || "Codex reset to its defaults.")}</div>${o.action ? `<span class="st-btn" style="margin:-4px 0">${esc(o.action)}</span>` : ""}</div></div>`;
  }
  // shell/quit_gate.rs:170
  function quitNotice() {
    return `<div class="ov-glass ov" style="width:auto;display:inline-block"${meta("shell/quit_gate.rs:170", "glass frame · px 20 · py 12")}><div style="position:relative;padding:12px 20px;font-size:13px;font-weight:500">Hold Ctrl+Q to Quit</div></div>`;
  }
  // transcript.rs:2768 response tooltip: a popover with padding 8
  function tooltip(text, detail, o) {
    return pop(`<div class="ov-tip-text"><span>${esc(text)}</span>${detail ? `<span class="d">${esc(detail)}</span>` : ""}</div>`, { max: (o && o.max) || 240, pad: 8, src: "transcript.rs:2768", spec: "popover · pad 8 · 12/16" });
  }
  const tooltipPlain = (text) => `<span class="ov-tip-plain ov"${meta("shell/project_rail.rs:308", "px 8 · py 4 · r 6 · 15% rule")}>${esc(text)}</span>`;
  // notifications/app_update.rs:250 What's new dialog
  function whatsNew(o) {
    o = o || {};
    return `<div class="ov-glass ov" style="width:512px;height:${o.h || 420}px;display:flex;flex-direction:column"${meta("notifications/app_update.rs:286", "w 512 · r 12")}><div style="position:relative;padding:16px 20px;border-bottom:1px solid ${ink(0.1)};display:flex;align-items:flex-start;gap:12px"><div style="flex:1"><div style="font-size:16px;font-weight:600">What's new</div><div style="margin-top:4px;font-size:12px;color:${ink(0.6)}">Monoptah ${esc(o.version || "0.61.0")} · Dec 3, 2026</div></div><span class="ov-chrome-btn" style="color:rgb(var(--ink))">${I("x", 14)}</span></div><div style="position:relative;padding:16px 20px;font-size:14px;line-height:22px">${o.body || ""}</div></div>`;
  }

  // ================================================================
  // settings (settings/widgets.rs, settings/mod.rs)
  // ================================================================
  const S = {};
  S.pageHeader = (t, d) => `<div class="st-page-head"${meta("settings/widgets.rs:29", "20/25 · desc 13/21 max 576")}><div class="t">${esc(t)}</div><div class="d">${esc(d)}</div></div>`;
  S.group = (o) => `<div class="st-group${o.first ? "" : " pt"}"${meta("settings/widgets.rs:215")}><div class="st-group-head"><div class="tx"><div class="t">${o.titleHtml || esc(o.title)}</div>${o.desc ? `<div class="d">${esc(o.desc)}</div>` : ""}</div>${o.action ? `<div class="act">${o.action}</div>` : ""}</div><div class="st-card${o.flash ? " flash" : ""}"${meta("settings/widgets.rs:258", "r 12 · 10% rule · content 3%")}>${(o.rows || []).join("")}</div></div>`;
  S.row = (label, desc, controls, o) => `<div class="st-row${o && o.stacked ? " stacked" : ""}${o && o.flash ? " flash" : ""}"${meta("settings/widgets.rs:279", "px 16 · py 14 · gap 24")}><div class="lbl"><div class="t">${esc(label)}</div>${desc ? `<div class="d">${esc(desc)}</div>` : ""}</div><div class="ctl">${[].concat(controls || []).join("")}</div></div>`;
  S.note = (t) => `<div class="st-note"${meta("settings/widgets.rs:53")}>${esc(t)}</div>`;
  S.toggle = (on, disabled) => `<span class="st-toggle${on ? " on" : ""}${disabled ? " disabled" : ""}" role="switch" aria-checked="${!!on}"${meta("settings/widgets.rs:404", "36 × 20 · knob 16")}></span>`;
  S.segmented = (opts, value, o) => `<span class="st-seg" role="radiogroup"${meta("settings/widgets.rs:464", "p 2 · gap 2 · r 6 · items r 5 px 10 py 4")}>${opts.map((x) => { const [v, l, g] = Array.isArray(x) ? x : [x, x]; return `<span class="${v === value ? "on" : o && o.hover === v ? "hover" : ""}">${g ? I(g, 12) : ""}${esc(l)}</span>`; }).join("")}</span>`;
  S.slider = (fraction, display, o) => {
    const f = Math.max(0, Math.min(1, fraction));
    return `<span class="st-slider${o && o.disabled ? " disabled" : ""}"${meta("settings/widgets.rs:533", "w 224 · track 4 · thumb 12 · value 40")}><span class="trk"><span class="th" style="left:calc(${f * 100}% + ${-6 + 12 * (0.5 - f)}px)${o && o.hover ? `;box-shadow:0 0 0 4px ${ink(0.1)}` : ""}"></span></span><span class="v">${esc(display)}</span></span>`;
  };
  S.select = (value, o) => {
    o = o || {};
    return `<span class="st-select${o.open ? " open" : ""}" style="display:block;${o.w ? `width:${o.w}px;max-width:none` : ""}"${meta("settings/widgets.rs:623", "py 4 · px 8 · r 6 · 10% rule · content 5%")}><span class="trg${o.hover ? " hover" : ""}"><span class="v">${o.icon ? `<span class="st-ico">${o.icon}</span>` : ""}<span>${esc(value)}</span></span>${I(o.updown ? "chevrons-up-down" : "chevron-down-hi", 14)}</span></span>`;
  };
  S.selectList = (options, value, o) => {
    o = o || {};
    const rows = options.map((x, i) => { const [v, l, icon] = Array.isArray(x) ? x : [x, x]; return `<div class="st-opt${i === o.active || v === value ? " on" : o.hover === i ? " hover" : ""}">${icon ? `<span class="st-ico">${icon}</span>` : ""}<span class="l">${esc(l)}</span>${v === value ? I("check-hi", 14) : ""}</div>`; }).join("");
    const filter = o.filter ? `<div class="st-opt-filter">${I("search-01", 14, { style: `color:${ink(0.45)}` })}${input({ placeholder: "Search", value: o.query, focused: true, size: 12, lh: 16, phA: .35 })}</div>` : "";
    return pop(`<div class="st-opt-panel">${filter}<div class="st-opt-list">${rows || `<div class="st-opt-none">No matches</div>`}</div></div>`, { w: 280, maxH: 320, pad: 4, src: "settings/widgets.rs:829", spec: "w 280 · max-h 320 · pad 4" });
  };
  S.swatch = (surface, panel, solid, accent) => `<span class="st-swatch" style="background:${surface}"${meta("settings/pages/appearance.rs:50")}><i style="background:${panel};border-color:${solid}"></i><b style="background:${accent}"></b></span>`;
  S.accents = (sel) => {
    const cols = ["rgb(var(--ink))", "#4da3f5", "#8b5cf6", "#ec4899", "#ef4444", "#f59e0b", "#10b981"];
    return `<span class="st-accents"${meta("settings/pages/appearance.rs:360", "dots 20 (14 inner) · gap 4")}>${cols.map((c, i) => `<span class="st-dot${i === (sel || 0) ? " on" : ""}"><i style="background:${c}"></i></span>`).join("")}<span class="st-dot${sel === 7 ? " on" : ""}"><i style="background:linear-gradient(135deg,#ff4d4d,#4d6bff)"></i></span></span>`;
  };
  S.btn = (label, o) => { o = o || {}; return `<span class="st-btn${o.primary ? " primary" : ""}${o.danger ? " danger" : ""}${o.hover ? " hover" : ""}${o.disabled ? " disabled" : ""}"${meta(o.primary ? "settings/widgets.rs:187" : "settings/widgets.rs:65", "px 10 · py 4 · r 6 · 12/16")}>${o.icon ? I(o.icon, o.iconSize || 14) : ""}${esc(label)}</span>`; };
  S.checkbox = (on, disabled) => `<span class="st-check${on ? " on" : ""}${disabled ? " disabled" : ""}"${meta("settings/widgets.rs:92", "14 · r 4")}>${on ? I("check", 10) : ""}</span>`;
  S.iconAction = (glyph, o) => { o = o || {}; const side = o.side || 24; return `<span class="st-iact${side === 20 ? " s20" : ""}${o.hover ? " hover" : ""}${o.disabled ? " disabled" : ""}" style="width:${side}px;height:${side}px;--a:${o.alpha || 0.5}"${meta("settings/widgets.rs:152", `${side} · r ${side === 20 ? 4 : 6}`)}>${I(glyph, o.iconSide || 14)}</span>`; };
  S.badge = (text, color, glyph) => `<span class="st-badge" style="color:${color};background:color-mix(in srgb, ${color} 13%, transparent)"${meta("settings/widgets.rs:971", "h 18 · px 6 · r 4 · 11 medium · tint 13%")}>${glyph ? I(glyph, 12) : ""}${esc(text)}</span>`;
  S.chip = (t) => `<span class="st-chip"${meta("settings/widgets.rs:996", "mono 11/16 · r 4 · content 8%")}>${esc(t)}</span>`;
  S.tile = (glyph, color, side) => `<span class="st-tile" style="width:${side}px;height:${side}px;background:color-mix(in srgb, ${color} 13%, transparent);color:${color}"${meta("settings/widgets.rs:1010", `${side} · r 5 · tint 13%`)}>${I(glyph, Math.round(side * 0.6))}</span>`;
  S.field = (label, hint, body) => `<div class="st-field"${meta("settings/widgets.rs:1024", "label col 136 · gap 16 · py 12")}><div class="lc"><div class="t">${esc(label)}</div>${hint ? `<div class="h">${esc(hint)}</div>` : ""}</div><div class="bd">${[].concat(body).join("")}</div></div>`;
  S.help = (t) => `<div class="st-help"${meta("settings/widgets.rs:1073")}>${esc(t)}</div>`;
  S.fieldError = (t) => `<div class="st-ferr"${meta("settings/widgets.rs:1082")}>${I("circle-x", 12)}<div style="flex:1">${esc(t)}</div></div>`;
  S.saved = () => `<div class="st-saved"${meta("settings/widgets.rs:1105")}>${I("check", 12)}Saved</div>`;
  S.status = (dot, facts) => `<div class="st-status"${meta("settings/widgets.rs:1120", "dot 6 · gap 6")}><span class="dot" style="background:${dot}"></span>${facts.map(([t, m]) => `<span class="${m ? "mono" : ""}">${esc(t)}</span>`).join("")}</div>`;
  S.textBox = (o) => { o = o || {}; return `<div class="st-tbox${o.bad ? " bad" : ""}"${meta("settings/widgets.rs:1142", "h 28 · px 8 · r 6")}>${input({ ...o, size: o.size || 12, lh: 16, mono: o.mono })}</div>`; };
  S.textArea = (o) => { o = o || {}; return `<div class="st-tarea${o.bad ? " bad" : ""}"${meta("settings/widgets.rs:1163", "px 8 · py 6 · r 6")}>${input({ ...o, multi: true, size: 12, lh: 20, h: o.h || 60 })}</div>`; };
  S.banner = (glyph, color, inkColor, text, action) => `<div class="st-banner" style="background:color-mix(in srgb, ${color} 10%, transparent)"${meta("settings/widgets.rs:1182", "px 12 · py 8 · r 6 · tint 10%")}>${I(glyph, 14, { style: `color:${color}` })}<div class="m" style="color:${inkColor}">${esc(text)}</div>${action || ""}</div>`;
  S.skeleton = () => `<div class="st-skel"${meta("settings/widgets.rs:1210", "h 56")}><i></i><b></b></div>`;
  S.code = (glyph, title, action, body) => `<div class="st-code"${meta("settings/widgets.rs:1232", "r 6 · mono 12/19")}><div class="hd">${I(glyph, 13)}<span class="t">${esc(title)}</span>${action}</div><div class="bd">${esc(body)}</div></div>`;
  S.env = (rows) => `<div class="st-env"${meta("settings/widgets.rs:1272", "rows ≥30 · key col 200")}>${rows.map((r) => `<div class="st-env-row"><span class="k">${esc(r.k)}</span><span class="v">${esc(r.v)}</span>${r.note ? `<span class="n">${I("lock", 11)}${esc(r.note)}</span>` : ""}<span class="tr">${r.trail || ""}</span></div>`).join("")}</div>`;
  S.radioCards = (cards, value, o) => `<div class="st-rcards"${meta("settings/widgets.rs:1393", "gap 8 · r 6 · preview 56")}>${cards.map((c) => { const on = c.value === value; const hv = o && o.hover === c.value; return o && o.compact ? `<div class="st-rcard compact${on ? " on" : hv ? " hover" : ""}">${c.glyph ? I(c.glyph, 16) : ""}<div style="flex:1;min-width:0"><div class="t">${esc(c.title)}</div><div class="d">${esc(c.desc)}</div></div></div>` : `<div class="st-rcard${on ? " on" : hv ? " hover" : ""}">${c.preview != null ? `<div class="pv">${c.preview}</div>` : ""}<div class="t">${esc(c.title)}</div><div class="d">${esc(c.desc)}</div><span class="rd"></span></div>`; }).join("")}</div>`;
  S.levels = (levels, value) => { const n = levels.length; const steps = [[null, "Default", 0]].concat(levels.map((l, i) => [l, l, i + 1])); return `<span class="st-levels"${meta("settings/widgets.rs:1519", "steps ≥56 · bars 3w, 4+1.5n h")}>${steps.map(([v, name, rank]) => `<span class="${v === value ? "on" : ""}"><span class="bars">${rank === 0 ? I("minus", 10, { style: `color:${ink(0.5)}` }) : Array.from({ length: n }, (_, b) => `<i class="${b < rank ? "lit" : ""}" style="height:${4 + b * 1.5}px"></i>`).join("")}</span>${esc(name)}</span>`).join("")}</span>`; };
  S.search = (o) => { o = o || {}; return `<div class="st-search${o.head ? " head" : ""}"${meta("settings/mod.rs:899", o.head ? "w 192 · h 28" : "h 30 · pl 7")}>${I("search-01", o.head ? 14 : 16, { style: `color:${ink(0.45)}` })}${input({ placeholder: "Search settings", value: o.value, focused: o.focused, size: o.head ? 12 : 14, phA: 0.35 })}${o.value ? `<span style="width:16px;height:16px;display:flex;align-items:center;justify-content:center;color:${ink(0.45)}">${I("x", 12)}</span>` : ""}</div>`; };
  // settings/model.rs GROUPS + Section::icon
  S.GROUPS = [
    ["App", [["general", "General", "sliders"], ["connections", "Connections", "internet"], ["appearance", "Appearance", "palette"], ["keybindings", "Keybindings", "keyboard"]]],
    ["Agents", [["chat", "Chat", "message-square"], ["providers", "Providers", "bot"], ["mcp", "MCP", "globe"], ["skills", "Skills", "sparkles"], ["monos", "Monos", "ghost"], ["cloud", "Cloud", "cloud-upload"]]],
    ["Workspace", [["inbox", "Inbox", "inbox-hi"], ["archive", "Archive", "archive"], ["worktrees", "Worktrees", "folder-tree"]]],
  ];
  S.nav = (section, o) => {
    o = o || {};
    const groups = S.GROUPS.map(([g, items]) => `<div class="st-nav-group"><div class="g">${g}</div>${items.map(([id, label, icon]) => `<div class="st-nav-row${id === section ? " on" : o.hover === id ? " hover" : ""}">${I(icon, 16)}<span class="l">${label}</span>${id === "connections" && o.waiting ? `<span class="cnt">${o.waiting}</span>` : ""}</div>`).join("")}</div>`).join("");
    return `<div class="st-nav st"${meta("settings/mod.rs:1094", "rows px 8 · py 6 · 14/17.5 · gap 20 between groups")}><div class="st-nav-search">${S.search({ value: o.query, focused: o.focused })}</div><div class="st-nav-scroll">${groups}</div><div class="st-nav-back"><span class="${o.hoverBack ? "hover" : ""}"><span style="width:16px;height:16px;display:flex;align-items:center;justify-content:center">${I("chevron-left", 14)}</span><span class="l">Back to app</span></span></div></div>`;
  };
  S.crumb = (label) => `<div class="st-crumb"${meta("settings/mod.rs:796", "13px")}><span class="a">Settings</span><span class="s">/</span><span>${esc(label)}</span></div>`;
  S.restore = (hover) => `<span class="st-restore${hover ? " hover" : ""}"${meta("settings/mod.rs:851")}>${I("rotate-ccw", 14)}Restore defaults</span>`;

  // A settings body can sit in a full window or be cropped into a component board.
  S.content = (title, desc, body) => `<div class="st-content st"${meta("settings/mod.rs:1350", "max 1024 · px 32 · pt 32")}>
    ${S.pageHeader(title, desc)}${[].concat(body).join("")}</div>`;
  S.header = (label, o = {}) => `<div class="st-titlebar"${meta("settings/mod.rs:797", "h 40 · gap 6")}>${S.crumb(label)}<div class="st-title-trailing">
    ${o.restore ? S.restore(o.hoverRestore) : ""}${o.search ? S.search({ head: true, value: o.query, focused: o.focused }) : ""}</div></div>`;
  S.accountProvider = (o) => `<div class="st-acct-head"${meta("accounts/ui.rs:284", "tile 28 · px 16 · py 14")}>
    <div class="who"><span class="pt">${provider(o.id, 16)}</span><div><div class="n">${esc(o.name)}</div><div class="c">${esc(o.count)}</div></div></div>
    ${o.canAdd ? S.btn("Add account", { icon: "plus" }) : ""}</div>`;
  S.accountRow = (o) => `<div class="st-acct-row"${meta("accounts/ui.rs:364", "pl 56 · pr 16 · py 8")}>
    <div class="main"><div class="nm">${esc(o.name)} ${o.tag ? `<span class="tag">${esc(o.tag)}</span>` : ""}</div>
    <div class="sub"><span><i class="dot" style="background:${o.ready ? "var(--success)" : ink(.25)}"></i>${esc(o.status)}</span>${o.profile ? `<span>${esc(o.profile)}</span>` : ""}</div></div>
    ${o.usage == null ? "" : `<div class="meter"><div class="lb"><span>wk</span><span>${o.usage}%</span></div><div class="bar"><i style="width:${o.usage}%"></i></div></div>`}
    <div class="def">${o.default ? "DEFAULT" : ""}${S.iconAction("pencil-edit-02", { side: 28, iconSide: 14, alpha: .4 })}</div></div>`;
  S.agentRow = (o) => `<div class="st-agent${o.hover ? " hover" : ""}${o.installed ? "" : " available"}${o.disabled ? " disabled" : ""}"${meta("settings/pages/agents.rs:746", "min-h 56 · tile 28 · gap 12")}>
    ${I(o.detail ? "chevron-down" : "chevron-right", 14, { style: `color:${ink(.45)}` })}
    <span class="pt">${provider(o.id, 16)}</span><div class="main"><div class="nm">${esc(o.name)}</div><div class="cmd">${esc(o.command)}</div></div>
    <div class="ctl">${o.version ? `<span class="ver">${esc(o.version)}</span>` : ""}
    ${o.surface ? S.segmented([["chat", "Chat", "message-square"], ["terminal", "TUI", "terminal"]], o.surface) : ""}
    ${o.installed ? S.toggle(!o.disabled) : S.btn("Install", { icon: "download", iconSize: 12 })}${S.iconAction("more-horizontal", { side: 28, iconSide: 16, alpha: .6 })}</div></div>
    ${o.detail ? `<div class="st-agent-panel">${o.detail}</div>` : ""}`;

  const sheet = {
    heading: (title, sources) => `<header class="kit-sheet-head"><h1 class="kit-h1">${esc(title)}</h1><span class="kit-meta">${esc(sources)}</span></header>`,
    section: (label, cells) => `<section class="ovb-sec"><h2 class="kit-h2">${esc(label)}</h2><div class="ovb-grid">${[].concat(cells).join("")}</div></section>`,
    sample: (label, body, reference) => `<figure class="ovb-cell ovb-sample">${body}<figcaption class="ovb-cap"><b>${esc(label)}</b>
      ${reference ? `<span class="kit-src">${esc(reference)}</span>` : `<span class="ovb-code" lang="zh-CN">按源码绘制 · 无实机截图</span>`}</figcaption></figure>`,
  };

  kit.c.overlay = {
    provider, fileIcon, input, pop, menu, row, items, presets, modelMenu, choiceSubmenu, modelList, modelFlyout,
    quickModels, recentModels, gitPicker, key, searchPanel, searchPage, quickOpen, btn, opt, card, drawer, deleteDialog,
    chromeBtn, severity, harness, reminders, layoutNotice, installedUpdate, settingsToast, quitNotice, tooltip, tooltipPlain,
    whatsNew, st: S, sheet, ink, esc, rich,
  };
})();
