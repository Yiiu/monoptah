/*
 * KitTheme: the native app's colour maths, ported from crates/monocode-gpui so boards paint
 * with the same tokens the app computes. Nothing here is invented; each value cites its source.
 * Paths below are relative to crates/monocode-gpui/src.
 *
 * Inputs (KitTheme.compute(opts); every field optional, defaults are Preferences::default,
 * settings/preferences.rs:170-181):
 *   mode            'dark' | 'light'                 Preferences.theme ("dark")
 *   palette         one of KitTheme.PALETTES ids     Preferences.workspace_theme ("default")
 *   accent          null | '#rrggbb' | preset name   Preferences.accent_color (None); presets are
 *                   ('blue','violet','pink','red','orange','green', settings/pages/appearance.rs:14)
 *   hue             0..360                           Preferences.theme_hue (240)
 *   saturation      0..100                           Preferences.theme_saturation (0)
 *   darkLightness   0..30                            Preferences.theme_dark_lightness (9)
 *   sidebarOpacity  15..100                          Preferences.sidebar_opacity (85)
 *   glass           platform glass (macOS/Windows)   theme.rs:206 GLASS_PLATFORM (true on Windows)
 *   bodyGlass       main-pane glass                  Preferences.body_glass (true)
 *   diffPalette     'default'|'colorblind'|'high-contrast'   Preferences.diff_palette ("default")
 *   desktop         "#rrggbb" kit-only backdrop behind glass windows (see the calibration below)
 *   When hue, saturation and darkLightness are all left out and palette is not "default", they
 *   come from the palette's dark surface, as picking that palette in Settings does
 *   (Preferences::apply_workspace_theme, settings/preferences.rs:252).
 *
 * Outputs (CSS custom properties). Convention: `--x` is a usable CSS colour, `--x-rgb` is an
 * "r, g, b" triple for rgba(var(--x-rgb), a). `--ink` is the one exception: it is the triple,
 * so the app's content(a) is written rgba(var(--ink), a).
 *
 *   --theme-light            1 in light mode, else 0                       theme.rs:84
 *   --glass                  1 when the window paints glass                theme.rs:207 window_glass
 *   --ink                    content ink triple                            theme.rs:118, content() :226
 *   --ink-color              content ink, opaque                           theme.rs:226
 *   --accent, --accent-rgb   accent_color(): custom accent or palette's    theme.rs:119, :218
 *   --picked-accent(-rgb)    picked_accent(): user accent else accent      theme.rs:261
 *   --has-user-accent        1 when an accent is picked                    theme.rs:120-121
 *   --shell, --shell-rgb     shell_fill(): window root, glass alpha        theme.rs:98-111, :428
 *   --shell-alpha            its alpha (sidebar opacity under glass)       theme.rs:104-110
 *   --background-base        background_base(): shell, opaque              theme.rs:451
 *   --pane                   pane_fill(): side panels, classic pane        theme.rs:112-113, :439
 *   --inset-pane             inset_pane_fill(): rounded main card          theme.rs:117-119, :474
 *   --chrome                 inset_chrome_wash(): ink 5% over the shell    theme.rs:471
 *   --chrome-solid           shell_fill().blend(wash), opaque (no glass)   shell/layout.rs:63-66
 *   --rail                   rail_color(): ink 14% over background_base    theme.rs:459
 *   --floating               floating_fill(): opaque popover/modal card    theme.rs:388
 *   --frost                  modal/popover tint over 24px blur (dark)      modal.rs:102-116, :17
 *   --frost-blur             24px under glass in dark, else 0px            modal.rs:17, :110
 *   --composer-fill          composer_fill()                               theme.rs:239
 *   --composer-blur          composer_blur()                               theme.rs:251
 *   --composer-border(-focus) composer_border()                            theme.rs:401
 *   --composer-shadow        composer_shadow() (light only)                theme.rs:309
 *   --selection              text_selection()                              theme.rs:303
 *   --user-bubble            user_bubble_fill(): accent 24% or ink 10%     theme.rs:265
 *   --draft-bubble           draft_bubble_fill()                           theme.rs:269
 *   --draft-bubble-edge      draft_bubble_edge()                           theme.rs:272
 *   --send, --send-ink       send button fill and glyph (enabled)          send_morph.rs:143, theme.rs:277
 *   --send-off, --send-off-ink  the same, disabled                         send_morph.rs:143
 *   --button-primary(-hover), --button-primary-ink   modal primary_button  modal.rs:212
 *   --button-danger(-hover)  modal danger_button / danger()                modal.rs:225, :340
 *   --tab, --tab-hover, --tab-selected   title_tab_fill()                  theme.rs:405
 *   --warning                warning_color()                               theme.rs:326
 *   --running                agent_running_color()                         theme.rs:330
 *   --unread                 agent_unread_color()                          theme.rs:334
 *   --success                success_color()                               theme.rs:338
 *   --danger                 danger_color()                                theme.rs:342
 *   --fail                   failed/cancelled subagent mascot              transcript/mascot.rs:100
 *   --perm-own, --perm-ask, --perm-accept-edits, --perm-auto, --perm-full
 *                            permission_color()                            theme.rs:348
 *   --diff-add, --diff-del   diff palette base                             theme.rs:752
 *   --diff-add-ink, --diff-del-ink        diff_foreground()                theme.rs:762
 *   --diff-add-bg, --diff-del-bg          diff_background(_, false)        theme.rs:769
 *   --diff-add-gutter, --diff-del-gutter  diff_background(_, true)         theme.rs:769
 *   --syntax-<key>           syntax_palette() for keyword, callable, string, type, tag, number,
 *                            comment, property, meta, invalid, heading     theme.rs:713, assets/editor-palettes.json
 */
(function () {
  "use strict";

  // settings/palettes.rs:10. [id, label, dark, light]; each {surface, panel, solid, content, accent}.
  // configure_project reads only content and accent (theme.rs:118-119); surface feeds
  // apply_workspace_theme (settings/preferences.rs:253).
  const P = (surface, panel, solid, content, accent) => ({ surface, panel, solid, content, accent });
  const PALETTES = [
    ["default", "Default", P(0x0d0d0d, 0x060606, 0x141414, 0xebebeb, 0x4da3f5), P(0xf5f5f5, 0xffffff, 0xffffff, 0x2e2e2e, 0x4da3f5)],
    ["harbor", "Harbor", P(0x0b1018, 0x060a10, 0x121a26, 0xdbe4f0, 0x5b9cf2), P(0xeef2f7, 0xffffff, 0xffffff, 0x1b2533, 0x2f6fd0)],
    ["moss", "Moss", P(0x0d110e, 0x070a08, 0x151b17, 0xdde5dc, 0x6fbf73), P(0xf1f4ee, 0xffffff, 0xffffff, 0x1f2a20, 0x3d8a45)],
    ["ember", "Ember", P(0x120e0c, 0x0a0706, 0x1c1613, 0xecdfd6, 0xf08a4b), P(0xf7f2ee, 0xffffff, 0xffffff, 0x2d211b, 0xc75c1e)],
    ["orchid", "Orchid", P(0x110d16, 0x09070c, 0x1a1522, 0xe6def0, 0xb57cf0), P(0xf4f0f8, 0xffffff, 0xffffff, 0x261e33, 0x8048c8)],
    ["tidepool", "Tidepool", P(0x0a1213, 0x050a0b, 0x111c1e, 0xd8e8e8, 0x3fc1b5), P(0xedf5f5, 0xffffff, 0xffffff, 0x162a2b, 0x138a80)],
    ["dune", "Dune", P(0x13110d, 0x0b0a07, 0x1d1a14, 0xebe3d2, 0xd9b25c), P(0xf6f1e7, 0xfffdf8, 0xfffdf8, 0x2e2819, 0xa57d1e)],
    ["rosewood", "Rosewood", P(0x140e10, 0x0b0809, 0x1e1518, 0xefdfe3, 0xe7798f), P(0xf8f0f2, 0xffffff, 0xffffff, 0x2f1f24, 0xc0405c)],
    ["glacier", "Glacier", P(0x0e1114, 0x080a0c, 0x161a1e, 0xe1e7ec, 0x7fb4d9), P(0xf2f5f8, 0xffffff, 0xffffff, 0x20262d, 0x3a7aa8)],
    ["arcade", "Arcade", P(0x0f0b1a, 0x08060f, 0x181229, 0xece6ff, 0xff5fd2), P(0xf5f2fc, 0xffffff, 0xffffff, 0x231a3a, 0xc2189a)],
    ["ink", "Ink", P(0x000000, 0x000000, 0x0a0a0a, 0xf5f5f5, 0x7aa7ff), P(0xffffff, 0xffffff, 0xffffff, 0x000000, 0x0050d8)],
  ];

  // settings/pages/appearance.rs:14 ACCENTS, after the Default swatch.
  const ACCENTS = [
    [0x4da3f5, "Blue"],
    [0x8b5cf6, "Violet"],
    [0xec4899, "Pink"],
    [0xef4444, "Red"],
    [0xf59e0b, "Orange"],
    [0x10b981, "Green"],
  ];

  // assets/editor-palettes.json, embedded verbatim (tools/gen-tokens.mjs refreshes this block).
  // prettier-ignore
  const SYNTAX = /*@editor-palettes*/{"default":{"dark":{"keyword":"#569cd6","callable":"#dcdcaa","string":"#ce9178","type":"#4ec9b0","tag":"#569cd6","number":"#b5cea8","comment":"#6a9955","property":"#9cdcfe","meta":"#dcdcaa","invalid":"#f44747","heading":"#f9a8c9"},"light":{"keyword":"#0000ff","callable":"#795e26","string":"#a31515","type":"#267f99","tag":"#800000","number":"#098658","comment":"#008000","property":"#001080","meta":"#795e26","invalid":"#cd3131","heading":"#be185d"}},"harbor":{"dark":{"keyword":"#bb9af7","callable":"#7aa2f7","string":"#9ece6a","type":"#2ac3de","tag":"#f7768e","number":"#ff9e64","comment":"#6b7599","property":"#73daca","meta":"#89ddff","invalid":"#ff7a93","heading":"#a3b6ff"},"light":{"keyword":"#7847bd","callable":"#2e7de9","string":"#587539","type":"#007197","tag":"#c64343","number":"#b15c00","comment":"#6c7594","property":"#387068","meta":"#006a83","invalid":"#c64343","heading":"#3b4fb8"}},"moss":{"dark":{"keyword":"#e67e80","callable":"#a7c080","string":"#dbbc7f","type":"#83c092","tag":"#e69875","number":"#d699b6","comment":"#859289","property":"#7fbbb3","meta":"#9da9a0","invalid":"#f85552","heading":"#c3d98a"},"light":{"keyword":"#e0444a","callable":"#5f7a00","string":"#9a7400","type":"#2b8a65","tag":"#c4621a","number":"#a3529b","comment":"#7a8778","property":"#2f7fae","meta":"#6e7a70","invalid":"#d0353b","heading":"#5d7a1c"}},"ember":{"dark":{"keyword":"#fe8019","callable":"#8ec07c","string":"#b8bb26","type":"#fabd2f","tag":"#fb4934","number":"#d3869b","comment":"#928374","property":"#83a598","meta":"#a89984","invalid":"#ff6b5b","heading":"#f3a37a"},"light":{"keyword":"#af3a03","callable":"#427b58","string":"#79740e","type":"#b57614","tag":"#9d0006","number":"#8f3f71","comment":"#7c6f64","property":"#076678","meta":"#665c54","invalid":"#cc241d","heading":"#a8461f"}},"orchid":{"dark":{"keyword":"#cba6f7","callable":"#89b4fa","string":"#a6e3a1","type":"#f9e2af","tag":"#f38ba8","number":"#fab387","comment":"#7f849c","property":"#b4befe","meta":"#94e2d5","invalid":"#ff8fab","heading":"#f2a2d6"},"light":{"keyword":"#8839ef","callable":"#1e66f5","string":"#2f7d1e","type":"#b06a00","tag":"#d20f39","number":"#c94f05","comment":"#7c7f93","property":"#5a65d6","meta":"#137a85","invalid":"#d20f39","heading":"#a83a85"}},"tidepool":{"dark":{"keyword":"#f28f6b","callable":"#5fd4e0","string":"#a8e6a1","type":"#ffd580","tag":"#7fdcd3","number":"#c4a7ff","comment":"#6f8d8f","property":"#8ad0e8","meta":"#8aa3a4","invalid":"#ff7a7a","heading":"#8ad0e8"},"light":{"keyword":"#c2502b","callable":"#0b7a8a","string":"#3c7d2a","type":"#8a6500","tag":"#0f7a71","number":"#6b4fc4","comment":"#6b8285","property":"#1d6f8f","meta":"#5b7072","invalid":"#c82828","heading":"#1d6f8f"}},"dune":{"dark":{"keyword":"#957fb8","callable":"#7e9cd8","string":"#98bb6c","type":"#7aa89f","tag":"#e46876","number":"#d27e99","comment":"#8a8170","property":"#e6c384","meta":"#a6a69c","invalid":"#ff5d62","heading":"#e5a86c"},"light":{"keyword":"#624c83","callable":"#4d699b","string":"#6f894e","type":"#597b75","tag":"#c84053","number":"#b35b79","comment":"#7d7465","property":"#8c6914","meta":"#716e61","invalid":"#e82424","heading":"#9c5a1c"}},"rosewood":{"dark":{"keyword":"#eb6f92","callable":"#ebbcba","string":"#f6c177","type":"#9ccfd8","tag":"#e7798f","number":"#ea9a97","comment":"#7d7891","property":"#c4a7e7","meta":"#908caa","invalid":"#ff5c7a","heading":"#f0b38a"},"light":{"keyword":"#b4637a","callable":"#b0605c","string":"#a86a0f","type":"#286983","tag":"#c0405c","number":"#9a4d2a","comment":"#797593","property":"#7a5f9b","meta":"#6e6a86","invalid":"#b4233c","heading":"#a3502a"}},"glacier":{"dark":{"keyword":"#81a1c1","callable":"#88c0d0","string":"#a3be8c","type":"#8fbcbb","tag":"#d08770","number":"#b48ead","comment":"#7b88a1","property":"#a7c2dc","meta":"#7f97b8","invalid":"#bf616a","heading":"#b9c8e8"},"light":{"keyword":"#3a6d9f","callable":"#2b7a8c","string":"#4f7a34","type":"#2a7a76","tag":"#b25a2e","number":"#7b4f8a","comment":"#6b7689","property":"#44598f","meta":"#5a6a80","invalid":"#b0353f","heading":"#44598f"}},"arcade":{"dark":{"keyword":"#ff5fd2","callable":"#5ff2ff","string":"#ffd35f","type":"#b38cff","tag":"#ff8f5f","number":"#f97e72","comment":"#7d71a8","property":"#72f1b8","meta":"#8d86c9","invalid":"#ff4f6d","heading":"#ffd35f"},"light":{"keyword":"#c2189a","callable":"#0a7f90","string":"#8a5a00","type":"#6a3fd1","tag":"#c2410c","number":"#c2304a","comment":"#7a6f99","property":"#0f7a55","meta":"#6b6390","invalid":"#c81e3a","heading":"#9a6608"}},"ink":{"dark":{"keyword":"#7aa7ff","callable":"#ffffff","string":"#a8a8a8","type":"#d6d6d6","tag":"#7aa7ff","number":"#9cc0ff","comment":"#7a7a7a","property":"#d6d6d6","meta":"#8f8f8f","invalid":"#ff6b6b","heading":"#ffffff"},"light":{"keyword":"#0050d8","callable":"#000000","string":"#5a5a5a","type":"#333333","tag":"#0050d8","number":"#0040b0","comment":"#767676","property":"#2a2a2a","meta":"#6a6a6a","invalid":"#c00000","heading":"#000000"}}}/*@end*/;
  const SYNTAX_KEYS = ["keyword", "callable", "string", "type", "tag", "number", "comment", "property", "meta", "invalid", "heading"]; // theme.rs:709

  // settings/preferences.rs:170-181
  const DEFAULTS = {
    mode: "dark",
    palette: "default",
    accent: null,
    hue: 240,
    saturation: 0,
    darkLightness: 9,
    sidebarOpacity: 85,
    glass: true,
    bodyGlass: true,
    diffPalette: "default",
    desktop: "#080808",
  };

  /*
   * --desktop (kit only, not an app value): what the Windows compositor shows through the glass
   * window. The app asks for WindowBackgroundAppearance::Blurred (theme.rs:211, Acrylic) and
   * paints shell_fill() at sidebar_opacity over it (shell.rs:10054), so the colour a capture
   * shows is shell over the blurred desktop. Window boards paint --desktop behind the window
   * and let CSS alpha-blend --shell over it.
   *
   * Calibration (2026-12-04): Native Dev, default Preferences, default layout (boxy,
   * workspace.rs:529), Windows 11 at 100%, capture mono-shots/kit/smoke-first.png (1920x1200):
   *   sidebar  #151515   main pane #151515   title bar #151515   composer field #1c1c1c
   *   selected title tab #2a2a2a            pixels outside the window frame #070707-#080808
   * shell = #171717 at 0.85, so 0.85*23 + 0.15*D = 21 gives D ~ 7..10; #080808 reproduces
   * #151515 for the shell, #151515 for the boxy main pane (pane_fill 0.28 over it),
   * #1c1c1c for content(0.03) and #2b2b2b for content(0.10).
   * The installed app's capture (mono-shots/app.png, rounded layout, the user's own theme
   * settings) samples chrome #181818 and main card #0d0d0d. The default theme cannot produce
   * #0d0d0d over any desktop (0.85*23 alone is 19.6), so that capture is not used for the
   * default; it is listed on tokens/glass.html.
   */

  // ---------- GPUI colour maths (vendor/gpui-pre/src/color.rs) ----------
  const hsla = (h, s, l, a) => ({ h, s, l, a: a == null ? 1 : a });
  // Rgba -> Hsla, color.rs:678
  function fromRgb({ r, g, b, a }) {
    const max = Math.max(r, g, b), min = Math.min(r, g, b), delta = max - min;
    const l = (max + min) / 2;
    const s = l === 0 || l === 1 ? 0 : l < 0.5 ? delta / (2 * l) : delta / (2 - 2 * l);
    const rem = (x, m) => ((x % m) + m) % m;
    const h = delta === 0 ? 0 : max === r ? rem((g - b) / delta, 6) / 6 : max === g ? ((b - r) / delta + 2) / 6 : ((r - g) / delta + 4) / 6;
    return { h, s, l, a: a == null ? 1 : a };
  }
  // Hsla -> Rgba, color.rs:195
  function toRgb({ h, s, l, a }) {
    const c = (1 - Math.abs(2 * l - 1)) * s;
    const x = c * (1 - Math.abs(((h * 6) % 2) - 1));
    const m = l - c / 2, cm = c + m, xm = x + m;
    let rgb;
    switch (Math.floor(h * 6)) {
      case 0: case 6: rgb = [cm, xm, m]; break;
      case 1: rgb = [xm, cm, m]; break;
      case 2: rgb = [m, cm, xm]; break;
      case 3: rgb = [m, xm, cm]; break;
      case 4: rgb = [xm, m, cm]; break;
      default: rgb = [cm, m, xm];
    }
    const cl = (v) => Math.max(0, Math.min(1, v));
    return { r: cl(rgb[0]), g: cl(rgb[1]), b: cl(rgb[2]), a };
  }
  // gpui::rgb(0xrrggbb)
  const rgb = (n) => fromRgb({ r: ((n >> 16) & 255) / 255, g: ((n >> 8) & 255) / 255, b: (n & 255) / 255, a: 1 });
  const withAlpha = (c, a) => ({ ...c, a });
  const opacity = (c, f) => ({ ...c, a: c.a * Math.max(0, Math.min(1, f)) }); // color.rs:637
  // Hsla::blend, color.rs:580: keeps self's alpha.
  function blend(self, other) {
    if (other.a >= 1) return other;
    if (other.a <= 0) return self;
    const a = toRgb(self), b = toRgb(other);
    return fromRgb({ r: a.r * (1 - b.a) + b.r * b.a, g: a.g * (1 - b.a) + b.g * b.a, b: a.b * (1 - b.a) + b.b * b.a, a: a.a });
  }
  const white = (a) => hsla(0, 0, 1, a); // theme.rs:702
  const black = (a) => hsla(0, 0, 0, a); // theme.rs:705

  // ---------- CSS output ----------
  const byte = (v) => Math.round(v * 255);
  const triple = (c) => { const x = toRgb(c); return `${byte(x.r)}, ${byte(x.g)}, ${byte(x.b)}`; };
  const hex6 = (n) => "#" + n.toString(16).padStart(6, "0");
  function css(c) {
    const x = toRgb(c);
    if (x.a >= 1) return "#" + [x.r, x.g, x.b].map((v) => byte(v).toString(16).padStart(2, "0")).join("");
    return `rgba(${byte(x.r)}, ${byte(x.g)}, ${byte(x.b)}, ${+x.a.toFixed(3)})`;
  }

  function palette(id, light) {
    const row = PALETTES.find((r) => r[0] === id) || PALETTES[0]; // palettes.rs:211
    return light ? row[3] : row[2];
  }

  function parseAccent(accent) {
    if (accent == null || accent === "" || accent === "default") return null;
    const preset = ACCENTS.find(([, name]) => name.toLowerCase() === String(accent).toLowerCase());
    if (preset) return preset[0];
    // theme.rs:120-122: only a 7-character "#rrggbb" counts.
    const s = String(accent);
    if (s.length !== 7) return null;
    const n = parseInt(s.replace(/^#+/, ""), 16);
    return Number.isNaN(n) ? null : n;
  }

  function diffPalette(name, light) {
    // theme.rs:752
    if (name === "colorblind") return light ? [0x0969da, 0xbc4c00, 0x0550ae, 0x953800] : [0x388bfd, 0xdb6d28, 0x79c0ff, 0xffa657];
    if (name === "high-contrast") return light ? [0x0550ae, 0x953800, 0x032563, 0x471700] : [0x58a6ff, 0xf0883e, 0xcae8ff, 0xffdfb6];
    return light ? [0x10b981, 0xf43f5e, 0x047857, 0xbe123c] : [0x10b981, 0xf43f5e, 0x6ee7b7, 0xfda4af];
  }

  function syntaxPalette(theme, light) {
    // theme.rs:713
    const p = SYNTAX[theme] || SYNTAX["default"];
    const side = p && p[light ? "light" : "dark"];
    return SYNTAX_KEYS.map((key) => {
      const v = side && side[key];
      const n = parseInt(String(v || "#ebebeb").replace(/^#+/, ""), 16);
      return Number.isNaN(n) ? 0xebebeb : n;
    });
  }

  function resolve(opts) {
    const o = { ...DEFAULTS };
    for (const k of Object.keys(DEFAULTS)) if (opts && opts[k] !== undefined) o[k] = opts[k];
    if (opts && opts.lightness !== undefined && opts.darkLightness === undefined) o.darkLightness = opts.lightness;
    const unset = !opts || (opts.hue === undefined && opts.saturation === undefined && opts.darkLightness === undefined && opts.lightness === undefined);
    if (unset && o.palette !== "default") {
      // Preferences::apply_workspace_theme, settings/preferences.rs:252
      const c = rgb(palette(o.palette, false).surface);
      o.hue = Math.round(c.h * 360);
      o.saturation = Math.round(c.s * 100);
      o.darkLightness = Math.min(30, Math.round(c.l * 100));
    }
    for (const k of ["hue", "saturation", "darkLightness", "sidebarOpacity"]) o[k] = Number(o[k]);
    for (const k of ["glass", "bodyGlass"]) o[k] = o[k] === true || o[k] === "true" || o[k] === 1 || o[k] === "1" || o[k] === "on";
    return o;
  }

  function compute(opts) {
    const o = resolve(opts);
    const light = o.mode === "light"; // theme.rs:84 (no "system" in the kit)
    const pal = palette(o.palette, light);
    const glass = o.glass && !light; // theme.rs:207 window_glass

    // theme.rs:98-111
    const shell = hsla(
      Math.min(o.hue, 360) / 360,
      Math.min(o.saturation, 100) / 100,
      light ? 0.97 : Math.min(o.darkLightness, 30) / 100,
      glass ? Math.max(15, Math.min(100, o.sidebarOpacity)) / 100 : 1,
    );
    const pane = withAlpha(shell, glass && o.bodyGlass ? 0.28 : 1); // theme.rs:112-113
    const insetPane = { ...shell, l: light ? 1 : shell.l * 0.45, a: glass && o.bodyGlass ? 0 : 1 }; // theme.rs:117-119
    const custom = parseAccent(o.accent);
    const ink = rgb(pal.content);
    const accent = rgb(custom == null ? pal.accent : custom);
    const userAccent = custom == null ? null : rgb(custom);
    const content = (a) => withAlpha(ink, a); // theme.rs:226

    const backgroundBase = withAlpha(shell, 1); // theme.rs:451
    const wash = content(0.05); // theme.rs:471
    // theme.rs:459: ink 14% over the opaque base, opaque.
    const rail = (() => {
      const b = toRgb(backgroundBase), i = toRgb(content(1));
      const mix = (x, y) => x + (y - x) * 0.14;
      return fromRgb({ r: mix(b.r, i.r), g: mix(b.g, i.g), b: mix(b.b, i.b), a: 1 });
    })();
    // theme.rs:388
    const floating = (() => {
      let f = light ? insetPane : pane;
      f = { ...f };
      if (light) f.l = Math.max(f.l, 0.995);
      f.a = 1;
      return f;
    })();
    const picked = userAccent || accent; // theme.rs:261

    // theme.rs:277 primary_action
    function primaryAction(enabled) {
      if (!userAccent) return null;
      if (!enabled) return [opacity(userAccent, 0.28), content(0.35)];
      const c = toRgb(userAccent);
      const lin = (v) => (v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4));
      const lum = 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
      return [userAccent, lum > 0.179 ? black(1) : white(1)];
    }
    // send_morph.rs:143
    function send(enabled) {
      const pair = primaryAction(enabled);
      if (pair) return pair;
      const solid = light ? black : white;
      const inkFn = light ? white : black;
      return [solid(enabled ? 1 : 0.3), inkFn(enabled ? 1 : 0.4)];
    }
    const [sendOn, sendOnInk] = send(true);
    const [sendOff, sendOffInk] = send(false);

    const danger = rgb(light ? 0xdc2626 : 0xf87171); // theme.rs:342
    const modalDanger = (a) => hsla(0, 0.66, light ? 0.5 : 0.47, a); // modal.rs:340
    const diff = diffPalette(o.diffPalette, light);
    const strong = o.diffPalette === "high-contrast";
    const syntax = syntaxPalette(o.palette, light);
    const primaryInk = withAlpha(floating, 1); // modal.rs:216

    const vars = {
      "--theme-light": light ? "1" : "0",
      "--glass": glass ? "1" : "0",
      "--ink": triple(ink),
      "--ink-color": css(ink),
      "--accent": css(accent),
      "--accent-rgb": triple(accent),
      "--picked-accent": css(picked),
      "--picked-accent-rgb": triple(picked),
      "--has-user-accent": userAccent ? "1" : "0",
      "--shell": css(shell),
      "--shell-rgb": triple(shell),
      "--shell-alpha": String(+shell.a.toFixed(3)),
      "--background-base": css(backgroundBase),
      "--pane": css(pane),
      "--inset-pane": css(insetPane),
      "--chrome": css(wash),
      "--chrome-solid": css(blend(backgroundBase, wash)),
      "--rail": css(rail),
      "--floating": css(floating),
      "--frost": light || !o.glass ? css(floating) : css(withAlpha(pane, 0.55)),
      "--frost-blur": light || !o.glass ? "0px" : "24px",
      "--composer-fill": light ? css(backgroundBase) : css(content(0.03)),
      "--composer-blur": light ? "0px" : "24px",
      "--composer-border": css(content(0.1)),
      "--composer-border-focus": css(content(0.2)),
      "--composer-shadow": light ? "0 1px 2px rgba(0, 0, 0, 0.04), 0 6px 20px -4px rgba(0, 0, 0, 0.07)" : "none",
      "--selection": css(opacity(accent, light ? 0.2 : 0.35)),
      "--user-bubble": css(userAccent ? opacity(userAccent, 0.24) : content(0.1)),
      "--draft-bubble": css(userAccent ? opacity(userAccent, 0.08) : content(0.04)),
      "--draft-bubble-edge": css(userAccent ? opacity(userAccent, 0.38) : content(0.3)),
      "--send": css(sendOn),
      "--send-ink": css(sendOnInk),
      "--send-off": css(sendOff),
      "--send-off-ink": css(sendOffInk),
      "--button-primary": css(content(0.92)),
      "--button-primary-hover": css(content(0.8)),
      "--button-primary-ink": css(primaryInk),
      "--button-danger": css(modalDanger(1)),
      "--button-danger-hover": css(modalDanger(0.85)),
      "--tab": css(content(0.04)),
      "--tab-hover": css(content(0.07)),
      "--tab-selected": css(content(0.1)),
      "--warning": hex6(light ? 0xb45309 : 0xfbbf24),
      "--running": hex6(light ? 0x2168b7 : 0x4da3f5),
      "--unread": hex6(light ? 0x0f766e : 0x2dd4bf),
      "--success": hex6(light ? 0x059669 : 0x34d399),
      "--danger": css(danger),
      "--fail": "#f87171",
      "--perm-own": css(content(0.6)),
      "--perm-ask": css(accent),
      "--perm-accept-edits": hex6(light ? 0x13917c : 0x3fbfa8),
      "--perm-auto": hex6(light ? 0x7c5cd6 : 0xa78bfa),
      "--perm-full": css(danger),
      "--diff-add": hex6(diff[0]),
      "--diff-del": hex6(diff[1]),
      "--diff-add-ink": hex6(diff[2]),
      "--diff-del-ink": hex6(diff[3]),
      "--diff-add-bg": css(withAlpha(rgb(diff[0]), strong ? 0.28 : 0.15)),
      "--diff-del-bg": css(withAlpha(rgb(diff[1]), strong ? 0.28 : 0.15)),
      "--diff-add-gutter": css(withAlpha(rgb(diff[0]), strong ? 0.45 : 0.25)),
      "--diff-del-gutter": css(withAlpha(rgb(diff[1]), strong ? 0.45 : 0.25)),
    };
    SYNTAX_KEYS.forEach((k, i) => (vars["--syntax-" + k] = hex6(syntax[i])));
    vars["--desktop"] = /^#[0-9a-f]{6}$/i.test(String(o.desktop)) ? String(o.desktop).toLowerCase() : DEFAULTS.desktop;
    vars["--window-blur"] = glass ? "24px" : "0px";
    return vars;
  }

  // Board parameters: window.ryugiProps / window.ryugiTweaks may carry mode, palette, accent,
  // hue, saturation, lightness (or darkLightness), sidebarOpacity, glass, bodyGlass, diffPalette.
  function boardOptions() {
    const g = typeof window !== "undefined" ? window : {};
    const out = {};
    for (const src of [g.ryugiProps, g.ryugiTweaks]) {
      if (!src || typeof src !== "object") continue;
      for (const k of [...Object.keys(DEFAULTS), "lightness"]) if (src[k] !== undefined && src[k] !== "") out[k] = src[k];
    }
    return out;
  }

  function apply(el, opts) {
    el = el || (typeof document !== "undefined" ? document.documentElement : null);
    const merged = { ...boardOptions(), ...(opts || {}) };
    const vars = compute(merged);
    for (const [k, v] of Object.entries(vars)) el.style.setProperty(k, v);
    el.setAttribute("data-appearance", merged.mode === "light" ? "light" : "dark");
    return vars;
  }

  // Where each output comes from (the same list as the header), for the token sheets.
  const SOURCES = {
    "--ink": "theme.rs:226 content()",
    "--ink-color": "theme.rs:226 content(1)",
    "--accent": "theme.rs:119 accent_color()",
    "--picked-accent": "theme.rs:261 picked_accent()",
    "--shell": "theme.rs:98 shell_fill()",
    "--background-base": "theme.rs:451 background_base()",
    "--pane": "theme.rs:112 pane_fill()",
    "--inset-pane": "theme.rs:117 inset_pane_fill()",
    "--chrome": "theme.rs:471 inset_chrome_wash()",
    "--chrome-solid": "shell/layout.rs:63 shell.blend(wash)",
    "--rail": "theme.rs:459 rail_color()",
    "--floating": "theme.rs:388 floating_fill()",
    "--frost": "modal.rs:102 card surface",
    "--composer-fill": "theme.rs:239 composer_fill()",
    "--composer-border": "theme.rs:401 composer_border()",
    "--composer-border-focus": "theme.rs:401 composer_border(focused)",
    "--selection": "theme.rs:303 text_selection()",
    "--user-bubble": "theme.rs:265 user_bubble_fill()",
    "--draft-bubble": "theme.rs:269 draft_bubble_fill()",
    "--draft-bubble-edge": "theme.rs:272 draft_bubble_edge()",
    "--send": "send_morph.rs:143 enabled fill",
    "--send-ink": "send_morph.rs:143 enabled glyph",
    "--send-off": "send_morph.rs:143 disabled fill",
    "--send-off-ink": "send_morph.rs:143 disabled glyph",
    "--button-primary": "modal.rs:212 primary_button",
    "--button-primary-hover": "modal.rs:212 primary hover",
    "--button-primary-ink": "modal.rs:216 primary label",
    "--button-danger": "modal.rs:340 danger()",
    "--button-danger-hover": "modal.rs:340 danger(0.85)",
    "--tab": "theme.rs:405 title_tab_fill()",
    "--tab-hover": "theme.rs:405 hovered",
    "--tab-selected": "theme.rs:405 selected",
    "--warning": "theme.rs:326 warning_color()",
    "--running": "theme.rs:330 agent_running_color()",
    "--unread": "theme.rs:334 agent_unread_color()",
    "--success": "theme.rs:338 success_color()",
    "--danger": "theme.rs:342 danger_color()",
    "--fail": "transcript/mascot.rs:100",
    "--perm-own": "theme.rs:348 permission_color(Own)",
    "--perm-ask": "theme.rs:348 Ask",
    "--perm-accept-edits": "theme.rs:348 AcceptEdits",
    "--perm-auto": "theme.rs:348 Auto",
    "--perm-full": "theme.rs:348 Full",
    "--diff-add": "theme.rs:752 diff palette",
    "--diff-del": "theme.rs:752 diff palette",
    "--diff-add-ink": "theme.rs:762 diff_foreground()",
    "--diff-del-ink": "theme.rs:762 diff_foreground()",
    "--diff-add-bg": "theme.rs:769 diff_background()",
    "--diff-del-bg": "theme.rs:769 diff_background()",
    "--diff-add-gutter": "theme.rs:769 gutter",
    "--diff-del-gutter": "theme.rs:769 gutter",
    "--desktop": "kit only: calibrated backdrop (theme.js)",
    "--window-blur": "kit only: Acrylic stand-in",
  };
  SYNTAX_KEYS.forEach((k) => (SOURCES["--syntax-" + k] = "theme.rs:713 · editor-palettes.json"));

  const KitTheme = {
    DEFAULTS,
    SOURCES,
    PALETTES: PALETTES.map(([id, label, dark, light]) => ({ id, label, dark, light })),
    ACCENTS: ACCENTS.map(([value, label]) => ({ value: hex6(value), label })),
    SYNTAX_KEYS,
    compute,
    apply,
    boardOptions,
  };
  if (typeof window !== "undefined") window.KitTheme = KitTheme;
  if (typeof module !== "undefined" && module.exports) module.exports = KitTheme;
})();
