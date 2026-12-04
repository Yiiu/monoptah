// Shared renderer for the model picker boards. A board calls ModelPicker.mount(el, state).
(function () {
  const P = {
    claude: { label: "Claude", icon: "claude", mono: false },
    codex: { label: "Codex", icon: "codex", mono: false },
    cursor: { label: "Cursor", icon: "cursor", mono: true },
    grok: { label: "Grok", icon: "grok", mono: true },
    opencode: { label: "OpenCode", icon: "opencode", mono: true },
  };
  const ORDER = ["claude", "codex", "cursor", "grok", "opencode"];
  const CLAUDE_EFF = ["low", "medium", "high", "xhigh", "max"];
  const CODEX_EFF = ["minimal", "low", "medium", "high", "xhigh"];
  const M = {
    claude: [
      { id: null, name: "Default", sub: "Opus 5.5", eff: CLAUDE_EFF, def: "high", fast: true },
      { id: "opus", name: "Opus 5.5", eff: CLAUDE_EFF, def: "high", fast: true },
      { id: "opus-1m", name: "Opus 5.5", sub: "1M context", eff: CLAUDE_EFF, def: "high", fast: true },
      { id: "sonnet", name: "Sonnet 5.5", eff: CLAUDE_EFF, def: "medium", thinking: true },
      { id: "sonnet-1m", name: "Sonnet 5.5", sub: "1M context", eff: CLAUDE_EFF, def: "medium", thinking: true },
      { id: "fable", name: "Fable 5.2", eff: CLAUDE_EFF, def: "high" },
      { id: "haiku", name: "Haiku 5.5", eff: [], thinking: true },
      { id: "opus-51", name: "Opus 5.1", eff: CLAUDE_EFF, def: "high" },
    ],
    codex: [
      { id: null, name: "Default", sub: "GPT-5.5-Codex", eff: CODEX_EFF, def: "medium", fast: true, tiers: true, reasoning: true },
      { id: "gpt-5.5-codex", name: "GPT-5.5-Codex", eff: CODEX_EFF, def: "medium", fast: true, tiers: true, reasoning: true },
      { id: "gpt-5.5", name: "GPT-5.5", eff: CODEX_EFF, def: "medium", fast: true, tiers: true, reasoning: true },
      { id: "gpt-5.4-codex", name: "GPT-5.4-Codex", eff: CODEX_EFF, def: "medium", tiers: true, reasoning: true },
      { id: "gpt-5.4-mini", name: "GPT-5.4-mini", eff: ["low", "medium", "high"], def: "medium", reasoning: true },
    ],
    cursor: [
      { id: null, name: "Default", sub: "Auto", eff: [] },
      { id: "composer-2", name: "Composer 2", eff: [] },
      { id: "c-sonnet", name: "Sonnet 5.5", eff: [] },
      { id: "c-gpt", name: "GPT-5.5", eff: [] },
      { id: "c-gemini", name: "Gemini 3 Pro", eff: [] },
    ],
    grok: [],
    opencode: [
      { id: null, name: "Default", sub: "anthropic/sonnet-5.5", eff: [] },
      { id: "oc-sonnet", name: "Sonnet 5.5", sub: "anthropic", eff: [] },
      { id: "oc-kimi", name: "Kimi K3", sub: "moonshot", eff: [] },
      { id: "oc-qwen", name: "Qwen3.5 Coder", sub: "openrouter", eff: [] },
    ],
  };
  const EFF_NAME = { minimal: "Minimal", low: "Low", medium: "Medium", high: "High", xhigh: "Extra High", max: "Max" };
  const EFF_TICK = { minimal: "Min", low: "Low", medium: "Med", high: "High", xhigh: "XHigh", max: "Max" };
  const TIERS = ["Standard", "Flex", "Priority"];

  const key = (p, id) => p + ":" + (id ?? "default");
  const find = (p, id) => (M[p] || []).find((m) => m.id === id);
  const icon = (p, sm) => {
    const d = P[p];
    return `<span class="pi ${d.mono ? "mono" : "img"} ${sm ? "sm" : ""}" style="--src:url('icons/${d.icon}.svg')" aria-hidden="true"></span>`;
  };
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const ctrl = navigator.platform.startsWith("Mac") ? "⌘" : "Ctrl ";

  function entries(s) {
    const q = s.query.trim().toLowerCase();
    if (q) {
      const out = [];
      for (const p of ORDER)
        for (const m of M[p]) {
          if (m.id === null) continue;
          const hay = (m.name + " " + (m.sub || "") + " " + P[p].label).toLowerCase();
          if (q.split(/\s+/).every((w) => hay.includes(w))) out.push({ p, m });
        }
      return out;
    }
    if (s.tab === "fav") return s.favs.map((k) => { const [p, id] = k.split(":"); return { p, m: find(p, id === "default" ? null : id) }; }).filter((e) => e.m);
    return M[s.tab].map((m) => ({ p: s.tab, m }));
  }

  function footer(s) {
    const m = find(s.cur.p, s.cur.id);
    if (!m) return "";
    const parts = [];
    const eff = m.eff || [];
    const dirty = s.effort !== null || s.fast || s.tier !== "Standard" || s.thinking;
    if (eff.length || m.fast) {
      const shown = s.effort ?? m.def;
      const ix = Math.max(0, eff.indexOf(shown));
      const pct = eff.length > 1 ? (ix / (eff.length - 1)) * 100 : 0;
      const val = eff.length
        ? s.effort === null
          ? `<span class="val def">Default<small>${EFF_NAME[m.def]}</small></span>`
          : `<span class="val">${EFF_NAME[s.effort]}</span>`
        : "";
      parts.push(`<div class="mp-head">
        ${eff.length ? `<span class="lbl">${m.reasoning ? "Reasoning" : "Effort"}</span>${val}` : ""}
        <span class="spacer"></span>
        ${m.fast ? `<button class="ibtn ${s.fast ? "on" : ""}" data-act="fast" aria-pressed="${s.fast}" title="Fast mode"><ryugi-icon name="zap" size="14"></ryugi-icon>Fast</button>` : ""}
        <button class="ibtn" data-act="reset" title="Reset to model defaults" aria-label="Reset to model defaults" ${dirty ? "" : "disabled"}><ryugi-icon name="rotate-ccw" size="14"></ryugi-icon></button>
      </div>`);
      if (eff.length) {
        const dots = eff.map((_, i) => { const x = eff.length > 1 ? (i / (eff.length - 1)) * 100 : 0; return `<span class="dot ${x <= pct ? "in" : ""}" style="left:calc(13px + (100% - 26px) * ${x / 100})"></span>`; }).join("");
        parts.push(`<div>
          <div class="slider ${s.effort === null ? "def" : ""}">
            <span class="fill" style="width:calc(26px + (100% - 26px) * ${pct / 100})"></span>${dots}
            <span class="knob" style="left:calc(13px + (100% - 26px) * ${pct / 100})"></span>
            <input type="range" min="0" max="${eff.length - 1}" step="1" value="${ix}" data-act="effort" aria-label="${m.reasoning ? "Reasoning" : "Effort"}" aria-valuetext="${EFF_NAME[shown]}">
          </div>
          <div class="ticks" style="margin-top:6px">${eff.map((e) => `<span class="${e === shown ? "cur" : ""}">${EFF_TICK[e]}</span>`).join("")}</div>
        </div>`);
      }
    }
    const chips = [];
    if (m.thinking) chips.push(`<button class="chip ${s.thinking ? "on" : ""}" data-act="thinking" aria-pressed="${s.thinking}"><ryugi-icon name="brain" size="13"></ryugi-icon>Thinking</button>`);
    if (m.tiers) chips.push(`<button class="chip ${s.tier !== "Standard" ? "on" : ""}" data-act="tier"><span class="k">Tier</span>${s.tier}<ryugi-icon name="chevron-down" size="12"></ryugi-icon></button>`);
    if (chips.length) {
      if (!parts.length) parts.push(`<div class="mp-head"><span class="lbl">Settings</span><span class="spacer"></span><button class="ibtn" data-act="reset" aria-label="Reset to model defaults" ${dirty ? "" : "disabled"}><ryugi-icon name="rotate-ccw" size="14"></ryugi-icon></button></div>`);
      parts.push(`<div class="chips">${chips.join("")}</div>`);
    }
    return parts.length ? `<div class="mp-foot">${parts.join("")}</div>` : "";
  }

  function render(s) {
    const list = entries(s);
    const searching = s.query.trim() !== "";
    const tabs = ["fav", ...ORDER].map((t) => {
      const sel = !searching && s.tab === t;
      const label = t === "fav" ? "Favorites" : P[t].label;
      const ic = t === "fav" ? `<ryugi-icon name="star" size="16"></ryugi-icon>` : icon(t);
      return `<button class="mp-tab" role="tab" aria-selected="${s.tab === t}" aria-label="${label}" title="${label}" data-tab="${t}">${ic}</button>`;
    }).join("");
    let n = 0;
    const rows = list.map(({ p, m }, i) => {
      const k = key(p, m.id);
      const cur = s.cur.p === p && s.cur.id === m.id;
      const off = s.busy && p !== s.cur.p;
      const fav = s.favs.includes(k);
      const showIcon = searching || s.tab === "fav";
      const num = !off && n < 9 ? ++n : null;
      return `<div class="mp-row ${i === s.hl ? "hl" : ""} ${off ? "off" : ""}" role="option" aria-selected="${cur}" aria-disabled="${off}" data-ix="${i}">
        ${showIcon ? icon(p, true) : ""}
        <span class="name">${esc(m.name)}${m.sub ? `<span class="sub">${esc(m.sub)}</span>` : ""}</span>
        ${cur ? `<span class="check"><ryugi-icon name="check" size="14"></ryugi-icon></span>` : ""}
        ${num ? `<span class="kbd">${ctrl}${num}</span>` : ""}
        <button class="star ${fav ? "on" : ""}" data-star="${k}" aria-label="${fav ? "Remove from" : "Add to"} favorites">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="${fav ? "currentColor" : "none"}" stroke="currentColor" stroke-width="2" stroke-linejoin="round" aria-hidden="true"><path d="M12 2.5l2.9 6.1 6.6.8-4.9 4.6 1.3 6.6L12 17.3l-5.9 3.3 1.3-6.6-4.9-4.6 6.6-.8z"/></svg></button>
      </div>`;
    }).join("");
    let body = rows;
    if (!list.length) {
      if (s.error && s.tab === "grok" && !searching)
        body = `<div class="mp-empty">Grok CLI didn't answer <code>models</code> in 20 s.<br><button class="retry" data-act="retry">Retry</button></div>`;
      else body = `<div class="mp-empty">${searching ? "No matching models" : s.tab === "fav" ? "No favorite models · star one to pin it here" : "No models"}</div>`;
    }
    const busyNote = s.busy ? `<div class="mp-note"><ryugi-icon name="clock" size="13"></ryugi-icon>Wait for the current turn to finish before switching providers</div>` : "";
    return `<div class="mp" role="dialog" aria-label="Model">
      <div class="mp-tabs ${searching ? "dim" : ""}" role="tablist" aria-label="Providers">${tabs}<span class="spacer"></span>${searching ? `<span class="mp-scope">All providers · ${list.length}</span>` : ""}</div>
      <div class="mp-search"><ryugi-icon name="search" size="14"></ryugi-icon>
        <input data-act="q" placeholder="Search models" value="${esc(s.query)}" aria-label="Search models">
        ${searching ? `<button class="clear" data-act="clear" aria-label="Clear search"><ryugi-icon name="x" size="13"></ryugi-icon></button>` : ""}</div>
      ${busyNote}
      <div class="mp-list ${s.keys ? "keys" : ""} ${s.short ? "short" : ""}" role="listbox" aria-label="Models">${body}</div>
      ${footer(s)}
    </div>`;
  }

  function mount(el, s, onChange) {
    const draw = (focus) => {
      el.innerHTML = render(s);
      const input = el.querySelector('input[data-act="q"]');
      if (focus && input) { input.focus(); input.setSelectionRange(input.value.length, input.value.length); }
      onChange && onChange(s);
    };
    const pick = (ix) => {
      const e = entries(s)[ix];
      if (!e || (s.busy && e.p !== s.cur.p)) return;
      if (e.p !== s.cur.p || e.m.id !== s.cur.id) { s.effort = null; s.fast = false; s.tier = "Standard"; s.thinking = false; }
      s.cur = { p: e.p, id: e.m.id };
      draw(true);
    };
    el.addEventListener("click", (ev) => {
      const t = ev.target.closest("[data-tab],[data-star],[data-act],[data-ix]");
      if (!t || !s.live) return;
      if (t.dataset.tab) { s.tab = t.dataset.tab; s.query = ""; s.hl = Math.max(0, entries(s).findIndex((e) => e.p === s.cur.p && e.m.id === s.cur.id)); return draw(true); }
      if (t.dataset.star) { const k = t.dataset.star; s.favs = s.favs.includes(k) ? s.favs.filter((x) => x !== k) : [...s.favs, k]; ev.stopPropagation(); return draw(true); }
      const a = t.dataset.act;
      if (a === "fast") { s.fast = !s.fast; return draw(); }
      if (a === "thinking") { s.thinking = !s.thinking; return draw(); }
      if (a === "tier") { s.tier = TIERS[(TIERS.indexOf(s.tier) + 1) % TIERS.length]; return draw(); }
      if (a === "reset") { s.effort = null; s.fast = false; s.tier = "Standard"; s.thinking = false; return draw(); }
      if (a === "clear") { s.query = ""; s.hl = 0; return draw(true); }
      if (t.dataset.ix !== undefined) pick(+t.dataset.ix);
    });
    el.addEventListener("mousemove", (ev) => {
      const r = ev.target.closest("[data-ix]");
      if (!r || !s.live || +r.dataset.ix === s.hl) return;
      el.querySelector(".mp-row.hl")?.classList.remove("hl");
      r.classList.add("hl"); s.hl = +r.dataset.ix;
    });
    el.addEventListener("input", (ev) => {
      if (!s.live) return;
      if (ev.target.dataset.act === "q") { s.query = ev.target.value; s.hl = 0; draw(true); }
      if (ev.target.dataset.act === "effort") { const m = find(s.cur.p, s.cur.id); s.effort = m.eff[+ev.target.value]; const v = ev.target.value; draw(); const r = el.querySelector('input[data-act="effort"]'); r && r.focus(); r && (r.value = v); }
    });
    el.addEventListener("keydown", (ev) => {
      if (!s.live) return;
      const list = entries(s);
      if ((ev.ctrlKey || ev.metaKey) && /^[1-9]$/.test(ev.key)) {
        ev.preventDefault();
        const live = list.map((e, i) => [e, i]).filter(([e]) => !(s.busy && e.p !== s.cur.p));
        const hit = live[+ev.key - 1]; if (hit) pick(hit[1]); return;
      }
      if (ev.ctrlKey && ev.key === "Tab") {
        ev.preventDefault();
        const tabs = ["fav", ...ORDER]; s.query = "";
        s.tab = tabs[(tabs.indexOf(s.tab) + (ev.shiftKey ? tabs.length - 1 : 1)) % tabs.length];
        s.hl = Math.max(0, entries(s).findIndex((e) => e.p === s.cur.p && e.m.id === s.cur.id)); return draw(true);
      }
      if (ev.target.dataset.act === "effort") return;
      if (ev.key === "ArrowDown" || ev.key === "ArrowUp") { ev.preventDefault(); s.hl = Math.min(list.length - 1, Math.max(0, s.hl + (ev.key === "ArrowDown" ? 1 : -1))); draw(true); el.querySelector(".mp-row.hl")?.scrollIntoView({ block: "nearest" }); return; }
      if (ev.key === "Enter") { ev.preventDefault(); pick(s.hl); return; }
      if (ev.key === "Control" || ev.key === "Meta") { el.querySelector(".mp-list")?.classList.add("keys"); }
    });
    el.addEventListener("keyup", (ev) => { if (ev.key === "Control" || ev.key === "Meta") el.querySelector(".mp-list")?.classList.toggle("keys", !!s.keys); });
    draw(false);
    return { redraw: draw };
  }

  function preset(name) {
    const base = { live: false, tab: "claude", query: "", hl: 1, cur: { p: "claude", id: "opus" }, effort: "high", fast: false, tier: "Standard", thinking: false, busy: false, error: false, keys: false, short: false,
      favs: ["claude:opus", "codex:gpt-5.5-codex", "claude:sonnet", "cursor:composer-2"] };
    const v = {
      main: { live: true },
      search: { query: "5.5", hl: 0 },
      favorites: { tab: "fav", hl: 0, keys: true },
      codex: { tab: "codex", cur: { p: "codex", id: "gpt-5.5-codex" }, effort: "high", fast: true, tier: "Priority", hl: 1 },
      nosettings: { tab: "cursor", cur: { p: "cursor", id: "composer-2" }, effort: null, hl: 1, short: true },
      busy: { tab: "codex", busy: true, hl: -1 },
      error: { tab: "grok", error: true, hl: -1, short: true },
    }[name] || {};
    return Object.assign(base, v);
  }

  window.ModelPicker = { mount, preset, find, EFF_NAME, icon };
})();
