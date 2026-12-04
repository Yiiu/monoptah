/*
 * kit.js: the runtime every native-ui board loads, after ../kit/theme.js and ../kit/sprites.js.
 *
 *   <script type="application/json" data-ryugi-tweaks>…</script>   (stamped by tools/sync-tweaks.mjs
 *                                                                   from kit/tweaks.json)
 *   <link rel="stylesheet" href="../tokens.css"><link rel="stylesheet" href="../kit/kit.css">
 *   <script src="../kit/theme.js"></script><script src="../kit/sprites.js"></script>
 *   <script src="../kit/kit.js"></script>
 *
 * Parameters. Values come from, lowest first: the board's declared defaults, the board's props
 * (window.ryugiProps in the viewer; the URL query when the board is opened on its own, as
 * tools/preview.sh does), then any viewer parameter the human moved off its default. So a board
 * whose props say mode=light stays light until someone changes Mode.
 *
 * Theme. On load and on every `ryugi-tweaks` event the theme is computed with KitTheme.compute and
 * written onto <html> (plus data-appearance). Any element carrying data-kit-mode="dark|light" gets
 * its own copy for that mode, so a board can show both side by side; data-kit-theme='{"glass":false}'
 * overrides other theme options the same way. Hue, saturation and dark
 * lightness left at their defaults (240 / 0 / 9) let a non-default palette use its own surface,
 * as picking a palette in Settings does (settings/preferences.rs:252).
 *
 * API (window.kit)
 *   kit.props                      the board's props (viewer) or query values (standalone)
 *   kit.values()                   current parameter values
 *   kit.vars(overrides)            KitTheme.compute output for the current parameters
 *   kit.theme(el, overrides)       write the theme onto el (defaults to <html>)
 *   kit.mount(sel, render)         render() -> html (or a Promise of it); re-rendered on every
 *                                  parameter change, then themed and annotated
 *   kit.onChange(fn)               called after each parameter change
 *   kit.icon(name, size, attrs)    markup for <kit-icon>: the app's own SVG from kit/icons
 *   kit.icons()                    Promise of icons/index.json
 *   kit.sprite(kind, nameOrIndex, color, size, frame, status)   KitSprites.svg markup
 *   kit.esc(text)                  HTML-escape
 *   kit.annotate()                 redraw redlines (data-spec) and sources (data-src)
 *
 * Annotations. Elements carry data-spec="h 40 · r 6 · --chrome" and data-src="theme.rs:608".
 * The Redlines and Sources parameters draw them as an overlay; both are off by default.
 */
(function () {
  "use strict";

  const script = document.currentScript;
  const KIT_URL = new URL(".", script ? script.src : location.href);
  const DECL = 'script[type="application/json"][data-ryugi-tweaks]';
  const THEME_DEFAULTS = { hue: 240, saturation: 0, darkLightness: 9 };

  function parse(v) {
    if (v === "true") return true;
    if (v === "false") return false;
    if (v !== "" && !Number.isNaN(Number(v)) && /^-?[\d.]+$/.test(v)) return Number(v);
    return v;
  }

  const standalone = !window.ryugiProps;
  const props = window.ryugiProps || Object.fromEntries([...new URLSearchParams(location.search)].map(([k, v]) => [k, parse(v)]));

  function declaredDefaults() {
    const el = document.querySelector(DECL);
    if (!el) return {};
    try {
      const decl = JSON.parse(el.textContent);
      return Object.fromEntries(Object.entries(decl.controls || {}).map(([k, c]) => [k, c.default]));
    } catch (e) {
      console.warn("kit: unreadable data-ryugi-tweaks", e);
      return {};
    }
  }
  let defaults = null;
  const tweaks = {};

  function values() {
    if (!defaults) defaults = declaredDefaults();
    if (window.ryugiTweaks) for (const [k, v] of Object.entries(window.ryugiTweaks)) if (!(k in tweaks)) tweaks[k] = v;
    const v = { ...defaults, ...props };
    if (props.lightness !== undefined && props.darkLightness === undefined) v.darkLightness = props.lightness;
    for (const [k, t] of Object.entries(tweaks)) if (t !== undefined && t !== defaults[k]) v[k] = t;
    return v;
  }

  function themeOptions(v) {
    const o = {
      mode: v.mode === "light" ? "light" : "dark",
      palette: v.palette || "default",
      glass: v.glass !== false && v.glass !== "false",
      sidebarOpacity: v.sidebarOpacity,
      desktop: v.desktop,
      accent: v.accent === "custom" ? v.accentCustom : v.accent,
    };
    if (v.bodyGlass !== undefined) o.bodyGlass = v.bodyGlass;
    if (v.diffPalette !== undefined) o.diffPalette = v.diffPalette;
    const hue = Number(v.hue ?? THEME_DEFAULTS.hue);
    const sat = Number(v.saturation ?? THEME_DEFAULTS.saturation);
    const light = Number(v.darkLightness ?? THEME_DEFAULTS.darkLightness);
    const untouched = hue === THEME_DEFAULTS.hue && sat === THEME_DEFAULTS.saturation && light === THEME_DEFAULTS.darkLightness;
    if (!(untouched && o.palette !== "default")) Object.assign(o, { hue, saturation: sat, darkLightness: light });
    for (const k of Object.keys(o)) if (o[k] === undefined) delete o[k];
    return o;
  }

  function vars(overrides) {
    return window.KitTheme.compute({ ...themeOptions(values()), ...(overrides || {}) });
  }

  function theme(el, overrides) {
    el = el || document.documentElement;
    const out = vars(overrides);
    for (const [k, val] of Object.entries(out)) el.style.setProperty(k, val);
    el.setAttribute("data-appearance", out["--theme-light"] === "1" ? "light" : "dark");
    return out;
  }

  function themeTree(root) {
    theme(document.documentElement);
    (root || document).querySelectorAll("[data-kit-mode],[data-kit-theme]").forEach((el) => {
      let extra = {};
      try {
        extra = JSON.parse(el.getAttribute("data-kit-theme") || "{}");
      } catch (e) {
        console.warn("kit: bad data-kit-theme", el, e);
      }
      const mode = el.getAttribute("data-kit-mode");
      theme(el, mode ? { ...extra, mode } : extra);
    });
  }

  // ---------- icons ----------
  let indexPromise = null;
  function icons() {
    if (!indexPromise) {
      indexPromise = fetch(new URL("icons/index.json", KIT_URL))
        .then((r) => r.json())
        .catch((e) => {
          console.warn("kit: icons/index.json", e);
          return { icons: {} };
        });
    }
    return indexPromise;
  }
  // A board can ask for 200+ icons at once; small static servers drop some of those requests,
  // so retry a few times with a short back-off.
  function fetchText(url, tries) {
    return fetch(url).then(
      (r) => (r.ok ? r.text() : null),
      (e) => {
        if (tries <= 1) throw e;
        return new Promise((done) => setTimeout(done, 150 * (4 - tries))).then(() => fetchText(url, tries - 1));
      },
    );
  }
  const svgCache = new Map();
  function iconSource(name) {
    if (!svgCache.has(name)) {
      const job = icons().then((index) => {
        const map = index.icons || {};
        const file = map[name] || map[name + ".svg"];
        if (!file) return null;
        const url = new URL("icons/" + file, KIT_URL);
        if (!file.endsWith(".svg")) return { img: url.href };
        return fetchText(url, 3).then((svg) => (svg ? { svg } : null));
      });
      // Keep a failed load out of the cache so the next render tries again.
      job.catch(() => svgCache.delete(name));
      svgCache.set(name, job);
    }
    return svgCache.get(name);
  }
  let uid = 0;
  // Inline copies of one SVG must not share ids (masks, gradients, clip paths).
  function uniquify(svg) {
    const ids = [...svg.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]);
    if (!ids.length) return svg;
    const n = ++uid;
    for (const id of ids) {
      const safe = id.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      svg = svg
        .replace(new RegExp(`id="${safe}"`, "g"), `id="${id}-k${n}"`)
        .replace(new RegExp(`url\\(#${safe}\\)`, "g"), `url(#${id}-k${n})`)
        .replace(new RegExp(`href="#${safe}"`, "g"), `href="#${id}-k${n}"`);
    }
    return svg;
  }

  class KitIcon extends HTMLElement {
    static get observedAttributes() {
      return ["name", "size"];
    }
    connectedCallback() {
      this.render();
    }
    attributeChangedCallback() {
      if (this.isConnected) this.render();
    }
    render() {
      const name = this.getAttribute("name") || "";
      const size = Number(this.getAttribute("size") || 14);
      this.style.width = size + "px";
      this.style.height = size + "px";
      if (!this.hasAttribute("aria-label")) this.setAttribute("aria-hidden", "true");
      const token = (this._token = {});
      iconSource(name).then((src) => {
        if (this._token !== token) return;
        this.classList.remove("kit-icon-failed");
        this.classList.toggle("kit-icon-missing", !src);
        if (!src) {
          this.title = "Not in the app's icon set: " + name;
          this.replaceChildren();
          return;
        }
        if (src.img) {
          this.innerHTML = `<img src="${src.img}" alt="" width="${size}" height="${size}">`;
          return;
        }
        this.innerHTML = uniquify(src.svg);
        const svg = this.querySelector("svg");
        if (svg) {
          svg.setAttribute("width", "100%");
          svg.setAttribute("height", "100%");
          svg.setAttribute("focusable", "false");
        }
      }, (e) => {
        if (this._token !== token) return;
        this.classList.add("kit-icon-failed");
        console.warn("kit-icon: could not load " + name, e);
      });
    }
  }
  if (!customElements.get("kit-icon")) customElements.define("kit-icon", KitIcon);

  const esc = (t) => String(t).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

  function attrs(a) {
    return a ? Object.entries(a).map(([k, v]) => ` ${k}="${esc(v)}"`).join("") : "";
  }
  // kit.icon("sidebar-right", 14) is the board twin of the app's icon("sidebar-right", 14.).
  function icon(name, size, extra) {
    return `<kit-icon name="${esc(name)}" size="${size == null ? 14 : size}"${attrs(extra)}></kit-icon>`;
  }

  function sprite(kind, which, color, size, frame, status) {
    const S = window.KitSprites;
    const index = typeof which === "number" ? which : kind === "mono" ? which : S.pick(kind, which);
    return S.svg(kind, index, color, size, frame, status);
  }

  // ---------- annotations ----------
  function annotate() {
    document.querySelectorAll(".kit-annot").forEach((n) => n.remove());
    const v = values();
    const redlines = v.redlines === true || v.redlines === "true";
    const sources = v.sources === true || v.sources === "true";
    document.documentElement.toggleAttribute("data-redlines", redlines);
    document.documentElement.toggleAttribute("data-sources", sources);
    if (!redlines && !sources) return;
    const layer = document.createElement("div");
    layer.className = "kit-annot";
    layer.setAttribute("aria-hidden", "true");
    const labels = [];
    function addLabel(element, left, top) {
      element.style.top = `${Math.max(0, top)}px`;
      layer.append(element);
      labels.push({ element, left });
    }
    const sx = window.scrollX, sy = window.scrollY;
    for (const el of document.querySelectorAll("[data-spec],[data-src]")) {
      const r = el.getBoundingClientRect();
      if (!r.width && !r.height) continue;
      const x = r.left + sx, y = r.top + sy;
      if (redlines && el.dataset.spec) {
        const box = document.createElement("div");
        box.className = "kit-rl-box";
        Object.assign(box.style, { left: x + "px", top: y + "px", width: r.width + "px", height: r.height + "px" });
        const label = document.createElement("div");
        label.className = "kit-rl-label";
        label.textContent = el.dataset.spec;
        layer.append(box);
        addLabel(label, x, y - 15);
      }
      if (sources && el.dataset.src) {
        const chip = document.createElement("div");
        chip.className = "kit-src-chip";
        chip.textContent = el.dataset.src;
        addLabel(chip, x + r.width + 4, y);
      }
    }
    const boardWidth = document.documentElement.clientWidth;
    document.body.append(layer);
    const positions = labels.map(({ element, left }) =>
      Math.max(0, Math.min(left, boardWidth - element.offsetWidth - 4)),
    );
    labels.forEach(({ element }, index) => {
      element.style.left = `${positions[index]}px`;
    });
  }

  // ---------- mounting ----------
  const mounts = [];
  const listeners = [];
  let pending = null;

  async function renderMount(m) {
    const html = await m.render();
    if (typeof html === "string") m.el.innerHTML = html;
    themeTree(m.el);
  }
  function refresh() {
    if (pending) return pending;
    pending = Promise.resolve().then(async () => {
      pending = null;
      themeTree(document);
      for (const m of mounts) await renderMount(m);
      for (const fn of listeners) fn(values());
      annotate();
      sizeHint();
    });
    return pending;
  }
  function mount(selector, render) {
    const go = () => {
      const el = typeof selector === "string" ? document.querySelector(selector) : selector;
      if (!el) return console.warn("kit.mount: no element", selector);
      const m = { el, render };
      mounts.push(m);
      renderMount(m).then(() => {
        annotate();
        sizeHint();
      });
    };
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", go, { once: true });
    else go();
  }
  function onChange(fn) {
    listeners.push(fn);
  }

  // Standalone renders (tools/preview.sh) read the content height from data-kit-height.
  function sizeHint() {
    const h = Math.ceil(Math.max(document.documentElement.scrollHeight, document.body ? document.body.scrollHeight : 0));
    document.documentElement.setAttribute("data-kit-height", String(h));
  }

  document.addEventListener("ryugi-tweaks", (e) => {
    Object.assign(tweaks, e.detail || {});
    refresh();
  });
  let resizeTimer = 0;
  window.addEventListener("resize", () => {
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(annotate, 120);
  });
  window.addEventListener("load", () => {
    annotate();
    sizeHint();
    if (document.fonts) document.fonts.ready.then(() => { annotate(); sizeHint(); });
  });

  // Theme <html> right away so the first paint already uses the board's parameters.
  try {
    theme(document.documentElement);
  } catch (e) {
    console.warn("kit: theme", e);
  }

  window.kit = { props, standalone, values, vars, theme, mount, onChange, refresh, icon, icons, sprite, esc, annotate, KIT_URL };
})();
