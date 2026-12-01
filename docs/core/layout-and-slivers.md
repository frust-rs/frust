# Layout Skipping and the Sliver Protocol

Per-pod layout skipping, its dirty channels, the layout audit, and the opt-in sliver layout
protocol.

Owning crates: `frust-core`

Read when: changing `ChildPod::layout_child`, layout dirtiness, `layout_epoch`, or `SliverWidget`.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-core::sliver` | The sliver layout protocol, opt-in beside `Widget::layout` and never inside it: `SliverConstraints` in, `SliverGeometry` out (Flutter's `RenderSliver`), `ScrollAxis`/`GrowthDirection` (Forward only)/`ScrollDirection`, and the `SliverWidget` trait; consumed by WIDGETS' sliver viewport |

## Data Flow

- `RenderRoot::layout` threads box constraints down and sizes up through the widget tree, kept
  renderer- and text-crate-agnostic via a type-erased text context. `BoxConstraints::enforce` clamps
  both of its bounds into the outer range, so the incoming constraints always win. Layout is skipped
  per pod: `ChildPod::layout_child` returns the recorded size without calling `Widget::layout`
  unless the pod is dirty, its constraints differ from last time's, the root's `layout_epoch` moved,
  or the window insets it sees changed. A pod (and every pod above it) turns dirty on a rebuild
  returning `LAYOUT` or a widget swap, `ChildPod::widget_mut` access (`widget_mut_for_rebuild` does
  not), a paint `request_layout`/`request_frame` (plus one trailing paint, so the landing frame is
  laid out), a consumed event or redraw request, and `EventCtx::request_layout`. Each of those
  channels also folds `LAYOUT` into the root's pending change flags (`RenderRoot::event` for the
  event-side marks, `RenderRoot::paint` for the paint-side ones), so a shell that runs layout only
  when `take_change_flags().needs_layout()` is true runs the pass that reaches the dirtied pods; the
  one exception is a paced-only (`TickClass::CosmeticLoop`) frame request, which marks its pods but
  folds nothing so frame-gate pacing keeps working (the next pass that runs lays those pods out),
  and the trailing landing paint folds once. The root bumps the epoch, forcing a full pass, on a
  theme swap, insets change, window-size change and a dirty floated overlay pod.
  `Widget::baseline` (default `None`) answers the distance from the widget's top edge to its
  first-line alphabetic baseline; it is read after layout, so it survives a skipped layout, and
  `Box<dyn Widget>` and the component boundary forward it. `ChildPod::baseline` reads it (a
  non-finite value reads as `None`) and `ChildPod::baseline_in_parent` adds the pod's origin y.
  `RenderRoot::set_layout_skip(false)` disables skipping; `set_layout_audit(true)` runs a debug
  two-pass comparison (skipped vs forced geometry), logging `layout-audit:` warnings and counting
  `layout_audit_mismatches()`. The widget-side contract is the `Widget::layout` rustdoc.

- A widget offers the sliver protocol through `Widget::as_sliver` (default `None`); `Box<dyn
  Widget>` and `ComponentWidget` forward it (a component answers as its own sliver face and lays out
  through its inner pod). A viewport calls `ChildPod::layout_sliver_child(ctx, &SliverConstraints)`:
  `None` for a box child (the caller adapts it, e.g. with `as_box_constraints()`); for a sliver it
  records the geometry (`ChildPod::sliver_geometry`) and sizes the pod to `(cross_axis_extent,
  paint_extent)` in axis terms, so contains, paint and semantics use the painted extent. It follows
  the same skip rule as `layout_child`; a layout under one protocol clears the other's key, and a
  geometry carrying `scroll_offset_correction` leaves the pod dirty. Debug builds check constraints
  and geometry with `debug_assert_valid` (Flutter's invariants, 1e-10 tolerance).

## Key Types

| Type | Purpose |
|------|---------|
| `ChildPod` | Child slot a container lays out through; carries the skip state (`layout_dirty`, last box constraints/epoch/insets) and the last sliver constraints and geometry |
| `SliverConstraints` / `SliverGeometry` / `SliverWidget` | The sliver protocol's input, output and widget-side trait; re-exported by `frust::authoring` with `ScrollAxis`/`GrowthDirection`/`ScrollDirection` |
