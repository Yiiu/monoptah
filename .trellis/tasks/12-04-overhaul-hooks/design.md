# Design: Hook visibility in the transcript

Requirements: `prd.md`. Wire format and the current code map, with file:line evidence:
`research/hook-frames-and-code-paths.md`. Boards: artboard `native-ui`, page `overhaul-hooks`.

## 1. Data flow

```
claude stream-json                     monocode-core                               monocode-gpui
───────────────────                    ─────────────                               ─────────────
system/hook_started   ─┐
system/hook_progress  ─┼─► Protocol::frame (provider.rs:506)
system/hook_response  ─┘     └─ HookTracker (new, provider/hooks.rs)
assistant tool_use    ───────►     ├─ remembers recent tool calls (id, name, state)
                                   ├─ resolves command names (hooks/config.rs)
                                   └─ emits Event::Hook(HookGroup) ─────────────► runtime.rs: hook_rows[key]
                                       Event::Interjection (systemMessage, Stop)      → transcript row role "hook"
                                       Event::Status ("Running <Event> hook")         → row role "interjection"
                                                                                       → status phase
                               store/shared/blocks.rs: role "hook" ⇄ block           transcript.rs: Body::Hook / tool-row meta
                               {"role":"system","text":<summary>,"nativeHook":{…}}  settings: show_hook_output filter
```

## 2. Core types (monocode-core)

New file `crates/monocode-core/src/transcript/hooks.rs` (declared `pub mod hooks;` in
`transcript.rs` next to `pub mod attachments;`):

```rust
pub const ROLE: &str = "hook";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookGroup {
    /// Stable within a session: "SessionStart:startup#1", "UserPromptSubmit#3", "tool:<tool_use_id>".
    pub key: String,
    /// Claude's hook_event, e.g. "SessionStart", "UserPromptSubmit"; "tool" for tool groups.
    pub event: String,
    /// The part of hook_name after ':' for session events ("startup", "resume", "compact").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Set for PreToolUse/PostToolUse groups; the tool row they belong to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_id: Option<String>,
    pub runs: Vec<HookRun>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookRun {
    pub id: String,                 // hook_id
    pub event: String,              // "PreToolUse" etc. (tool groups mix Pre and Post)
    pub name: String,               // "session-start.py" or "SessionStart hook 2" (R6)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,    // full configured command line (tooltip)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matcher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_file: Option<String>, // display form, e.g. ".claude/settings.json"
    pub state: HookState,
    pub started_at: u64,            // unix ms
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    /// What the hook added to Claude's context (additionalContext or plain stdout), bounded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(default)]
    pub context_bytes: u64,         // size before bounding
    #[serde(default)]
    pub context_lines: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr: Option<String>,     // bounded
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,     // block / deny / stop reason
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HookState { Running, Succeeded, Blocked, Failed, Cancelled }
```

Helpers on `HookGroup`: `running()`, `failed()`, `blocked()`, `total_duration_ms()`,
`context_bytes()`, `summary_line() -> String` (the plain-text fallback, e.g.
"Ran 2 SessionStart hooks · exit 0 · 1.9s · +2.1 KB context"), and `visible(show_output: bool)`
(false only for an all-succeeded group when the setting is off).

Bounds (R7.3): `context` and `stderr` keep at most 64 lines and 16 KB each (cut on a char
boundary, `truncated = true`); the row stays one `Row` whose JSON is written with
`rows[0].text = …` like tool rows (`runtime.rs:1296-1300`), not through `Transcript::append`.

`Interjection` (`transcript.rs:8`) gains
`#[serde(default, skip_serializing_if = "Option::is_none")] pub source: Option<String>` for the
"SessionStart · session-start.py" text after the label (R2.2, R4.3). Older builds ignore the
unknown field (no `deny_unknown_fields`). New severity value `"continue"` (Stop continuation).

`provider.rs` `Event` (`:105`) gains `Hook(crate::transcript::hooks::HookGroup)` — a full
snapshot of the group each time it changes, keyed by `group.key`, mirroring `Event::Tool`.

## 3. Hook tracking in the Claude protocol

New file `crates/monocode-core/src/provider/hooks.rs`, a field `hooks: HookTracker` on
`Protocol` (`provider.rs:332`), used only for `Kind::Claude`.

- `hook_started` → find or open the group:
  - `hook_event` ∈ {PreToolUse, PostToolUse, PostToolUseFailure, PermissionRequest} → tool group
    `tool:<id>` of the most recent tool call whose name equals the matcher suffix of `hook_name`
    (e.g. `PreToolUse:Bash` → `Bash`) and that is running (Pre) or the most recent completed
    (Post). The tracker learns tool calls where `frame()` pushes `Event::Tool` for Claude
    `tool_use` blocks and their results. No match → attach to the last tool call; none at all →
    a standalone group (rendered like a session group).
  - any other event → the open group with the same `hook_name` whose runs are not all finished;
    else a new group with key `"{hook_name}#{n}"` (`n` counts groups per session).
  - push a `Running` run with `started_at = now`, name from §4; emit `Event::Hook(snapshot)`.
  - if the group is a SessionStart or UserPromptSubmit group and the turn has produced no assistant
    text yet, emit `Event::Status(format!("Running {event} hook"))`.
- `hook_progress` → ignored for display (no UI on the boards); keep nothing.
- `hook_response` → find the run by `hook_id` (unknown id → create it finished, so frames
  without `hook_started` still show); set `duration_ms`, `exit_code`, and:
  - parse `stdout` (then `output`) as a JSON object when possible (R7.1):
    `systemMessage` → emit `Event::Interjection { custom_type: "hook", severity: None,
    source: "<Event> · <name>", text }` **after** the group snapshot;
    `hookSpecificOutput.additionalContext` → `context`;
    PreToolUse `hookSpecificOutput.permissionDecision == "deny"` or `decision == "block"` →
    `state = Blocked`, `reason`;
    Stop / SubagentStop `decision == "block"` → emit the Stop interjection (R4.3,
    severity `"continue"`, text = reason), run state `Succeeded`.
  - non-JSON stdout with exit 0 on SessionStart / UserPromptSubmit → `context` (R7.2).
  - exit code 2 → `Blocked` with `reason = stderr` (PreToolUse, UserPromptSubmit) or Stop
    continuation (Stop).
  - `outcome == "error"` or other non-zero exit → `Failed`, `stderr`.
  - `outcome == "cancelled"` → `Cancelled`.
  - emit `Event::Hook(snapshot)`; when the last running session-start/prompt group finishes,
    emit `Event::Status("Streaming…".into())` so the strip returns to normal.
- The old failure path (`provider.rs:1275-1304`) is replaced: a failed hook becomes a group with a
  `Failed` run (R4.4). Rewrite test `claude_failed_hook_surfaces_as_an_interjection` accordingly.

## 4. Command names (R6)

New file `crates/monocode-core/src/provider/hooks/config.rs` (or `hooks_config.rs`):

- Load, once per turn launch, the `hooks` objects of: user settings
  `<claude home>/settings.json` (resolve the home exactly as `provider/goal.rs:115-135` does:
  account directory, then `CLAUDE_CONFIG_DIR` in the request environment, then the account home),
  `<cwd>/.claude/settings.json`, `<cwd>/.claude/settings.local.json`, in that order (Claude merges
  them; the order is what `--setting-sources=user,project,local` loads, `provider.rs:2010`).
- For an event and the matcher from `hook_name`, list `type: "command"` entries whose matcher
  matches (exact, `*`/empty, or a regex as Claude does; `regex = "1"` is already a
  monocode-core dependency) in file order.
- The n-th `hook_started` for that `hook_name` in a group gets the n-th entry: `name` = file name of
  the first token that contains `/` or `\` (strip quotes and `$CLAUDE_PROJECT_DIR`), else the first
  token; `command`, `matcher`, `settings_file` (displayed relative to the cwd, or `~/…`).
- If the number of `hook_started` frames exceeds the list, or nothing loads, use
  `"{event} hook {n}"` and leave the optional fields empty. Plugin hooks are not read.
- Pure functions, no I/O inside matching; the loader takes file contents so tests need no files.

## 5. Launch flag (R8.3)

`--include-hook-events` is added to the Claude args in `provider.rs:1916-1927` only when hooks
are enabled (`!settings.disable_claude_hooks && !settings.text_only`) **and** the binary supports
it. Support is probed by running `<binary> --help` once per `(path, mtime)` and caching the
answer, following the identity cache in `provider/discovery.rs:5-30` (binary resolution calls
`discovery::matches` from `provider.rs:262-277`); timeout 5 s; any failure = unsupported. The
launch never waits for it: the first call starts the probe on a background thread and returns
"unknown", which launches without the flag; later launches use the cached answer.
Parked processes are keyed on launch settings (`provider/parked.rs:515-531`); add the flag
decision to that key so a process launched without the flag is not reused once support is known.

## 6. GPUI runtime and persistence

- `crates/monocode-gpui/src/runtime.rs`: next to `tool_rows`, keep `hook_rows: HashMap<String,
  usize>`. `Event::Hook(group)` → `begin(hooks::ROLE)` on first sight, then
  `rows[ix].text = serde_json::to_string(&group)`, update `start` and `pending` exactly like
  `Event::Tool` (`:1287-1311`), including the `block_extents` dirty-block path. Mark `boundary`
  only for the first snapshot. `Event::Interjection` keeps its path; pass `source` through.
- `crates/monocode-core/src/store/shared/blocks.rs`:
  - `update()` (`:225`): `role == "hook"` → `block["role"] = "system"`,
    `block["text"] = group.summary_line()`, `block["nativeHook"] = <group JSON>`; `sentAt` as for
    interjections. Interjection branch (`:247`) also writes `interjection.source` when present.
  - `project_content()` (`:118`): if `block["nativeHook"].is_object()` → a single row with role
    `"hook"` and the JSON text (before the interjection and generic branches);
    interjection branch reads `interjection.source`.
  - Older Native builds: `nativeHook` is unknown → the block projects as a `system` plain-text row
    showing the summary line (generic branch, `:157-170`). The Tauri app renders it as dim text
    (`AgentTranscript.tsx:2482-2492`). Both satisfy R8.2.
- `crates/monocode-gpui/src/mobile/transcript.rs:322`: map `"hook"` to a one-line system item using
  `summary_line()` (or skip it when the group is a tool group); keep interjection mapping.

## 7. GPUI rendering

- `transcript.rs` row → body (`:3980`): `role == "hook"` → parse `HookGroup`:
  - `tool_id: Some(id)` → no own row; insert into `self.tool_hooks: HashMap<String, HookGroup>`
    (filled in a pre-pass over the source rows so a tool row drawn before its hook row still gets
    it).
  - else → `Body::Hook(Box<HookGroup>)` unless `!group.visible(show_hook_output)`.
  - Hook rows are **not** work: do not add `"hook"` to the `"tool" | "reasoning"` sets
    (`:3661-3665`, `:3925`, `:4088`, `transcript/phases.rs:42`) so "Fold finished work" leaves them
    visible (R2.5).
- New file `crates/monocode-gpui/src/transcript/hooks.rs` with the renderers:
  - `hook_group_row`: the phase-row layout (`transcript.rs` `Body::Phase` render: tile 22×18,
    gap 8, py 4, 14/20, ink .5) with right-aligned meta (12 px, ink .4, tabular numbers) like the
    subagent row (`transcript/tasks.rs:419`). Tile: spinner while running, `zap` icon otherwise,
    chevron on hover/open (`phase_tile` as for phases). Open state in `self.expanded` keyed by the
    row's message start.
  - `hook_run_line`: on the rail (`activity.rs:383`), glyph 14 (spinner / `check` / `shield-alert`
    warning / `close` fail), mono 12 ink .7 name, meta, chevron; tooltip with command + matcher.
  - `hook_output_frame`: code-block frame (`transcript.rs:5101`: r 10, border ink .1, bg ink .04;
    warning/fail tone = border colour 45 % + bg 7 %), header 32 px, body mono 12/20 first 6 lines,
    "Show all N lines" toggle, footer 30 px with stderr / settings file, copy button
    (`chrome_button("copy")`).
  - Live timer: while a run is `Running`, show `crate::shell::live_elapsed(now - started_at)`;
    reuse the 1 s clock the status line uses (`composer_dock.rs:481-488`) by notifying the
    transcript when any running hook row is visible. ≥ 10 s → `warning_color()`.
- Tool rows (`transcript/tools.rs:71` `tool_line`): append the meta from `self.tool_hooks[call.id]`
  right-aligned: all succeeded → "N hooks ✓" (hidden when the setting is off); blocked →
  "Blocked by PreToolUse" warning; mixed → "PreToolUse ✓ · PostToolUse failed" with the failed
  part in fail colour. Blocked/failed runs render `hook_output_frame` under the tool line, open by
  default.
- Interjection render (`transcript.rs:5407`): draw `note.source` after the label in ink .4;
  severity `"continue"` → label "Asked Claude to continue" in `warning_color()`.
- Search text (`transcript.rs:1060-1070`): `Body::Hook` → names + context text.
- Status strip: `Transcript::live_turn` (`transcript.rs:1160`): when the active turn's newest row
  is a running session/prompt hook group, the step is
  `"{longest running run name} · Claude starts when it finishes"`. The phase comes from
  `Event::Status` (§3).

## 8. Setting (R5)

- `settings/preferences.rs`: `pub show_hook_output: bool` (default `true` in `Default`, `:209`
  area). Native-only: **not** added to `desktop_preferences/workspace_preferences.rs`.
- `settings/pages/providers.rs:135`: after the "Claude Code hooks" row, a sub-row with id
  `"hook-output"`, label "Show hook output in chat", the board's description, and
  `toggle("hook-output", …, p.show_hook_output, !p.claude_hooks, cx, …)`.
- `settings/widgets.rs`: add `sub_row(..)` (same as `row` with left padding 40 px = row px 16 +
  24) or an `indent: bool` on `row`; use it only here for now.
- `settings/model.rs:583`: index entry `("hook-output", Section::Providers, "Show hook output in
  chat", "hooks receipts transcript sessionstart chat output")`.
- The transcript reads it in `Transcript::apply_preferences` (`transcript.rs:2939-2960`), next to
  `fold_work = p.fold_finished_work`: add `show_hook_output` to the early-return comparison and
  the assignments so a change rebuilds the rows.

## 9. Edge cases

| Case | Behaviour |
|---|---|
| Hooks disabled (`disableAllHooks`) | No frames; nothing shows. Flag not passed. |
| Text-only / side questions (`btw.rs:690`, `emoji_library/import.rs:390`) | `disable_claude_hooks: true` already; unaffected. |
| Parked process reused for the next turn (`provider/parked.rs`) | No new SessionStart runs; nothing to show. Frames that arrive while parked are dropped by the settle loop (`:658-700`); acceptable, since they belong to no turn. |
| Prewarmed processes | Do not exist today (no prewarm code); the old board note about buffering a prewarmed SessionStart does not apply. If prewarming is added later, it must replay buffered hook groups into the first turn. |
| `--resume` launch | SessionStart source `resume`; group title still "Ran N SessionStart hooks", meta source `resume`. |
| Compaction | SessionStart `compact` arrives mid-turn; it becomes a group at that point in the turn. |
| Stop pressed while a hook runs | Mark running runs `Cancelled` where tool rows are cancelled: add `Row::cancel_running_hook()` beside `cancel_running_tool` (core `transcript.rs:62`) and call it at the same sites (`monocode-gpui/src/transcript.rs:2980`, `conversation/history.rs:646`). |
| Frames without `hook_started` (older CLI) | `hook_response` creates a finished run. |
| Many hooks on every tool call | Tool groups are folded into tool-row meta; no extra rows. |
| Codex, Pi, OpenCode, ACP | No change; their interjections keep working. Pi's interjections (`provider/pi.rs:477`) get `source: None`. |
| Claude TUI sessions | Out of scope (`tui_session.rs` uses hooks only for busy state). |
| Old sessions with "Hook" concern interjections | Render unchanged (R8.1). |

## 10. Compatibility and rollout

- No schema change; the desktop database stays untouched (`.trellis/spec/core/persistence-and-compat.md`).
- New JSON fields are optional with `serde(default)`; unknown-field tolerance both ways.
- Rollback: revert the PR; saved `nativeHook` blocks then read as plain system text (the older
  behaviour in §6).

## Decisions (user, 2026-12-05: "都按你推荐")

- Tool hooks attach to the latest tool call with the matching tool name (open question 3). Accepted limitation: with parallel calls of the same tool a result can land on the wrong row; note it in the PR.
- All other open questions in §11 take their recommended default.

## 11. Open questions (recommended defaults are what this design implements)

1. **Command names from settings files (R6).** Frames carry no command. Default: resolve from the
   three settings files by order; fall back to "<Event> hook n". Alternative: always the fallback
   (simpler, less informative).
2. **`--include-hook-events` probe.** Default: probe `--help` per binary, background-warmed, launch
   without the flag until known. Alternative: require a minimum Claude version (needs the version
   that introduced the flag, not known from the docs read).
3. **Tool-hook attribution without `tool_use_id`.** Default: latest matching tool name (§3). With
   parallel calls of the same tool the meta may land on the wrong row; acceptable for v1.
4. **Output bounds.** Default 64 lines / 16 KB per field; "Show all" shows what was kept and says
   "truncated" when cut.
5. **UserPromptSubmit placement.** Default: after the user bubble, before the work line (board
   `hooks-done`).
