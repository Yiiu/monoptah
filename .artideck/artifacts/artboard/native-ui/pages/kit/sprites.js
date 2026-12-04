/*
 * Kit sprites: the native app's 8x8 pixel faces, copied verbatim, and the logic that picks them.
 *
 *   mascot   crates/monocode-gpui/src/transcript/mascot.rs:10 (REST) and :53 (TALK)
 *            the subagent row mascot; picked by hashing the subagent name (mascot.rs:118).
 *   project  crates/monocode-gpui/src/project_settings.rs:24 (SPRITES)
 *            the project icon; picked by ProjectAppearance::mascot (monocode-core
 *            src/project_appearance.rs:48), coloured by ProjectAppearance::color (:40).
 *   mono     crates/monocode-gpui/src/monos/sprites.json (rest, talk, eyes per name)
 *            the Mono avatar, drawn with shading by monos/avatar.rs:48; picked by name,
 *            falling back to index 1 (ghost) (avatar.rs:49).
 *
 * API
 *   KitSprites.pick(kind, name)               -> sprite index (same rule as the Rust code)
 *   KitSprites.projectColor(projectPath)      -> "#rrggbb" (ProjectAppearance::color)
 *   KitSprites.svg(kind, index, color, sizePx, frame)
 *       kind  'mascot' | 'project' | 'mono'; index from pick() (or a mono name)
 *       color any CSS colour for mascot/project (default currentColor); a "#rrggbb" or
 *             0xrrggbb number for mono (the base colour avatar.rs shades)
 *       frame 'rest' | 'talk' (talk also hops the mascot 1px up, mascot.rs:144)
 *     returns an inline <svg shape-rendering="crispEdges"> string.
 */
(function () {
  "use strict";

  // transcript/mascot.rs:10. "Keep this order in sync with projectMascots.ts: the name hash indexes it."
  const MASCOT_REST = [
    ["..#..#..", ".######.", "##.##.##", "########", ".######.", ".#.##.#.", "#.#..#.#", "........"],
    ["..####..", ".######.", "##.##.##", "########", "########", "########", "########", "#.##.##."],
    ["...#....", ".######.", ".#.##.#.", ".######.", ".#....#.", ".######.", "..#..#..", "........"],
    [".#....#.", ".##..##.", "########", "#.####.#", "########", "###..###", ".######.", "..#..#.."],
    [".######.", "########", "##.##.##", "########", ".##..##.", ".######.", ".#.##.#.", "........"],
    ["#......#", ".#....#.", ".######.", "##.##.##", "########", "#.####.#", "#......#", "........"],
    ["..####..", ".######.", "########", "##.##.##", "########", "...##...", "...##...", "..####.."],
    ["...##...", "..####..", "..#..#..", "..####..", ".######.", ".######.", "##....##", "..####.."],
    ["...#####", "...##.##", "...#####", ".#######", "########", "#####...", ".##.##..", "..#..#.."],
    ["........", "##....##", "#.####.#", "########", "########", ".######.", "##....##", "........"],
  ];
  // transcript/mascot.rs:53
  const MASCOT_TALK = [
    ["..#..#..", ".######.", "##.##.##", "########", ".######.", "#.####.#", ".#....#.", "#......#"],
    ["..####..", ".######.", "#.##.###", "########", "########", "########", "########", ".##.##.#"],
    ["....#...", ".######.", ".#.##.#.", ".######.", ".##..##.", ".######.", ".#....#.", "........"],
    [".#....#.", ".##..##.", "########", "#.####.#", "########", "########", ".######.", ".#....#."],
    [".######.", "########", "##.##.##", "########", ".##..##.", ".######.", ".#....#.", "..####.."],
    ["#......#", "##....##", ".######.", "##.##.##", "########", ".######.", "#.#..#.#", "........"],
    ["........", "..####..", ".######.", "########", "##.##.##", "...##...", "...##...", "..####.."],
    ["...##...", "..####..", "..#..#..", "..####..", ".######.", ".######.", "##....##", "...##..."],
    ["...#####", "...##.##", "...#####", ".#######", "########", "#####...", "..##.##.", "..#...#."],
    ["##....##", "#.####.#", "########", "########", ".######.", "##....##", "#......#", "........"],
  ];

  // project_settings.rs:24 "The original 8x8 project sprites from projectMascots.ts."
  const PROJECT = [
    ["..#..#..", ".######.", "##.##.##", "########", ".######.", ".#.##.#.", "#.#..#.#", "........"],
    ["..####..", ".######.", "##.##.##", "########", "########", "########", "########", "#.##.##."],
    ["...#....", ".######.", ".#.##.#.", ".######.", ".#....#.", ".######.", "..#..#..", "........"],
    [".#....#.", ".##..##.", "########", "#.####.#", "########", "###..###", ".######.", "..#..#.."],
    [".######.", "########", "##.##.##", "########", ".##..##.", ".######.", ".#.##.#.", "........"],
    ["#......#", ".#....#.", ".######.", "##.##.##", "########", "#.####.#", "#......#", "........"],
    ["..####..", ".######.", "########", "##.##.##", "########", "...##...", "...##...", "..####.."],
    ["...##...", "..####..", "..#..#..", "..####..", ".######.", ".######.", "##....##", "..####.."],
    ["...#####", "...##.##", "...#####", ".#######", "########", "#####...", ".##.##..", "..#..#.."],
    ["........", "##....##", "#.####.#", "########", "########", ".######.", "##....##", "........"],
  ];
  // monocode-core src/project_appearance.rs:14 and :11
  const PROJECT_MASCOTS = ["invader", "ghost", "robot", "cat", "skull", "crab", "mushroom", "rocket", "dino", "frog"];
  const PROJECT_COLORS = [0x8b949c, 0x459cf7, 0xea603e, 0xf4bf25, 0x39c363, 0xe45a9f, 0xb168d4, 0x37beb4, 0xef8c39];

  // monos/sprites.json, verbatim.
  const MONO = [
    {"name":"invader","rest":["..#..#..",".######.","##.##.##","########",".######.",".#.##.#.","#.#..#.#","........"],"talk":["..#..#..",".######.","##.##.##","########",".######.","#.####.#",".#....#.","#......#"],"eyes":[[[2,2],[5,2]],[[2,2],[5,2]]]},
    {"name":"ghost","rest":["..####..",".######.","##.##.##","########","########","########","########","#.##.##."],"talk":["..####..",".######.","#.##.###","########","########","########","########",".##.##.#"],"eyes":[[[2,2],[5,2]],[[1,2],[4,2]]]},
    {"name":"robot","rest":["...#....",".######.",".#.##.#.",".######.",".#....#.",".######.","..#..#..","........"],"talk":["....#...",".######.",".#.##.#.",".######.",".##..##.",".######.",".#....#.","........"],"eyes":[[[2,2],[5,2]],[[2,2],[5,2]]]},
    {"name":"cat","rest":[".#....#.",".##..##.","########","#.####.#","########","###..###",".######.","..#..#.."],"talk":[".#....#.",".##..##.","########","#.####.#","########","########",".######.",".#....#."],"eyes":[[[1,3],[6,3]],[[1,3],[6,3]]]},
    {"name":"skull","rest":[".######.","########","##.##.##","########",".##..##.",".######.",".#.##.#.","........"],"talk":[".######.","########","##.##.##","########",".##..##.",".######.",".#....#.","..####.."],"eyes":[[[2,2],[5,2]],[[2,2],[5,2]]]},
    {"name":"crab","rest":["#......#",".#....#.",".######.","##.##.##","########","#.####.#","#......#","........"],"talk":["#......#","##....##",".######.","##.##.##","########",".######.","#.#..#.#","........"],"eyes":[[[2,3],[5,3]],[[2,3],[5,3]]]},
    {"name":"mushroom","rest":["..####..",".######.","########","##.##.##","########","...##...","...##...","..####.."],"talk":["........","..####..",".######.","########","##.##.##","...##...","...##...","..####.."],"eyes":[[[2,3],[5,3]],[[2,4],[5,4]]]},
    {"name":"rocket","rest":["...##...","..####..","..#..#..","..####..",".######.",".######.","##....##","..####.."],"talk":["...##...","..####..","..#..#..","..####..",".######.",".######.","##....##","...##..."],"eyes":[[[3,2],[4,2]],[[3,2],[4,2]]]},
    {"name":"dino","rest":["...#####","...##.##","...#####",".#######","########","#####...",".##.##..","..#..#.."],"talk":["...#####","...##.##","...#####",".#######","########","#####...","..##.##.","..#...#."],"eyes":[[[5,1]],[[5,1]]]},
    {"name":"frog","rest":["........","##....##","#.####.#","########","########",".######.","##....##","........"],"talk":["##....##","#.####.#","########","########",".######.","##....##","#......#","........"],"eyes":[[[1,2],[6,2]],[[1,1],[6,1]]]}
  ];

  // u32 wrapping `h * mul + c` over UTF-16 code units, as the Rust folds do
  // (`encode_utf16().fold(0u32, |h, c| h.wrapping_mul(mul).wrapping_add(c))`).
  function hash(text, mul) {
    let h = 0;
    for (let i = 0; i < text.length; i++) h = (Math.imul(h, mul) + text.charCodeAt(i)) >>> 0;
    return h;
  }

  // ProjectAppearance::mascot fallback (project_appearance.rs:48): hash the folder name.
  function projectFolder(project) {
    const trimmed = project.replace(/[\/\\]+$/, "");
    const last = trimmed.split(/[\/\\]/).pop();
    return last ? last : project;
  }

  function pick(kind, name) {
    name = String(name);
    if (kind === "mascot") return hash(name, 131) % MASCOT_REST.length; // mascot.rs:118-121
    if (kind === "project") {
      const explicit = PROJECT_MASCOTS.indexOf(name); // an explicit appearance.mascot name
      if (explicit >= 0) return explicit;
      return hash(projectFolder(name), 131) % PROJECT_MASCOTS.length; // project_appearance.rs:61
    }
    if (kind === "mono") {
      const i = MONO.findIndex((m) => m.name === name); // avatar.rs:49
      return i >= 0 ? i : 1;
    }
    throw new Error("KitSprites.pick: unknown kind " + kind);
  }

  // ProjectAppearance::color (project_appearance.rs:40): hash the full path with 31, skip the grey.
  function projectColor(project) {
    const h = hash(String(project), 31);
    const c = PROJECT_COLORS[(h % (PROJECT_COLORS.length - 1)) + 1];
    return "#" + c.toString(16).padStart(6, "0");
  }

  // --- colour helpers for the Mono avatar (GPUI Hsla maths) ---
  function parseRgb(color) {
    if (typeof color === "number") return [(color >> 16) & 255, (color >> 8) & 255, color & 255];
    const hex = String(color).replace("#", "");
    const n = parseInt(hex.length === 3 ? hex.replace(/./g, "$&$&") : hex, 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  }
  function toHsl([r, g, b]) {
    r /= 255; g /= 255; b /= 255;
    const max = Math.max(r, g, b), min = Math.min(r, g, b), l = (max + min) / 2;
    if (max === min) return { h: 0, s: 0, l };
    const d = max - min;
    const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
    let h = max === r ? (g - b) / d + (g < b ? 6 : 0) : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    return { h: h / 6, s, l };
  }
  function css({ h, s, l }) {
    const k = (n) => (n + h * 12) % 12;
    const a = s * Math.min(l, 1 - l);
    const f = (n) => l - a * Math.max(-1, Math.min(k(n) - 3, 9 - k(n), 1));
    const to = (v) => Math.round(Math.max(0, Math.min(1, v)) * 255);
    return `rgb(${to(f(0))},${to(f(8))},${to(f(4))})`;
  }
  function hsl(hex) { return toHsl(parseRgb(hex)); }
  // avatar.rs:14
  function tone(c, t) {
    return { h: c.h, s: c.s, l: t >= 0 ? c.l + (1 - c.l) * t : c.l * (1 + t) };
  }
  // avatar.rs:22
  function material(name, x, y, base) {
    switch (name) {
      case "ghost": if (y >= 6) return tone(base, -0.08); break;
      case "robot":
        if (y === 0) return hsl(0xf0d9b1);
        if (y === 2 || y === 3) return tone(base, 0.26);
        if (y === 4) return tone(base, -0.24);
        break;
      case "cat":
        if ((x === 2 || x === 5) && y === 1) return hsl(0xd78f8b);
        if (y <= 1) return tone(base, -0.03);
        if (y === 5 || y === 6) return tone(base, 0.07);
        break;
      case "crab": if (y <= 1) return tone(base, 0.05); break;
      case "mushroom": if (y >= 5) return hsl(0xf1e3be); break;
      case "rocket":
        if (y >= 6) return hsl(0xf9c081);
        if (y === 5) return tone(base, -0.25);
        break;
      case "dino": if (y === 2 && x >= 5) return hsl(0xece0ae); break;
      case "frog": if (y === 4) return tone(hsl(0xf5e7ad), -0.03); break;
    }
    return base;
  }

  const f = (n) => +n.toFixed(4);
  const rect = (x, y, w, h, fill) => `<rect x="${f(x)}" y="${f(y)}" width="${f(w)}" height="${f(h)}" fill="${fill}"/>`;

  // Flat sprite: transcript mascot (filled runs merged, mascot.rs:138) or project mascot
  // (one quad per pixel, project_settings.rs:66). Same picture either way.
  function flat(rows, color, size, hop) {
    let body = "";
    rows.forEach((row, y) => {
      let x = 0;
      while (x < row.length) {
        if (row[x] !== "#") { x++; continue; }
        const begin = x;
        while (x < row.length && row[x] === "#") x++;
        body += rect(begin, y + hop, x - begin, 1, "currentColor");
      }
    });
    return `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 8 8" ` +
      `shape-rendering="crispEdges" overflow="visible" style="color:${color};display:block">${body}</svg>`;
  }

  // Mono avatar (avatar.rs:48), still pose: depth layer, faces, highlights, eyes, mushroom spots.
  // Units are a 16-grid (bounds / 16); `status` "needs-you" adds the badge (avatar.rs:178).
  function mono(index, color, size, talk, status) {
    const sprite = MONO[index];
    const rows = talk ? sprite.talk : sprite.rest;
    const base0 = hsl(color == null ? 0x6f84a3 : color);
    const base = { h: base0.h, s: base0.s * 0.55, l: base0.l + (0.82 - base0.l) * 0.55 }; // avatar.rs:74-76
    const filled = (x, y) => x >= 0 && y >= 0 && rows[y] && rows[y][x] === "#";
    let body = "";
    for (const depth of [true, false]) {
      rows.forEach((row, y) => {
        for (let x = 0; x < row.length; x++) {
          if (row[x] !== "#") continue;
          const face = tone(material(sprite.name, x, y, base), 0.04 + (7 - y) * 0.009 + (3 - x) * 0.006);
          const offset = depth ? 0.14 : 0;
          body += rect(2 + (x + offset) * 1.5, 2 + (y + offset * 0.66) * 1.5, 1.5, 1.5, css(depth ? tone(face, -0.32) : face));
          if (!depth) {
            if (!filled(x, y - 1)) body += rect(2 + x * 1.5, 2 + y * 1.5, 1.5, 0.12, "rgba(255,255,237,0.239)");
            if (!filled(x - 1, y)) body += rect(2 + x * 1.5, 2 + y * 1.5, 0.09, 1.5, "rgba(255,255,237,0.129)");
          }
        }
      });
    }
    for (const [ex, ey] of sprite.eyes[talk ? 1 : 0]) {
      const x = 2 + ex * 1.5, y = 2 + ey * 1.5;
      body += rect(x, y, 1.5, 1.5, sprite.name === "rocket" ? "#243e51" : "#263331");
      body += rect(x + 0.225, y + 0.225, 0.375, 0.375, "rgba(255,255,244,0.749)");
    }
    if (sprite.name === "mushroom") {
      for (const [x, y, w, h] of [[3, 0.42, 0.6, 0.35], [1.65, 1.4, 0.5, 0.38], [5.5, 1.7, 0.35, 0.4]]) {
        body += rect(2 + x * 1.5, 2 + (y + (talk ? 1 : 0)) * 1.5, w * 1.5, h * 1.5, "rgba(255,248,226,0.659)");
      }
    }
    if (status === "needs-you") {
      body += rect(12.5, -2.5, 3, 3, "#ffd24a");
      body += rect(13.25, 0.5, 1.5, 1, "#8c8680");
    }
    return `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 16 16" ` +
      `shape-rendering="crispEdges" overflow="visible" style="display:block">${body}</svg>`;
  }

  function svg(kind, index, color, sizePx, frame, status) {
    const talk = frame === "talk";
    const size = sizePx == null ? 12 : sizePx;
    if (kind === "mascot") {
      const rows = (talk ? MASCOT_TALK : MASCOT_REST)[index];
      return flat(rows, color || "currentColor", size, talk ? -8 / size : 0); // 1px hop, mascot.rs:144
    }
    if (kind === "project") return flat(PROJECT[index], color || "currentColor", size, 0);
    if (kind === "mono") {
      const i = typeof index === "string" ? pick("mono", index) : index;
      return mono(i, color, size, talk, status);
    }
    throw new Error("KitSprites.svg: unknown kind " + kind);
  }

  const KitSprites = {
    mascot: { rest: MASCOT_REST, talk: MASCOT_TALK },
    project: { sprites: PROJECT, names: PROJECT_MASCOTS, colors: PROJECT_COLORS },
    mono: MONO,
    pick,
    projectColor,
    svg,
  };
  if (typeof window !== "undefined") window.KitSprites = KitSprites;
  if (typeof module !== "undefined" && module.exports) module.exports = KitSprites;
})();
