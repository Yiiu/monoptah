/* Shared fictional Windows window used by the screen comparisons. */
(() => {
  "use strict";

  const S = kit.c.shell;
  // GPUI hashes the canonical Windows path for the project mascot color.
  const demoProjectPath = String.raw`\\?\C:\dev\monoptah`;
  const appWindows = {
    w: 1904,
    h: 1192,
    platform: "windows",
    sidebarWidth: 260,
    rightWidth: 326,
  };
  const sessions = [
    { id: "charts", title: "Native visuals · Charts inside an answer", provider: "claude", age: "28m" },
    { id: "controls", title: "Native visuals · Controls, charts and 3D", provider: "codex", age: "31m" },
  ];
  const specialTabs = [
    { id: "search", title: "Search", kind: "search" },
    { id: "new", title: "New session", provider: "codex" },
    { id: "tools", title: "Native chat · Markdown and tools", provider: "codex" },
  ];
  const tabIds = ["charts", "search", "new", "controls", "tools"];
  const nav = ["Today", "New", "Inbox", "Notes", "Automations", "Contributors"];
  const files = [
    ".agents", ".artideck", ".claude", ".codex", ".devcontainer", ".github", ".trellis", "crates", "docs",
    "host", "mobile", "output", "public", "scripts", "src", "src-tauri", "tests", "vendor", "web",
  ].map(name => ({ name, dir: true })).concat([
    ".gitattributes", ".gitignore", "AGENTS.md", "Cargo.lock", "Cargo.toml", "CHANGELOG.md", "CLAUDE.md",
    "CODE_OF_CONDUCT.md", "CONTEXT.md", "CONTRIBUTING.md", "index.html", "LICENSE", "mono-chat.html", "NOTICE",
    "package-lock.json", "package.json", "playwright.config.ts",
  ].map(name => ({ name })));

  function sidebar(layout, active, rows, searchOn, navActive) {
    const selected = rows.map(row => ({ ...row, st: row.st || (active === row.id ? "selected" : "") }));
    if (layout === "tree") {
      return S.treeSidebar({
        search: { st: searchOn ? "selected" : "" },
        projects: S.treeProject({ name: "monoptah", path: demoProjectPath, open: true, st: "selected" }) +
          selected.map((row, index) => S.treeSession({ ...row, last: index === selected.length - 1 })).join(""),
      });
    }
    return S.focusedSidebar({
      header: { path: demoProjectPath, searchOn },
      nav: nav.map(label => ({
        label,
        st: label === navActive ? "selected" : "",
        trailing: label === "New" ? "Ctrl+T" : label === "Notes" ? 0 : undefined,
      })),
      sessions: [{ title: "Today", rows: selected, filter: true }],
      spaces: { projects: [demoProjectPath] },
    });
  }

  function tabs(active, rows, selectedIds) {
    const byId = new Map([...rows, ...specialTabs].map(tab => [tab.id, tab]));
    return {
      tabs: selectedIds.filter(id => byId.has(id)).map(id => ({
        width: 224,
        fade: true,
        ...byId.get(id),
        st: id === active ? "selected" : "",
      })),
    };
  }

  function explorer({ rows = files, selected = "", hover } = {}) {
    return S.explorerToolbar(hover) + S.explorerRoot("monoptah") + `<div class="sc-explorer">${rows.map(row =>
      S.explorerRow({ ...row, st: row.st || (row.name === selected ? "selected" : "") }),
    ).join("")}</div>`;
  }

  function viewport(html, overlay = "") {
    return `<div class="sc-viewport kit-desktop">${html}${overlay}</div>`;
  }

  // `active` selects a fixture tab/session. Pass native shell options to replace any region.
  function frame({ layout = "focused", style = "boxy", active = "charts", sessionRows = sessions,
    openTabs = tabIds, overlay = "", searchOn = false, navActive = active === "new" ? "New" : "", ...overrides } = {}) {
    const opts = {
      ...appWindows,
      layout,
      style,
      sidebar: sidebar(layout, active, sessionRows, searchOn, navActive),
      right: explorer(),
      tabs: tabs(active, sessionRows, openTabs),
      footer: active === "charts" ? { usage: { provider: "claude", label: "usage unavailable" } } : {},
      ...overrides,
      corner: { stat: ["1,852", "0"], label: false, dot: true, ...overrides.corner },
    };
    return viewport(S.frame(opts), overlay);
  }

  kit.screens = { frame, viewport, explorer, appWindows };
})();
