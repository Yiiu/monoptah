# Research: Claude hook frames and the Native code paths they touch

Collected 2026-12-05 while planning `12-04-overhaul-hooks`. Read-only; no build was run.

## 1. What Claude Code sends

Claude Code (stream-json and the Agent SDK) has three hook lifecycle messages
(Agent SDK reference, `SDKHookStartedMessage` / `SDKHookProgressMessage` /
`SDKHookResponseMessage`; copy read from the docs mirror in
`zhukunpenglinyutong/jetbrains-cc-gui:docs/sdk/claude-agent-sdk.md`):

```ts
{ type: "system", subtype: "hook_started",  hook_id, hook_name, hook_event, uuid, session_id }
{ type: "system", subtype: "hook_progress", hook_id, hook_name, hook_event, stdout, stderr, output, uuid, session_id }
{ type: "system", subtype: "hook_response", hook_id, hook_name, hook_event, output, stdout, stderr,
  exit_code?, outcome: "success" | "error" | "cancelled", uuid, session_id }
```

- `hook_name` is `<Event>:<matcher or source>`, e.g. `SessionStart:startup`, `SessionStart:resume`
  (t3code fixture `multi_turn_restart`), `PreToolUse:Bash`.
- `hook_id` is one UUID per **command run**; two commands under one matcher give two ids with the
  same `hook_name`. **No frame carries the command line or the script path.**
- SDK option `includeHookEvents` / CLI flag `--include-hook-events`: "Include hook lifecycle events
  in the message stream". Without it Claude still emits SessionStart `hook_started` and
  `hook_response` (observed in every t3code Claude fixture, e.g.
  `apps/server/src/orchestration-v2/testkit/fixtures/multi_turn_restart/claude_transcript.ndjson`,
  where they arrive **before** `system/init`). UserPromptSubmit, PreToolUse, PostToolUse and Stop
  frames need the flag.
- The hook's own JSON output (when its stdout is JSON) carries `systemMessage` (shown to the user),
  `hookSpecificOutput.additionalContext` (added to Claude's context), `decision`/`reason`,
  `hookSpecificOutput.permissionDecision` / `permissionDecisionReason` (PreToolUse), `continue` /
  `stopReason`. Plain stdout of SessionStart and UserPromptSubmit is added to context; exit code 2
  blocks and stderr is the reason.

Real frame pair (t3code fixture, trimmed):

```json
{"type":"system","subtype":"hook_started","hook_id":"96353a54-8984-4e77-8060-b1dc6b030cf6","hook_name":"SessionStart:startup","hook_event":"SessionStart","uuid":"ffbfcc28-…","session_id":"a9b9a331-…"}
{"type":"system","subtype":"hook_response","hook_id":"96353a54-8984-4e77-8060-b1dc6b030cf6","hook_name":"SessionStart:startup","hook_event":"SessionStart","output":"","stdout":"","stderr":"","exit_code":0,"outcome":"success","uuid":"bbf29fb9-…","session_id":"a9b9a331-…"}
```

## 2. What Native does today

| Concern | Where | Today |
|---|---|---|
| Claude launch args | `crates/monocode-core/src/provider.rs:1916-1927` | `--verbose --input-format stream-json --output-format stream-json --include-partial-messages --replay-user-messages --permission-prompt-tool stdio`; **no `--include-hook-events`** |
| Hooks on/off | `provider.rs:1993-1995` | `disableAllHooks` in `--settings` when `settings.disable_claude_hooks` or `text_only` |
| Hook frames | `provider.rs:1275-1304` | only `hook_response` with `outcome != "success"` → `Event::Interjection { custom_type: "hook", severity: "concern", text: "<name> hook failed (exit code N)\n<stderr|stdout|output>" }`; `hook_started` / `hook_progress` / successful responses are dropped |
| Test | `provider.rs:3088` `claude_failed_hook_surfaces_as_an_interjection` | asserts the above, and that a success frame yields no event |
| Event enum | `provider.rs:105-152` | no hook variant |
| Runtime → transcript | `crates/monocode-gpui/src/runtime.rs:1369-1385` | `Event::Interjection` → `transcript.begin("interjection")` + JSON; `Event::Tool` (`:1287`) keeps `tool_rows` by id; `Event::Status` (`:1424`) sets the status phase |
| Core row model | `crates/monocode-core/src/transcript.rs:8-23, 47-56` | `Row { role, text, first, sent_at }`; `Interjection` JSON, label `"hook" => "Hook"` |
| Persistence | `crates/monocode-core/src/store/shared/blocks.rs:118-182` (project) and `:225-420` (update) | rows ↔ desktop blocks. Interjection ↔ `{"role":"system","interjection":{customType,severity}}`. A row role that is not special-cased falls to the generic branch and, on reload, projects back as `"system"` plain text → **a new role needs explicit handling in both directions** |
| Chunk reader | `crates/monocode-core/src/store/native_chunks/reader.rs:59-76` | lowercase/hyphen roles are `Other`; no change needed for a new role |
| Tauri app | `src/features/sessions/ui/AgentTranscript.tsx:2482-2492` | a `system` block without `interjection` renders its `text` as dim pre text → a readable fallback line |
| GPUI row → body | `crates/monocode-gpui/src/transcript.rs:3980-3993` | `"interjection"` → `Body::Interjection` |
| GPUI interjection render | `transcript.rs:5407-5470` | rule + label + severity, body 12.5/20 clamped to 80 px with Show more |
| Work/fold classification | `transcript.rs:3655-3670, 3925, 4088`; `transcript/phases.rs:42` | only `tool` / `reasoning` (and assistant prose) count as work, so a new role stays outside the fold |
| Tool line | `crates/monocode-gpui/src/transcript/tools.rs:71` `tool_line` | no hook meta slot |
| Status strip | `crates/monocode-gpui/src/conversation/composer_dock.rs:493-560` | phase = `state.phase`, step = `transcript.live_turn(..)` (`transcript.rs:1160`) |
| Search text | `transcript.rs:1060-1070` | per-body text for find-in-transcript |
| Mobile web transcript | `crates/monocode-gpui/src/mobile/transcript.rs:322` | maps roles; unknown roles need a decision |
| Settings row | `crates/monocode-gpui/src/settings/pages/providers.rs:135` | "Claude Code hooks" toggle → `p.claude_hooks` |
| Settings search index | `crates/monocode-gpui/src/settings/model.rs:583-587` | `("claude-hooks", Section::Providers, …)` |
| Preference | `crates/monocode-gpui/src/settings/preferences.rs:24-26, 103, 209` | `#[serde(default)]` struct; `claude_hooks: true` default |
| Desktop mirror | `crates/monocode-core/src/desktop_preferences/workspace_preferences.rs:32` | `claude_hooks` ↔ localStorage `claudeHooks`; native-only prefs (e.g. `idle_agents`) are not in this list |
| Pref → request | `crates/monocode-gpui/src/conversation.rs:1830-1832`, `conversation/commands.rs:128-130` | `disable_claude_hooks = !claude_hooks` |
| Widgets | `crates/monocode-gpui/src/settings/widgets.rs:279` `row`, `:404` `toggle(id, label, on, disabled, cx, change)` | `toggle` already has `disabled`; `row` has no indent |
| Parked processes | `crates/monocode-core/src/provider/parked.rs:640-700` | frames that arrive while a process is parked are read and dropped (only approvals/questions resolved); the parked key includes `disable_claude_hooks` (`:527`) |
| Prewarming | none | there is no process started before the first prompt; a parked process is reused for the **same** conversation, so it runs no new SessionStart |
| CLI capability probing | none | no helper checks whether a Claude flag exists |

## 3. Consequences for the plan

1. Per-command names ("session-start.py") are not on the wire. They can only come from reading the
   hook configuration Claude loaded (`--setting-sources=user,project,local`: `~/.claude/settings.json`,
   `<cwd>/.claude/settings.json`, `<cwd>/.claude/settings.local.json`) and matching by event,
   matcher and start order. Fallback when that fails: `<Event> hook N`.
2. Turning on `--include-hook-events` is required for UserPromptSubmit / tool / Stop hooks. An
   older Claude that does not know the flag would exit at launch, so the flag needs a capability
   check.
3. Hook frames carry no `tool_use_id`. Tool hooks attach to the most recent tool call whose name
   matches the matcher suffix and is still running (PreToolUse) or just completed (PostToolUse).
4. A new transcript role must be special-cased in `blocks.rs` both ways, or it reloads as plain
   system text.
