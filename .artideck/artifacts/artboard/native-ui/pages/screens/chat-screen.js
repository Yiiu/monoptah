/* Screen compositions use the approved Shell and Chat kit helpers. */
(() => {
  "use strict";

  const C = kit.c.chat;
  const S = kit.c.shell;
  const screen = kit.screens;
  const md = C.md;
  const codex = { provider: "codex", providerLabel: "Codex", model: "GPT-6.2-Sol", effort: "Low" };
  const claude = { provider: "claude", model: "Opus 5.5", effort: "High", access: "supervised" };
  const baseSessions = [
    { id: "charts", title: "Native visuals · Charts inside an answer", provider: "claude", age: "28m" },
    { id: "controls", title: "Native visuals · Controls, charts and 3D", provider: "codex", age: "28m" },
  ];
  const checkpoint = "Fix the Windows checkpoint tests";
  const draft = checkpoint + " and keep the Linux runner green";
  const initialTabs = ["charts", "search", "new"];
  const tabsWithDraft = [...initialTabs, "controls", "tools"];
  const commandRows = [
    { command: "draft", label: "Draft", detail: "Save this message without starting the agent" },
    { command: "orchestrator", label: "Orchestrator", detail: "Plan and coordinate agent work" },
    { command: "operator", label: "Operator", detail: "Give this thread access to Monoptah" },
    { command: "plan", label: "Plan mode", detail: "Review a plan before building" },
    { command: "btw", label: "Side question", detail: "Ask a read-only side question about the current turn" },
    { command: "compact", label: "Compact context", detail: "Summarize older conversation context to free space" },
    { command: "stage", label: "Add to staging", detail: "Stage changes in the current checkout" },
  ];
  const skills = ["trellis-before-dev", "trellis-brainstorm", "trellis-break-loop", "trellis-channel"];
  const mentionRows = skills.map(name => ({ label: "SKILL.md", detail: `.agents/skills/${name}/SKILL.md`, file: true })).concat([
    { label: "command-reference.md", detail: ".agents/skills/trellis-channel/references/command-reference.md", file: true },
    { label: "forum.md", detail: ".agents/skills/trellis-channel/references/forum.md", file: true },
    { label: "README.md", detail: "README.md", file: true },
  ]);
  const chartsIntro = "Deploys had a strong quarter: volume climbed steadily and finished at a record 74 in the last week.";
  const deploys = [42, 48, 45, 55, 51, 58, 54, 63, 52, 61, 68, 74];
  const noteAfterChart = "The dips in weeks 3, 5 and 9 line up with the release freezes, so they aren't a reliability signal. What changed is the pipeline itself. The CI cache fix landed in week 10, and builds have been faster and steadier since:";
  const report = "Nearly half come from flaky end-to-end tests rather than real regressions. Quarantining the five worst tests would remove most of that noise. I'd do that before adding runners.";
  const failureData = [
    { label: "Flaky e2e tests", count: 11, tint: "--accent" },
    { label: "Migrations", count: 6, tint: "--cs-positive" },
    { label: "Config drift", count: 4, tint: "--cs-violet" },
    { label: "Other", count: 2, tint: "--cs-warning" },
  ];
  const healthStats = [
    { label: "Success rate", value: "97.3%", delta: "▲ +1.2%", detail: "vs last week", trend: [94, 95, 95.5, 94.8, 96, 96.4, 97.3] },
    { label: "Median build", value: "6m 12s", delta: "▼ −48s", detail: "after the cache fix", trend: [8.1, 7.9, 7.6, 7.7, 6.9, 6.4, 6.2] },
  ];

  function empty(state) {
    const options = { ...codex, access: state === "draft" || state === "slash" || state === "mention" ? "supervised" : "own",
      text: state === "draft" ? draft : "", focused: true, caret: true };
    if (state !== "slash" && state !== "mention") {
      return `<div class="cs-main"><div class="cs-empty">${C.emptyState(options)}</div></div>`;
    }
    const mention = state === "mention";
    const popover = C.completion({
      title: mention ? "FILES & NOTES" : "SKILLS & COMMANDS",
      rows: mention ? mentionRows : commandRows,
    });
    return `<div class="cs-main"><div class="cs-empty"><div class="cc-empty"><div class="cc-empty-title" aria-hidden="true">What should we work on in monoptah?</div>${
      C.composer({ ...options, text: mention ? "@" : "/", under: { draft: true }, above: `<div class="cs-completion-anchor">${popover}</div>` })
    }</div></div></div>`;
  }

  function visualHealth() {
    const stats = healthStats.map((item, index) => `
      <div class="cs-stat">
        <div class="cs-stat-label">${item.label}</div>
        <div class="cs-stat-value">${item.value}</div>
        <div class="cs-stat-detail"><strong>${item.delta}</strong>${item.detail}</div>
        <canvas class="cs-spark" data-spark="${index}" width="252" height="56" aria-hidden="true"></canvas>
      </div>`).join("");
    return `<figure class="cs-fixture-visual cs-health" data-src="visuals.rs:812">
      <div class="cs-health-grid">${stats}
        <div class="cs-gauge" data-src="visuals/charts.rs:801">
          <canvas width="220" height="201" data-gauge aria-hidden="true"></canvas>
          <strong>82%</strong><span>Runner capacity used</span><div class="cs-axis" aria-hidden="true"><span>0</span><span>100</span></div>
        </div>
      </div>
      <figcaption class="cs-fixture-caption">Pipeline health this week</figcaption>
    </figure>`;
  }

  function visualDeploys() {
    return `<figure class="cs-fixture-visual cs-deploys" data-src="visuals/charts.rs:632">
      <canvas width="786" height="200" data-bars role="img" aria-label="Weekly deploys rise from 42 in week 1 to 74 in week 12."></canvas>
      <figcaption class="cs-fixture-caption">Deploys per week, last 12 weeks</figcaption>
    </figure>`;
  }

  function visualFailures() {
    const legend = failureData.map(({ label, count, tint }) =>
      `<div class="cs-legend-row" style="--series:var(${tint})"><i aria-hidden="true"></i><span>${label}</span><span>${count} · ${Math.round(count / 23 * 100)}%</span></div>`,
    ).join("");
    return `<figure class="cs-fixture-visual cs-failures" data-src="visuals/charts.rs">
      <div class="cs-failure-grid">
        <div class="cs-donut"><canvas width="184" height="184" data-donut aria-hidden="true"></canvas><div class="cs-donut-text">FAILURES<strong>23</strong></div></div>
        <div class="cs-legend">${legend}</div>
      </div>
      <figcaption class="cs-fixture-caption">Where the 23 failed deploys came from</figcaption>
    </figure>`;
  }

  function toolTrail() {
    const steps = [
      { action: "Read", target: "ops/deploys.json" },
      { action: "Run", target: "jq length ops/deploys.json" },
      ...["Deploys per week, last 12 weeks", "Pipeline health this week", "Where the 23 failed deploys came from"]
        .flatMap(target => [{ action: "Checked", target: "a chart", visual: true }, { action: "Drew", target, visual: true }]),
    ];
    const group = C.phaseHeader({ title: "Read deploys.json · Ran a command · Drew 3 charts", kind: "monocode", open: true }) +
      steps.map((step, index) => C.rail(C.tool(step), { tail: index === steps.length - 1 })).join("");
    return C.rail(`<div class="cs-trail-intro">${md.p("I'll pull the deploy history and chart what changed.", { gap: 8, tone: "work" })}</div>`) +
      C.rail(group, { tail: true });
  }

  function chartTranscript(state) {
    const expanded = state === "expanded";
    const bottom = state === "bottom";
    const work = C.workLine({ provider: "claude", open: expanded }) + (expanded ? toolTrail() : "");
    return conversation({
      className: bottom ? "is-bottom" : "",
      rows: C.userBubble({ text: "How did deploys go this quarter? Anything I should worry about?" }) +
        `<div class="cs-work">${work}</div>` + md.p(chartsIntro, { gap: expanded ? 10 : 8 }) +
        visualDeploys() + md.p(noteAfterChart, { gap: 26 }) + visualHealth() +
        md.p("The one thing to watch is runner capacity. At 82% you'll start queueing builds during the Monday rush, and the trend is still rising.", { gap: 24 }) +
        md.p("Failures are low overall, but they're concentrated:") + visualFailures() + md.p(report, { gap: 24 }) +
        C.responseActions({}),
      jump: !bottom,
      composer: { ...claude, focused: !expanded, caret: !expanded, under: { started: true } },
    });
  }

  function conversation({ rows, composer, composerMarkup, takeover, outline, jump = false, className = "" }) {
    return `<div class="cs-main">
      <div class="cs-transcript ${className}" role="region" aria-label="Conversation transcript">
        ${C.column(rows)}${outline ? `<div class="cs-outline">${C.outlineRail(outline)}</div>` : ""}
        ${jump ? `<div class="cs-jump" role="button" aria-label="Scroll to bottom" data-src="transcript.rs:6685">${kit.icon("chevron-down", 16)}</div>` : ""}
      </div>
      <div class="cs-dock${takeover ? " is-takeover" : ""}">${composerMarkup || C.composer(composer)}${takeover || ""}</div>
    </div>`;
  }

  function working(state) {
    const user = C.userBubble({ text: draft });
    const summary = md.p("I’ll reproduce the failure in a nested worktree and check the restore path on Windows.", { gap: 4, tone: "work" });
    const running = C.workLine({ provider: "codex", model: "GPT-6.2-Sol", live: true, ms: 18000, open: true });
    const composer = { ...codex, focused: true, caret: true, under: { started: true, context: 0.27 } };
    const readTool = C.tool({ action: "Read", target: "crates/monocode-gpui/src/transcript.rs" });
    const active = C.phaseHeader({ title: "Running the checkpoint tests", kind: "terminal", active: true, open: true });
    const trail = C.rail(summary) + C.rail(readTool) + C.rail(active, { tail: true });
    const rows = user + `<div class="cs-work">${running}${trail}</div>`;

    if (state === "approval") {
      return conversation({ rows, composer, takeover: C.approval({ title: "Run command", detail: "cargo ntest checkpoint", note: true }) });
    }
    if (state === "question") {
      return conversation({ rows, composer, takeover: C.question({
        prompt: "Where should I run the checkpoint tests?",
        options: [
          { label: "Create a worktree", description: "Leave the current checkout available." },
          { label: "Use the current checkout", description: "Run against the files as they are now." },
          { label: "Review the plan only" },
        ],
        highlighted: 0,
      }) });
    }
    return conversation({
      rows,
      composer: {
        ...composer,
        send: { face: "stop" },
        docks: [
          C.statusStrip({ phase: "Working", elapsed: "18s", step: "Running the checkpoint tests" }),
          C.queue({ messages: [
            { text: "Verify that the nested workspace works too.", steer: true },
            { text: "Record the Windows test command in the spec index.", steer: true },
          ], movable: true, clear: true }),
        ],
      },
    });
  }

  function extendedTranscript() {
    const prior = `${draft}. Start by tracing how the checkpoint records the worktree path, then compare the path used when applying the restore. Keep the same test fixtures on both platforms. Add coverage for a nested worktree under a folder with spaces. If the watcher test is involved, wait on a file event; preserve the other event-ordering assertions. Put a short note in the testing guide describing how to run the relevant tests. Before closing the task, confirm the existing history and draft tests are still green.`;
    const rows = C.userBubble({ text: prior, multiline: true, clamp: true }) +
      `<div class="cs-work">${C.workLine({ provider: "codex", model: "GPT-6.2-Sol", ms: 128000 })}</div>` +
      md.p(`The saved checkpoint and restore paths now resolve with the same helper. The Windows restore test passes with a space in the parent directory. I kept the existing Linux fixture.`, { gap: 8 }) +
      C.responseActions({}) +
      `<div class="cs-next-prompt">${C.userBubble({ text: "Show me the regression test and the command to run it." })}</div>` +
      `<div class="cs-work">${C.workLine({ provider: "codex", model: "GPT-6.2-Sol", ms: 7000, open: true })}${
        C.rail(C.reasoning({ nested: true, open: true, text: ["Use the nested-worktree test so the example shows exactly which path used to fail."] }), { tail: true })
      }</div>` +
      md.p(`The new case lives in ${md.file("tests/checkpoint.rs")} and asserts that the original bytes can be restored.`, { gap: 8 }) +
      C.codeBlock({ label: "checkpoint.rs", language: "rust", numbered: true, startLine: 84, lines: [
        [["keyword", "let"], ["", " checkout = workspace."], ["callable", "create_worktree"], ["", "("], ["string", "\"nested workspace\""], ["", ")?;"]],
        [["keyword", "let"], ["", " saved = "], ["callable", "checkpoint"], ["", "(&checkout)?;"]],
        [["", ""], ["callable", "restore"], ["", "(&checkout, saved)?;"]],
        [["", ""], ["callable", "assert_eq!"], ["", "(checkout."], ["callable", "read"], ["", "("], ["string", "\"fixture.txt\""], ["", ")?, original);"]],
      ] }) +
      md.p(`Run ${md.code("cargo ntest checkpoint")} from the native workspace.`) + C.responseActions({});
    return conversation({
      rows,
      composer: { ...codex, focused: true, caret: true, under: { started: true, context: 0.28 } },
      outline: { count: 2, active: 1 },
    });
  }

  function specialRows() {
    const goal = "Restore a checkpoint from a nested Windows worktree.";
    const rows = C.userBubble({ text: "Find why checkpoint restore fails on Windows." }) +
      `<div class="cs-work">${C.workLine({ provider: "codex", model: "GPT-6.2-Sol", ms: 55000 })}</div>` +
      md.p("The restore compares a normalized checkout path with the original worktree path. I found a focused regression test that covers the mismatch.", { gap: 8 }) +
      C.responseActions({}) + C.providerSwitch("claude") +
      C.userBubble({ text: "Set a goal to verify restore from a nested Windows worktree." }) +
      C.goal({ phase: "set", detail: goal }) +
      `<div class="cs-work">${C.workLine({ provider: "claude", model: "Opus 5.5", ms: 81000, open: true })}${C.rail(
        C.subagent({
          name: "checkpoint reviewer", model: "Haiku", status: "Completed", state: "completed", open: true,
          phases: [{ kind: "research", title: "Traced checkpoint restore", open: true, steps: [{ action: "Read", target: "tests/checkpoint.rs" }] }],
          report: "The regression fixture now creates the nested directory before applying the restore.",
        }), { tail: true },
      )}</div>` +
      C.interjection({ label: "Hook", text: "The Windows test fixture is ready. The checkout is clean." }) +
      C.milestone({ label: "Context compacted", state: "completed" }) +
      C.goal({ phase: "checkin", text: "The nested-worktree case passes. Checking the original fixture next." }) +
      md.p(`Both checkpoint tests passed. The restore keeps spaces in the worktree path and recovers the original file contents. Run ${md.code("cargo ntest checkpoint")} to replay the checks.`) +
      C.goal({ phase: "achieved", detail: goal }) + C.responseActions({});
    return conversation({ rows, composer: { ...claude, focused: true, caret: true, under: { started: true, context: 0.14 } } });
  }

  function monoDate() {
    const name = "Patch";
    const mono = { name, mono: "ghost", color: "#b77df8" };
    const avatar = kit.sprite("mono", mono.mono, mono.color, 14, "rest");
    const signature = `<div class="cc-fold cs-mono-signature" data-src="transcript.rs:1494">${S.tile({ face: "neutral", mark: avatar })}${name}</div>`;
    const rows = C.dateDivider("Yesterday") +
      C.userBubble({ text: "How did the Windows checkpoint tests go?" }) +
      `<div class="cs-work">${signature}</div>` +
      md.p("The checkout passed. A new nested-worktree test still needs to run with the Windows fixture.", { gap: 8 }) +
      C.dateDivider("Today") +
      C.userBubble({ text: "What happened on the overnight run?" }) +
      `<div class="cs-work">${signature}</div>` +
      md.p("Both checkpoint cases passed overnight. The restore recovered the original files even with a space in the worktree path.", { gap: 8 });
    const composerMarkup = `<div class="cs-mono-dock" data-src="conversation/mono.rs:1144">${
      C.composer({ ...codex, access: "read-only", placeholder: `Message ${name}`, focused: true, caret: true, under: false })
    }<div class="cs-mono-tools" data-src="conversation/mono.rs:1417">${
      C.chromeButton("mono-attach", "Attach files") + C.chromeButton("smile", "Add emoji")
    }<span class="cs-mono-context">${C.contextRing(0.14)}</span></div></div>`;
    return screen.frame({
      main: conversation({ rows, composerMarkup }), active: "patch", openTabs: ["patch", "search", "new"],
      sessionRows: [{ id: "patch", title: name, kind: "mono", mark: avatar }],
      sidebar: S.focusedSidebar({ monos: [{ ...mono, st: "selected" }] }),
      footer: { usage: { provider: "codex", percent: 10, label: "10% 6d 3h" } },
      right: false,
    });
  }

  function render() {
    const state = kit.values().scene || "empty";
    if (state === "mono-date") return monoDate();
    if (["top", "expanded", "bottom"].includes(state)) {
      return screen.frame({ main: chartTranscript(state), active: "charts", openTabs: state === "bottom" ? tabsWithDraft : initialTabs });
    }
    if (["running", "extended", "approval", "question", "special-rows"].includes(state)) {
      const needsUser = state === "approval" || state === "question";
      const special = state === "special-rows";
      const sessionRows = [{ id: "checkpoint", title: checkpoint, provider: special ? "claude" : "codex", age: "1m", mark: needsUser ? "attention" : state === "running" ? "working" : "idle" }];
      return screen.frame({
        main: special ? specialRows() : state === "extended" ? extendedTranscript() : working(state),
        active: "checkpoint", openTabs: ["checkpoint", "search", "new"], sessionRows,
        right: screen.explorer({ rows: [{name:"crates",dir:true},{name:"docs",dir:true},{name:"tests",dir:true},{name:"Cargo.toml"},{name:"README.md"}] }),
        corner: { stat: ["32", "8"] },
      });
    }
    const completion = state === "slash" || state === "mention";
    const isDraft = completion || state === "draft";
    const light = kit.values().mode === "light";
    const sessionRows = completion ? [...baseSessions, { id: "tools", title: "Native chat · Markdown and tools", provider: "codex", draft: true, st: "selected" }] : baseSessions;
    return screen.frame({
      main: empty(state), active: isDraft ? "tools" : "new", navActive: "New", openTabs: isDraft || light ? tabsWithDraft : initialTabs, sessionRows,
      right: screen.explorer({ selected: isDraft || light ? "docs" : "" }),
      footer: { usage: { provider: "codex", label: state === "empty" && !light ? "9% 6d 4h" : "10% 6d 3h", percent: state === "empty" && !light ? 9 : 10 } },
    });
  }

  // Fixture visual placements use the native 3 px Bayer grid.
  // Exact raster phase depends on the GPUI window's backing surface.
  const tile = 3;
  const bayer = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
  const inked = (x, y, tone) => tone > (bayer[(y % 4) * 4 + x % 4] + 0.5) / 16;

  function raster(canvas, fill, colorAt) {
    const ctx = canvas.getContext("2d");
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    for (let y = 0; y * tile < canvas.height; y += 1) {
      for (let x = 0; x * tile < canvas.width; x += 1) {
        const color = colorAt(x, y);
        if (!color) continue;
        ctx.fillStyle = color === true ? fill : color;
        ctx.fillRect(x * tile, y * tile, tile, tile);
      }
    }
    return ctx;
  }

  function paintBars(canvas, accent, style) {
    const ctx = canvas.getContext("2d");
    const left = 23;
    const top = 16;
    const rows = Math.floor((canvas.height - top - 22) / tile);
    const width = Math.floor((canvas.width - left) / tile) * tile;
    const height = rows * tile;
    const band = width / deploys.length;
    const barColumns = 12;
    const ink = style.getPropertyValue("--ink").trim();
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    ctx.font = `9px ${style.getPropertyValue("--font-mono").trim()}`;
    ctx.textBaseline = "middle";
    ctx.textAlign = "right";
    for (const value of [0, 20, 40, 60, 80]) {
      const y = top + Math.round(height * (1 - value / 80));
      ctx.fillStyle = `rgba(${ink},0.07)`;
      ctx.fillRect(left, y, width, 1);
      ctx.fillStyle = `rgba(${ink},0.4)`;
      ctx.fillText(value, left - 10, y);
    }
    ctx.textAlign = "center";
    deploys.forEach((value, index) => {
      const center = band * (index + 0.5);
      const start = Math.round(center / tile - barColumns / 2);
      const firstRow = Math.round(rows * (1 - value / 80));
      ctx.fillStyle = accent;
      for (let y = firstRow; y < rows; y += 1) {
        const tone = 0.75 - 0.625 * Math.min((y - firstRow) / (rows * 0.7), 1);
        for (let x = start; x < start + barColumns; x += 1) {
          if (y === firstRow || inked(x, y, tone)) ctx.fillRect(left + x * tile, top + y * tile, tile, tile);
        }
      }
      if (index % 2 === 0) {
        ctx.fillStyle = `rgba(${ink},0.4)`;
        ctx.fillText(`W${index + 1}`, left + center, top + height + 13);
      }
      if (index === deploys.length - 1) {
        ctx.fillStyle = `rgba(${ink},0.9)`;
        ctx.fillText(value, left + center, top + firstRow * tile - 9);
      }
    });
  }

  function paintSpark(canvas, accent) {
    const values = healthStats[Number(canvas.dataset.spark)].trend;
    const low = Math.min(...values);
    const high = Math.max(...values);
    const ys = values.map(value => 6 + (1 - (value - low) / (high - low)) * 31.8);
    const step = (canvas.width - 3) / (ys.length - 1);
    const yAt = (x) => {
      const part = Math.min(x / step, ys.length - 1);
      const left = Math.floor(part);
      const blend = part - left;
      return ys[left] * (1 - blend) + ys[Math.min(left + 1, ys.length - 1)] * blend;
    };
    const ctx = raster(canvas, accent, (x, y) => {
      const depth = y * tile + 1.5 - yAt(x * tile + 1.5);
      const levels = [10 / 16, 6 / 16, 3 / 16, 1 / 16];
      return depth >= 0 && inked(x, y, levels[Math.min(3, Math.floor(depth / 7))]);
    });
    ctx.strokeStyle = accent;
    ctx.lineWidth = 2;
    ctx.beginPath();
    ys.forEach((y, index) => index ? ctx.lineTo(index * step, y) : ctx.moveTo(0, y));
    ctx.stroke();
    ctx.fillStyle = accent;
    ctx.fillRect(canvas.width - 8, ys.at(-1) - 3, 6, 6);
  }

  function paintGauge(canvas, warning) {
    const track = `color-mix(in srgb, ${warning} 14%, transparent)`;
    raster(canvas, warning, (x, y) => {
      const dx = x * tile + 1.5 - 110;
      const dy = y * tile + 1.5 - 110;
      const radius = Math.hypot(dx, dy);
      const angle = (Math.atan2(dx, -dy) * 180 / Math.PI) + 135;
      if (radius < 79 || radius > 109 || angle < 0 || angle >= 270) return false;
      const segment = Math.floor(angle / 7.5);
      const along = angle % 7.5;
      if (along < 0.6 || along > 6.9 || (radius > 106 && segment !== 29)) return false;
      if (segment >= 30 || (segment === 29 && along > 4.3)) return track;
      return segment === 29 || inked(x, y, Math.max(9 / 16, 1 - (29 - segment) / 16));
    });
  }

  function paintDonut(canvas, style) {
    const colors = failureData.map(item => style.getPropertyValue(item.tint).trim());
    const cuts = [0, 11 / 23, 17 / 23, 21 / 23, 1];
    const outer = 85.5;
    const inner = 55.5;
    raster(canvas, "", (x, y) => {
      const dx = x * tile + 1.5 - 91.5;
      const dy = y * tile + 1.5 - 91.5;
      const radius = Math.hypot(dx, dy);
      const angle = (Math.atan2(dx, -dy) / (Math.PI * 2) + 1) % 1;
      if (radius < inner || radius > outer) return false;
      const distance = Math.min(...cuts.map(cut => Math.abs(angle - cut)));
      const near = radius * Math.sin(distance * Math.PI * 2) / tile;
      if (near < 0.75) return false;
      const index = cuts.findIndex(cut => angle < cut) - 1;
      const tone = 3 / 16 + 13 / 16 * ((radius - inner) / (outer - inner)) ** 1.4;
      const outline = radius > outer - tile || radius < inner + tile || near < 1.75;
      return (outline || inked(x, y, tone)) && colors[index];
    });
  }

  function paint() {
    const transcript = document.querySelector(".cs-transcript");
    if (!transcript) return;
    const style = getComputedStyle(transcript);
    const accent = style.getPropertyValue("--accent").trim();
    const bars = transcript.querySelector("[data-bars]");
    if (bars) paintBars(bars, accent, style);
    for (const canvas of transcript.querySelectorAll("[data-spark]")) paintSpark(canvas, accent);
    const gauge = transcript.querySelector("[data-gauge]");
    if (gauge) paintGauge(gauge, style.getPropertyValue("--cs-warning").trim());
    const donut = transcript.querySelector("[data-donut]");
    if (donut) paintDonut(donut, style);
  }

  kit.mount("#board", () => {
    requestAnimationFrame(paint);
    return render();
  });
})();
