# Virtualized ListView

The baseline windowed `ListView`: row identity, extents, visible range, scroll-to-item and
stick-to-end.

Owning crates: `frust-widgets`

Read when: changing `ListView`, keyed or variable-extent rows, `scroll_to_item`, or transcript-style
lists.

## Key Types

| Type | Purpose |
|------|---------|
| `ListView` / `ListViewWidget` | Baseline virtualized list: windowed rebuild-time materialization, positional or keyed (`ChildKey`) row identity, optional variable (estimated keyed) or exact declared extents, `on_visible_range`, refresh/overscroll parity with `ScrollView` |

## Virtualized ListView (baseline)

`ListView`/`ListViewWidget`/`list_view()` (`list_view.rs`, re-exported by the facade;
`frust_material::list_view` is a `#[deprecated]` alias): each `rebuild` reads the retained widget's
offset and cached viewport to materialize only the visible window plus a buffer (with
`sliver_fixed_extent_list`, among the few `View`s reading retained state in `rebuild`). Layout
measures only existing pods and paint builds nothing, so the row builder runs only in `rebuild`.
Refresh, overscroll, claim/veto and physics come from the shared core.

**Two row-identity models.** `ListView::builder` reconciles by raw index (right for append-only,
truncate-only or full-replace data; a mid-list mutation reattaches state to whatever now sits at the
index). `builder_keyed` adds a `ChildKey` per row (as `keyed()` does for `Flex`, see
WIDGETS_CODE_STANDARDS.md) so state follows the row, and re-anchors its offset in `rebuild`, before
windowing, so a single-sided prepend/removal above the viewport does not visibly jump the content,
except rows inserted into, or the row removed from, the gap between the window's first buffered row
and the viewport-top row, which are not corrected (`list-view-leading-buffer-edit-not-anchored` in
[LIMITATIONS.md](../LIMITATIONS.md)). A same-frame mutation on both sides of the anchor can also
miss it (registered). A duplicate key `debug_assert!`s with no positional fallback in release: the
first slot wins.

**Variable extents are keyed-only.** `.estimated_item_extent(px)` switches a keyed list from the
closed-form uniform path to a measured-by-key cache (estimate for unvisited rows, laid-out height
once visited); on a positional list it `debug_assert!`s and is inert. A measurement revising a row
above the viewport's top is committed on the next rebuild so the anchor row never moves; during a
fling it accumulates and commits at settle.

**Exact extents.** `.item_extent_of(|index| px)` (positional or keyed) declares every row's extent
up front, so the content extent, row positions and a `jump_to` landing are exact from frame one;
rows lay out tight at their declared extent. A cached prefix sum gives an O(1) total and an O(log N)
offset-to-row lookup, rebuilt (O(N) callback calls) only when `item_count` or
`.extent_generation(u64)` changes; closures are not comparable, so the app bumps the generation when
extents change under an unchanged count. It is exclusive with `estimated_item_extent`
(`debug_assert!`; release keeps the exact extents), and the builders' required `item_extent` is
overridden. A keyed exact list keeps its anchor row in place across a count or generation re-flow
above the viewport; a positional one never anchors, and the first exact frame shifts nothing. Pick
by knowledge: **uniform** when every row is the same height, **estimated keyed** when heights are
only known by laying rows out, **exact** when the app can state every height.

**Visible range.** `.on_visible_range(|state, first, last|)` reports the inclusive indexes of rows
intersecting the viewport (cache buffer excluded; a row only touching an edge is not visible) in all
three modes, beside `on_near_start`/`on_near_end`: computed at layout, delivered one event late
through the same flush, and only on change.

**Scroll-to-item.** `scroll_to_item(key, ItemAlignment, animated)`
(`Start`/`Center`/`End`/`Nearest`) resolves `key` from measured extents plus the estimate for unlaid
rows (one O(item count) scan for a key outside the window). Over unmeasured rows the jump lands on
the estimate, then settle-and-correct re-resolves for up to 4 layouts (or within 0.5px), so an
animated request can end with a small correction snap. An unknown key, or any key on a positional
list, is a no-op (debug log).

**Stick to end.** `.stick_to_end(true)` (default off) keeps a keyed variable-extent list on its live
edge, e.g. a transcript; exact-extent, unkeyed and `sliver_list` lists are not covered and ignore
it. The list opens at its end and is *stuck*: whenever a layout finds the maximum offset moved (last
row grew, rows appended or prepended, viewport height or width changed) it places the content at the
new end in the same frame, so the end is the anchor instead of the viewport-top row. The pin rides
the measured-correction channel (recorded as the pending correction, so layout's only offset write
stays the range clamp) and is suspended while a drag or fling/spring/tween is live. A user's move
(drag, wheel, scrollbar, fling frames) leaving the content more than `STICK_TO_END_THRESHOLD_PX`
short of the end releases it; growth and programmatic commands never do; coming back within the
threshold by any means sticks it again. A `jump_to` or `scroll_to_item` away while stuck is pulled
back at the next layout that finds the end moved, so an app turns the mode off first.
`on_stick_change(|state, stuck|)` reports transitions from an event pass (late ones ride the
Housekeeping flush; the initial state is no transition) and `ListViewWidget::is_stuck_to_end` reads
the flag.
