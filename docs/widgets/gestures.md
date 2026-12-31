# Gestures: Drag and Drop, Pinch and Pan-Zoom

The drag-and-drop session model, the pinch recognizer and the pan-zoom view.

Owning crates: `frust-widgets`

Read when: changing `draggable`, `drag_target`, `reorderable_list`, `pinch_detector`, `pan_zoom`,
`edge_pan` or a detector's drags.

Custom raw-pointer widgets take their thresholds from `frust::input` and count multi-taps with
`TapCounter`; `GestureDetector` keeps its own recogniser.

A `GestureDetector` with a vertical drag callback above a same-axis `ScrollView`/`ListView` reads
the scroll's nested-scroll claim at its own slop. A scroll built with `.yield_drag_at_edge()` makes
it stand down: when that surface will take the drag's direction the press is the scroll's and no
drag starts, once the scroll took the drag the detector stays out whichever way the finger turns,
and a direction the surface yields (resting at its edge, or nothing to scroll) starts the
detector's drag as usual. Otherwise both act, as before, unless the detector opts in (next
section). The scroll rule, its limits and the detector's horizontal exemption are in
[scroll-physics.md](scroll-physics.md) (*Yielding at an edge*).

## Drags Inside Scroll Views

Once a `GestureDetector`'s vertical or horizontal drag is recognised, the scroll surfaces around it
that scroll across that axis stand down for the rest of the press. A started drag of a built-in
slider does the same. A same-axis scroll still wins as before, and a pan recogniser holds nothing
off. If one `Move` crosses both the scroll's slop and the child's, the scroll takes it. So in a row
of swipe-up chips in a horizontal `custom_scroll_view`, a started swipe survives sideways drift,
and a sideways drag still scrolls the row. See
[scroll-physics.md](scroll-physics.md) (*Standing down mid-press*).

## Detectors Around Draggable Content

A detector around content with its own drags lets both act by default. `.defer_to_nested_drags()`
on the `GestureDetectorView` (off by default) makes it stand down instead, for the whole press: a
nested detector, `pan_zoom`, any slider or any widget that called `claim_drag` on the winning
drag's axis (a pan stands down for any claimed axis) takes the press, and the detector's moves
keep reaching the child. A cross-axis claim does not block: a horizontal slider under a vertical
drag leaves it to the detector. A vertical or pan winner also stands down for a scroll below that
can take its vertical direction, flagged or not. A scroll whose content fits leaves the press to a
control inside it that claimed the scroll's own axis, on any physics, and the detector stands down.
The opt-in is per detector and is not inherited: with only the outer detector opted in, a same-axis
detector without it between the outer one and a fitting scroll still starts a drag together with a
control inside that scroll, and the outer detector stays out.

The claim is a per-press cell. A detector with a drag wired hosts one around its child's primary
`Down` and claims what it collected, plus its own wired axes, from the host above; `pan_zoom`
claims both axes for a press its child ignores, and the sliders claim their own axis while
enabled. A custom widget declares its drag while handling the primary `Down`, in `Widget::event`,
before it captures the pointer, and only when it will really drag:

```rust
use frust::authoring::{EventCtx, EventResult, InputEvent, PointerPhase};
use frust::{DragAxes, claim_drag};

fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
    if let InputEvent::Pointer(p) = event {
        if p.phase == PointerPhase::Down && self.enabled {
            claim_drag(DragAxes::HORIZONTAL); // `NONE`, `VERTICAL` and `BOTH` also exist
            ctx.capture_pointer();
            return EventResult::Handled;
        }
    }
    EventResult::Ignored
}
```

`claim_drag` does not hold off a scroll surface that can take the drag: it takes a same-axis drag
and cancels the claimant. `claim_drag_exclusive(axes)`, called from the same primary `Down`, does. A
scroll surface at rest at that `Down` whose scroll axis is among `axes` takes nothing over,
overflowing or not and with no opt-in above: the claimant keeps every move, and same-axis surfaces
further up stand down too. A surface flinging (however nearly stopped), settling, animating or
displaced (overscrolled) keeps its ordinary rule, so handle `Cancel`; with a moving outer surface
around a resting one, the ordinary innermost-wins rule decides. Claim only the axes the widget
handles, and leave part of the viewport free of it: a press that starts on it does not scroll a
resting surface along them. This covers `scroll_view` and `list_view` (both vertical only),
`custom_scroll_view`, `item_strip` and `page_view`. It lasts one press, leaves wheel, trackpad and
keyboard scrolling alone, and no built-in control, sliders included, claims this way.

The exclusive mark holds off scroll surfaces only, not edge pan and back swipe, sheet or dismissible
drags, or other drag engines. A detector above with `.defer_to_nested_drags()` sees the axis as
claimed and does not start its drag. One without the opt-in still starts its drag. The surface stays
put and the claimant gets the whole press with no `Cancel`, so both act. A detector wrapped round
the claimant forwards the mark, and adds its own axes as plain claims.

Limits: the claim is a snapshot at the press, so a claimant that claims and then long-presses, or
never drags, still keeps the opted-in detector out for that press, and second contacts take no
part; the scroll rule covers vertical drags only, so a horizontal detector does not defer to a
horizontal pager or scroll; only detectors, `pan_zoom`, the sliders and `claim_drag` callers write
a claim, so every other drag-taking widget (`edge_pan`, `draggable`, `card_switcher`, a scrollbar
thumb and the rest) does not stand the detector down. The other limits are in
[limitations/scroll-physics.md](../limitations/scroll-physics.md).
`tests/nested_drag_stand_down.rs` and `tests/nested_cross_axis_scroll.rs` count drag callbacks to
pin all of this.

`.drag_cursor(CursorIcon)` on a detector shows that cursor while one of its drags (pan, vertical or
horizontal) is active, for example `Grabbing` over a `Grab` surface. It is requested on the `Move`
that starts the drag and on each dragged `Move` after it, after the child is routed, so it wins
over an enclosing `mouse_region`; not while the press is armed, after a long-press fired, or
after the detector stood down for a nested drag or scroll. When the drag ends the detector asks
for nothing and the next `Move` resolves the cursor.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-widgets::pinch` | `PinchRecognizer` (a pure two-contact state machine) and `pinch_detector`, the wrapper feeding it from a gesture's contacts |
| `frust-widgets::pan_zoom` | `PanZoomView`/`PanZoomWidget` — one child under a pan/pinch-or-wheel-zoom transform, with inertia and a `PanZoomController` handle |
| `frust-widgets::edge_pan` | `edge_pan(child)` / `EdgePanView`: a detector for a drag that starts in a thin zone along one `EdgePanEdge` of the child and travels into it, reporting `EdgePanUpdate` / `EdgePanEnd` |
| `frust-widgets::drag` | Drag-and-drop session model: `DragCoordinator`, `draggable()` source, `drag_target()` target, `auto_scroll_zone()`, `reorderable_list()` — single public path `drag`, re-exported flat from the crate root and the `frust` facade |

## Data Flow

- Drag-and-drop flow: an ambient, Rc-shared `DragCoordinator` (one per scope, cloneable like
  `ScrollController`) is the single source of truth for a session
  (idle/armed/dragging/dropping/cancelled) and its typed `Box<dyn Any>` payload, so several targets
  type-gate against one handle. `draggable()` arms on a primary press and begins once a `DragPolicy`
  is crossed (a mouse travels a distance threshold, a touch press holds through a long-press; `Auto`
  picks per press from the pointer source), floating a ghost through the overlay portal at
  `OverlayAnchor::Window` (CORE_ARCHITECTURE.md's Overlay Portal) and cancelling on Escape or a
  release with nothing hovered. A begun drag vetoes the takeover of every enclosing scroll surface
  for the session. `drag_target()` resolves against bounds the coordinator's registry collects at
  paint, never a hit test, so later registration wins an overlap and a drop can land across
  containers. Keyboard lift/cycle/drop (`move_to_next_target`/`move_to_previous_target`,
  Enter/Space/arrows, Escape) is the assistive-technology path, driving the same coordinator from
  the source's focus; semantics advertise a `Role::Button` source and a `Role::Group` target, each
  supporting `Action::Click`: the target's drops a live, accepting KEYBOARD session onto it (a
  pointer session's `Up` belongs to its source), the source's drops (or cancels) its own live
  keyboard session and is a plain tap otherwise (see `drag-no-custom-accessibility-actions` in
  [LIMITATIONS.md](../LIMITATIONS.md)). `auto_scroll_zone()` drives an attached `ScrollController`
  toward whichever edge the dragged pointer sits inside (`AutoScroll::edge_px`/`max_px_per_s`).
  `reorderable_list()` composes both over keyed rows with `N + 1` gap targets, firing
  `on_reorder(state, from, to)` on an actual move. A desktop `InputEvent::FileDrop` opens an
  `ExternalFiles` session so a `drag_target::<Vec<PathBuf>>` accepts an OS file drop like a
  widget-originated one (see [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)).

- Secondary tap: `on_secondary_tap(Fn(&mut State, SecondaryTapDetails))` fires on the secondary
  (right) button's `Up` inside the bounds, reporting `local_position` and `modifiers`. The press is
  never captured, so both events still reach the child and primary tap and long-press are
  unaffected. The callback fires only when the `Up` of the same press lands inside the detector's
  bounds. The **same-press rule**: the
  `Down` records `EventCtx::pointer_press_seq()` and the `Up` fires only while it is unchanged, so
  any newer pointer `Down` (another button held at once, a second finger, a touch on a hybrid
  device) cancels a held secondary press. The middle button never fires it.

- Pinch flow: `PinchRecognizer::handle(PointerId, &PointerEvent, time_ms) -> Option<ScaleEvent>`
  reduces a gesture's first two contacts (in `Down` order) to the desktop `ScaleEvent`/`ScalePhase`
  stream. `pinch_detector(child)` captures the pointer and calls `EventCtx::capture_contacts()` on
  the first primary `Down`, forwards the first contact to the child unchanged, and steals an
  in-progress child gesture with one synthesized `Cancel` once a pinch begins (`on_scale` never
  fires from a `Cancel`); a desktop `InputEvent::Scale` reaches `on_scale` only when the child
  ignores it. Nesting two detectors is unsupported. Its claiming `Down` raises the ambient
  multi-contact veto (`ambient_scroll_veto`) while it tracks a second contact, so a pinch over a
  single-finger press inside a `ScrollView`/`ListView` survives the claimant's slop; it never joins
  the nested-scroll claim.
  Rotation is opt-in: `pinch_detector(..).rotation(true)`, or `PinchRecognizer::with_rotation(bool)`
  / `set_rotation(bool)`, default off. Off, only the distance slop (`PINCH_SLOP`) begins a gesture
  and `rotation_delta` is always `0.0`. On, a turn of the line between the contacts also begins
  one, once it is past `ROTATION_SLOP` (0.1 rad) and sweeps an arc past `PINCH_SLOP` at the current
  span; Updates then carry `rotation_delta` in radians since the previous event, positive clockwise
  on screen. The turn accumulated under the slop is not replayed, and `Begin`, `End` and contacts
  under one logical px apart report `0.0`. `pan_zoom` never turns it on and ignores the field.

- Pan-zoom flow: `pan_zoom(child)` places its child in a `ChildPod` transformed by
  `Affine::translate(offset) * Affine::scale(scale)` (`PanZoomTransform`), so frust-core's
  transformed-pod seam (see CORE_ARCHITECTURE.md) inverse-maps the child's hit-testing and events. A
  primary `Down` is offered to the child first; an ignored press pans on the claimant's moves. An
  `InputEvent::Scale` (desktop ctrl/⌘+wheel, trackpad pinch) is likewise offered to the child first;
  a touch pinch is recognised in-widget by a `PinchRecognizer` fed from every primary `Down`'s
  contacts, so a second finger routes here even when the child owns the first. On a `Down` the child
  ignores, the view publishes the nested-scroll claim (both drag directions, unconditionally) so an
  enclosing scrollable defers to it; when the child owns the press, it captures the multi-contact
  veto as `pinch_detector` does, cleared back down to one contact. A `Scroll` between `Scale` events
  clears the stale `last_focal` an open bracket left (a macOS pinch whose modifier released
  mid-gesture finishes as wheel events). `.min_scale`/`.max_scale` (`0.25`/`8.0`) clamp zoom;
  `.inertia(bool)` (off by default) glides a released pan on a per-axis `FrictionSimulation`;
  `.on_transform(Fn(&mut State, PanZoomTransform))` notifies after every change;
  `.controller(PanZoomController)` attaches a cloneable handle
  (`jump_to`/`fit_to_bounds`/`fit_rect`/`transform`/`viewport_size`/`content_size`) whose commands
  apply at the next layout or paint. Panning is unbounded; only panning glides.

- Edge-pan flow: `edge_pan(child)` arms on a primary `Down` inside a zone `.zone(px)` deep (20
  by default) along `.edge(EdgePanEdge)` (`Leading` the left edge, `Trailing` the right, then `Top`
  and `Bottom`; text direction is not consulted, so Leading/Trailing never swap in right-to-left),
  measured from the widget's own bounds, not the window's; a mouse drag works like a touch. Until
  decided every event passes to the child, so a tap, a long press or a cross-axis scroll that
  starts in the zone still reaches it. It **claims** on the first `Move` past `TOUCH_SLOP` along
  the pan axis, into the child and further along the axis than across it: it captures the pointer
  and sends the child one synthesized `Cancel`. A drag that first goes across the axis or out
  toward the edge is the child's for the rest of the press; a second contact during a claimed pan
  is ignored. On the claim `on_start` fires, then `on_update(EdgePanUpdate { progress, delta,
  velocity })` with the travel since the `Down` (so updates sum to the whole travel); `progress` is
  that travel over `.extent(px)` (the widget's size along the axis by default), clamped to `0..=1`.
  A primary `Up` fires `on_end(EdgePanEnd)` with the last progress and release velocity; a
  `Cancel`, a non-primary release or removal mid-pan fires `on_cancel` (a `Cancel` is paid from the
  next pass that carries application state). `.enabled(false)` is read at each press.
  **Arbitration** follows parent-first dispatch, so the higher recogniser sees each `Move` first.
  Against *in-content drags*: the detector claims on its own slop, before its child sees the
  `Move`, so a horizontal scroll or a text selection that starts in a horizontal zone loses to it
  once the drag runs along the axis, while a vertical scroll that starts in a Leading zone is
  unaffected. Against the *navigator's pop swipe* (left edge only), the swipe wins a `Leading`
  detector on the same press in both nestings: inside a navigator page the navigator steals first
  whenever its swipe can arm and the detector gets the `Cancel`; when it cannot (a root page, a
  vetoed pop, `pop_swipe` off) the detector claims. Wrapped around a navigator, the detector reads
  the navigator's arm through the nested-claim seam, stays out of that press and passes the arm on
  to an enclosing navigator. Detectors on the other three edges ignore the pop swipe, and with
  nested detectors on one edge the inner one wins. **OS-gesture caveat:** Android gesture
  navigation takes swipes from the left and right screen edges and iOS reserves the screen edges
  for its own gestures, so a zone touching a screen edge gets a `Cancel` or nothing for those;
  frust has no API to exclude a region from the system gestures.
