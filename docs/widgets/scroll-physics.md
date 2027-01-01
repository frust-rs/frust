# Scroll Surfaces, Physics and ScrollController

The shared scroll core, pluggable physics, nested-scroll arbitration and programmatic scrolling.

Owning crates: `frust-widgets`

Read when: changing `ScrollView`, scroll physics, overscroll, nested scrolling, long-press vetoes,
or `ScrollController`.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-widgets::physics` | Pluggable scroll-motion strategy (`ScrollPhysics`, `OverscrollEffect`, `Simulation` ports, platform-adaptive defaults) the scroll surfaces consult — see *Scroll Physics* |
| `frust-widgets::scroll_controller` | `ScrollController` — a cloneable, reactive-free handle onto a scroll surface's offset and a keyed `ListView` or `ItemStrip`'s item position — see *Scroll Physics* and *Virtualized ListView* below |
| `frust-widgets::scrollbar` | The opt-in overlay scrollbar for the vertical `ScrollView`/`ListView` (`.scrollbar(ScrollbarStyle)`; no horizontal or `CustomScrollView` bar): thumb geometry, hover widening, a paint-clock fade (`reduce_motion` snaps it), thumb drag and track paging written through the bound `ScrollController`'s `jump_to`; its state lives on `ScrollSurfaceCore`, and without the call nothing paints, hit-tests or binds |

## Key Types

| Type | Purpose |
|------|---------|
| `ScrollController` / `ScrollSubscription` / `AnimateTo` / `ItemAlignment` | Programmatic-scroll handle for every scroll surface, its `on_change` guard, the animate-to duration/curve, and the keyed-item landing alignment (keyed `ListView`, `ItemStrip`) — see *Scroll Physics* and *Virtualized ListView* |

## Scroll Physics

`ScrollView`, `ListView` and the sliver viewport (`scroll.rs`/`list_view.rs`/`viewport.rs`) are thin
owners (viewport geometry, child origins, list windowing) around one `ScrollSurfaceCore` plus the
`ScrollSurface` trait in `scroll_core.rs` (crate-internal, not facade API). The core is the single
copy of the drag accumulator and edge pull, the takeover with claim and veto,
fling/settle/ballistic, controller attach/drain/jump/animate/publish, and the `on_scroll`
owed-notification rule. Each owner supplies only its position arithmetic: `ScrollWidget` keeps an
out-of-range offset, `ListViewWidget` a clamped offset plus `overscroll`. A new surface implements
`ScrollSurface` and copies none of the machinery.

The feel is a pluggable strategy (`crate::physics`, mirroring Flutter): a `ScrollPhysics` trait
(drag mapping, boundary rejection, ballistic simulation, fling thresholds, spring; composed with
`.chain(parent)`, never inheritance) is orthogonal to `OverscrollEffect` (how a rejected
displacement paints: `Translate`/`Stretch`/`None`) and to `Simulation`
(Friction/Spring/Clamping/Bouncing ports). `default_physics()`/`default_overscroll_effect()` pick
the pair per platform (Android `Clamping` + `Stretch`; elsewhere `Bouncing` + `Translate`) unless
the app names its own. `RubberBand` is an explicit opt-in only, and the only physics still on the
legacy fling/settle path (`create_ballistic_simulation` returns `None` by design). `PageSnap`
(`fraction(f)` or `extent(px)`) and `SnapPoints` (over a shared `SnapOffsets` list) chain over
`default_physics()` or a named parent, overriding only `create_ballistic_simulation` so an in-range
release ends on a page boundary or a listed offset: the nearest at rest; on a fling the one nearest
the parent's projected rest, never behind the travel (none ahead: the parent's own rest); a slow
release past the last offset or before the first stays put. Wheel input is a physics-independent
hard clamp offered to the content under the pointer first — the innermost surface that can move
takes the notch, one at its pushed edge passes it outward (`ScrollSurface::route_wheel`). A release
carries interrupted momentum forward only when it plainly continues it (Flutter's
`ScrollDragController.end`). The physics' `min_fling_velocity`/`max_fling_velocity` bound the
generic simulation driver only: a release below the minimum that the physics declines
(`Bouncing`'s is 100 px/s) falls through to the legacy fling path, which stops at its own pinned
`FLING_STOP` (30 px/s), so a release between the two still glides, on the legacy curve; pinned by
`default_min_fling_gate_is_one_hundred` in `scroll.rs`.

Each drag `Move` hands the physics that move's raw delta against the live position (a path-dependent
mapping). The core accumulates the boundary-rejected excess as its own edge-pull state, so
pull-to-refresh and `Stretch` fire under a clamping physics too. Stretch is a paint-only affine
scale about the held edge (`stretch_transform`); no layout pass reads the pull. A ballistic
simulation that ends fully pinned outward stops early, handing the residual pull to the settle path.

**`ScrollView::shrink_wrap(bool)`** (default off, vertical): the viewport follows the content extent
up to the max instead of filling the bound, so a short body takes only the room it needs and
scrolls once it outgrows the cap; a view that fits claims no drags and shows no scrollbar. It only
has an effect under a bounded max height (an unbounded one gives a viewport equal to the content),
and it is not offered by `list_view` or the sliver viewport.

**Nested-scroll arbitration** runs the ambient-claim shape of the navigator's edge-swipe arming
(`nav::ambient`'s `with_swipe_claim`/`ambient_swipe_claim`, see *Data Flow*): a surface pushes a
fresh claim cell around the `Down` it forwards, the nearest scrollable underneath reports what it
could do with the drag (`InnerScrollState`), and the outer reads that at the touch-slop takeover,
deferring when the inner can consume the direction. A claim registers only with real scroll capacity
(a deliberate deviation from Flutter's `BouncingScrollPhysics`); the report is a `Down`-time
snapshot and the defer decision is sticky for the gesture. All surfaces also run a
live **multi-contact veto**, a per-gesture cell replaced on every primary `Down` and consulted on
every `Move` takeover check, so a nested `pinch_detector`/`pan_zoom` reporting a second contact
still suppresses the takeover. Claims are axis-aware: a viewport registers only into a same-axis
host.

**Yielding at an edge.** `.yield_drag_at_edge()` on `ScrollView` and `ListView` (off by default)
lets an enclosing same-axis `GestureDetector`, such as a bottom sheet around a list, have the drags
the scroll would only pull past its edge. The decision is made once per gesture, at the primary
`Down` (`takes_at_down`, from `resting_edges`), and stored: the scroll's takeover (`yields_drag`)
and its ambient claim (`claim_report`, with `yields_at_edge` set and `can_consume_*` exactly the
directions it will take) both read that answer, never live pixels, so a jump or appended rows
before the slop cannot make them disagree. Resting at an edge (within `SETTLE_STOP_PX`, nothing
moving at the `Down`) the scroll leaves the pull-away direction to the detector: no takeover, no
overscroll, no pull-to-refresh, and the gesture forwards to the content. Mid-content, moving at the
`Down`, or displaced past an edge it takes both directions; with nothing to scroll it takes neither,
even while moving. It works under both physics. A scroll that took the drag marks the press's claim
(`took_drag`) and the detector stays out of it whichever way the finger turns; an enclosing scroll
reads the same claim and takes a yielded drag over. Limits: no hand-off after the scroll took the
drag, a detector separated from the flagged scroll by another scroll surface sees its press-time
report only when that surface's own report is unregistered and never sees `took_drag`, and a flagged
clamping scroll settling at its edge claims the pull-away direction to an enclosing scroll for that
press. See `detent-sheet-handle-only` and `scroll-physics-claim-down-snapshot` in
[LIMITATIONS.md](../LIMITATIONS.md).

**Under an opted-in detector.** A detector built with `.defer_to_nested_drags()` (see
[gestures.md](gestures.md)) reads any same-axis scroll below it, flagged or not, for a vertical or
pan drag. A scroll that can consume the drag's direction keeps the drag; one that cannot (content
fits, or a clamping or flagged scroll pinned at that edge) lets the detector start; a bouncing
scroll at its edge can still consume the pull. `.yield_drag_at_edge()` is still what hands an edge
drag up from a flagged scroll with the opt-in off. The detector's horizontal recognizer does not
defer to a horizontal scroll or pager; both act. A fitting scroll (nothing to scroll, at rest) under
the opt-in leaves the press to a control inside it that claimed its own axis, on any physics, and
the detector stands down; with no opted-in detector above, a fitting `Bouncing` scroll still takes
the press to rubber-band.

**Scroll surfaces and drag claims.** A surface always passes a cross-axis drag claim from its
content up to a detector above. It passes an own-axis claim up only when it will not take the drag
on this press: its physics refuses the press, every direction is deferred to a nested scroll or
yielded, or it is the fitting scroll under the opt-in described above. Otherwise it hides the claim
and its own scroll claim speaks for the content. The exception is an own-axis claim made with
`claim_drag_exclusive`: a surface at rest leaves that press to the claimant and passes the claim up
with its mark, even when its content overflows (the rule is in [gestures.md](gestures.md)). One
limit, for a plain claim: a flagged scroll that yields only one direction still hides the content's
own-axis claim, so a same-axis control inside it and an opted-in detector both drag in the yielded
direction. A surface whose own scroll report is unregistered (nothing to scroll, or a physics that
refuses drags) hands a nested same-axis scroll's report up to the scroll claim above it, with no
detector involved, so a long scroll around such a surface around a long scroll defers to the
innermost one, and a drag the inner scroll cannot consume (a finger-up drag at its end) moves the
enclosing scroll; the tests cover `Clamping` physics on all three surfaces only
(`nested_scroll_report.rs`). This limit and the rest of the opt-in's gaps are in
[limitations/scroll-physics.md](../limitations/scroll-physics.md).

**Long-press follow-ups.** With any of `on_long_press_move_update`, `on_long_press_end` or
`on_long_press_cancel` set, a fired long press reports its later moves (`LongPressMoveDetails`, any
distance, no slop), its release (`LongPressEndDetails`) or its cancel, and no longer falls back to
`on_tap`. Until its `Up` or `Cancel` it vetoes every enclosing scroll surface on both axes (the
controller can still scroll); before it fires, a drag past the slop still scrolls and cancels the
press. The veto is one flag per scroll surface, shared with a nested multi-contact recognizer: the
detector re-asserts it on every move and lowers it when the press ends; teardown lowers it and
delivers `on_long_press_cancel`. `global_position` is the detector's last painted origin plus the
local position, so it can lag when an ancestor moves without repainting and is inexact under a
scaled ancestor. `on_long_press_cancel` runs on the next state-bearing pass after a system cancel;
`Tester::long_press_then_drag` drives the sequence.

**Standing down mid-press.** A surface that has not yet taken the drag stands down for a followed
long press, a drag-and-drop session, a rich-text selection, the navigator's edge swipe, a second
contact reported by a `pinch_detector` or `pan_zoom`, and a `GestureDetector`'s recognised drag
or a slider's started drag across its axis (see [gestures.md](gestures.md); a custom widget does
the same with `frust::authoring::DragHoldTrack`). A Material time picker dial's ring drag holds
the surfaces of both axes once it has passed the slop. At pointer `Down` each surface hands down two
things: the veto cell that the first five write, and a separate counted drag hold
(`scroll::DragHold`) that only a recognised cross-axis drag raises and lowers. The surface takes
nothing over while either is raised, so a pinch above a dragging child and a drag that ends cannot
lower each other.

**Programmatic scroll (`scroll_controller.rs`).** `ScrollController` is a cloneable, reactive-free
handle that every scroll surface's `.controller` attaches; one surface holds a handle at a time (the
latest attach wins) and dropping the widget detaches it. With `.scrollbar(..)` and no app handle, a
surface binds an internal controller only while the bar is enabled; bar writes are user-move
`jump_to`s, so `on_scroll` hears them. Writes (`jump_to`/`animate_to`, plus `scroll_to_item` on a
keyed surface) are recorded, not applied: the surface drains them at its next layout or paint (a
`ListView` also at rebuild), so the clamp lands against fresh extents, and recording raises CORE's
pending-result-flush flag so a frame-gated mobile shell runs the applying frame. The queue is
bounded by superseding within a segment (the offset commands since the last item command): a jump
supersedes every earlier offset command, an animate an earlier animate but not a preceding jump, and
nothing crosses a queued `scroll_to_item`; item commands keep an ordered channel capped at 8 (the
oldest drops, with a debug log). `jump_to` clamps to `[0, max_offset]`, stops any fling or settle,
and (like `animate_to` and `scroll_to_item`) ends an established live drag, whose remaining `Move`s
and `Up` fall through to the child. `animate_to` runs a `TweenSimulation` on the release fling's
ballistic pump; a user `Down` or wheel interrupts it, a later command replaces it, `reduce_motion`
collapses it to a jump, and a fling, a settle and a tween are never live together. A moving tween
owes each frame's Housekeeping flush, so `on_scroll` arrives with no input event (flings and settles
stay one event late). Only a keyed `ListView` or an `ItemStrip` resolves `scroll_to_item`; a surface
that resolves no keys ignores it with a debug-build log. A write into an empty queue requests a
repaint, waking an idle desktop loop (`PanZoomController` waits for the next frame); more in the
rustdoc.

**`on_scroll` at rest.** Drag and wheel motion notify from their own events. While a release's
fling, spring-back or settle runs, frames in between are delivered only with the next input event.
When that motion runs to its end, `on_scroll` is called once with the at-rest position (`overscroll`
0) on the next frame, with no input needed. If an input event arrives first, it carries the
notification instead; a `Cancel` drops it. A press that interrupts the motion is not covered: if it
halts a bounce past an edge and never drags, the return to range is not delivered. A `Cancel`
mid-drag delivers nothing and no settle follows. `ListView` has no public `on_scroll`, so apps see
this on `scroll_view` and `custom_scroll_view`.

**End commands.** `jump_to_end`/`animate_to_end` resolve the end against the maximum when applied,
not when recorded, and supersede as a jump and an animate; a keyed variable-extent list follows the
measured end (stuck under `stick_to_end`, else re-pinned for a bounded settle). A scrollbar's writes
are a user jump: applied like `jump_to`, but the user's move. Two `ScrollSurface` hooks carry both:
`after_end_command` and `after_user_jump`.
