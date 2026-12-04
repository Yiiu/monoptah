(() => {
  "use strict";

  const S = kit.c.overlay.st;
  const Chrome = kit.c.shell;
  const X = kit.screens;
  const group = (title, rows, first = false, desc) => S.group({ title, rows, first, desc });
  const toggle = (title, desc, on, disabled = false) => S.row(title, desc, S.toggle(on, disabled));
  const segmented = (title, desc, values, value) => S.row(title, desc, S.segmented(values, value));

  function general() {
    return [
      group("Alerts", [
        toggle("Sounds", "Play sounds for activity, completed turns, and updates.", true),
        toggle("Notifications", "Alert when reminders are due or agents finish or need input.", false),
      ], true),
      group("Workspace", [
        segmented("File tabs", "Choose where files open.", ["Beside chat", "Top bar"], "Beside chat"),
        toggle("Word wrap", "Wrap long lines to fit the editor.", true),
        toggle("Tab animations", "Animate tabs as they open and close.", false),
        toggle("Notes", "Show Notes in project navigation. Mention saved notes with @note.", true),
        S.row("Work day starts at", "Today counts the hours before this time as the day before.", S.select("04:00", { w: 96 })),
        toggle("Search as command panel", "Open search as a floating panel over your work instead of a page with its own tab.", false),
        toggle("Working agents", "Show active chats across projects. Finished chats stay until opened.", true),
        toggle("Show terminal for actions", "Open the terminal when an action runs. Off, actions run in the background.", true),
        segmented("Terminal", "Where new terminals open: docked below the chat, as a tab in the right panel (Focused layout), or as their own tabs in the title bar.", ["Bottom", "Side panel", "Title bar"], "Bottom"),
        toggle("Close to tray", "Closing a window hides it to the system tray instead of quitting, so running agents keep going. Reopen from the tray icon, and quit for real from its menu. Turn this off to have close end the window.", true),
      ]),
      group("About", [
        S.row("Version", null, [S.chip("0.61.0"), S.btn("What's new")]),
        S.row("Updates", null, [S.btn("Check harness updates"), S.btn("Check for updates", { icon: "rotate-ccw" })]),
      ]),
    ];
  }

  const hex = (value) => "#" + value.toString(16).padStart(6, "0");
  function palettes(light) {
    return KitTheme.PALETTES.map(({ id, label, dark, light: pale }) => {
      const { surface, panel, solid, accent } = light ? pale : dark;
      return [id, label, S.swatch(...[surface, panel, solid, accent].map(hex))];
    });
  }
  function appearance() {
    const p = kit.values();
    const light = p.mode === "light";
    const options = palettes(light);
    const current = options.find(([id]) => id === p.palette) || options[0];
    return [
      group("Theme", [
        segmented("Theme", "System follows the OS appearance.", ["System", "Dark", "Light"], light ? "Light" : "Dark"),
        S.row("Workspace theme", "Choose a color preset.", S.select(current[1], { w: 192, icon: current[2] })),
        S.row("Accent color", "Used for the composer send button and your message bubbles.", S.accents(Math.max(0, ["default", "blue", "violet", "pink", "red", "orange", "green", "custom"].indexOf(p.accent)))),
        segmented("Diff colors", "Colorblind and High contrast use blue and orange for changes.", ["Default", "Colorblind", "High contrast"], "Default"),
      ], true),
      group("Color", [
        S.row("Hue", "Base hue for the window and main-pane surfaces.", S.slider(p.hue / 360, p.hue + "°")),
        S.row("Saturation", "How strongly the hue tints the interface. Zero keeps it neutral.", S.slider(p.saturation / 100, p.saturation + "%")),
        S.row("Dark-mode lightness", light ? "This only affects dark mode. Your dark-mode value is preserved." : "Base brightness of the dark theme. Lower values are darker; zero is true black.", S.slider(p.darkLightness / 30, p.darkLightness + "%", { disabled: light })),
      ]),
      group("Translucency", [
        S.row("Sidebar opacity", "Applies to the project rail and the other glass panes.", S.slider((p.sidebarOpacity - 15) / 85, p.sidebarOpacity + "%", { disabled: light })),
        toggle("Main pane glass", "Extend the translucent treatment to the main pane behind sessions and editors.", p.glass !== false, light),
      ], false, light ? "Translucency is available in dark mode." : "How much of the desktop shows through Monoptah."),
      group("Chat background", [`<div style="padding:16px"><div class="st-dropzone" data-src="settings/pages/appearance.rs:551" data-spec="h 144 · r 8">${kit.icon("image-add", 20)}<span class="l">Choose an image</span></div></div>`], false, "An image behind your chat panes. It stays on this device."),
      group("Layout", [
        segmented("Layout", "Tree groups sessions by project and worktree and keeps the workspace tabs and right panel.", ["Classic", "Focused", "Tree"], "Focused"),
        segmented("Workspace style", "Choose a rounded card or a full-height boxy workspace. Ctrl+Alt+L switches between them.", ["Rounded", "Boxy"], "Boxy"),
        S.row("Interface scale", "Zoom the whole interface. You can also use Ctrl+=, Ctrl+-, and Ctrl+0 (Cmd on macOS).", S.select("100%", { w: 72 })),
        toggle("Show excluded files", "Show files and folders Git excludes, such as build output and dependencies, in the explorer.", false),
      ]),
    ];
  }
  function chat() {
    return [
      group("Transcript", [
        segmented("Transcript layout", "Show prompts at full width or as right-aligned chat bubbles.", ["Full width", "Chat"], "Chat"),
        toggle("Anchor prompts to top", "Place new prompts at the top, with replies below.", true),
        toggle("Smooth text reveal", "Reveal incoming text gradually.", true),
        toggle("Collapse tool groups", "Keep tool groups closed, even while they run. Click a group to see its steps.", false),
        toggle("Fold finished work", 'Fold a finished reply’s tool calls under "worked for". Turn off to keep text and tool groups inline.', true),
      ], true),
      group("Composer", [
        segmented("Follow-up behavior", "Queue follow-ups until the active turn finishes, or steer the active turn immediately.", ["Queue", "Steer"], "Steer"),
        toggle("Auto resume at usage limit reset", "When a session hits its usage limit, resume it automatically once the limit resets. You can still turn it off per session from the usage notice.", false),
        segmented("Model controls", "Show model options beside the picker instead of inside the model menu.", ["Menu", "Beside"], "Menu"),
        toggle("Autocorrect", "Spell check and autocorrect prompts.", false),
      ]),
      group("Editor", [
        toggle("Format on save", "Format supported files with Prettier before saving.", true),
        toggle("Inline blame", "Show who last changed the line under the cursor, and when, at the end of that line.", true),
      ]),
      group("Code review", [segmented("Diff view", "Review changes in the editor or in a combined diff.", ["Editor", "Unified"], "Editor")]),
      group("Extras", [
        toggle("Composer mascot", "Show the project mascot while an agent works.", true),
        segmented("Empty session", "Stir dithered ink, play a game, or leave it blank.", ["Ink", "Games", "Off"], "Ink"),
      ]),
    ];
  }

  const providerGroups = (() => {
    const text = (title, desc, control) => S.row(title, desc, control);
    const toggle = (title, desc, on) => text(title, desc, S.toggle(on));
    const group = (title, rows, opts = {}) => S.group({ title, rows, ...opts });
    const groupAction = (label, icon = "rotate-ccw") => S.btn(label, { icon });
    const accounts = [
      { id: "claude", name: "Claude Code", count: "1 account", canAdd: true, account: { name: "CLI login", status: "Claude usage updates after your next Claude message.", profile: "Provider CLI profile", default: true } },
      { id: "codex", name: "Codex", count: "1 account", canAdd: true, account: { name: "CLI login", status: "Ready", tag: "Personal", ready: true, usage: 10, default: true } },
      { id: "devin", name: "Devin", count: "1 account", account: { name: "CLI login", status: "Devin CLI not found", profile: "Provider CLI profile", default: true } },
    ];
    const starts = [
      { value: "chat", title: "Chat", desc: "Chat in Monoptah", glyph: "message-square" },
      { value: "terminal", title: "Terminal (TUI)", desc: "The agent’s own terminal UI", glyph: "terminal" },
      { value: "choose", title: "Choose per agent", desc: "Set it on each agent below" },
    ];
    const installed = [
      { id: "claude", name: "Claude Code", command: "claude", version: "v2.1.333", installed: true },
      { id: "codex", name: "Codex", command: "codex app-server", version: "v0.172.0", installed: true },
      { id: "omp", name: "omp", command: "omp --mode rpc", version: "v17.2.7", installed: true },
    ];
    const available = [
      ["cursor", "Cursor"], ["grok", "Grok Build"], ["opencode", "OpenCode"], ["pi", "Pi"],
      ["fx", "fx"], ["hermes", "Hermes Agent"], ["antigravity", "Antigravity"], ["devin", "Devin"],
    ];
    const line = (width, prompt = false) => `<div class="ovb-preview-line${prompt ? " prompt" : ""}" style="width:${width}%"></div>`;
    const illustration = [
      line(60) + line(45, true) + line(70),
      '<div class="ovb-preview-console">$ claude\nThinking…\nEdited 2 files</div>',
      `<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px"><div>${line(80)}${line(60, true)}</div><div class="ovb-preview-console">$ codex</div></div>`,
    ];
    const permission = (value) => S.select(value, { w: 248, icon: kit.icon("settings", 14), updown: true });
    const agentDetails = () => [
      S.field("Opens in", "Same for all agents", [
        S.radioCards(starts.slice(0, 2).map((v, i) => ({ ...v, desc: i === 0 ? v.desc : "Claude Code’s own terminal UI" })), "chat", { compact: true }),
        S.help('Picking a different option here switches "Open new sessions in" to Choose per agent.'),
      ]),
      S.field("Permissions", null, permission("Same as all agents · Agent’s own settings")),
      S.field("Command", null, [
        `<div style="display:flex;gap:8px">${S.textBox({ placeholder: "claude", mono: true })}${S.iconAction("folder")}${S.iconAction("rotate-ccw")}</div>`,
        S.status("var(--success)", [["Auto-detected", false], ["C:/Tools/claude.exe 2.1.333 (Claude Code)", true]]),
      ]),
      S.field("Model", null, [S.select("Agent default", { w: 240 }), S.help("Agent default passes no model.")]),
      S.field("Reasoning effort", null, S.levels(["Low", "Medium", "High", "Extra High", "Max"], null)),
    ].join("");
    function providers(expanded) {
      return [
        group("Accounts", accounts.flatMap((provider) => [S.accountProvider(provider), S.accountRow(provider.account)]), {
          first: true, desc: "Manage sign-ins and choose accounts for each project.", action: groupAction("Refresh"),
        }),
        group("Usage and privacy", [
          toggle("Show remaining usage", "Show remaining capacity in usage meters.", false),
          toggle("Mask account emails", "Hide email addresses until clicked.", true),
        ]),
        group("Agent CLIs", [
          S.row("Open new sessions in", "Where a new session with an agent starts.", S.radioCards(starts.map((v, i) => ({ ...v, preview: illustration[i] })), "chat"), { stacked: true }),
          text("Permissions", "What every agent may do without asking. You can set one agent differently below.", permission("Agent’s own settings")),
        ], { desc: "Detect, install and configure every agent. Changes apply to new sessions." }),
        group("Installed", installed.map((record, i) => S.agentRow(expanded && i === 0 ? { ...record, detail: agentDetails() } : record)), {
          titleHtml: 'Installed <span class="kit-src">3 detected</span>', action: `<span class="kit-meta">Checked just now</span>${groupAction("Refresh")}`,
        }),
        group("Available to install", available.map(([id, name], i) => S.agentRow({ id, name, command: "Not found on your PATH", hover: i === 1 })), {
          titleHtml: 'Available to install <span class="kit-src">8 agents</span>',
        }),
        group("Background tasks", [
          text("Background model", "Writes session titles, progress summaries, worktree branch names, commit messages and pull requests. Automatic uses each session’s provider and its quick model.", S.select("Automatic", { w: 240 })),
        ], { desc: "Small jobs Monoptah runs with a model on your behalf." }),
        group("Advanced", [
          text("Keep idle agents ready", "Keep up to this many idle agents running for faster follow-ups. Uses additional memory.", S.segmented(["None", "1", "2", "3", "5"], "3")),
          toggle("Claude Code hooks", "Run your configured Claude Code hooks. Changes apply on the next turn.", true),
          toggle("Identify as Monoptah to Claude (experimental)", "Report Monoptah as the client instead of the default sdk-cli. Applies to new sessions.", false),
        ]),
      ];
    }

    return providers;
  })();

  const settings = {
    general: { title: "General", description: "The build you are running, how Monoptah reaches you, and the panels it shows.", content: general },
    appearance: { title: "Appearance", description: "Theme, tint, translucency, workspace layout, and conversation backgrounds.", content: appearance },
    chat: { title: "Chat", description: "How transcripts read, what the composer does with a follow-up, how files save, and how diffs open.", content: chat },
    providers: { title: "Providers", description: "Provider accounts, agent CLIs Monoptah can drive, and the model new sessions start with.", content: providerGroups },
  };

  kit.mount("#screen", () => {
    const { section = "appearance", scroll, expanded = false } = kit.values();
    const view = settings[section] || settings.appearance;
    if (scroll) {
      requestAnimationFrame(() => {
        const pane = document.querySelector(".ss-viewport");
        pane.scrollTop = scroll === "end" ? pane.scrollHeight : Number(scroll);
      });
    }
    return X.viewport(`<div class="ss-window kit-window" data-src="shell/layout.rs:373" data-spec="nav 260 · title 40 · footer 28">
      <div class="ss-navigation">${Chrome.navigation({ width: 260, platform: "windows", back: true })}</div>
      <aside class="ss-sidebar">${S.nav(section)}</aside>
      <div class="ss-titlebar">
        ${S.header(view.title, { restore: section === "appearance" })}
        <div class="ss-controls">${Chrome.windowControls({ platform: "windows" })}</div>
      </div>
      <div class="ss-viewport">${S.content(view.title, view.description, view.content(expanded))}</div>
      <div class="ss-footer">${Chrome.footer({ usage: { provider: "codex", percent: 10, label: "10% 6d 4h" } })}</div>
    </div>`);
  });
})();
