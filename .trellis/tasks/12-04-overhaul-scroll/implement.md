# Implement: Collapse long content

Read first: `prd.md`, `design.md`, `research/code-map.md`, `.trellis/spec/native/index.md`
(+ component-guidelines.md "Actions and keybindings", testing.md "Windows gotchas"), the
boards on Artideck page `overhaul-scroll`. All code paths under `crates/monocode-gpui/src/`.

## 0. Setup (this Windows machine)

- Branch `feat/transcript-sticky-collapse` in a worktree from `origin/main`.
- Do not copy the 85 GB target. Share the main checkout's: from the worktree,
  `export CARGO_TARGET_DIR=C:/dev/monoptah/crates/monocode-gpui/target`.
- Toolchain: `export RUSTUP_TOOLCHAIN=1.98.1` (stable 1.93 cannot build vendored gpui-pre).
- No nextest here. Close Native Dev before running tests (it locks the exe), or always pass
  `--bin monocode-gpui`.

## 1. Ordered checklist

Make all edits first; test once at the end (CLAUDE.md "Test in one pass per task").

1. **Motion-loop re-anchor fix (R2.3)** — `transcript.rs`
   - Extract the "nearest surviving row of the same turn at or above, else first below" rule
     from `rebuild` (`transcript.rs:4603-4627`) into `fn reanchor_after_removal(&mut self,
     key: (usize, usize), turn: Option<usize>, offset: Pixels)`.
   - Call it from `rebuild` (same behaviour) and from the motion loop
     (`transcript.rs:4918-4952`) when the anchor key is no longer present.
2. **Block index** — new `transcript/sticky.rs` (`mod sticky;` in `transcript.rs`)
   - `enum Block`, `struct BlockSlot`, `fn build_index(rows, …) -> Vec<Option<BlockSlot>>`
     (design §2). Field `blocks: Vec<Option<BlockSlot>>` on `TranscriptView`, built in
     `rebuild` after `index_messages()` and kept in sync on the partial rebuild paths.
3. **Resolver + state** — `sticky.rs`
   - `fn resolve_sticky(&self) -> Option<Sticky>` (design §2 steps 1–4), `Sticky { block,
     header_key, title, icon, position: Option<(u32, u32)> }`.
   - In `render` (`transcript.rs:6492`), after `logical_scroll_top`, set `self.sticky`.
4. **Collapse** — `transcript.rs` / `sticky.rs`
   - `collapse_block`, `collapse_sticky`, `collapse_all`, fields `collapse_anchor`, `flash`
     (design §4). `AgentPanels::close_all()` in `transcript/tasks.rs`.
   - Motion loop prefers `collapse_anchor`; clear it when no closing motion remains.
   - Header highlight in the Phase / WorkLine / Tool / prompt row renderers when `flash`
     matches; respect `cx.reduce_motion()`.
5. **Sticky overlay** — `sticky.rs` `fn sticky_row(&mut self, cx) -> Option<AnyElement>`,
   added as `.children(self.sticky_row(cx))` after the list in render (next to the jump button,
   `transcript.rs:~6646`). Visuals per design §3 and board `scroll-sticky`.
6. **Prompt navigation** — `transcript/outline.rs`: `previous_prompt`, `next_prompt` using
   `measure_active` + `jump_to_prompt`.
7. **Escape** — `conversation.rs` `dismiss_transient` (`:3619`): last step
   `collapse_sticky`.
8. **Actions, bindings, routing** — `actions!(transcript, [CollapseAllBlocks, PreviousPrompt,
   NextPrompt])`; bindings `shift-escape`, `alt-up`, `alt-down` in `shell::bind_keys`
   (`Workspace` context, `shell.rs:~290`); handlers on the Shell root next to `DismissMenu`
   (`shell.rs:10272`) using `escape_stop_target` to find the conversation.
9. **Keymap names** — `settings/keymap.rs` `command()` (design §5).
10. **Context menu** — `shell/session_groups.rs`: "Collapse all" item after Rename (single
    session; disabled without a loaded conversation) and its handler.
11. **Hint** — `Preferences.collapse_hint_seen` (`settings/preferences.rs`, serde default
    false); hint overlay in `sticky.rs`; set the preference when shown (design §6).

## 2. Tests to add (Linux-portable, `#[gpui::test]`)

Put transcript tests in `transcript/sticky.rs` (`#[cfg(test)] mod tests`) using the window
helpers from `transcript/follow_tests.rs` (`chat_mode(cx, false)`, `row(..)`) and the setup of
`closing_a_phase_keeps_its_header_and_final_frame_in_place` (`transcript.rs:7454`): a source of
one user row, an assistant row, N `tool` rows serialized from `ToolCall`, final assistant rows;
`work_folds.insert(1, true)`, `phases.insert(2, true)`, `rebuild(0)`. Use a 600 px tall window
so a 14-tool group is taller than the viewport.

| Test | Asserts |
|---|---|
| `sticky_shows_the_tool_group_and_its_position` | scroll to the 6th tool row → `sticky` is `Phase { group: 2 }` with position `(6, 14)` |
| `sticky_hides_when_the_header_is_visible` | scroll to the header row → None; close the group → None |
| `sticky_picks_the_innermost_open_block` | open work fold + phase, top inside phase → Phase |
| `sticky_covers_a_tall_single_row_part` | tool with long error output, part open, `offset_in_item` > 28 → `Part` |
| `collapse_from_inside_keeps_the_header_at_the_top` | twice: `set_reduce_motion(true)` and motion on (drive frames until `motions` is empty, as the existing closing test does); header row `bounds_for_item` top == list top ±1 px; `flash` set |
| `removing_the_anchored_row_keeps_the_reader_in_its_turn` | motion-loop regression: anchor on a row that a closing motion removes → top row is in the same turn, at or above |
| `collapse_all_closes_every_block` | phases/work folds/parts/prompts closed, top row's turn unchanged |
| `previous_and_next_prompt_move_between_messages` | 3 prompts; Alt-arrow actions move to neighbours; no-op at the ends |
| `the_hint_shows_once` | first sticky sets the hint and the preference; a second sticky does not show it |

Escape ordering test in `shell/escape_tests.rs` (follow the existing busy-session tests there):
busy session with a sticky block → first `simulate_keystrokes("escape")` keeps the turn busy
and closes the block; second stops it. Keystrokes: `escape`, `shift-escape`, `alt-up`,
`alt-down` (no `cmd-…`).

Keep green: `transcript::follow_tests`, `transcript::scroll_tests`, `transcript::perf_scroll`,
`transcript::outline`, `shell::escape_tests`, and `closing_a_phase_keeps_its_header_and_final_frame_in_place`.

## 3. Validation (one pass, from `crates/monocode-gpui` in the worktree)

```bash
export RUSTUP_TOOLCHAIN=1.98.1 CARGO_TARGET_DIR=C:/dev/monoptah/crates/monocode-gpui/target
cargo fmt --all
cargo nclippy -p monocode-gpui --all-targets -- -D warnings      # judge only your files (testing.md, Windows gotchas)
cargo ntest -p monocode-gpui --bin monocode-gpui transcript::sticky -- --test-threads=1
cargo ntest -p monocode-gpui --bin monocode-gpui transcript::follow_tests -- --test-threads=1
cargo ntest -p monocode-gpui --bin monocode-gpui transcript::scroll_tests -- --test-threads=1
cargo ntest -p monocode-gpui --bin monocode-gpui transcript::perf_scroll -- --test-threads=1
cargo ntest -p monocode-gpui --bin monocode-gpui transcript::outline -- --test-threads=1
cargo ntest -p monocode-gpui --bin monocode-gpui closing_a_phase -- --test-threads=1
cargo ntest -p monocode-gpui --bin monocode-gpui shell::escape_tests -- --test-threads=1
cargo ntest -p monocode-gpui --bin monocode-gpui settings::keymap -- --test-threads=1
```

Fix and rerun only what failed. Read exit codes directly, never through a pipe. CI runs the full
GPUI suite on Linux.

## 4. Verify against the boards in Native Dev

1. From the worktree: `RUSTUP_TOOLCHAIN=1.98.1 npm run native:dev -- --detach` (isolated data;
   never the installed app's data).
2. Produce a long tool group: in a new Claude session ask for something that runs 14+
   commands (e.g. "run `ls` in each of crates, docs, scripts, src, host, web, tests, mobile,
   public, vendor, output, src-tauri, .github, .trellis one by one"), wait for the answer, open
   "worked for" and the tool group.
3. Capture with PrintWindow (`.artideck/artifacts/artboard/native-ui/tools/capture.ps1`) and
   compare side by side with the boards on Artideck page `overhaul-scroll`:
   - `scroll-sticky`: scroll into the group → sticky row, "· N of 14", Collapse + Esc.
   - `scroll-collapsed`: press Esc → header at the top, highlighted, answer below.
   - `scroll-keys`: Shift+Esc closes everything; Alt+↑/↓ jump between messages; the hint bar
     appeared once (restart the app: it does not appear again).
4. Also check: Esc during a running turn (first collapses, second stops); Alt+↑ inside the diff
   review still moves between hunks; light theme.
5. Remove nothing of the user's; stop Native Dev when done.

## 5. Review gate and delivery

- One review for the whole task (CLAUDE.md "Review once per request"): hand the reviewer this
  file's checklist mapped to `file:line` + test names.
- PR `feat(native): keep long transcript blocks collapsible from anywhere`, body per
  `.github/pull_request_template.md`, screenshots of the three states.

## Rollback points

- Step 1 alone is a safe standalone fix (can ship first as `fix(native): keep the reader's
  place when closing work folds`).
- Everything else is additive; reverting the PR removes it. The preference defaults to false and
  is ignored by older builds.
