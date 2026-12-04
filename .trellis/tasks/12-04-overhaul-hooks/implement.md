# Implement: Hook visibility in the transcript

Ordered steps. Requirements: `prd.md`; design and file:line anchors: `design.md`; wire format:
`research/hook-frames-and-code-paths.md`. Read `.trellis/spec/native/index.md` and
`.trellis/spec/core/index.md` (and the files listed in `implement.jsonl`) first.

Branch `feat/overhaul-hooks` in its own worktree from `origin/main`. No other overhaul child is
required first. `12-04-overhaul-features` also adds a settings row; whichever lands second
rebases (parent `prd.md`, "Ordering").

**Test discipline (CLAUDE.md "Developing the native app").** Make all edits of a phase first,
then run fmt, clippy and only the related tests once. Do not re-run tests after each small edit.

## A. Confirm the wire (no code yet)

1. Record real frames from the Claude CLI this machine runs, in a scratch directory outside the
   repo, with a throwaway project whose `.claude/settings.json` defines: two SessionStart commands
   (one prints `{"systemMessage":"…","hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"…"}}`,
   one sleeps 12 s), one UserPromptSubmit command, a PreToolUse `Bash` command that exits 2 on
   `rm -rf`, a PostToolUse command that exits 1, and a Stop command that returns
   `{"decision":"block","reason":"…"}` once.
   Run `claude -p "…" --output-format stream-json --verbose --include-hook-events` and once
   without the flag. Check: (a) which events appear without the flag, (b) the `hook_name` format
   for tool hooks, (c) that one `hook_id` = one command, (d) ordering against the tool's
   `tool_use` and `tool_result`. Update `research/hook-frames-and-code-paths.md` §1 if anything
   differs, and save the trimmed frames as test fixtures (step B5). Keep fixture content
   fictional (no real paths or tokens).
2. Run `claude --help` and confirm the flag is listed. If the installed CLI does not list it, keep
   going: §5 of the design handles that.

## B. Core (monocode-core)

3. `src/transcript/hooks.rs` (new) + `pub mod hooks;` in `src/transcript.rs`: `ROLE`,
   `HookGroup`, `HookRun`, `HookState`, helpers (`summary_line`, `visible`, `total_duration_ms`,
   `context_bytes`, bounding helper), `Row::cancel_running_hook` next to `cancel_running_tool`
   (`src/transcript.rs:62`). Add `source: Option<String>` to `Interjection` (`src/transcript.rs:8`)
   with `serde(default, skip_serializing_if)`; fix every struct literal (`provider.rs:1299`,
   `provider/pi.rs:477`, `provider/goal.rs:561` area, `store/monocode_import.rs:266`,
   `store/shared/blocks.rs:130`, GPUI `runtime.rs:1374`, tests).
4. `src/provider/hooks.rs` (new): `HookTracker` (design §3) and the settings-file name resolver
   (design §4) as pure functions over file contents plus a thin loader. `Event::Hook(HookGroup)`
   in `src/provider.rs:105`. In `Protocol` (`provider.rs:332`) add the tracker; in `frame()`
   (`:506`) route `system/hook_started|hook_progress|hook_response` to it, and feed it tool calls
   where Claude `tool_use` / tool results become `Event::Tool`. Remove the old failure branch
   (`:1275-1304`).
5. Launch flag (design §5): probe cache beside `provider/discovery.rs`; in the Claude args
   (`provider.rs:1916-1927`) add `--include-hook-events` when hooks are on and the probe said yes;
   add that decision to the parked key (`provider/parked.rs:515-531`).
6. `src/store/shared/blocks.rs`: `update()` hook branch and interjection `source`;
   `project_content()` `nativeHook` branch and interjection `source` (design §6).
7. Core tests (in the files they test, `#[cfg(test)]`; fixtures as `json!` literals built from
   step 1):
   - `provider/hooks.rs`: `session_start_pair_becomes_one_group_with_two_runs`,
     `system_message_emits_a_hook_interjection_after_the_group`,
     `additional_context_and_plain_stdout_count_as_context`,
     `pre_tool_use_exit_2_blocks_with_stderr_reason`,
     `deny_permission_decision_blocks_with_its_reason`,
     `post_tool_use_failure_attaches_to_the_completed_tool`,
     `stop_block_emits_a_continue_interjection`,
     `response_without_started_creates_a_finished_run`,
     `status_reports_running_hook_until_the_group_finishes`,
     `output_is_bounded_and_marked_truncated`,
     name resolver: `names_follow_config_order_per_matcher`,
     `unmatched_count_falls_back_to_event_hook_n`, `matcher_star_and_regex_match_tools`.
   - `provider.rs`: rewrite `claude_failed_hook_surfaces_as_an_interjection` into
     `claude_failed_session_start_hook_is_a_failed_group`; add
     `claude_args_include_hook_events_only_when_supported_and_enabled` (with the probe stubbed).
   - `store/shared/blocks.rs`: `hook_rows_round_trip_through_desktop_blocks`,
     `hook_block_is_a_system_block_with_a_summary_text` (the stored block has `role:"system"`
     and the summary line as `text`, which is what older readers show),
     `interjection_source_round_trips`.

## C. GPUI (monocode-gpui)

8. `src/runtime.rs`: `hook_rows` map and the `Event::Hook` arm (design §6), `source` on
   interjections; cancel running hooks where tools are cancelled
   (`src/transcript.rs:2980`, `src/conversation/history.rs:646`).
9. `src/transcript/hooks.rs` (new, `mod hooks;` in `src/transcript.rs`): group row, run line,
   output frame, tool-row meta (design §7). Hook rows into `Body::Hook`; tool groups into
   `tool_hooks`; tool meta in `src/transcript/tools.rs:71`; interjection `source` and
   `"continue"` severity in the render at `src/transcript.rs:5407`; search text at `:1060`;
   `live_turn` step at `:1160`. Do not add `"hook"` to the work-role sets.
10. `src/mobile/transcript.rs:322`: map `"hook"` (design §6).
11. Settings: `settings/preferences.rs` field + default; `settings/widgets.rs` sub-row;
    `settings/pages/providers.rs:135` row; `settings/model.rs:583` index entry;
    `Transcript::apply_preferences` (`src/transcript.rs:2939`).
12. GPUI tests (Linux-portable: no `cmd-` keys, no macOS paths; see `.trellis/spec/native/testing.md`),
    in a new `src/transcript/hooks_tests.rs` (`#[cfg(test)] mod hooks_tests;`) unless noted:
    - `session_hook_group_renders_outside_the_fold` — a finished turn with "Fold finished work" on
      keeps the receipt row visible.
    - `running_hook_shows_spinner_timer_and_turns_warning_after_ten_seconds` — use
      `cx.executor().advance_clock`.
    - `receipt_expands_to_runs_and_run_expands_to_output_with_show_all`.
    - `tool_row_shows_hook_meta_and_auto_expands_a_block`.
    - `stop_continue_interjection_shows_source_and_label`.
    - `show_hook_output_off_hides_receipts_but_not_failures_or_messages`.
    - `status_step_names_the_running_hook` (or extend the existing
      `streaming_step_parses_only_when_the_latest_tool_changes` neighbourhood, `transcript.rs:6770`).
    - In `settings/` (beside existing settings tests): `hook_output_toggle_is_disabled_when_hooks_are_off`
      and that settings search finds "hook output".
    - `runtime` follow-up tests (`src/runtime/follow_up_tests.rs` pattern): an `Event::Hook`
      updated twice keeps one row.

## D. One-pass validation (this Windows machine)

Run from the worktree. The memory note `windows-build-env` applies: no nextest; use toolchain
1.98.1 for GPUI; reuse the main checkout's target dir instead of copying it.

```bash
export RUSTUP_TOOLCHAIN=1.98.1
export CARGO_TARGET_DIR=C:/dev/monoptah/crates/monocode-gpui/target
M=crates/monocode-gpui/Cargo.toml
cargo fmt --manifest-path $M --all
cargo clippy --locked --manifest-path $M -p monocode-core -p monocode-gpui --all-targets --profile native-dev -- -D warnings
cargo test --locked --manifest-path $M -p monocode-core --profile native-dev --lib -- hooks blocks::
cargo test --locked --manifest-path $M -p monocode-core --profile native-dev --lib -- provider::tests::claude
cargo test --locked --manifest-path $M -p monocode-gpui --profile native-dev -- hooks settings:: runtime:: --test-threads=1
```

Read each command's exit status directly (never through a pipe). Older local clippy may flag
`nonminimal_bool` in untouched files; CI's stable is authoritative for those. Fix and re-run only
what failed. CI runs the full GPUI and core suites on Linux for the PR.

## E. Verify against the boards (Native Dev)

13. `npm run native:dev -- --detach` from the worktree (isolated data). Open the throwaway project
    from step 1 in a Claude session and send a prompt that runs `rm -rf target` then a safe
    command. Compare with the Artideck boards (artboard `native-ui`, page `overhaul-hooks`):
    `hooks-running` while the 12 s hook runs (spinner, timers, yellow after 10 s, status strip),
    `hooks-done` after (receipt line, systemMessage divider, UserPromptSubmit line),
    `hooks-expanded` (expand twice, Show all, copy), `hooks-fail` (blocked + failed tool hooks,
    Stop continuation), `hooks-settings` (sub-toggle, disabled state, toggling hides receipts in
    the open transcript).
14. Quit and relaunch Native Dev: the same session shows the same rows.
15. Open the same session in the installed Tauri app or an older Native build if available:
    it opens; receipts read as one-line system text.
16. Capture screenshots of each state for the PR's Screenshots section (fictional project only).

## F. Land

17. One PR `feat(native): show Claude hooks in the transcript`, body per
    `.github/pull_request_template.md`, with the checklist mapping each PRD requirement to
    `file:line` and test (CLAUDE.md "Review once per request"). Squash-merge after review.
18. Update `.trellis/spec/core/persistence-and-compat.md` (the `nativeHook` block field) and
    `.trellis/spec/native/` if a reusable pattern emerged (sub-row widget), via
    `trellis-update-spec`.

## Rollback points

- B and C land together: `runtime.rs` matches `Event` without a catch-all arm, so adding
  `Event::Hook` does not compile until the GPUI arm exists.
- Abandoning: revert the PR. Saved `nativeHook` blocks then show as system text lines.
