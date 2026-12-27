# Safe Area, Scaffold, Two Panes and Overlay Placement

Window-inset consumption, the four-slot scaffold, the fold-aware two-pane split, framework-owned
anchored overlay placement, flex alignment, and the bounds-probe and ignore-pointer wrappers.

Owning crates: `frust-widgets`, `frust-core` (overlay portal)

Read when: changing `safe_area`, `scaffold`, the corner-inset bar contract, `place`/`OverlaySlot`,
`overlay_portal`, `two_pane`, flex cross alignment, `bounds_probe` or `ignore_pointer`.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-widgets::overlay` | The widget-author face of CORE's overlay portal: anchored placement geometry (`place`/`place_with_side`/`OverlayPlacement`), the `OverlaySlot` a widget hosting its own floated pod keeps, and the declarative `overlay_portal` wrapper |
| `frust-widgets::two_pane` | `two_pane(first, second)`: two panes split along an active fold, side by side when wide, one at a time otherwise (see Two-pane flow) |
| `frust-widgets::bounds_probe` | `bounds_probe(&probe, child)`: a transparent wrapper recording the child's window rectangle |
| `frust-widgets::ignore_pointer` | `ignore_pointer(child)`: keeps pointer input from a child that still lays out and paints |

## Data Flow

- Safe-area flow: `safe_area(child)` pads by the resolved `WindowInsets` on its enabled edges,
  then **removes** what it consumed from its subtree via `WindowInsets::consuming` (installed
  through `LayoutCtx`/`PaintCtx::with_window_insets`), so a self-insetting descendant or nested
  `safe_area` does not inset the same edge twice. `.minimum` is extra padding, never consumed;
  `view_insets` (the IME) flows through unchanged unless `.keyboard(true)` (default off) lifts the
  bottom edge to `max(view_padding.bottom, view_insets.bottom)` and consumes both. A pod floated
  through the overlay portal carries its owner's consumed insets in its `OverlayEntry`, so
  paint-time reads agree with layout-time ones; `corner_insets` (each window control's protrusion
  beyond the safe area, logical px) are ignored by `safe_area` and `padding()`.

- Scaffold flow: `scaffold(body)` assembles the four fixed chrome slots
  (`app_bar`/`body`/`bottom_bar`/`fab`), theme-agnostic (a design system's bars plug into the
  slots from app code). **R-B4-inset:** the Scaffold itself consumes no window inset; `app_bar`
  and `bottom_bar` self-size for the window insets by reading `ctx.window_insets()` in their own
  `layout` (Material's `app_bar`/`search_app_bar` self-inset the top and the left/right edges by
  default, its `navigation_bar` the bottom and the left/right edges, and Glyph's app bar the top
  and the left/right edges, each painting its fill edge to edge, see
  [PLUGINS_ARCHITECTURE.md](../PLUGINS_ARCHITECTURE.md); the sliver and bottom app bars do not,
  wrap them in `safe_area`), and `body` is never pre-inset, so wrapping it is the app's job; `fab`
  is the one slot the Scaffold insets itself, floating above `bottom_bar` when present and off the
  raw window edge otherwise. **Bar contract:** the Glyph app bar and the Material top and sliver
  app bars shift their leading slot right by `top_left.width` and their trailing edge left by
  `top_right.width` whenever that corner's height > 0. The shift assumes the bar spans the
  window's top edge (layout cannot see a bar's window-space position), so a bar hosted in a pane,
  sheet or dialog opts out with `corner_shift(false)`. Other catalogs' top bars do not yet apply
  the rule; see `corner-insets-ios-26-only` in [LIMITATIONS.md](../LIMITATIONS.md).

- Two-pane flow: each layout of `two_pane(first, second)` takes the first rule that applies. (1) An
  active fold crossing the widget splits it there, left and right of a vertical fold, above and
  below a horizontal one; the fold's bounds and margins get no pane, and a fold leaving a side under
  48 px is ignored. `.fold_aware(false)` turns this off. (2) From `.breakpoint(width)` of the
  widget's own width (default 840) both show side by side, shared by `.first_fraction` (default 0.5)
  around `.gap`. (3) Otherwise only the `.single(PaneChoice)` pane shows, except that a resize never
  hides the pane holding keyboard focus: it stays until focus leaves or a rebuild changes `single`.
  The hidden pane stays mounted and is rebuilt, so its state survives, but it is not laid out,
  painted, hit-tested or published to semantics; it is no Tab stop, takes no key or shortcut, and a
  navigator in it claims no back press. A gesture it held gets a `Cancel`, and focus inside it is
  released.
  Folds are in window coordinates and layout does not know the widget's window position, so it uses
  the last paint's: the split is wrong for the one frame in which the widget appeared or moved under
  an active fold. Use it at a stable, page-level place, not inside scrolling or animating content.

- Overlay flow: anchored placement is framework-owned — `place(anchor, content, area, placement)`
  (`place_with_side` returns the same rect plus the side a flip landed on) and `OverlaySlot` resolve
  a side, a cross-axis alignment, an offset, a collision flip and a clamp-back-inside, pure and
  total — so a widget, a catalog and an app place a floated surface the same way. A widget hosting
  its own pod keeps an `OverlaySlot` (whose substituted-state route forwards layout requests to the
  owner) and forwards five calls to it (rebuild; layout, loosely against the window; paint-time
  placement and registration; event, before its own children; semantics, after its own children);
  `overlay_portal(child)` is the declarative case, anchoring a surface to that child's bounds.
  Window, owner-local and pod space meet in a slot, which owns both the translation and the pod's
  capture lifetime. `frust-shadcn`'s tooltip and hover card ride the slot directly and the Glyph
  popover places through `place_with_side`; the shadcn, material and beui `overlay::anchored` hosts
  still carry plugin-local copies. See CORE_ARCHITECTURE.md's Overlay Portal for the mechanism.

- Overlay visibility: a float hides on the first frame a route covers its page, so it neither
  paints over nor taps through the covering route, and returns when the transition revealing the
  page has finished, not when the pop starts. `overlay_portal` gates on the page it was built on
  by default (`.keep_when_covered(true)` opts out; a portal built outside any page is never
  gated). Opted out, the float stays drawn and interactive above a transparent route; a page
  under an opaque route is not painted at rest, so the float is not drawn there;
  `OverlaySlot` opts in with `set_page_reach(PageReach::capture())` from build. A withheld slot
  registers nothing (not painted, not hit-tested), drops the pod's focus link at that paint and
  contributes no Tab stops; the pod stays mounted. `OverlaySlot::set_visible` is the owner's own
  switch; `is_visible` reads it and `is_shown` reports whether the last paint registered the
  surface. `.visible_when(predicate)` is evaluated every paint (no predicate means visible) and
  nothing schedules a repaint: the handler that flips the value calls `frust::request_repaint()`,
  or the owner rebuilds. See [back-and-dismiss.md](back-and-dismiss.md) for `PageReach`.
- Input class: the default `OverlayInput::Interactive` surface takes every tap that lands on its
  rect, handled or not, so an inert corner still blocks what is underneath; to let taps through use
  `OverlayInput::Transparent`, `visible_when`, or a smaller surface.
- Overlay semantics: the slot owner publishes the pod with `OverlaySlot::semantics(ctx)` from its
  own `Widget::semantics` (`overlay_portal` does it for its users), in place right after the owner's
  own nodes, at the rect the float is painted at, and only while `is_shown()` (the root's most
  recent paint registered it, so a float whose owner is culled or scrolled away is not published); a
  `Transparent` surface still publishes, its nodes with no tap fallback, so an accessibility
  activation aimed at one presses nothing beneath it. An in-tree control a non-modal float covers
  stays in the tree, and which of the two a screen reader reports at an overlapped point depends on
  the platform (see `overlay-portal-v1-scope`). A show, hide or move reaches the accessibility tree
  one frame later (the slot requests a repaint). The catalogs' tooltips, rich tooltip, hover card
  and the beUI floating host publish through the same call; the tooltip panels are gated on their
  page. A float kept with `keep_when_covered(true)` is published while a transparent route covers
  its page, before the covering page's nodes; under an opaque route the page is not painted at rest
  and publishes nothing. `OverlaySlot::route` forwards a plain routed accessibility action into
  the pod of every shown float, `Transparent` ones included, and returns `None` so the owner's own
  tree sees it too: a control in a non-modal float answers a routed Click itself, and other
  routed actions (`SetValue`, custom actions, scroll, increment) reach it. With a modal open only
  a node inside the topmost modal is routed; `Focus` is never routed; a `Transparent` float's node
  gets no synthesized tap. The beUI select, tooltip and popover contents and the shadcn tooltip and
  hover-card contents have no handler for a routed action, so only the synthesized tap activates
  them.
- Overlay housekeeping: `OverlaySlot::route` forwards every `Housekeeping` pass into its pod
  whether or not the surface is shown, so work queued inside it (an effect included) drains as it
  does in the main tree; the owner's own tree still gets the pass.

- Flex and fill setters: `FlexChild::loose()` lays a flexible child out with main constraint
  `0..=share`, so one with a smaller natural size keeps it. A row of a name and its trailing words
  keeps the words beside a short name and ellipsizes a long one:
  `FlexView::new(Axis::Horizontal, vec![flexible(1, text(name).max_lines(1)).loose(),
  inflexible(text(words))])`. Main-axis alignment does nothing while any child is flexible, loose
  or tight, so a loose child's unused space trails the last child.
  `ContainerView::fill_brush(brush)` fills the box with any brush, such as a gradient:
  `colored_box().fill_brush(Gradient::new_linear((0.0, 0.0), (0.0, 100.0)).with_stops([Color::WHITE,
  Color::BLACK])).expand()` runs top to bottom over a 100 px box. Gradient coordinates are
  box-local (the container translates them to scene space); an image brush is passed through
  unchanged, in scene space. A brush paints with the largest corner radius as one uniform radius.

- Flex cross alignment: `CrossAxisAlignment::Center` centres each child of a `row()` or
  `column()` within the flex's final cross extent, which is the largest child or the incoming cross
  minimum when that is greater (a tight height on a Row, a tight width on a Column). A
  `CrossAxisAlignment::Baseline` row is not raised to that minimum before its children are placed,
  so it still packs at the top and the extra space goes below.

- Window rectangle: `bounds_probe(&probe, child)` lays out, paints, routes events and publishes
  semantics as `child` would alone, and writes its window logical rectangle into the `BoundsProbe`
  on every paint. `probe.rect()` is `None` before the first paint and after the wrapper is removed.
  It is not reactive: the write wakes no frame and re-runs no `build`, so read it in an event
  handler, where it is at most one frame old while the view is being painted. Ancestor scroll
  offsets and paint translations are included, a scale or rotation applied while painting is not,
  and a view scrolled out of its painted range keeps its last rectangle. `.on_first_paint(..)` runs
  once per mounted widget, one frame after the view is first painted with a non-zero area inside the
  scrolling viewports around it. That means painted, not seen by a person: a view under a
  transparent ancestor, behind a covering view or past the window edge still counts. To anchor a
  design system's own overlay use that crate's `overlay_anchor`; `bounds_probe` is for app code
  that needs the rectangle itself. It has a paint cost: a subtree holding a probe is painted live on
  every frame, never replayed from a page kept by `repaint_boundary` or a page transition.

- Inert subtree: `ignore_pointer(child)` (`.ignoring(true)` by default) keeps presses, moves, hover,
  the scroll wheel, pinch and file drags from the child, which lays out and paints as it would
  alone. What is painted beneath receives them, unless `.absorb(true)` consumes them over the
  wrapper's bounds. It stops pointer input only and is not a way to prevent re-submission: the
  handler, or the control's own disabled state, does that. Turning `ignoring` on cancels a press or
  drag the child holds, without firing it, and ends its hover. A surface the child floats above the
  page still takes input. Keyboard input, and an accessibility action a widget answers itself (a
  button's Click, an Increment), still reach the child, and its semantics are unchanged. An
  accessibility Focus, and a Click the target widget does not answer through its own semantics
  handler, are delivered as synthesized pointer events at the node's centre, so `ignore_pointer`
  withholds them like any other pointer input: with `.absorb(false)` the tap can land on what is
  painted beneath, with `.absorb(true)` it is consumed. So when making a control inert, also mark it
  disabled with `semantics(..).disabled(true)`: that is what stops assistive technology offering the
  action. It covers the wrapper's own node; where the control inside publishes its own node, disable
  the control too (`button(..).disabled(true)`).

- Choosing a wrapping or capped layout: `wrap()` keeps every child at its natural width, so rows
  of unequal cells are ragged. `grid()` (`GridView`) gives every child one column width, chosen as
  `floor((W + column_gap) / (min_column_width + column_gap))` columns (at least one, at most
  `max_columns`) under box layout, so a last row lines up with the rows above and an underfull
  one keeps empty cells. Under an unbounded width (an inflexible child of a `row()`, a horizontal
  scroll) there is nothing to divide: the columns stay `min_column_width` wide, or as wide as the
  widest child when that is 0, and wrap at `max_columns` (one row when unset). `sliver_grid` is
  the lazy form, for a long list inside a custom scroll view. For a content column that should not
  stretch across a wide window, `ConstrainedBox().max_width(w)` caps the child's width and the
  parent's cross alignment places the capped column (`.cross_axis(CrossAxisAlignment::Center)` on
  the enclosing flex centres it).

## Key Types

| Type | Purpose |
|------|---------|
| `scaffold()` / `ScaffoldView` | Four-slot screen layout (`app_bar`/`body`/`bottom_bar`/`fab`), self-sizing inset consumption (R-B4-inset) |
| `two_pane()` / `TwoPane` / `PaneChoice` | Fold-aware two-pane layout and the pane shown when only one fits |
| `bounds_probe()` / `BoundsProbeView<State, V>` / `BoundsProbe` | The handle app code keeps in state to read a view's last painted window rectangle |
| `ignore_pointer()` / `IgnorePointerView<State, V>` | A wrapper that makes its child inert to the pointer (`ignoring`, `absorb`) |
