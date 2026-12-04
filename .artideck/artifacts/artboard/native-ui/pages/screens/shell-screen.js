(() => {
  "use strict";
  const S = kit.c.shell;
  const C = kit.c.chat;
  const sessionRows = [
    { id: "charts", title: "Native visuals · Charts inside an answer", provider: "claude", age: "34m", activity: "done" },
    { id: "controls", title: "Native visuals · Controls, charts and 3D", provider: "codex", age: "34m", activity: "done" },
  ];

  const topFolders = [".agents", ".artideck", ".claude", ".codex", ".devcontainer", ".github", ".trellis", "crates"];
  const rootFolders = ["host", "mobile", "output", "public", "scripts", "src", "src-tauri", "tests", "vendor", "web"];
  const rootFiles = [".gitattributes", ".gitignore", "AGENTS.md", "Cargo.lock", "Cargo.toml", "CHANGELOG.md", "CLAUDE.md", "CODE_OF_CONDUCT.md", "CONTEXT.md", "CONTRIBUTING.md", "index.html", "LICENSE", "mono-chat.html", "NOTICE", "package-lock.json", "package.json", "playwright.config.ts"];
  const docsFolders = ["adr", "native", "guides"];
  const docsFiles = ["agent-access.md", "building.md", "checkpoint-notes.md", "cloud-workspaces.md", "composer-basics.md", "container-setup.html", "git-conventions.md", "install.md", "keyboard.md", "linux-runner.md", "providers.md", "remote-access.md", "shell-preview.jpg", "terminal-layout.md", "transcript.md"];
  const folder = (name) => ({ name, dir: true, git: [".artideck", ".trellis"].includes(name) ? "untracked" : undefined });

  function explorer(expanded) {
    const children = expanded ? [
      ...docsFolders.map(name => ({ name, dir: true, depth: 1, st: name === "native" ? "hover" : "" })),
      ...docsFiles.map(name => ({ name, depth: 1 })),
    ] : [];
    const rows = [...topFolders.map(folder), { name: "docs", dir: true, open: expanded }, ...children, ...rootFolders.map(folder), ...rootFiles.map(name => ({ name }))];
    return kit.screens.explorer({ rows, selected: "docs" });
  }

  const subjects = [
    "Close out the Windows checkpoint tasks", "Archive the workspace recovery tasks",
    "End the turn when the local runner exits", "Archive agent overview follow-ups",
    "Redesign the Native composer controls", "Resolve the selected model in completion",
    "Recover unsent replies after reconnecting", "Make the stop status visible in chat",
    "Align the Native visual fixtures", "Restore composer drafts across tabs",
    "Accept local folders as chat references", "Reuse the checkpoint index",
    "Coalesce updates to the review pane", "Use the selected model in Operator mode",
    "Read git status and diff counts together", "Batch review updates per project",
    "Keep local Windows turns recoverable", "Archive the finished smoke test tasks",
    "Make sidebar row states consistent", "Recover stalled tool runs on Windows",
    "Add project sessions to the Tree sidebar", "Reuse transcript row measurements",
    "Restore rapid scrolling for long threads", "Redesign the agent overview",
    "Clip code blocks to the main pane", "Keep provider status stable across tabs",
  ];
  function history() {
    const color = "#85c6ff"; // History lane and reference pill tint, history.rs:766.
    const names = {
      0: "main", 4: "native-v0.61.0", 5: "feat/composer-controls", 8: "native-v0.60.0",
      16: "native-v0.59.0", 19: "native-v0.58.0", 22: "native-v0.57.1", 23: "native-v0.57.0",
    };
    const rows = subjects.map((subject, i) => S.historyRow({
      subject, author: "Sam", head: i === 0, st: i === 5 ? "hover" : "",
      sha: (0x842b721 + 0x220ff * i).toString(16).slice(-7),
      date: i < 2 ? "Dec 4" : i < 4 ? "Dec 1" : `Nov ${30 - Math.floor((i - 4) / 3)}`,
      ref: names[i] && { name: names[i], local: i === 0 || i === 5, color },
      lane: { first: i === 0, last: i === subjects.length - 1, color },
    })).join("");
    return `<div class="sh-screen-pane">${S.historyHeader("main")}${rows}</div>`;
  }

  const changeGroups = [
    ["design/native-ui", [".gitignore", "check.jsonl", "design.md", "implement.jsonl", "implement.md", "README.md", "task.json"]],
    ["design/native-ui/components", ["approval.html", "chat.css", "composer.html", "fold.html", "notification.html", "send.html", "tokens.css", "provider-menu.html", "history.html", "changes.html", "terminal.html"]],
    ["design/native-ui/components/icons", ["codex.svg", "claude.svg", "cursor.svg", "grok.svg", "hermes.svg", "opencode.svg", "picker.css", "picker.js", "preview.html"]],
    ["design/native-ui/screens", ["focused.html", "tree.html", "session.html", "search.html", "appearance.html", "chat.html", "providers.html", "screen-tokens.css", "screen-warning.png", "preview.png"]],
    ["docs/native", ["app-shell.md", "capture-notes.md", "component-inventory.md", "release-checks.md", "visual-fixtures.md"]],
    ["tests/native", ["appearance.json", "changes.json", "empty.json", "explorer.json", "history.json", "message.json", "project.json", "terminal.json", "tree.json", "workspace.json"]],
  ];
  function changes() {
    const files = changeGroups.flatMap(([dir, names]) => names.map(name => ({ name, dir, status: "untracked" })));
    return `<div class="sh-screen-pane">${S.changesHeader("main")}${S.commitBox({ canGenerate: false })}${S.changesSection({ count: files.length })}${files.map(S.changeRow).join("")}</div>`;
  }

  const compose = (focused = false) => ({
    provider: "codex", model: "GPT-6.2-Sol", effort: "Low", access: "supervised",
    focused, caret: focused, under: { branch: "main", draft: true },
  });
  function emptySession(terminal, focused) {
    const prompt = "PS Microsoft.PowerShell.Core\\FileSystem::\\\\?\\C:\\dev\\monoptah>";
    const dock = terminal ? `<div class="sh-scr-terminal">${S.terminalDock({ prompt })}</div>` : "";
    return `<div class="sh-screen-main"><div class="sh-scr-empty">${C.emptyState(compose(focused))}</div>${dock}</div>`;
  }

  function sidebar(layout, active) {
    const rows = sessionRows.map(row => ({ ...row, st: row.id === active ? "selected" : "" }));
    if (layout === "tree") {
      return S.treeSidebar({
        nav: { selected: active === "tools" ? "New" : undefined },
        projects: S.treeProject({ name: "monoptah", st: "selected" }) +
          rows.map((row, i) => S.treeSession({ ...row, last: i === rows.length - 1 })).join(""),
      });
    }
    const nav = [
      { label: "Today" }, { label: "New", trailing: "Ctrl+T", st: "selected" }, { label: "Inbox" },
      { label: "Notes", trailing: 0 }, { label: "Automations" }, { label: "Contributors" },
    ];
    return S.focusedSidebar({ nav, sessions: [{ title: "Today", filter: true, rows }] });
  }

  // The visible excerpt of the public 3-D fixture, with a static canvas for the camera pose.
  function geometrySession() {
    const table = [["Wed", 48], ["Thu", 72], ["Fri", 65], ["Sat", 83], ["Sun", 91]]
      .map(([day, count]) => `<tr><td>${day}</td><td>${count}</td></tr>`).join("");
    const slider = (name, value, percent) => `<div class="demo-control"><label>${name}<span>${value}</span></label><div class="demo-slider"><span style="width:${percent}%"></span></div></div>`;
    return `<div class="sh-screen-main">
      <div class="sh-screen-scene" data-src="fixtures.rs:67 · docs/native/examples/visual-scene.js">
        <div style="height:10px;border-bottom:1px solid rgba(var(--ink),0.08)"></div>
        <table aria-label="Requests by day"><tbody>${table}</tbody></table>
        <button class="demo-reset" type="button" disabled>Reset scenario</button>
        <p class="demo-label">Geometry explorer</p>
        <h1>Geometry explorer</h1>
        <p class="demo-desc">Drag to orbit. Hold Command or Control while scrolling to zoom.</p>
        <div class="demo-tabs" role="tablist" aria-label="Geometry shape">
          <button type="button" role="tab" aria-selected="true" disabled>Box</button><button type="button" role="tab" aria-selected="false" disabled>Sphere</button><button type="button" role="tab" aria-selected="false" disabled>Cylinder</button>
        </div>
        <shell-reference-scene><canvas width="786" height="360" role="img" aria-label="Box, sphere and cone on a perspective grid"></canvas></shell-reference-scene>
        <div class="demo-scene-footer"><span>Drag to orbit · ⌘/Ctrl + scroll to zoom</span><button type="button" disabled>Reset camera</button></div>
        ${slider("Rotation", "0.4", 6.45)}${slider("Height", "1.5", 40)}
        <div class="demo-check" role="switch" aria-checked="true" aria-disabled="true" data-src="visuals.rs:477"><span class="demo-check-track" aria-hidden="true"></span>Show reference grid</div>
      </div>
      <div class="sh-screen-scene-dock"><span class="sh-scroll-latest">${kit.icon("chevron-down", 14)}</span>${C.composer(compose(true))}</div>
    </div>`;
  }

  function drawGeometry(canvas) {
    const ctx = canvas.getContext("2d");
    const ink = getComputedStyle(canvas).getPropertyValue("--ink");
    function path(points) {
      ctx.beginPath();
      ctx.moveTo(...points[0]);
      points.slice(1).forEach(point => ctx.lineTo(...point));
    }
    function fill(points, color) {
      path(points);
      ctx.closePath();
      ctx.fillStyle = color;
      ctx.fill();
    }
    const lerp = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);
    const [a, b, c, d] = [[221, 227], [365, 177], [548, 208], [429, 329]];
    ctx.strokeStyle = `rgba(${ink},0.2)`;
    for (let i = 0; i <= 6; i++) {
      const t = i / 6;
      path([lerp(a, b, t), lerp(d, c, t)]);
      ctx.stroke();
      path([lerp(a, d, t), lerp(b, c, t)]);
      ctx.stroke();
    }
    const sphere = ctx.createRadialGradient(319, 154, 2, 331, 163, 24);
    sphere.addColorStop(0, "#bc74ff");
    sphere.addColorStop(0.55, "#811be8");
    sphere.addColorStop(1, "#33006b");
    ctx.fillStyle = sphere;
    ctx.beginPath();
    ctx.arc(330, 162, 23, 0, Math.PI * 2);
    ctx.fill();
    fill([[346, 148], [369, 130], [436, 134], [422, 151]], "#1683ea");
    fill([[422, 151], [436, 134], [426, 193], [419, 217]], "#06457a");
    fill([[346, 148], [422, 151], [419, 217], [344, 209]], "#0d5f9f");
    const cone = ctx.createLinearGradient(449, 0, 492, 0);
    cone.addColorStop(0, "#37da74");
    cone.addColorStop(0.48, "#12a94d");
    cone.addColorStop(1, "#08391c");
    ctx.fillStyle = cone;
    ctx.beginPath();
    ctx.moveTo(475, 164);
    ctx.lineTo(489, 232);
    ctx.bezierCurveTo(478, 241, 458, 235, 448, 226);
    ctx.closePath();
    ctx.fill();
  }

  customElements.define("shell-reference-scene", class extends HTMLElement {
    connectedCallback() {
      queueMicrotask(() => drawGeometry(this.querySelector("canvas")));
    }
  });

  const states = {
    explorer: { right: () => explorer(true) },
    tree: { layout: "tree", right: () => explorer(false), focus: true },
    rounded: { layout: "tree", style: "rounded", right: () => explorer(false), scene: true },
    history: { right: history, tab: "history" },
    changes: { right: changes, tab: "changes" },
    terminal: { right: changes, tab: "changes", terminal: true },
    "terminal-side": { right: () => S.terminalDock({ panel: true, prompt: "PS C:\\dev\\monoptah>" }), tab: "terminal" },
  };
  const scene = states[kit.props.state] ?? states.explorer;
  const active = scene.scene ? "controls" : "tools";
  kit.mount("#screen", () => kit.screens.frame({
    layout: scene.layout, style: scene.style, active, sessionRows,
    sidebar: sidebar(scene.layout, active),
    main: scene.scene ? geometrySession() : emptySession(scene.terminal, scene.focus),
    right: scene.right(),
    corner: { statSelected: scene.tab === "changes", tab: scene.tab ?? "explorer", terminal: scene.tab === "terminal" },
    footer: { usage: { provider: "codex", percent: 10, label: "10% 6d 4h" }, terminal: { open: !!scene.terminal } },
  }));
})();
