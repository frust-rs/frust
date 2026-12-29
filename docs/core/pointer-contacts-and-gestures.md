# Multi-Contact Pointers, Scale Gestures and File Drop

Pointer contact identity, what a contact reports (tool, pressure, tilt), multi-touch capture rules,
the scale gesture event and the desktop file-drop event.

Owning crates: `frust-core`

Read when: changing `PointerId`, `PointerDetails`, `capture_contacts`, `ScaleEvent`, or
`FileDropEvent` handling, or writing a widget that takes a pen.

## Data Flow

- **Multi-contact pointer routing.** A `PointerId` (`PointerSource::Mouse`/`Touch` plus a slot)
  names a live contact; `PointerEvent` itself carries no identity. A shell reports a non-mouse
  contact as `InputEvent::PointerContact { pointer_id, event }`; the root unwraps it and delivers
  the plain `InputEvent::Pointer` a widget already handles, with `EventCtx::pointer_id()` reporting
  which contact it was (`PointerId::MOUSE` for a bare `Pointer`). With no live capture, slot `0` is
  hit-tested exactly like the mouse and a capture taken on its `Down` latches that id as the
  claimant; slot ≥ 1 is dropped. While a capture is live, the claimant's events take the captured
  path as usual; another contact reaches only the captor — the widget that called
  `EventCtx::capture_contacts()` on its capturing `Down` — and nothing above it on the active path:
  each intervening container is handed an inert `InputEvent::Overlay` broadcast instead of running
  its own pointer handling, while the real event rides alongside, re-based into each pod's space
  (`ChildPod::event_child`/`walk_secondary`/`dispatch_local`); where a container does not forward
  broadcasts to its children (an overlay owner whose captured pod is a floated surface), the real
  event falls back to ordinary delivery to that child alone. Only the claimant's `Up`/`Cancel`
  releases the capture. A per-thread `ContactPass` guard brackets each root dispatch with the
  contact identity and opt-in flag so both survive a `ComponentWidget` boundary's fresh `EventCtx`.
  A container that takes a gesture over from a captured child releases it through
  `EventCtx::release_captured_child`, not `ChildPod::set_active(false)` directly: the claimant keeps
  the capture until its own `Up`/`Cancel`, but the captor's contact opt-in ends (`capture_contacts`
  clears) when the released subtree held it. `crates/frust-widgets/tests/contact_forwarding.rs`
  pins the contract, driven through a real `RenderRoot`: when several widgets on the active path
  call `capture_contacts` in the same capturing `Down`, the outermost is the captor and receives
  every other contact's real events with that contact's id, while an inner one hears nothing for
  them unless the captor forwards; a captor that re-delivers a secondary contact with `event_child`
  gives the child that contact's own `pointer_id`; `release_captured_child` called from the
  captor's own handler cancels the child and keeps the captor's routing, so a later contact still
  reaches it and the released child gets no claimant moves; and when a captor is removed mid-gesture
  nothing stays captured once the claimant lifts and a fresh `Down` reaches its replacement (the
  claimant latch itself lasts until the claimant lifts, which the tests do not assert).
- **Pointer details (pen input).** `PointerEvent` carries no tool either: `PointerDetails` rides
  beside it. The platform code that fills it in has never run against a pen
  (`pen-input-mobile-unverified` in [LIMITATIONS.md](../LIMITATIONS.md)).
  - `PointerTool` is `Finger`, `Pen`, `Eraser` (only Android reports it) or `Mouse`. A pen's
    `PointerId` has source `Touch` and takes a slot like a finger, so the tool is what tells them
    apart. Routing does not read it.
  - `PointerDetails::pressure` is `0.0..=1.0`. `None` means no pressure is reported (a finger, the
    mouse), which is neither zero nor one.
  - `PenTilt` is in radians, in the convention Flutter and Android use. `tilt` is the angle from the
    perpendicular to the screen: `0` upright, `PI/2` flat. `orientation` is where the pen points,
    projected on the screen, in `(-PI, PI]`: `0` up the screen from the contact point, `PI/4` up
    and right, `-PI/2` left, `PI` down. That is the direction the tip points along the screen, so
    the pen's upper end leans the opposite way.
  - A shell sends `InputEvent::PointerContactDetailed { pointer_id, event, details }`, the
    shell-facing form of `PointerContact`. The root dispatches `event` as `InputEvent::Pointer`, so
    widgets never receive the variant, and routes it exactly like a plain contact.
  - A widget reads `EventCtx::pointer_details()`. A plain contact reads as `Finger` and a bare
    `Pointer` as `Mouse`, both with no pressure or tilt. The value crosses a `ComponentWidget`
    boundary like the contact id. An event on a hosted platform-view surface reads as `Mouse`.
  - Every gesture details struct has a `pointer` field, sampled at the event the struct reports.
    `DragStartDetails::pointer` is the crossing `Move`'s by default and the `Down`'s under
    `DragStartBehavior::Down`. `SecondaryTapDetails::new` fills in the mouse's; `with_pointer`
    replaces them.
  - `CanvasView::on_contact` receives a `CanvasContact` (`event`, `pointer_id`, `details`) on the
    phases `on_pointer` receives; with both set, `on_pointer` runs first. The canvas does not call
    `capture_contacts`, so it sees one contact at a time: a pen that lands beside a resting palm
    never reaches it. A `Cancel`, or an `Up` outside the hit test, fires no callback.
- **Scale gestures.** `InputEvent::Scale(ScaleEvent { phase, scale_delta, focal, velocity,
  rotation_delta })`
  (`ScalePhase::Begin`/`Update`/`End`) is hit-tested and bubbles exactly like `Scroll`;
  `OverlayEventKind::Scale` is its floated-surface mirror, and `InputEvent::position`/`translated`/
  `transformed` cover both new variants alongside the existing ones. `rotation_delta` is radians,
  positive clockwise on screen, and `0.0` where the source has no rotation (wheel, trackpad pinch,
  `Begin`/`End`); the overlay variant carries the same field.
- **Desktop file drop.** `InputEvent::FileDrop(FileDropEvent { phase, position, paths })`
  (`FileDropPhase::Hover`/`Drop`/`Cancel`) is hit-tested and bubbles by `position` exactly like
  `Scroll`, so a container routes it with no change of its own. It is deliberately **not** routed
  through the overlay pre-pass: a native OS drag is a window-level signal with no floated-surface
  concept on the platform side, so it is hit-tested straight against the main tree — a drop target
  living inside a popover is a gap this does not close (see `file-drop-desktop-only` in
  [LIMITATIONS.md](../LIMITATIONS.md)). Only `frust-shell-desktop` publishes it today (see
  [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)); Android, iOS and web publish nothing. Every
  `Drop` or `Cancel`, handled or not — it may resolve over a region with no drop target, or be
  handled by one widget while the drag opened state in another — is followed by `RenderRoot::event`
  in the same call with `FileDropPhase::Ended`, a positionless broadcast (`is_broadcast()`), so all
  state the drag opened (`frust-widgets`' external drag sessions, one per coordinator) ends;
  answering it must be idempotent. Dropped `paths` arrive verbatim from the OS drag source and are
  untrusted input.

## Recipe: a pen paints while fingers pan

Routing does not change for a pen, and the stock recognisers take any tool. A surface that takes
both therefore does it in one widget of its own:

1. On a primary `Down`, call `capture_pointer` and `capture_contacts`, and remember the first
   contact's id (the claimant).
2. Dispatch every event on `ctx.pointer_details().tool`: a `Pen` contact inks; `Finger` contacts go
   to `PinchRecognizer`, whose two-finger `ScaleEvent` zooms and, by its focal point, pans.
3. When the claimant's `Up` or `Cancel` arrives, close the open stroke and reset the recogniser.
   The capture ends with the claimant, so a contact still down, a pen included, gets no further
   event, not even an `Up` or `Cancel`.

The model is `PaintPad` / `PaintPadWidget` in `crates/frust/src/testing/gesture.rs` (module
`pen_tests`, test `paint_pad_recipe_inks_with_the_pen_and_pinches_with_fingers`). It drives three
orders: the pen then two fingers, two fingers then the pen (both check the pen's samples and a
scale above 1), and a resting finger (a palm) then the pen (the pen still inks).
`a_palm_that_lifts_first_ends_the_delivery_of_the_pen_beside_it` pins step 3. The test widget
ignores `Eraser`, and it writes app state on `Cancel`, which a real widget must not do
([interaction rules](../standards/interaction-events.md)): keep what a `Cancel` ends in the
widget's own fields.

The recipe does not remove these limits:

- A stock `GestureDetector` with nothing below it opting into other contacts drops a second contact
  whatever its tool. Over a captor such as `pan_zoom`, a second contact cancels its pending press.
- A window has one capture, so a pen and fingers on two separate widgets at once are not supported.
- On iOS and Android finger samples still buffered when a pen contact arrives go ahead of it
  unresampled, and order within one platform callback is the platform's (see
  [input routing](../shells/input-and-pointer.md)).

## Key Types

| Type | Purpose |
|------|---------|
| `PointerId` / `PointerSource` | A pointer contact's identity (device plus slot), riding beside a `PointerEvent` and read via `EventCtx::pointer_id()` — see Data Flow's Multi-contact pointer routing |
| `PointerDetails` / `PointerTool` / `PenTilt` | What a contact reports beside its event, read via `EventCtx::pointer_details()` — see Data Flow's Pointer details |
| `CanvasContact` | What `CanvasView::on_contact` receives: the event, the contact id and its details |
| `ScaleEvent` / `ScalePhase` | A pinch/zoom/rotate gesture event, hit-tested and bubbling like `Scroll` — see Data Flow's Scale gestures |
| `FileDropEvent` / `FileDropPhase` | A desktop OS file-drag event (`Hover`/`Drop`/`Cancel`), hit-tested and bubbling like `Scroll`, bypassing the overlay pre-pass, plus the root's broadcast-only `Ended` follow-up to every `Drop`/`Cancel` — see Data Flow's Desktop file drop |
