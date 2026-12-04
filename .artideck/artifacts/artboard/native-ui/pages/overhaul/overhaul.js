/*
 * overhaul.js: the session overhaul's new pieces, composed from kit helpers.
 * Boards are component sheets like the kit's Components page; design notes live in Artideck
 * stickies beside each board. New parts carry data-new so the "marks" parameter outlines them.
 * Load after kit.js and kit/c/chat.js.
 */
(() => {
  "use strict";
  const C = kit.c.chat;
  const esc = kit.esc;

  const marks = () => { const v = kit.values().marks; return v !== false && v !== "false"; };
  const isNew = (html, tag = "NEW") => `<div data-new="${tag}">${html}</div>`;

  /** sheet({ title, tag: "now"|"new", meta, body }) — one board. */
  function sheet({ title, tag, meta, body }) {
    const t = tag === "now" ? `<span class="ov-tag is-now">现状</span>` : tag === "new" ? `<span class="ov-tag is-new">改后</span>` : "";
    return `<div class="kit-sheet${marks() ? " ov-marks" : ""}"><header class="kit-sheet-head">${t}<h1 class="kit-h1">${title}</h1>${meta ? `<span class="kit-meta">${meta}</span>` : ""}</header>${body}</div>`;
  }

  // ---------------------------------------------------------------- hook pieces
  const glyph = {
    ok: () => kit.icon("check", 14),
    warn: () => `<span class="ov-c-warn">${kit.icon("shield-alert", 14)}</span>`,
    fail: () => `<span class="ov-c-fail">${kit.icon("close", 14)}</span>`,
    run: () => C.spinner(0.6),
  };
  /** Right-aligned grey meta, as on subagent rows (transcript/tasks.rs:419). ["warn", text] colours a part. */
  const meta = (parts) => `<span class="ov-meta">${parts.filter(Boolean).map((p) => (typeof p === "string" ? `<span>${esc(p)}</span>` : `<span class="ov-c-${p[0]}">${esc(p[1])}</span>`)).join("<span>·</span>")}</span>`;

  /** hookHead({ title, meta, running, open, hover }): a phase row (transcript.rs:5637) for one hook event. */
  function hookHead(o) {
    const tile = o.running ? C.tile({ spinning: true, fraction: 0.4 }) : C.tile({ kind: "zap", chevron: o.open || o.hover, open: o.open });
    return `<div class="ov-hook" role="button" aria-expanded="${!!o.open}">${tile}<span class="cc-fold-title">${o.running ? C.shimmer(o.title, 0.55) : esc(o.title)}</span>${meta(o.meta || [])}</div>`;
  }
  /** hookLine({ state: ok|warn|fail|run, name, meta, open, chevron }): one hook command, a tool line. */
  function hookLine(o) {
    const chev = o.chevron === false ? "" : `<span class="ov-chev">${kit.icon(o.open ? "chevron-down" : "chevron-right", 14)}</span>`;
    return `<div class="ov-hline${o.hover ? " is-hover" : ""}"><span class="ov-glyph">${glyph[o.state || "ok"]()}</span><span class="ov-name">${esc(o.name)}</span>${meta(o.meta || [])}${chev}</div>`;
  }
  /** hookOutput({ tone: ""|warn|fail, title, meta, body, foot, copy }): code-block frame (transcript.rs:5101). */
  function hookOutput(o) {
    const lead = o.tone ? glyph[o.tone]() : "";
    return `<div class="ov-out${o.tone ? " is-" + o.tone : ""}"><div class="ov-out-head">${lead}<span class="ov-out-title">${esc(o.title)}</span>${o.meta ? `<span>${esc(o.meta)}</span>` : ""}<span class="grow"></span>${o.copy ? C.chromeButton("copy", "Copy output") : ""}</div><pre class="ov-out-body">${esc(o.body)}</pre>${o.foot ? `<div class="ov-out-foot">${o.foot}</div>` : ""}</div>`;
  }
  /** A kit tool row with its hook results right-aligned. */
  const toolWithHooks = (toolOpts, parts) => `<div class="ov-toolmeta">${C.tool(toolOpts)}${meta(parts)}</div>`;
  /** The existing "Hook" interjection (transcript.rs:5404), with the source hook after the label. */
  function hookMessage({ source, text, severity }) {
    const html = C.interjection({ label: "Hook", text, severity });
    return source ? html.replace('<span class="cc-interject-label">Hook</span>', `<span class="cc-interject-label">Hook</span><span class="cc-interject-label ov-src-label">${esc(source)}</span>`) : html;
  }

  kit.overhaul = { marks, isNew, sheet, meta, hookHead, hookLine, hookOutput, toolWithHooks, hookMessage };
})();
