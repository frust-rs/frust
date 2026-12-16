# Slivers, Viewport, PageView and ItemStrip

The sliver viewport, the sliver family and the eager keyed strips built over it.

Owning crates: `frust-widgets`, `frust-core` (sliver protocol)

Read when: changing `custom_scroll_view`, a sliver, `page_view`, `item_strip`, or the cache-window
rule.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-widgets::page_view` | `page_view` + `PageController` (Flutter `PageView` parity: `viewport_fraction`, `pad_ends`, `on_page_changed`, `animate_to_page`/`jump_to_page`, live fractional `page()`, both axes) over `custom_scroll_view` with a crate-private page sliver; `on_page_changed` fires once the page has settled, not mid-drag; eager children only (`page-view-eager-children`) |
| `frust-widgets::item_strip` | `item_strip` (`ItemStrip`, `ItemSnap`): an eager keyed strip of unequal items over `custom_scroll_view` with optional item snapping and item commands — see *Slivers and the viewport* |
| `frust-widgets::viewport` / `slivers` | `CustomScrollView`/`ViewportWidget` (the sliver viewport) and the sliver family (`slivers::adapter` holds `sliver_box`); `scroll_core` holds the shared `ScrollSurfaceCore` — see *Slivers and the viewport* |

## Key Types

| Type | Purpose |
|------|---------|
| `CustomScrollView` / `ViewportWidget` / `SliverBoxView` / `ScrollAxis` | Sliver viewport and its box adapter (`ViewportWidget`, `SliverBoxWidget` are frust-widgets-only); `ScrollAxis` is re-exported flat from frust-widgets and the facade |
| `ItemStrip` / `ItemStripWidget` / `ItemSnap`; `SnapPoints` / `SnapOffsets` | Keyed strip of unequal items and its snap alignment; the uneven-offset snap physics over a shared, rewritable offset list (see *Scroll Physics*) |

## Slivers and the viewport

`custom_scroll_view((slivers...))` (`viewport.rs`, `CustomScrollView`/`ViewportWidget`, the third
`ScrollSurface`; `.axis(ScrollAxis)`, `.cache_extent`, `.controller`) composes children that speak
the sliver protocol (`frust_core::sliver`, see CORE_ARCHITECTURE.md). Layout hands each child
sanitised `SliverConstraints` (a plain box child is wrapped by `sliver_box`, a non-forwarding
wrapper is laid out as a box), restarts on a `scroll_offset_correction` (10 cycles max), clamps,
drains the controller and places children in layout only, so paint-driven motion shows a frame late.

Paint runs last to first, hit-testing first to last, within `hit_test_extent`; the semantics node is
`Role::ScrollView` with `scroll_x`/`scroll_y` per axis. An unbounded main axis shrink-wraps; a
horizontal viewport builds its core on its own axis (only the stretch overscroll transform is
transposed). A vertical `ScrollView` holding the focused widget scrolls its caret into view
(`reveal_focused_caret(bool)`, default on) and can end the focus session on a downward drag
(`dismiss_keyboard_on_drag(bool)`, default off); `ListView`/`CustomScrollView` do neither.

| Sliver | Behavior |
|--------|----------|
| `sliver_box(child)` | Adapts a box child; the geometry every box fallback uses |
| `sliver_padding(insets, child)` | Main-axis insets scroll before/after the child, cross insets narrow it; the cache window is recomputed from the incoming one |
| `sliver_fill_remaining(child)` | `has_scroll_body(true)`: tight to the remaining paint extent. `false`: fills viewport minus preceding scroll extent, or the child's extent if larger |
| `sliver_fixed_extent_list` / `_keyed` | Lazy list of equal-extent rows, closed-form geometry |
| `sliver_list(...)` | Lazy keyed rows that size themselves; measured-by-key extents shared with `ListView` |
| `sliver_grid` / `_keyed` | Lazy grid; `SliverGridDelegate::FixedCrossAxisCount` or `MaxCrossAxisExtent`; `delegate.offset_of_index(i, cross_extent)` is a cell's row offset in the grid's own coordinates (add the preceding slivers' extent, then `jump_to`/`animate_to`) |
| `sliver_persistent_header(delegate)` | `{min_extent, max_extent, build(shrink_offset, overlaps_content)}`, `.pinned`/`.floating` |
| `keep_alive(child)` | Row scope of `sliver_list` only (a request in a nested list's row pins the enclosing `sliver_list` row): parked rows sit uncapped in a `ChildKey` side map, re-adopted when the key returns, released when it leaves the data or the list tears down; parking cancels a gesture |

**Cache-window rule.** A lazy sliver materialises exactly the rows covering `[scroll_offset +
cache_origin, + remaining_cache_extent)`; the viewport's `cache_extent` (`DEFAULT_CACHE_EXTENT`,
frust-widgets-only) is the buffer, with no separate constant. Rows are built only at rebuild from
the last layout's constraints; paint requests one more frame until the rows cover the window
(`ListView`'s catch-up). `ListView` and the sliver lists share the windowed reconcilers and key
lookup. Near-edge callbacks are checked at layout, once the list has moved, and ride Housekeeping.

**Correction-based anchoring.** `sliver_list` anchors on a row. Keyed prepends and removals above
the anchor (and a leading edge disagreeing with the list's start) are reported as
`scroll_offset_correction` and applied by the retry loop, not a private nudge, only while the list's
start is at or above the viewport's leading edge.

**Persistent header.** The child is laid out tight at `max(min, max - shrink)`, `shrink =
min(scroll_offset, max)`. Pinned: `paint_origin = overlap` (pinned headers stack), the header paints
at least `min_extent` while its layout extent shrinks to 0, so the next sliver scrolls under it
(`overlaps_content = overlap > 0`). Floating: it keeps its own effective offset and reveals only
under a Forward `user_scroll_direction`, which the viewport sets only during a drag or fling;
floating+pinned never paints below `min_extent`. Layout records shrink and `overlaps_content` and
the next `View::rebuild` calls `build`, so `build` must be pure and content lags geometry by a frame
(a sub-pixel change skips it). An outside sliver can hold `SliverPersistentHeaderWidget`
(frust-widgets-only, not in the facade) as a geometry core, as Material's `sliver_app_bar` does.

**Item strip.** `item_strip(items)` composes `custom_scroll_view` over a private sliver, like
`page_view`: eager, uniquely keyed items of unequal extent back to back (`.gap`, `.insets`, either
axis), hugging the largest under an unbounded cross axis. It installs the viewport's item resolver,
so `scroll_to_item` reaches it (a plain `CustomScrollView` has none: `offset_of_index` for grid
cells). `.snap(ItemSnap)` chains `SnapPoints` over each item's aligned offset (the release spring
runs under `reduce_motion` too); `.pad_ends` lets the end items reach it; without snap nothing
re-centres. At rest a snapping strip re-anchors across a resize or keyed reorder (a change
mid-motion waits for rest) on an item command's item until the user or an offset command moves it,
else on the snap offset it rests on; a tail rest past the last offset or before the first keeps its
position. Sized for tens of items: no virtualisation, settled-item callback or right-to-left order.

**Forwarding wrappers** forward `Widget::as_sliver`: `Either`/`EitherOf3..8`, `hero`, `shield`,
`auto_scroll_zone`, `GestureDetector`, `shortcuts`, plus `AnyView`/component boundaries (CORE).
Others are boxes.

**Reference surface and limits.** The playground Slivers page composes a pinned `sliver_app_bar`, a
floating header, `sliver_list`, `sliver_grid` and `sliver_fill_remaining` under a
`ScrollController`; its smoke test pins bar heights, wheel, jumps and zero layout-audit mismatches.
v1 limits: `sliver-v1-scope`; `ScrollView`/`ListView` are not viewport-based.
