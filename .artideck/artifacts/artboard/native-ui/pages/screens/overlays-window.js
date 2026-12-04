(() => {
  "use strict";

  const C = kit.c.chat;
  const O = kit.c.overlay;
  const X = kit.screens;
  const defaultModel = { name: "Default", current: true, on: true };
  const codexModels = [
    defaultModel,
    ...["GPT-6.2-Sol", "GPT-6.2-Astra", "GPT-6.1 Terra", "GPT-6.1-Sol", "GPT-6-Astra", "GPT-6-Sol", "GPT-6-Luna", "GPT-5.6-Luna"].map(name => ({ name })),
  ];
  const conversations = [
    { kind: "conv", provider: "codex", title: "<b>Native chat</b> · Markdown and tools", meta: "monoptah", active: true },
    { kind: "conv", provider: "claude", title: "<b>Native</b> visuals · <b>Chart</b>s inside an answer", meta: "monoptah" },
    { kind: "conv", provider: "codex", title: "<b>Native</b> visuals · Controls, <b>char</b>ts and 3D", meta: "monoptah" },
  ];
  const branches = [
    { label: "feat/checkpoint-validation", on: true },
    { label: "feat/checkpoint-validation", detail: "origin" },
    { label: "docs/native-window-layout" },
    { label: "main", current: true },
    { label: "main", detail: "origin" },
    { label: "chore/refresh-example-fixtures" },
    { label: "chore/refresh-example-fixtures", detail: "origin" },
  ];

  function modal(content, cls = "os-centered") {
    return `<div class="os-layer ${cls}"><div class="ov-scrim"></div>${content}</div>`;
  }

  function search(state) {
    if (state === "search-empty") {
      const recent = conversations.slice(1).map(({ title, ...row }, index) => ({
        ...row, title: title.replace(/<\/?b>/g, ""), active: index === 0,
      }));
      return O.searchPanel({ sections: [{ title: "Recent conversations", rows: recent }] });
    }
    return O.searchPanel({
      query: "Native chat", scope: "conversations", count: 3,
      sections: [{ title: "Conversations", rows: conversations }],
    });
  }

  function menu(state, catalog) {
    if (state === "add") return O.presets.composerAdd();
    if (state === "access") return O.presets.access({ active: "read-only" });
    if (state === "workspace") return O.presets.workspace();
    if (state === "branch") return O.gitPicker({ rows: branches });
    const expanded = state === "model-list";
    const flyout = expanded ? `<div class="os-model-flyout">${O.modelFlyout({
      rows: catalog === "loading" ? [defaultModel] : codexModels, loading: catalog === "loading",
    })}</div>` : "";
    return O.modelMenu({ open: expanded ? "model" : "reasoning" }) + flyout;
  }

  function sampleOverlay(state, catalog) {
    switch (state) {
      case "search":
      case "search-empty":
        return modal(`<div class="os-search" data-src="shell/search.rs:28">${search(state)}</div>`, "");
      case "model":
      case "model-list":
      case "add":
      case "access":
      case "workspace":
      case "branch":
        return `<div class="os-layer"><div class="os-anchor ${state === "model-list" ? "model" : state}">${menu(state, catalog)}</div></div>`;
      case "delete":
        return modal(O.deleteDialog({ title: "Restore checkpoints from nested worktrees" }));
      case "prompt":
        return modal(`<div data-src="shell.rs:2616">${O.card({
          title: "Reload Monoptah Native?",
          body: "Running agents and terminals will stop.",
          actions: [O.btn("ghost", "Cancel"), O.btn("primary", "Reload")],
        })}</div>`);
      case "notifications":
        return `<div class="os-layer"><div class="os-notices" data-src="shell/notifications.rs:983" data-spec="w 360 · inset 12 · gap 8">
          ${O.severity("warning", "The project folder is unavailable.")}
          ${O.reminders({ rows: [{ title: "Fix Windows checkpoint tests", project: "monoptah", time: "Today, 14:00" }] })}
          ${O.harness({ updates: [{ provider: "codex", name: "Codex", installed: "0.171.0", latest: "0.172.0" }] })}
        </div></div>`;
      default:
        return "";
    }
  }

  kit.mount("#screen", () => {
    const { state = "search", catalog } = kit.values();
    const searchOn = state === "search" || state === "search-empty";
    const main = `<div class="os-new-pane">${C.emptyState({
      provider: "codex",
      model: "GPT-6.2-Sol",
      effort: "Low",
      access: "supervised",
      modelOpen: state === "model" || state === "model-list",
      addOpen: state === "add",
      accessOpen: state === "access",
    })}</div>`;
    const openTabs = searchOn ? ["charts", "new", "controls", "tools"] : undefined;
    return X.frame({
      active: "tools", openTabs, searchOn, main,
      right: X.explorer({ selected: state === "delete" ? "" : "docs" }),
      overlay: sampleOverlay(state, catalog),
    });
  });
})();
