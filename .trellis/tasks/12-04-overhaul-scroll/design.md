# Design: Collapse long content

Requirements: `prd.md`. Code facts with line numbers: `research/code-map.md`. All paths under
`crates/monocode-gpui/src/`.

## 1. Shape of the change

```
transcript/sticky.rs        NEW  block index, sticky resolver, sticky row element, hint bar
transcript.rs                    wire: build the block index in rebuild, render the overlay,
                                 collapse_block / collapse_all / collapse_sticky, motion-loop
                                 anchor fix, header highlight
transcript/outline.rs            previous_prompt / next_prompt (reuse jump_to_prompt)
conversation.rs                  dismiss_transient: collapse the sticky block last
shell.rs, shell/escape.rs        actions + bindings, route to the focused conversation
shell/session_groups.rs          "Collapse all" context-menu item
settings/keymap.rs               command() mapping for the new actions
settings/preferences.rs          collapse_hint_seen: bool
```

No `monocode-core` change. No persisted transcript format change.

## 2. Blocks and the sticky resolver

### Block kinds

```rust
// transcript/sticky.rs
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(super) enum Block {
    Work { turn: usize },                 // WorkLine header + rows with `work`
    Phase { group: usize },               // Phase header + Tool rows of that group (+ thought rows)
    Message { start: usize },             // `expanded` assistant message fold
    Prompt { start: usize },              // expanded user message (one row)
    Part { row_key: (usize, usize), part: String }, // agent panel / tool detail inside one Tool row
}
```

Hook groups (`overhaul-hooks`) add one variant later; keep every `match` on `Block`
exhaustive so that addition is compiler-guided.

### Index, built once per rebuild (not per frame)

In `rebuild` (after `self.rows` is final, next to `index_messages`, `transcript.rs:~4568`),
build `self.blocks: Vec<BlockSlot>` parallel to `rows`:

```rust
struct BlockSlot { header: usize, block: Block, ordinal: u32, count: u32 }   // per row, Option<…>
```

- For each open multi-row block, every child row stores the header's row index, the block,
  its 1-based ordinal among the block's step rows and the block's step count. Only
  `Body::Tool` rows count as steps for "N of M"; other children (reasoning, output) carry the
  ordinal of the step above them.
- Innermost wins: a Tool row inside an open Phase inside an open Work fold stores the Phase.
- Single-row blocks (Prompt, Part) are not indexed; they are resolved from the top item
  itself (below).

Cost: one pass over rows, which `rebuild` already does several times. Nothing is computed per
frame beyond an index lookup.

### Resolving the sticky block (per render, O(1) + one bounds read)

`fn sticky(&self) -> Option<Sticky>` with `top = self.list.logical_scroll_top()`:

1. `top.item_ix == footer_ix` → None. `document` → None.
2. If `self.blocks[top.item_ix]` is Some(slot) and `slot.header < top.item_ix` → sticky for
   `slot.block` with position `(slot.ordinal, slot.count)` (count only for `Phase`).
   If `slot.header == top.item_ix` → None (header visible).
3. Else, single tall item: if the top row is a `Body::Tool` with an open part
   (`agent_panels.part_open(..)` for its panel or error key) or an expanded prompt, and
   `top.offset_in_item > HEADER_LINE` (28 px, the tool line height) → sticky for that part, no
   count. This is why subagent panels do **not** need splitting into rows: `offset_in_item`
   already says the reader is inside the item below its header line.
4. Running phases inside their bounded window (`windowed_phases`) never yield a sticky (their
   header stays visible by construction).

Store the result in `self.sticky: Option<Sticky>` during render; change detection only
`cx.notify()`s when it changes (render already runs on every scroll via the list scroll handler,
`transcript.rs:6526`).

## 3. Sticky row: overlay, not a list element

GPUI's `list` virtualizes rows and positions them through `ListState`; it has no sticky
support, and re-rendering a header row element twice in a frame would duplicate element ids
and the phase tile entity. So the sticky row is an **absolute overlay** in the transcript root,
added after the list like the jump button:

- Position: top 0 of the transcript, full width, contents centred in the column
  (`max_w(COLUMN)`, `px(COLUMN_PAD)`), height = tool line (28) + 8 px padding.
- Surface: the pane background colour (opaque, so text below never shows through) with a
  1 px bottom rule `content(0.08)`. Above the macOS top edge fade.
- Content: a static tile (same icon as the header: terminal / pencil-line / provider tile for
  work folds / mascot for subagents; do **not** reuse the header's `PhaseTile` entity), title
  at ink 0.7 with `· N of M` at ink 0.35, then a "Collapse" pill (icon `fold-vertical` 14,
  label, `Esc` keycap) at the right. Copy and spacing from board `scroll-sticky`.
- Click title → `scroll_to(header row, 0)`. Click Collapse → `collapse_block(block)`.
- Element ids: `"transcript-sticky"`, `"transcript-sticky-collapse"`; role/aria labels
  "Collapse <title>".

## 4. Collapsing with a kept header

`fn collapse_block(&mut self, block: Block, cx)`:

1. Read `top = logical_scroll_top()` and the header row (`header_ix` from the index or the
   top row itself for single-row blocks). `above = header_ix < top.item_ix ||
   (header_ix == top.item_ix && top.offset_in_item > 0)`.
2. Close it through the existing toggles: `toggle_phase(group, false)`,
   `work_folds.insert(turn, false)` + `rebuild(turn)`, `toggle(start)` for messages,
   `toggle_prompt(start)`, `toggle_agent_part(key, false, start)`.
3. If `above`: set `self.collapse_anchor = Some(header_key)` and
   `scroll_to(ListOffset { item_ix: new header ix, offset_in_item: 0 })` right after the
   toggle's rebuild. Start the highlight: `self.flash = Some((header_key, now))`.
4. Motion loop (`transcript.rs:4918-4952`): when `collapse_anchor` is Some, use it as the
   anchor key instead of the top row's key; clear it when no closing motion remains.
5. Motion-loop fallback (R2.3): if the anchor key is gone after removals, re-anchor to the
   nearest surviving row of the same turn at or above it, else the first below — extract the
   rule already used by `rebuild` (`transcript.rs:4603-4627`) into one helper
   `fn reanchor_after_removal(&mut self, key, turn, offset)` and call it from both places.
6. Highlight: in the header row render, when `flash` matches its key, paint a background of
   `running` accent at 14 % fading to 0 over 900 ms (request animation frames only while it
   runs); with `cx.reduce_motion()` show it flat for 600 ms. Remove when done.

`closing_shrink` (`transcript.rs:2006`) is untouched; when the list is following the tail,
step 3 does not apply (the header is below the top by definition).

`fn collapse_all(&mut self, cx)`: set every `phases` entry of a group present in `rows` to
false, every expandable `work_folds` turn to false, clear `expanded` and `expanded_prompts`,
close every open `agent_panels` part (add `AgentPanels::close_all()` in `transcript/tasks.rs`),
then one `rebuild(0)`; the anchor is the top row's turn, so `reanchor_after_removal` keeps the
reader in that turn. No highlight.

`fn collapse_sticky(&mut self, cx) -> bool`: if `self.sticky` is Some, `collapse_block` it and
return true.

## 5. Keys and routing

Actions (declare in `transcript.rs` or `transcript/sticky.rs`):

```rust
actions!(transcript, [CollapseAllBlocks, PreviousPrompt, NextPrompt]);
```

Bindings in `shell::bind_keys` (`shell.rs:~290`), context `Workspace`, no platform modifier:

| Key | Action |
|---|---|
| `shift-escape` | `CollapseAllBlocks` |
| `alt-up` | `PreviousPrompt` |
| `alt-down` | `NextPrompt` |

- Deeper contexts keep their own `alt-up/down` (`DiffReview`, `FileEditor`), because GPUI ranks
  the focused context above `Workspace`.
- `Esc` needs no new binding: `Conversation::dismiss_transient` (`conversation.rs:3619`) gets
  a last step `self.transcript.update(cx, |t, cx| t.collapse_sticky(cx))` after
  `dismiss_visible_approval`. Shell order is unchanged, so a collapse consumes the keystroke and
  the turn is stopped only by the next Esc.
- Shell handlers for the three actions resolve the conversation the same way Escape does
  (`escape_stop_target`, `shell/escape.rs:63`): a Mono chat or the focused session pane; then
  call `transcript.collapse_all` / `previous_prompt` / `next_prompt`. Nothing happens when the
  target is None (settings, app views, file or terminal pane focused).
- `outline.rs`: `previous_prompt` / `next_prompt` pick the neighbour of `measure_active()` in
  `outline.prompts` and call `jump_to_prompt`. They work when the rail is hidden.
- `settings/keymap.rs` `command()` (`:52`, matched on the action name): add
  `"transcript::CollapseAllBlocks" => "Session: Collapse All"`,
  `"transcript::PreviousPrompt" => "Session: Previous Message"`,
  `"transcript::NextPrompt" => "Session: Next Message"` so users can rebind them.
- Keycaps reuse `search::keycap` (`search.rs:516`); the hint surface reuses
  `transcript::floating_surface()` (`transcript.rs:6712`).
- Context menu: `shell/session_groups.rs` adds `MenuAction::new("collapse-all", "Collapse all")`
  for a single session, disabled when that session has no loaded conversation; the handler
  calls the conversation's `transcript.collapse_all`. Place it after "Rename".
  (`overhaul-features` also adds items to this menu; whichever lands second rebases.)

## 6. One-time hint

- `Preferences.collapse_hint_seen: bool` (serde default false), `settings/preferences.rs`.
- The transcript emits an event (or reads a global) the first time `self.sticky` becomes Some
  while `collapse_hint_seen` is false; it shows the bar and the owner sets the preference to
  true immediately (so a crash does not show it twice).
- Bar: absolute overlay at the bottom centre, 12 px above the jump button when that is shown
  (bottom 8 + 30 + 12), otherwise bottom 12; floating surface like the jump button
  (`floating_surface()`), 12 px text at ink 0.6, keycaps from the existing keycap helper.
  Hidden after 6 s, on Esc / Shift+Esc / Alt+↑↓, or on click.

## 7. Performance constraints

- No new list items, no remeasure on scroll, no per-frame walk over rows: the sticky lookup is
  an index read plus at most one `bounds_for_item`/`offset_in_item` check.
- The block index is rebuilt inside `rebuild` only; `rebuild_rows`/patch paths that skip a full
  rebuild must keep it in sync (append for appended rows, or rebuild the tail from the first
  changed index, like `index_messages`).
- The overlay renders only when `self.sticky` is Some; the hint only when visible.
- Keep `transcript::perf_scroll` tests green (`transcript/perf_scroll.rs`).

## 8. Compatibility and rollback

No data migration; one new preference with a default. Rollback is reverting the PR. The
motion-loop re-anchor fix (§4.5) is independent and safe to keep alone if the rest is reverted.
