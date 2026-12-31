//! The `GestureDetector` widget: a transparent wrapper that recognises a tap and
//! a long-press on its child and forwards raw events through.
//!
//! [`GestureDetector`] wraps an arbitrary child view and fires either an
//! `on_tap` closure (a `Down`→`Up` that stays within [`TOUCH_SLOP`]) or an
//! `on_long_press` closure (a press held past [`LONG_PRESS_MS`] without moving
//! past the slop). Moving past the slop disarms both (it became a drag). The
//! wrapper is transparent — every event is still forwarded to the child, so
//! interactive descendants keep working. It recognises **tap + long-press**,
//! a **double tap** when [`on_double_tap`](GestureDetectorView::on_double_tap)
//! is attached (see [Double tap](self#double-tap)) and, when a drag callback is
//! attached, **vertical, horizontal and pan drags** (see [Drag
//! recognition](self#drag-recognition)); lacking an input-kind flag on events
//! the slop is [`TOUCH_SLOP`] uniformly.
//! Two-finger pinch lives in [`crate::pinch`] ([`crate::pinch::pinch_detector`]).
//!
//! # Drag recognition
//!
//! Three single-pointer drag recognizers sit beside tap and long-press, each
//! with `start`/`update`/`end`/`cancel` builders
//! ([`on_vertical_drag_start`](GestureDetectorView::on_vertical_drag_start),
//! [`on_horizontal_drag_start`](GestureDetectorView::on_horizontal_drag_start),
//! [`on_pan_start`](GestureDetectorView::on_pan_start), …). A recognizer takes
//! part in a press when any of its four callbacks is wired; with none wired the
//! detector behaves exactly as a tap/long-press detector.
//!
//! - **Slops.** A primary `Down` arms and captures as for a tap. The vertical
//!   recognizer starts once the travel from the `Down` along **its own axis**
//!   exceeds [`TOUCH_SLOP`] (18 px) — horizontal travel alone never starts it,
//!   and the horizontal recognizer mirrors that. Pan starts once the straight-line
//!   travel exceeds twice that (36 px).
//! - **First to cross wins.** With several recognizers wired, the first whose
//!   slop is crossed starts and locks the gesture; the others stay silent until
//!   the next press. When one `Move` crosses several slops at once, the one with
//!   the largest travel-to-slop ratio wins — the one a straight move from the
//!   `Down` would have crossed first (ties: vertical, horizontal, pan).
//! - **Start point and deltas.**
//!   [`drag_start_behavior`](GestureDetectorView::drag_start_behavior) picks
//!   where a drag begins. Under the default [`DragStartBehavior::Start`]
//!   the start reports the position where the slop was crossed, and the first
//!   update's delta is measured from there, so the slop travel is never
//!   replayed. Under [`DragStartBehavior::Down`] the start reports the `Down`
//!   position, and the crossing `Move` at once delivers one update whose delta
//!   is the whole travel from the `Down` (the slop plus any overshoot), so
//!   content following the finger lands where it would had it tracked from the
//!   `Down`; later updates are the same under both. Either way the start still
//!   waits for the slop — a pan-only detector waits the full 36 px, which stays
//!   twice [`TOUCH_SLOP`] so the race below keeps its meaning. Each update
//!   carries that `Move`'s delta; the axis recognizers zero the cross-axis
//!   component and also report the signed
//!   [`primary_delta`](DragUpdateDetails::primary_delta). Positions are local to
//!   the detector.
//! - **End and velocity.** An `Up` after the start fires `end` with the release
//!   velocity in logical px/s, from two [`frust_core::VelocityTracker`]s (x and y)
//!   fed on every `Move` of the press. The event pass carries no clock, so each
//!   sample is stamped with the last paint's raw [`PaintCtx::input_time`] —
//!   the scroll view's approach — never the animation-scaled
//!   [`PaintCtx::frame_time`], so an animation time scale leaves the velocity
//!   unchanged. The trackers see each `Move` once, whatever the start
//!   behaviour, and already hold the slop travel's samples (they are fed from
//!   the first `Move`, before any start): the update a
//!   [`DragStartBehavior::Down`] drag replays on the crossing `Move` adds no
//!   sample of its own, so its velocity spans the slop exactly as a
//!   [`DragStartBehavior::Start`] drag's does and a release reports the same
//!   velocity under both.
//! - **Held modifiers.** Every details struct carries a `modifiers` field, the
//!   chord held at the event that produced the callback. It is sampled per
//!   event, not latched at the `Down`: a chord change mid-drag shows on the next
//!   update, and [`DragEndDetails`] carries the chord at the `Up`. On desktop
//!   ctrl (Cmd on macOS) plus wheel is turned into Scale by the shell, so wheel
//!   chords meant for app use should be Alt or Shift.
//! - **Pointer details.** Every details struct carries a `pointer` field, the
//!   tool, pressure and tilt ([`EventCtx::pointer_details`]) of the contact at
//!   the event the struct reports, sampled per event like the modifiers. The
//!   one struct reporting an earlier event than the one that produced it, a
//!   [`DragStartDetails`] under [`DragStartBehavior::Down`], carries the
//!   `Down`'s. No recognizer filters by tool.
//! - **Exclusivity.** Moving past [`TOUCH_SLOP`] disarms tap, long-press and
//!   hold-progress exactly as before, even when no drag slop has been crossed
//!   yet; a drag recognizer can still start later in the same press. A
//!   long-press that already fired keeps the press: no drag starts after it.
//!   With [`on_long_press_move_update`](GestureDetectorView::on_long_press_move_update),
//!   [`on_long_press_end`](GestureDetectorView::on_long_press_end) or
//!   [`on_long_press_cancel`](GestureDetectorView::on_long_press_cancel) set,
//!   the fired press also reports its later moves, release and cancellation,
//!   and until its `Up` or `Cancel` it vetoes every enclosing scroll surface
//!   (on both axes) so none takes the drag over or cancels the detector;
//!   before the long-press fires a drag past the slop still scrolls and
//!   cancels the press. The detector re-asserts the veto on every `Move` it
//!   reports, so a multi-contact recognizer below it that rewrites the shared
//!   cell on its own events cannot lift it; it lowers the veto only when it
//!   raised it, so a press that never fired writes no cell. The veto is a
//!   single flag per scroll surface: a nested multi-contact recognizer shares
//!   the cell, and ending a live press lowers it even if that recognizer had
//!   raised it too. A detector torn down mid-press lowers its veto.
//! - **Tap fallback.** With any of those three callbacks set, a fired
//!   long-press no longer falls back to `on_tap`: the press ends in the
//!   follow-up callbacks only, even when `on_long_press` itself is absent.
//! - **Cancel.** A platform `Cancel` before any drag started stays silent, as
//!   for a tap. A `Cancel` after a drag started owes that recognizer's `cancel`
//!   callback, but the `Cancel` arm itself never reaches application state (a
//!   structural rebuild delivers its `Cancel` over a throwaway state; see
//!   `docs/CODE_STANDARDS.md`). It only records the debt and raises
//!   [`frust_core::mark_pending_result_flush`], and the callback runs from the
//!   next pass that carries real state — the `Housekeeping` broadcast of the
//!   next `RenderRoot::rebuild` (the same rebuild, for a structural cancel), or
//!   an earlier `Down`. A detector removed from the tree delivers the same
//!   callbacks a `Cancel` at that moment would have owed, once, from a final
//!   callback that runs against application state right after the diff that
//!   removed it (see the Removal bullet under Press state).
//!   A release of a non-primary button ends a started drag the same way the
//!   press ends, but immediately: the `cancel` fires from the `Up` arm, because
//!   the root releases the pointer capture on that release and the primary's
//!   own `Up` will not arrive.
//!
//! **Inside a scroll view** the scroll sees each `Move` before its child and
//! claims a drag along its own axis at the same [`TOUCH_SLOP`], sending the
//! child a `Cancel`: wherever the scroll accepts the drag, a same-axis drag
//! recognizer never starts (the press is cancelled silently), while a
//! cross-axis one starts normally.
//! Once a vertical or horizontal drag has started, every enclosing scroll
//! surface that scrolls **across** its axis stays out until the press ends,
//! however far the finger then drifts along the scroll's axis: the detector
//! raises that surface's drag hold when the drag starts and lowers it at the
//! `Up`, `Cancel`, next primary `Down` or removal. The hold counts the drags
//! that raised it and is separate from the veto a followed long-press, a pinch
//! or a pan-zoom raises on the same surface, so none of them can end another's.
//! Three cases stay the scroll's: a surface along the drag's own axis is not
//! held off, a pan holds off none, and a single `Move` that crosses both slops
//! goes to the scroll, which sees it first.
//!
//! **Around a scroll view** — the detector above a same-axis `ScrollView` or
//! `ListView`, the shape of a bottom sheet whose body is a list — the
//! detector's recogniser and the scroll reach their slops on the same `Move`,
//! and the scroll cancels only its own content, so by default both act: the
//! scroll scrolls (or overscrolls at an edge) and the detector reports the
//! drag. A scroll built with `.yield_drag_at_edge()` splits the drag instead.
//! With a vertical drag wired, the detector listens to the nested-scroll claim
//! around its `Down` forward (sharing an enclosing scroll's claim cell when
//! one is forwarding the `Down`, otherwise providing its own), and at its own
//! slop it does not start the vertical drag when an opted-in surface below
//! registered and can take the drag's direction — the press is the scroll's
//! and no drag starts for the rest of it. A drag the surface yields (finger
//! down with its content at the top, finger up at the end, or either way with
//! nothing to scroll) starts here as usual, with the scroll staying out. A
//! surface without the opt-in makes the detector stand down only under
//! [`defer_to_nested_drags`](GestureDetectorView::defer_to_nested_drags),
//! below.
//!
//! **Nested drag claim.** A detector with any drag wired hosts a fresh
//! drag-claim cell around its child's `Down` (`crate::drag_claim`), keeps it
//! for the press, and claims what the widgets below collected in it, plus its
//! own wired axes (vertical, horizontal, or both for a pan), from the drag
//! host enclosing it. A detector with only tap or long-press handlers hosts
//! and claims nothing.
//!
//! **Deferring to nested drags.** By default the slop decision reads neither
//! that claim nor an unflagged scroll. A detector built with
//! [`defer_to_nested_drags`](GestureDetectorView::defer_to_nested_drags)
//! stands its winning recognizer down (the press ends as a non-drag here and
//! its moves keep reaching the child) when the claim collected below on this
//! press shares an axis with it (a pan shares both, a both-axes claimant such
//! as `pan_zoom` contests every recognizer), or when the vertical recognizer
//! or a pan wins and a scroll surface below can take the drag's vertical
//! direction, with or without `.yield_drag_at_edge()` (an opted-in pan also
//! listens to the scroll claim for this). Both inputs are snapshots of the
//! press's `Down`, so a claimant that later fires a long press instead of
//! dragging keeps this detector out for that press. Claims are per axis: a
//! horizontal claimant leaves a vertical drag to this detector. A scroll
//! surface always passes its content's cross-axis claims up; its own-axis
//! claims pass up only when its takeover will not fire on this press (its
//! physics refuses the drag, or every direction is deferred or yielded),
//! and otherwise its own rule decides. A surface yielding only one direction
//! at its edge still hides them: the claim is a direction-free snapshot. A
//! scroll pinned at the edge the drag pulls away from, or with nothing to
//! scroll, cannot take that direction, so the detector drags. Under this
//! opt-in a surface with nothing to scroll, at rest at the `Down`, whose
//! content claimed its own axis takes nothing over even on a physics that
//! rubber-bands content that fits (`Bouncing`): it passes the claim up and
//! the claimant drags. The opt-in reaches it through the drag-claim cells,
//! across detectors without it and other scroll surfaces.
//!
//! # Press state
//!
//! [`on_tap_down`](GestureDetectorView::on_tap_down),
//! [`on_tap_up`](GestureDetectorView::on_tap_up) and
//! [`on_tap_cancel`](GestureDetectorView::on_tap_cancel) make a still press
//! observable (a "hold to see" preview, a pressed highlight). The contract:
//! while the detector stays mounted, every `on_tap_down` is followed by exactly
//! one `on_tap_up` or `on_tap_cancel` before the next `on_tap_down`. On
//! removal the follow-up arrives when the detector is torn down under a build
//! context the root or a `Component` drains (the normal case); a pod dropped
//! without teardown or a hot-patch layout mismatch delivers nothing.
//!
//! - **Down.** A primary `Down` fires `on_tap_down` at once, with no delay and
//!   even inside a scroll view, carrying the local position. A second `Down`
//!   while a press is still active (a missed `Up`/`Cancel`) first delivers the
//!   `on_tap_cancel` of the old press.
//! - **Up.** A release of an active press ends in `on_tap_up`. A normal tap
//!   fires `on_tap_up` before `on_tap`. A press held past [`LONG_PRESS_MS`] that
//!   resolves as a long-press fires `on_long_press` before `on_tap_up`, so the
//!   order is always down, long, up — whether the threshold fired from the
//!   Housekeeping pass or the release arrived first. A release of a
//!   non-primary button (a chorded secondary press) while a press is in flight
//!   ends it with `on_tap_cancel`, because the root releases the pointer
//!   capture on any release and this press's own `Up` never arrives; no
//!   `on_tap_up` or `on_tap` follows. Such a release with no press in flight
//!   changes nothing. A non-primary `Move` is not a release and never cancels.
//! - **Secondary click.** With `on_secondary_tap` set, a secondary `Down`
//!   inside the bounds is recorded with the root's
//!   [`EventCtx::pointer_press_seq`], and the secondary `Up` of that same
//!   press, inside the bounds, fires it once, with the `Up`'s local position
//!   and the held modifiers. The press is never captured, so an `Up` outside
//!   the bounds never reaches the detector; any newer pointer `Down`, anywhere,
//!   moves the sequence on, so a record left behind that way never fires for a
//!   later press. Both events still reach the child; whether the child handled
//!   them does not suppress the callback, so a child that wants its own
//!   right-click should not sit under a detector that sets it. An `Up` of
//!   another press or outside the bounds, a `Cancel`, or a release that ends a
//!   primary press in flight (`on_tap_cancel`) clears the record without
//!   firing. The middle button never fires it.
//! - **Cancel by movement.** A `Move` that passes [`TOUCH_SLOP`] from the
//!   `Down`, or leaves the detector's bounds, fires `on_tap_cancel` at once;
//!   the later `Up` then fires no `on_tap_up`. This is stricter than `on_tap`:
//!   leaving the bounds within the slop cancels the press, yet does not stop a
//!   later `on_tap`. `on_tap`, long-press, hold-progress and drag recognition
//!   keep their own rules.
//! - **Cancel by steal.** A `Cancel` (a scroll view taking the press over, a
//!   system cancel, a structural rebuild over throwaway state) owes the
//!   `on_tap_cancel`, like a drag `cancel`: the `Cancel` arm never reaches
//!   application state, so the callback runs one frame late, from the next
//!   `Housekeeping` broadcast or the next pointer event, whichever comes
//!   first.
//! - **Cancel by a second contact.** Another finger landing during the press
//!   fires `on_tap_cancel` at once, when the detector hears it (see [Several
//!   contacts](self#several-contacts)); the later `Up` fires no `on_tap_up`.
//! - **Removal.** A detector removed mid-press fires `on_tap_cancel` (and
//!   a started drag's `cancel`, a live long-press's `on_long_press_cancel`, a
//!   held double-tap `on_tap`), once, after the diff that removed it, in that
//!   order of payment: held tap, drag cancel, tap cancel, long-press cancel.
//!   Hold progress, `on_long_press_end`, `on_*_drag_end` and `on_tap_up` do not
//!   fire. This also covers an `AnyView` type swap or `Either` arm swap. These
//!   callbacks run after the diff that removed the detector, so a held `on_tap`,
//!   like the cancel callbacks, can run after its control is gone and must not
//!   assume it is still mounted.
//!
//! # Double tap
//!
//! [`on_double_tap`](GestureDetectorView::on_double_tap) fires when a second
//! primary press lands within [`DOUBLE_TAP_MS`] (300 ms, inclusive) of the
//! first tap's release and within [`DOUBLE_TAP_SLOP`] (100 px) of where it was
//! released, and itself resolves as a tap. Within each press the ordinary
//! [`TOUCH_SLOP`] still applies. The window is measured on the raw
//! [`PaintCtx::input_time`], like the long-press: the first tap is dated by the
//! last paint before its `Up`, the second press by the last paint before its
//! `Down`, so an animation time scale never stretches it. While the window is
//! open the detector requests a frame on every paint, so the clock keeps
//! advancing on a dirty-driven shell with no input.
//!
//! - **Delayed single tap.** With `on_double_tap` wired, a tap's `on_tap` waits
//!   for the window: a second tap replaces it with `on_double_tap`, and
//!   otherwise it fires once the window lapses — from the `Housekeeping` pass
//!   after the paint that observes the lapse (up to [`DOUBLE_TAP_MS`] plus a
//!   frame late), or at once when a press lands outside the window or the
//!   slop, before that press's `on_tap_down`. A detector without
//!   `on_double_tap` fires `on_tap` at the `Up`, as before.
//! - **Press state.** Both presses keep the press-state contract:
//!   `on_tap_down` fires for each `Down`, `on_tap_up` for each `Up`, and the
//!   second tap orders `on_tap_up` before `on_double_tap`.
//! - **A failed second press.** A second press that moves past [`TOUCH_SLOP`],
//!   leaves the bounds, resolves as a long-press or is cancelled ends as any
//!   press does (`on_tap_cancel`, or the long-press) and fires no
//!   `on_double_tap`. The first tap's `on_tap` is dropped, as Flutter drops
//!   it; a press that left the bounds and is released inside them counts as a
//!   fresh first tap.
//! - **Cancel.** A `Cancel` while the window is open ends it; the owed `on_tap`
//!   runs from the next state-bearing pass, like an owed `on_tap_cancel`.
//!
//! # Several contacts
//!
//! A press belongs to the contact whose `Down` armed it. Another contact
//! landing while that one is still down ends the press: `on_tap_cancel` fires
//! at once for an active press, and a press not yet resolved is disarmed — no
//! `on_tap`, `on_long_press` or `on_double_tap`, and `on_hold_progress` gets a
//! final `0.0`. The first contact's `Up` then fires nothing, so two resting
//! fingers or a near-still pinch never long-press. The second contact fires no
//! `on_tap_down`: it is no press of its own. A drag recognizer stays armed, so
//! the first contact may still start a drag; a drag already started runs on.
//!
//! The detector hears another contact only when a widget below it opted into
//! the gesture's other contacts ([`EventCtx::capture_contacts`]), as
//! [`crate::pinch::pinch_detector`] and [`crate::pan_zoom()`] do. The
//! root walks each such contact down past the detector to that widget, across
//! component boundaries too; the detector cancels its press as the walk
//! passes, and the widget below still receives the contact unchanged, so it
//! goes on scaling. A detector with no such widget below never hears a second
//! contact: the root drops it and the press runs on (see LIMITATIONS
//! `gesture-second-contact-needs-a-contact-captor`). The detector does not opt
//! in itself, because the opt-in would make it the widget every other contact
//! is delivered to, hiding them from a recogniser below it.
//!
//! # Long-press firing semantics
//!
//! Timing is measured across **paints**, not events: only the paint pass carries
//! a clock. The hold reads the raw [`PaintCtx::input_time`], so an animation
//! time scale never stretches it. A press records `press_start` on its first
//! paint and marks itself *elapsed* on a later paint once
//! `input_time - press_start >= LONG_PRESS_MS`.
//!
//! **The callback never fires during paint itself** (there is no `&mut
//! State`/`EventCtx` there). Instead, the paint that observes the threshold
//! crossed calls [`frust_core::mark_pending_result_flush`] — the same mechanism
//! [`crate::nav::navigator`] uses to run a queued pop-result callback from a
//! state-free `View::rebuild` pass — and [`PaintCtx::request_frame`]s a follow-up
//! frame. Every shipping shell (desktop/Android/iOS) runs `RenderRoot::rebuild`
//! before `RenderRoot::paint` on every frame it drives, so the very next frame's
//! rebuild drains that mark, dispatches an `InputEvent::Housekeeping` broadcast
//! carrying a real `EventCtx`, and this widget fires `on_long_press` from there —
//! **at the threshold, in wall time**, whether or not the finger ever moves again.
//!
//! A pointer-delivered fire's `EventCtx::request_redraw` rides the shell's own
//! `RenderRoot::event` call back out; a Housekeeping-delivered one reaches the
//! shell only because `RenderRoot::rebuild` propagates the broadcast's
//! `EventOutcome` into `ChangeFlags::PAINT` and the deferred frame request
//! (`docs/CORE_ARCHITECTURE.md`'s event-routing data flow) — so a fire whose
//! consumer mutates nothing the view diff can see still repaints on both a
//! frame-gated mobile loop and a dirty-driven desktop one.
//!
//! Two delivery paths race for the same fire, and whichever reaches the widget
//! first wins — the `Recognizer::Fired` transition makes the other one a no-op:
//!
//! - the **Housekeeping broadcast** above, ordinarily one frame after the
//!   threshold, needing no pointer event at all; or
//! - a **live pointer event** that arrives first — `Up` (a hold that exceeded
//!   the threshold releases as a long-press instead of a tap) or an in-slop
//!   `Move` (so a context menu can still open the instant a held finger jitters,
//!   without waiting out the extra frame).
//!
//! The Housekeeping path runs only when
//! [`on_long_press`](GestureDetectorView::on_long_press) is wired: an
//! `on_hold_progress`-only detector keeps its final observation deferred to the
//! next pointer event, and when both are wired and `on_long_press` fires via
//! Housekeeping the paired final `1.0` (below) rides along in the same pass. The
//! paint timer itself runs for either handler and never for a **tap-only**
//! detector, which therefore never marks `elapsed`: a press held past the threshold
//! still resolves as an ordinary tap on an in-bounds release (the fire-on-up-inside
//! contract is independent of hold duration when there is no long-press to promote
//! it to), and the pending-timer [`PaintCtx::request_frame`] calls are skipped — a
//! small battery win, since a tap-only hold needs no clock. A held-past-threshold
//! resolution falls through to `on_tap` whenever `on_long_press` is absent (e.g.
//! unwired mid-gesture), so a held press never silently swallows its release.
//!
//! Frame liveness while the finger is held still is guaranteed on mobile by the
//! pointer capture keeping the `FrameGate` running; desktop is dirty-driven, so
//! paint calls [`PaintCtx::request_frame`] both while the timer is pending, and
//! once more on the frame that crosses the threshold — that second request is
//! what actually reaches the Housekeeping-flushing rebuild above on a desktop
//! shell with no further input.
//!
//! # Hold-progress observation
//!
//! [`on_hold_progress`](GestureDetectorView::on_hold_progress) reuses the same
//! paint-clock timer as `on_long_press` to let a widget render charge-up feedback
//! (e.g. a charge ring) for a held press. Paint computes progress —
//! `(input_time - press_start) / threshold`, clamped `0.0..=1.0` — every frame
//! while a press is pending, but (the same callback-from-paint caveat as above)
//! can only *record* it; the observation is delivered on the next pointer event
//! that already carries a mutable `EventCtx` (an in-slop `Move`, matching
//! `on_long_press`'s fire-on-move-arrival) — **or, when `on_long_press` is also
//! wired, on the Housekeeping-triggered fire above, whichever reaches the widget
//! first.** A drag past [`TOUCH_SLOP`], an early release or a second contact
//! (see [Several contacts](self#several-contacts)) *before* the threshold
//! — i.e. the arm handling that transition, never
//! `PointerPhase::Cancel` (see the Cancel staleness gap below) — delivers a final
//! `0.0`; reaching the threshold delivers a final `1.0`. An
//! `on_hold_progress`-only detector (no `on_long_press` wired) has its final
//! `1.0` deferred to the next pointer event too — the Housekeeping path never
//! runs for it. [`hold_threshold_ms`](GestureDetectorView::hold_threshold_ms)
//! overrides [`LONG_PRESS_MS`] for both `on_long_press` and this timer.
//!
//! ## Cancel staleness gap
//!
//! A platform `Cancel` (gesture steal, e.g. a parent `ScrollView` claiming the
//! drag; or structural teardown, e.g. the child subtree changing shape mid-hold)
//! delivers **no** final observation — the Cancel-never-mutates-state convention
//! (`docs/CODE_STANDARDS.md`) means `on_hold_progress` is never called from that
//! arm. The consumer's last-observed `progress` therefore stays stale (whatever
//! it was mid-hold) until a full new press cycle (`Down`→...→`Up`/threshold)
//! delivers a fresh `0.0`/`1.0` through the normal path — there is no
//! Cancel-delivered reset. **Consumer-side reset idiom:** since a fresh press
//! cycle's *first* observation is always a low value counting up from near `0.0`,
//! a consumer that stored a stale non-zero `progress` can self-correct at the top
//! of its `on_hold_progress` callback by treating an incoming value lower than
//! the last-stored one as the new cycle's baseline rather than carrying the stale
//! high value forward — `demo_charge_ring` in `examples/glyph-catalog`'s
//! `pages/interactions.rs` is a worked instance. Do not add a Cancel-arm callback
//! to close this gap; it would violate that convention.
//!
//! # Detectors inside moving frames
//!
//! Pointer positions reach a child through its [`ChildPod`](frust_core::ChildPod)
//! transform: the pod maps each event into the child's local space by the
//! inverse of its current transform. If a drag moves a layer by changing that
//! transform or offset, a detector inside the layer receives positions in the
//! moving frame, and its per-event deltas shrink toward zero as the layer
//! tracks the finger. A drag-follow detector therefore belongs outside the
//! layer the drag translates; the detector moves the child, not itself.
//!
//! This holds for a pod transform or offset. A transform pushed only during
//! paint (`PaintScene::push_transform`) changes what is drawn, not what hit
//! routing sees. A pod transform set during paint takes effect for routing
//! only from the next frame.

use std::cell::Cell;
use std::rc::Rc;

use frust_core::event::{OverlayEvent, OverlayEventKind, PointerDetails, PointerId, PointerTool};
use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, CursorIcon, EventCtx, EventResult,
    FrameTime, InputEvent, LayoutCtx, Modifiers, PaintCtx, PaintScene, PointerPhase, ScrollAxis,
    SemanticsCtx, SliverConstraints, SliverGeometry, SliverWidget, TOUCH_SLOP, VelocityTracker,
    View, Widget, any,
};
use kurbo::{Point, Size, Vec2};

use crate::authoring::{
    ErasedArgCallback, ErasedCallback, TypedArgCallback, erase_callback, erase_callback_arg,
    presses,
};
use crate::drag_claim::{DragAxes, DragClaim, claim_drag_up, with_drag_claim};
use crate::scroll::{
    DragHold, InnerScrollState, ambient_drag_holds_by_axis, ambient_scroll_claim, with_scroll_claim,
};

pub(crate) use frust_core::input::{DOUBLE_TAP_MS, DOUBLE_TAP_SLOP, LONG_PRESS_MS, PAN_SLOP};

/// Whether `pos` lies outside a detector of `size` (its local bounds, origin
/// at zero). Leaving the bounds cancels a press, even within the slop.
fn outside(pos: Point, size: Size) -> bool {
    pos.x < 0.0 || pos.y < 0.0 || pos.x > size.width || pos.y > size.height
}

/// Where a started drag reports its start point, set with
/// [`GestureDetectorView::drag_start_behavior`] (see the [module
/// docs](self#drag-recognition)).
///
/// `#[non_exhaustive]` so behaviours can be added later.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum DragStartBehavior {
    /// The drag begins where the recognizer won: the start reports the `Move`
    /// that crossed the slop, and the slop travel is never replayed. The
    /// default.
    #[default]
    Start,
    /// The drag begins at the `Down`: the start reports the `Down` position,
    /// and the crossing `Move` delivers one update carrying the whole travel
    /// from the `Down`, so content tracks the finger from the first contact.
    /// The start still waits for the slop.
    Down,
}

/// What a drag `start` callback receives: where the drag began.
///
/// `#[non_exhaustive]` so fields can be added later; read the public fields.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct DragStartDetails {
    /// The pointer position, local to the detector, where the drag began: the
    /// `Move` that crossed the recognizer's slop under
    /// [`DragStartBehavior::Start`] (the default), the `Down` under
    /// [`DragStartBehavior::Down`].
    pub position: Point,

    /// The modifier chord held at the event that produced this callback.
    pub modifiers: Modifiers,

    /// The contact's tool, pressure and tilt at the event `position` reports: the
    /// crossing `Move`, or the `Down` under [`DragStartBehavior::Down`].
    pub pointer: PointerDetails,
}

/// What a drag `update` callback receives for one `Move`.
///
/// `#[non_exhaustive]` so fields can be added later; read the public fields.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct DragUpdateDetails {
    /// The pointer position, local to the detector.
    pub position: Point,
    /// The movement since the previous update (or since the start point, for
    /// the first update — the `Down` under [`DragStartBehavior::Down`], so it
    /// spans the slop), in logical px. An axis drag zeroes the cross-axis
    /// component.
    pub delta: Vec2,
    /// The signed movement along the drag's axis — `delta.y` for a vertical
    /// drag, `delta.x` for a horizontal one; `None` for a pan.
    pub primary_delta: Option<f64>,

    /// The modifier chord held at the event that produced this callback.
    pub modifiers: Modifiers,

    /// The contact's tool, pressure and tilt at this `Move`.
    pub pointer: PointerDetails,
}

/// What a drag `end` callback receives on release.
///
/// `#[non_exhaustive]` so fields can be added later; read the public fields.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct DragEndDetails {
    /// The release velocity in logical px/s, measured on the raw input clock.
    /// An axis drag zeroes the cross-axis component.
    pub velocity: Vec2,
    /// The signed velocity along the drag's axis; `None` for a pan.
    pub primary_velocity: Option<f64>,

    /// The modifier chord held at the event that produced this callback.
    pub modifiers: Modifiers,

    /// The contact's tool, pressure and tilt at the `Up`.
    pub pointer: PointerDetails,
}

/// What an `on_tap_down` callback receives: where the press began.
///
/// `#[non_exhaustive]` so fields can be added later; read the public fields.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TapDownDetails {
    /// The pointer position, local to the detector, at the `Down`.
    pub local_position: Point,

    /// The modifier chord held at the event that produced this callback.
    pub modifiers: Modifiers,

    /// The contact's tool, pressure and tilt at the `Down`.
    pub pointer: PointerDetails,
}

/// What an `on_tap_up` callback receives: where the press was released.
///
/// `#[non_exhaustive]` so fields can be added later; read the public fields.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TapUpDetails {
    /// The pointer position, local to the detector, at the `Up`.
    pub local_position: Point,

    /// The modifier chord held at the event that produced this callback.
    pub modifiers: Modifiers,

    /// The contact's tool, pressure and tilt at the `Up`.
    pub pointer: PointerDetails,
}

/// What an `on_secondary_tap` callback receives: where the secondary button
/// (a right click) was released.
///
/// `#[non_exhaustive]` so fields can be added later; read the public fields.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SecondaryTapDetails {
    /// The pointer position, local to the detector, at the `Up`.
    pub local_position: Point,

    /// The modifier chord held at the event that produced this callback.
    pub modifiers: Modifiers,

    /// The contact's tool, pressure and tilt at the `Up`; the mouse's from
    /// [`new`](Self::new).
    pub pointer: PointerDetails,
}

impl SecondaryTapDetails {
    /// Build the details for a secondary tap a widget recognises itself, such
    /// as a design system's own control, so it can hand them to its own
    /// callbacks with the same shape `GestureDetector` reports.
    ///
    /// `local_position` is the release position in that widget's own
    /// coordinates; `modifiers` are those held at the release. The
    /// [`pointer`](Self::pointer) details are the mouse's; a widget that has
    /// its event's own passes them to [`with_pointer`](Self::with_pointer).
    pub fn new(local_position: Point, modifiers: Modifiers) -> Self {
        Self {
            local_position,
            modifiers,
            pointer: PointerDetails::new(PointerTool::Mouse),
        }
    }

    /// The same details reporting `pointer`, normally
    /// [`EventCtx::pointer_details`] at the release.
    pub fn with_pointer(self, pointer: PointerDetails) -> Self {
        Self { pointer, ..self }
    }
}

/// What an `on_double_tap` callback receives: where the second tap was
/// released.
///
/// `#[non_exhaustive]` so fields can be added later; read the public fields.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct DoubleTapDetails {
    /// The pointer position, local to the detector, at the second tap's `Up`.
    pub local_position: Point,

    /// The modifier chord held at the event that produced this callback.
    pub modifiers: Modifiers,

    /// The contact's tool, pressure and tilt at the second tap's `Up`.
    pub pointer: PointerDetails,
}

/// What an `on_long_press_move_update` callback receives for one `Move` of a
/// press whose long-press has fired.
///
/// `#[non_exhaustive]` so fields can be added later; read the public fields.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct LongPressMoveDetails {
    /// The pointer position, in the detector's coordinates. It may lie
    /// outside the detector's bounds.
    pub local_position: Point,
    /// The pointer position in window coordinates.
    pub global_position: Point,
    /// The movement since the position at which the long press fired, in the
    /// detector's coordinates. If the detector itself moves in the window
    /// during the press (a layout change above it, a scroll), this differs
    /// from the pointer's movement on screen by that shift.
    pub offset_from_origin: Vec2,

    /// The modifier chord held at the event that produced this callback.
    pub modifiers: Modifiers,

    /// The contact's tool, pressure and tilt at this `Move`.
    pub pointer: PointerDetails,
}

/// What an `on_long_press_end` callback receives when the press whose
/// long-press fired is released.
///
/// `#[non_exhaustive]` so fields can be added later; read the public fields.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct LongPressEndDetails {
    /// The release position, in the detector's coordinates. It may lie
    /// outside the detector's bounds.
    pub local_position: Point,
    /// The release position in window coordinates.
    pub global_position: Point,

    /// The modifier chord held at the event that produced this callback.
    pub modifiers: Modifiers,

    /// The contact's tool, pressure and tilt at the `Up`.
    pub pointer: PointerDetails,
}

/// Milliseconds from `earlier` to `now` on the paint clock, `0.0` if `now` is
/// not later.
fn elapsed_ms(now: FrameTime, earlier: FrameTime) -> f64 {
    now.saturating_sub(earlier).as_secs_f64() * 1000.0
}

/// Which drag recognizer a press is tracking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragAxis {
    Vertical,
    Horizontal,
    Pan,
}

impl DragAxis {
    /// Project a 2D quantity onto this recognizer's axis: the zeroed-cross-axis
    /// vector and the signed primary component (`None` for a pan).
    fn project(self, v: Vec2) -> (Vec2, Option<f64>) {
        match self {
            DragAxis::Vertical => (Vec2::new(0.0, v.y), Some(v.y)),
            DragAxis::Horizontal => (Vec2::new(v.x, 0.0), Some(v.x)),
            DragAxis::Pan => (v, None),
        }
    }

    /// How far past its slop `travel` (from the `Down`) has carried this
    /// recognizer, as `travel / slop`; above `1.0` means crossed. Along a
    /// straight move from the `Down`, the larger ratio was crossed first.
    fn slop_ratio(self, travel: Vec2) -> f64 {
        match self {
            DragAxis::Vertical => travel.y.abs() / TOUCH_SLOP,
            DragAxis::Horizontal => travel.x.abs() / TOUCH_SLOP,
            DragAxis::Pan => travel.hypot() / PAN_SLOP,
        }
    }

    /// Whether a nested claim on `claimed` contests this recognizer: it
    /// shares an axis with it (a pan shares both).
    fn contested_by(self, claimed: DragAxes) -> bool {
        match self {
            DragAxis::Vertical => claimed.vertical(),
            DragAxis::Horizontal => claimed.horizontal(),
            DragAxis::Pan => !claimed.is_empty(),
        }
    }
}

/// One drag recognizer's view-held, typed callbacks (erased on build).
struct DragCallbacks<State: 'static> {
    start: Option<TypedArgCallback<State, DragStartDetails>>,
    update: Option<TypedArgCallback<State, DragUpdateDetails>>,
    end: Option<TypedArgCallback<State, DragEndDetails>>,
    cancel: Option<GestureCallback<State>>,
}

impl<State: 'static> DragCallbacks<State> {
    const fn new() -> Self {
        Self {
            start: None,
            update: None,
            end: None,
            cancel: None,
        }
    }

    fn erase(&self) -> ErasedDragCallbacks {
        ErasedDragCallbacks {
            start: self.start.as_ref().map(erase_callback_arg),
            update: self.update.as_ref().map(erase_callback_arg),
            end: self.end.as_ref().map(erase_callback_arg),
            cancel: self.cancel.as_ref().map(erase_callback),
        }
    }
}

/// One drag recognizer's widget-held, `State`-erased callbacks.
#[derive(Default)]
struct ErasedDragCallbacks {
    start: Option<ErasedArgCallback<DragStartDetails>>,
    update: Option<ErasedArgCallback<DragUpdateDetails>>,
    end: Option<ErasedArgCallback<DragEndDetails>>,
    cancel: Option<ErasedCallback>,
}

impl ErasedDragCallbacks {
    /// Whether this recognizer takes part in a press: any callback wired.
    fn is_wired(&self) -> bool {
        self.start.is_some() || self.update.is_some() || self.end.is_some() || self.cancel.is_some()
    }
}

/// The paint-clock hold timer behind a stationary long-press: the press epoch,
/// the threshold it is measured against, and the two reads every hold consumer
/// makes of them.
///
/// Time only enters a widget through paint, and a hold reads the raw
/// [`PaintCtx::input_time`], so the epoch is not the `Down` itself but the
/// **first observation after it** — the first
/// paint that asks [`progress`](Self::progress) or [`fired`](Self::fired)
/// records it, and every later read differences against it (see the [module
/// docs](self#long-press-firing-semantics)). [`cancel`](Self::cancel) forgets
/// the epoch, so the next press re-anchors on its own first paint.
///
/// `Copy` and state-free beyond those two values, so a recogniser keeps one per
/// widget and resets it on every arming `Down` rather than allocating per press.
/// Shared by [`GestureDetectorWidget`] and [`crate::drag`]'s draggable, whose
/// touch long-press initiation must hold for exactly as long as every
/// `GestureDetector` around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HoldTracker {
    /// The first observed frame time of the current press; `None` before the
    /// first observation (and after [`cancel`](Self::cancel)).
    press_start: Option<FrameTime>,
    /// The hold duration, in ms, after which [`fired`](Self::fired) reports
    /// `true` and [`progress`](Self::progress) reaches `1.0`.
    threshold_ms: f64,
}

impl HoldTracker {
    /// A tracker with no press recorded, firing after `threshold_ms`.
    pub(crate) const fn new(threshold_ms: f64) -> Self {
        Self {
            press_start: None,
            threshold_ms,
        }
    }

    /// Change the hold duration. Takes effect on the next read, so a threshold
    /// changed mid-press is measured against the press's original epoch.
    pub(crate) fn set_threshold_ms(&mut self, threshold_ms: f64) {
        self.threshold_ms = threshold_ms;
    }

    /// Milliseconds held as of `now`, recording `now` as the epoch on the first
    /// observation of a press.
    fn elapsed_ms(&mut self, now: FrameTime) -> f64 {
        let start = *self.press_start.get_or_insert(now);
        now.saturating_sub(start).as_secs_f64() * 1000.0
    }

    /// Hold progress as of `now`: `elapsed / threshold`, clamped `0.0..=1.0`.
    pub(crate) fn progress(&mut self, now: FrameTime) -> f64 {
        (self.elapsed_ms(now) / self.threshold_ms).clamp(0.0, 1.0)
    }

    /// Whether the hold has reached the threshold as of `now`.
    pub(crate) fn fired(&mut self, now: FrameTime) -> bool {
        self.elapsed_ms(now) >= self.threshold_ms
    }

    /// Forget the current press: the next observation records a fresh epoch.
    pub(crate) fn cancel(&mut self) {
        self.press_start = None;
    }
}

/// A view-held, typed gesture callback (erased on build). Shared by `on_tap`
/// and `on_long_press` — both are `Fn(&mut State)`.
type GestureCallback<State> = Rc<dyn Fn(&mut State)>;

/// A declarative gesture wrapper. See the [module docs](self).
pub struct GestureDetectorView<State: 'static> {
    child: AnyView<State>,
    on_tap: Option<GestureCallback<State>>,
    on_long_press: Option<GestureCallback<State>>,
    on_long_press_move_update: Option<TypedArgCallback<State, LongPressMoveDetails>>,
    on_long_press_end: Option<TypedArgCallback<State, LongPressEndDetails>>,
    on_long_press_cancel: Option<GestureCallback<State>>,
    on_tap_down: Option<TypedArgCallback<State, TapDownDetails>>,
    on_tap_up: Option<TypedArgCallback<State, TapUpDetails>>,
    on_tap_cancel: Option<GestureCallback<State>>,
    on_secondary_tap: Option<TypedArgCallback<State, SecondaryTapDetails>>,
    on_double_tap: Option<TypedArgCallback<State, DoubleTapDetails>>,
    on_hold_progress: Option<TypedArgCallback<State, f64>>,
    hold_threshold_ms: Option<u64>,
    vertical_drag: DragCallbacks<State>,
    horizontal_drag: DragCallbacks<State>,
    pan: DragCallbacks<State>,
    drag_start_behavior: DragStartBehavior,
    defer_to_nested_drags: bool,
    drag_cursor: Option<CursorIcon>,
}

/// Wrap `child` in a gesture detector (no recognisers until one is attached,
/// e.g. with [`GestureDetectorView::on_tap`] or
/// [`GestureDetectorView::on_long_press`]).
#[allow(non_snake_case)]
pub fn GestureDetector<State: 'static, V: View<State>>(child: V) -> GestureDetectorView<State> {
    GestureDetectorView {
        child: any(child),
        on_tap: None,
        on_long_press: None,
        on_long_press_move_update: None,
        on_long_press_end: None,
        on_long_press_cancel: None,
        on_tap_down: None,
        on_tap_up: None,
        on_tap_cancel: None,
        on_secondary_tap: None,
        on_double_tap: None,
        on_hold_progress: None,
        hold_threshold_ms: None,
        vertical_drag: DragCallbacks::new(),
        horizontal_drag: DragCallbacks::new(),
        pan: DragCallbacks::new(),
        drag_start_behavior: DragStartBehavior::Start,
        defer_to_nested_drags: false,
        drag_cursor: None,
    }
}

/// The builders for one drag recognizer's four callbacks: `$field` names the
/// view's [`DragCallbacks`], `$label` the recognizer and `$slop` its start
/// threshold in rustdoc.
macro_rules! drag_builders {
    (
        $field:ident,
        $label:literal,
        $slop:literal,
        $start:ident,
        $update:ident,
        $end:ident,
        $cancel:ident
    ) => {
        #[doc = concat!("Call `f` when a ", $label, " starts: once the press has travelled ")]
        #[doc = concat!($slop, " from the `Down`, before any other wired drag recognizer")]
        #[doc = "crossed its own slop. The details carry the local position where the slop"]
        #[doc = "was crossed, or the `Down` under [`DragStartBehavior::Down`] (see"]
        #[doc = "[`drag_start_behavior`](Self::drag_start_behavior)); a press that starts a"]
        #[doc = "drag never taps, long-presses or reports hold progress afterwards."]
        pub fn $start<F: Fn(&mut State, DragStartDetails) + 'static>(mut self, f: F) -> Self {
            self.$field.start = Some(Rc::new(f));
            self
        }

        #[doc = concat!("Call `f` on every `Move` of a started ", $label, " with that move's")]
        #[doc = "local position and delta. The first delta is measured from the start point:"]
        #[doc = "by default the slop travel is never replayed, while under"]
        #[doc = "[`DragStartBehavior::Down`] the crossing `Move` itself delivers a first update"]
        #[doc = "spanning the whole travel from the `Down`."]
        pub fn $update<F: Fn(&mut State, DragUpdateDetails) + 'static>(mut self, f: F) -> Self {
            self.$field.update = Some(Rc::new(f));
            self
        }

        #[doc = concat!("Call `f` when a started ", $label, " is released, with the release")]
        #[doc = "velocity in logical px/s, measured on the raw input clock (an animation time"]
        #[doc = "scale does not change it)."]
        pub fn $end<F: Fn(&mut State, DragEndDetails) + 'static>(mut self, f: F) -> Self {
            self.$field.end = Some(Rc::new(f));
            self
        }

        #[doc = concat!("Call `f` when a started ", $label, " is cancelled: a gesture steal")]
        #[doc = "(such as a scroll view taking the press over) or a structural rebuild. It"]
        #[doc = "runs from the next pass that carries application state (normally the next"]
        #[doc = "rebuild), never from the `Cancel` event itself; a `Cancel` before the drag"]
        #[doc = "started calls nothing."]
        pub fn $cancel<F: Fn(&mut State) + 'static>(mut self, f: F) -> Self {
            self.$field.cancel = Some(Rc::new(f));
            self
        }
    };
}

impl<State: 'static> GestureDetectorView<State> {
    drag_builders!(
        vertical_drag,
        "vertical drag",
        "more than 18 px vertically",
        on_vertical_drag_start,
        on_vertical_drag_update,
        on_vertical_drag_end,
        on_vertical_drag_cancel
    );
    drag_builders!(
        horizontal_drag,
        "horizontal drag",
        "more than 18 px horizontally",
        on_horizontal_drag_start,
        on_horizontal_drag_update,
        on_horizontal_drag_end,
        on_horizontal_drag_cancel
    );
    drag_builders!(
        pan,
        "pan",
        "more than 36 px in any direction",
        on_pan_start,
        on_pan_update,
        on_pan_end,
        on_pan_cancel
    );
}

impl<State: 'static> GestureDetectorView<State> {
    /// Fire `on_tap` when the child is tapped (a press+release within
    /// [`TOUCH_SLOP`] and shorter than [`LONG_PRESS_MS`]).
    pub fn on_tap<F: Fn(&mut State) + 'static>(mut self, on_tap: F) -> Self {
        self.on_tap = Some(Rc::new(on_tap));
        self
    }

    /// Fire `on_long_press` when the child is pressed and held past
    /// [`LONG_PRESS_MS`] without moving beyond [`TOUCH_SLOP`]. Composes with
    /// [`on_tap`](Self::on_tap): a given press fires exactly one of the two,
    /// never both (see the [module docs](self) for the firing semantics).
    /// Without it, a fired long-press falls back to [`on_tap`](Self::on_tap)
    /// unless one of the three long-press follow-up callbacks is set.
    pub fn on_long_press<F: Fn(&mut State) + 'static>(mut self, on_long_press: F) -> Self {
        self.on_long_press = Some(Rc::new(on_long_press));
        self
    }

    /// Call `f` for every `Move` of a press after its long-press has fired,
    /// with no slop and at any distance. Set without
    /// [`on_long_press`](Self::on_long_press), the long-press still arms and
    /// fires internally at the threshold.
    ///
    /// While any of this and its two siblings is set, the fired press vetoes
    /// every enclosing scroll surface until its `Up` or `Cancel` (see the
    /// [module docs](self)); the scroll view stays free to be scrolled through
    /// its controller meanwhile.
    ///
    /// Setting this, [`on_long_press_end`](Self::on_long_press_end) or
    /// [`on_long_press_cancel`](Self::on_long_press_cancel) also stops a fired
    /// long-press from falling back to [`on_tap`](Self::on_tap).
    ///
    /// `global_position` is the pointer's window-space position, taken from
    /// the origin the detector last painted at.
    pub fn on_long_press_move_update<F: Fn(&mut State, LongPressMoveDetails) + 'static>(
        mut self,
        f: F,
    ) -> Self {
        self.on_long_press_move_update = Some(Rc::new(f));
        self
    }

    /// Call `f` when the press whose long-press fired is released.
    /// See [`on_long_press_move_update`](Self::on_long_press_move_update);
    /// setting this also stops a fired long-press from falling back to
    /// [`on_tap`](Self::on_tap).
    pub fn on_long_press_end<F: Fn(&mut State, LongPressEndDetails) + 'static>(
        mut self,
        f: F,
    ) -> Self {
        self.on_long_press_end = Some(Rc::new(f));
        self
    }

    /// Call `f` when the press whose long-press fired is cancelled instead of
    /// released: a system cancel, a second contact, a route change. Not
    /// followed by [`on_long_press_end`](Self::on_long_press_end). See
    /// [`on_long_press_move_update`](Self::on_long_press_move_update);
    /// setting this also stops a fired long-press from falling back to
    /// [`on_tap`](Self::on_tap).
    ///
    /// A detector removed while its long-press is live fires this once, after
    /// the diff that removed it, and lowers the scroll veto the press raised.
    pub fn on_long_press_cancel<F: Fn(&mut State) + 'static>(mut self, f: F) -> Self {
        self.on_long_press_cancel = Some(Rc::new(f));
        self
    }

    /// Call `f` the instant a primary press lands on the detector, with the
    /// local position. No delay, even inside a scroll view. Exactly one of
    /// [`on_tap_up`](Self::on_tap_up) or [`on_tap_cancel`](Self::on_tap_cancel)
    /// follows before the next `on_tap_down`; on removal it arrives only when the
    /// detector is torn down under a build context the root or a `Component`
    /// drains. A pod dropped without teardown or a hot-patch layout mismatch
    /// delivers nothing. See the [module docs](self).
    pub fn on_tap_down<F: Fn(&mut State, TapDownDetails) + 'static>(mut self, f: F) -> Self {
        self.on_tap_down = Some(Rc::new(f));
        self
    }

    /// Call `f` when an active press is released: after
    /// [`on_long_press`](Self::on_long_press) when the press resolved as a
    /// long-press, and before [`on_tap`](Self::on_tap). A press held past the
    /// long-press threshold still ends here. See the [module
    /// docs](self).
    pub fn on_tap_up<F: Fn(&mut State, TapUpDetails) + 'static>(mut self, f: F) -> Self {
        self.on_tap_up = Some(Rc::new(f));
        self
    }

    /// Call `f` when an active press ends without a release: the pointer
    /// passed [`TOUCH_SLOP`] or left the detector's bounds, or another contact
    /// landed (all immediately), or the press was cancelled by a steal or
    /// system cancel (one frame late, from the next state-bearing pass).
    /// Stricter than [`on_tap`](Self::on_tap): leaving the bounds within the
    /// slop cancels the press but not a later tap. See the [module
    /// docs](self).
    pub fn on_tap_cancel<F: Fn(&mut State) + 'static>(mut self, f: F) -> Self {
        self.on_tap_cancel = Some(Rc::new(f));
        self
    }

    /// Call `f` when the secondary button (a right click from a mouse or
    /// trackpad; touch is always primary) is released inside the detector,
    /// as the `Up` of a secondary press that began inside it. `f` receives the
    /// release's local position and the held modifiers.
    ///
    /// The secondary press is never captured, and both events still reach the
    /// child exactly as without this callback; whether the child handled them
    /// does not suppress `f`. A child that wants its own right-click handling
    /// should therefore not sit under a detector with this callback. The
    /// record of the press fires only for the `Up` of that same press: any
    /// newer pointer `Down` anywhere invalidates it
    /// ([`EventCtx::pointer_press_seq`]), so a press released outside the
    /// detector never fires it later. A `Cancel`, a release outside the
    /// bounds, a release that ends a primary press in flight (it fires
    /// `on_tap_cancel` instead), and any other non-primary button fire
    /// nothing. See the [module docs](self).
    pub fn on_secondary_tap<F: Fn(&mut State, SecondaryTapDetails) + 'static>(
        mut self,
        f: F,
    ) -> Self {
        self.on_secondary_tap = Some(Rc::new(f));
        self
    }

    /// Call `f` when a second tap lands within [`DOUBLE_TAP_MS`] and
    /// [`DOUBLE_TAP_SLOP`] of the first, with the second tap's release
    /// position. Fires after that tap's [`on_tap_up`](Self::on_tap_up), and
    /// neither tap fires [`on_tap`](Self::on_tap).
    ///
    /// Wiring this delays every single [`on_tap`](Self::on_tap) until the
    /// double-tap window lapses (up to [`DOUBLE_TAP_MS`] plus a frame), since
    /// only then is a tap known not to be the first of two. See the [module
    /// docs](self#double-tap).
    pub fn on_double_tap<F: Fn(&mut State, DoubleTapDetails) + 'static>(mut self, f: F) -> Self {
        self.on_double_tap = Some(Rc::new(f));
        self
    }

    /// Observe press-hold progress (`0.0..=1.0` against
    /// [`hold_threshold_ms`](Self::hold_threshold_ms), default [`LONG_PRESS_MS`])
    /// while the child is held — the primitive a charge-up ring or similar hold
    /// feedback widget renders from. See the [module docs](self#hold-progress-observation)
    /// for the delivery/firing semantics: paint-clock timed, delivered on the
    /// next pointer event, with a final `0.0` on an early lift/drag-past-slop
    /// or a final `1.0` on reaching the threshold.
    ///
    /// **Cancel staleness gap**: a platform `PointerPhase::Cancel` (gesture
    /// steal or structural teardown) delivers **no** final observation — the
    /// last value this callback saw stays stale until the next full press
    /// cycle. See the [module docs](self#cancel-staleness-gap) for the
    /// consumer-side reset idiom that self-corrects on the next touch-down
    /// rather than waiting for a full press-release.
    pub fn on_hold_progress<F: Fn(&mut State, f64) + 'static>(
        mut self,
        on_hold_progress: F,
    ) -> Self {
        self.on_hold_progress = Some(Rc::new(on_hold_progress));
        self
    }

    /// Override the hold threshold (milliseconds), used by both
    /// [`on_long_press`](Self::on_long_press) and
    /// [`on_hold_progress`](Self::on_hold_progress); defaults to [`LONG_PRESS_MS`].
    ///
    /// Resolved with a floor of 1ms (`ms.max(1)`) at both `build`/`rebuild` —
    /// `hold_threshold_ms(0)` never divides progress by zero (`f64::clamp`
    /// passes a `NaN` numerator/denominator-zero result straight through
    /// rather than clamping it away), so it instead yields a defined, finite
    /// progress that reaches `1.0` on the very next paint.
    pub fn hold_threshold_ms(mut self, ms: u64) -> Self {
        self.hold_threshold_ms = Some(ms);
        self
    }

    /// Choose where every wired drag recognizer (pan, vertical, horizontal)
    /// begins its drag; defaults to [`DragStartBehavior::Start`].
    ///
    /// [`DragStartBehavior::Down`] reports the start at the `Down` and replays
    /// the slop travel in the first update, on the `Move` that crossed the
    /// slop, so a surface that follows the finger does not jump by the slop.
    /// The start still waits for the slop, and which recognizer wins is
    /// unchanged. See the [module docs](self#drag-recognition).
    pub fn drag_start_behavior(mut self, behavior: DragStartBehavior) -> Self {
        self.drag_start_behavior = behavior;
        self
    }

    /// Stand this detector's drags down for a press that something inside it
    /// will drag on the same axis; off by default.
    ///
    /// At its own slop the detector starts no drag (the press ends as a
    /// non-drag here, and its moves keep reaching the child) when either:
    ///
    /// - a widget below claimed the winning recognizer's axis on this press's
    ///   `Down` (a nested drag detector, a `pan_zoom` panning a press its
    ///   child ignored, or a custom widget calling
    ///   [`claim_drag`](crate::claim_drag)); a pan stands down for any claimed
    ///   axis, and a claim on both axes stands down every recognizer;
    /// - the vertical recognizer wins and a same-axis scroll surface below
    ///   can take the drag's direction, with or without
    ///   `.yield_drag_at_edge()`. A winning pan stands down the same way for
    ///   the direction of its vertical travel.
    ///
    /// The decision reads a snapshot taken at the press's `Down`. Claims are
    /// per axis: a horizontal claimant below a vertical drag leaves a
    /// vertical drag to this detector. A scroll surface passes its content's
    /// cross-axis claims up, and its own-axis claims only when it cannot take
    /// the drag on this press (its own rule above decides otherwise; a
    /// one-direction edge yield still hides them). A scroll that cannot take
    /// the drag's direction (pinned at that edge, or nothing to scroll)
    /// leaves the drag to this detector. See the [module
    /// docs](self#drag-recognition).
    pub fn defer_to_nested_drags(mut self) -> Self {
        self.defer_to_nested_drags = true;
        self
    }

    /// Show `cursor` while one of this detector's drags (pan, vertical or
    /// horizontal) is active, for example [`CursorIcon::Grabbing`] over a
    /// surface that shows [`CursorIcon::Grab`] on hover; off by default.
    ///
    /// The request is made on the `Move` that starts the drag and on every
    /// dragged `Move` after it, so it applies only while a drag of this
    /// detector is active: not while the press is merely armed, after a
    /// long-press has fired, or after the detector stood down for a nested
    /// drag or a scroll surface. It is made after the child is routed, so it
    /// wins over an enclosing `mouse_region` cursor. When the drag ends the
    /// detector asks for nothing; the cursor is whatever the next `Move`
    /// resolves.
    pub fn drag_cursor(mut self, cursor: CursorIcon) -> Self {
        self.drag_cursor = Some(cursor);
        self
    }
}

/// The gesture recogniser's state machine. `Copy` so an event arm can inspect it
/// by value without holding a borrow of the widget while it reassigns.
#[derive(Clone, Copy)]
enum Recognizer {
    /// No press in flight.
    Idle,
    /// A press is down and still within the slop (tap + long-press both viable).
    /// The widget's [`HoldTracker`] records the press epoch on the first paint
    /// after `Down`; `elapsed` flips once a paint observes the hold exceeding
    /// the threshold — the same
    /// paint also latches a Housekeeping flush when `on_long_press` is wired
    /// (see the [module docs](self#long-press-firing-semantics)). `progress`
    /// is paint's latest `0.0..=1.0` hold-progress observation, delivered to
    /// `on_hold_progress` on the next pointer event or the Housekeeping-triggered
    /// fire, whichever arrives first (see the [module
    /// docs](self#hold-progress-observation)).
    Pressed {
        down_pos: Point,
        elapsed: bool,
        progress: f64,
    },
    /// The press moved past the slop — became a drag; neither recogniser fires.
    /// Reached when no drag recognizer is wired, or when the vertical one
    /// stood down for an opted-in scroll surface below (see the [module
    /// docs](self#drag-recognition)); no drag starts for the rest of the press.
    Dragged,
    /// The press moved past the tap slop (tap, long-press and hold are
    /// disarmed) and a drag recognizer is wired, but none has crossed its own
    /// slop yet. `down_pos` is where every drag slop is measured from.
    DragArmed { down_pos: Point },
    /// A drag recognizer won the press; `last_pos` is the position the next
    /// update's delta is measured from.
    Dragging { axis: DragAxis, last_pos: Point },
    /// A long-press already fired for this press — via the threshold-time
    /// Housekeeping broadcast (the common case; see the [module
    /// docs](self#long-press-firing-semantics)) or a post-threshold `Move`/`Up`
    /// arrival that won the race instead; we hold capture until `Up`/`Cancel`
    /// but fire nothing further.
    Fired,
    /// A tap was released while `on_double_tap` is wired, and its `on_tap` is
    /// held for the double-tap window. No press is in flight. `first_up_at` is
    /// the raw paint clock dating the release (the last paint before the
    /// `Up`), `at` the release position the next press is measured against.
    /// Paint ends the window once it lapses, owing the held `on_tap`; a press
    /// inside the window and the slop becomes the second tap, any other ends
    /// the window (see the [module docs](self#double-tap)).
    DoubleTapPending { first_up_at: FrameTime, at: Point },
}

/// The state of a fired long-press: tracked from the fire to its `Up` or
/// `Cancel`, with the scroll veto it raised and the cancel it owes.
#[derive(Default)]
struct LongPressTrack {
    /// The fired long-press is being tracked: its moves, release and
    /// cancellation are reported and `vetoes` are raised. Set at the fire
    /// when any of the three follow-up callbacks is wired.
    live: bool,
    /// Where the live long-press fired, the origin of
    /// [`LongPressMoveDetails::offset_from_origin`].
    origin: Point,
    /// A `Cancel` ended a live long-press, whose `on_long_press_cancel` is
    /// owed to the next state-bearing pass.
    owed_cancel: bool,
    /// The enclosing scroll surfaces' veto cells, captured on the `Down`.
    vetoes: Vec<Rc<Cell<bool>>>,
    /// This detector raised `vetoes` and has not lowered them yet; only then
    /// does ending the press write the cells.
    raised: bool,
}

/// The scroll surfaces one press's drag holds off: what a
/// [`GestureDetector`](crate::GestureDetector)'s vertical or horizontal drag
/// uses, and what a widget with drag handling of its own (a slider) uses to
/// keep a drag it has started from a scroll surface that scrolls across it.
///
/// Keep one in the retained widget and call:
///
/// - [`press`](Self::press) while handling the primary `Down` that may start
///   the drag;
/// - [`drag_to`](Self::drag_to) on each `Move` of that press;
/// - [`end`](Self::end) on `Up`, on `Cancel`, from the view's `teardown`, and
///   wherever else the widget gives the press up (disabled mid-drag).
///
/// Nothing is held until the drag has travelled past
/// [`TOUCH_SLOP`](frust_core::TOUCH_SLOP) along its axis, so a surface whose
/// own slop the finger crosses first still takes the press. Once held, the
/// surfaces across the drag's axis stay out until [`end`](Self::end); surfaces
/// along it are never held.
#[derive(Default)]
pub struct DragHoldTrack {
    /// Where the press landed, in the widget's coordinates.
    origin: Point,
    /// Each enclosing surface's drag hold and scroll axis, captured on the
    /// `Down`.
    surfaces: Vec<(DragHold, ScrollAxis)>,
    /// The scroll axis whose captured holds this track has raised, once each,
    /// and not lowered yet; `None` while it has raised none, and then ending
    /// the press lowers none. Only [`DragHoldTrack::raise`] sets it.
    raised: Option<ScrollAxis>,
}

impl DragHoldTrack {
    /// Start tracking a press at `at`: take the holds of the scroll surfaces
    /// forwarding this `Down`, lowering anything an earlier press left raised.
    ///
    /// Call it while handling the `Down` itself; in any other pass there is no
    /// surface to take.
    pub fn press(&mut self, at: Point) {
        self.capture();
        self.origin = at;
    }

    /// The press's drag, running along `axis`, is now at `to` (in the
    /// coordinates [`press`](Self::press) was given): once it has travelled
    /// past the touch slop along `axis`, hold off the captured surfaces that
    /// scroll across it. Later calls change nothing.
    pub fn drag_to(&mut self, to: Point, axis: ScrollAxis) {
        let travel = to - self.origin;
        let (along, across) = match axis {
            ScrollAxis::Vertical => (travel.y, ScrollAxis::Horizontal),
            ScrollAxis::Horizontal => (travel.x, ScrollAxis::Vertical),
        };
        if along.abs() > TOUCH_SLOP {
            self.raise(across);
        }
    }

    /// The press is over: lower what this track raised, and drop the captured
    /// holds. Safe to call when nothing was pressed or raised.
    pub fn end(&mut self) {
        self.held().for_each(DragHold::lower);
        *self = Self::default();
    }

    /// The `Down` half of [`Self::press`], for a recognizer that decides for
    /// itself when its drag has started and then calls [`Self::raise`].
    fn capture(&mut self) {
        self.end();
        self.surfaces = ambient_drag_holds_by_axis();
    }

    /// Hold off the captured surfaces that scroll along `axis`. A no-op while
    /// a raise is outstanding, so every hold owes exactly one lowering.
    fn raise(&mut self, axis: ScrollAxis) {
        if self.raised.is_none() {
            self.raised = Some(axis);
            self.held().for_each(DragHold::raise);
        }
    }

    /// The captured holds this track has raised.
    fn held(&self) -> impl Iterator<Item = &DragHold> {
        self.surfaces
            .iter()
            .filter(|(_, axis)| self.raised == Some(*axis))
            .map(|(hold, _)| hold)
    }
}

/// The retained widget for a [`GestureDetectorView`].
pub struct GestureDetectorWidget {
    child: ChildPod,
    state: Recognizer,
    on_tap: Option<ErasedCallback>,
    on_long_press: Option<ErasedCallback>,
    on_long_press_move_update: Option<ErasedArgCallback<LongPressMoveDetails>>,
    on_long_press_end: Option<ErasedArgCallback<LongPressEndDetails>>,
    on_long_press_cancel: Option<ErasedCallback>,
    /// The fired long-press being tracked, and what it owes.
    long_press: LongPressTrack,
    /// The scroll surfaces a recognised drag holds off.
    drag_hold: DragHoldTrack,
    /// The detector's origin in window space, recorded at paint, the base of
    /// the `global_position` of the long-press follow-up details.
    window_origin: Point,
    /// The latest position of the primary press, so a fire with no pointer
    /// position (the Housekeeping pass) still has an origin.
    press_last_pos: Point,
    on_tap_down: Option<ErasedArgCallback<TapDownDetails>>,
    on_tap_up: Option<ErasedArgCallback<TapUpDetails>>,
    on_tap_cancel: Option<ErasedCallback>,
    on_secondary_tap: Option<ErasedArgCallback<SecondaryTapDetails>>,
    /// Where a secondary press began inside the bounds, with the root's
    /// pointer-press sequence at its `Down`, awaiting that press's release.
    secondary_down: Option<(Point, u64)>,
    /// A press `on_tap_down` was delivered for, with no `on_tap_up` or
    /// `on_tap_cancel` yet.
    press_active: bool,
    /// Where the active press began, for the tap-cancel slop check.
    press_origin: Point,
    /// The contact's details at the arming `Down`, for a drag start reported
    /// there ([`DragStartBehavior::Down`]).
    down_pointer: PointerDetails,
    /// A `Cancel` ended an active press, whose `on_tap_cancel` is owed to the
    /// next state-bearing pass (see the [module docs](self)).
    owed_tap_cancel: bool,
    /// The contact whose `Down` armed the press in flight
    /// ([`EventCtx::pointer_id`]); `None` with no press in flight. Any other
    /// contact reaching the detector while that press is pending cancels it
    /// (see the [module docs](self#several-contacts)).
    primary: Option<PointerId>,
    on_double_tap: Option<ErasedArgCallback<DoubleTapDetails>>,
    /// The double-tap window ended without a second tap (a paint observed it
    /// lapse, or a `Cancel` arrived), and the held `on_tap` is owed to the next
    /// state-bearing pass (see the [module docs](self#double-tap)).
    owed_single_tap: bool,
    /// The press in flight landed inside an open double-tap window: resolving
    /// as a tap, it fires `on_double_tap` instead of `on_tap`. Cleared when the
    /// press ends or leaves the bounds.
    second_tap: bool,
    on_hold_progress: Option<ErasedArgCallback<f64>>,
    /// The press timer, firing at the resolved hold threshold —
    /// [`GestureDetectorView::hold_threshold_ms`] if set, else
    /// [`LONG_PRESS_MS`]. Shared by the long-press timer and the hold-progress
    /// computation; reset on every arming `Down`.
    hold: HoldTracker,
    vertical_drag: ErasedDragCallbacks,
    horizontal_drag: ErasedDragCallbacks,
    pan: ErasedDragCallbacks,
    /// The release-velocity estimators, x and y, cleared on every arming
    /// `Down` and fed on every `Move` while a drag recognizer is wired.
    velocity_x: VelocityTracker,
    velocity_y: VelocityTracker,
    /// The most recent paint's raw clock ([`PaintCtx::input_time`]), stashed
    /// on every paint: the event-pass timestamp for the velocity samples and
    /// for the double-tap window (the event pass carries no clock).
    last_input_time: FrameTime,
    /// A started drag a `Cancel` ended, whose `cancel` callback is owed to the
    /// next state-bearing pass (see the [module docs](self#drag-recognition)).
    owed_cancel: Option<DragAxis>,
    /// Where a started drag reports its start (see
    /// [`GestureDetectorView::drag_start_behavior`]).
    drag_start_behavior: DragStartBehavior,
    /// What a scroll surface below reported about this press at its `Down`,
    /// read through the ambient claim cell (see the [module
    /// docs](self#drag-recognition)); unregistered unless the detector
    /// listens ([`Self::forward_down_scroll`]) and a surface reported.
    /// Replaced on every primary `Down`.
    scroll_claim: InnerScrollState,
    /// The claim cell `scroll_claim` was read from, kept for the press: a
    /// flagged scroll surface marks `took_drag` in it when its takeover runs,
    /// after the `Down`-time report. Replaced on every primary `Down`.
    scroll_claim_cell: Option<Rc<Cell<InnerScrollState>>>,
    /// The drag-claim cell this detector hosted around the press's `Down`
    /// forward, holding the axes claimed below it (see the [module
    /// docs](self#drag-recognition)); `None` unless a drag is wired.
    /// Replaced on every primary `Down`.
    drag_claim_cell: Option<Rc<Cell<DragClaim>>>,
    /// [`GestureDetectorView::defer_to_nested_drags`]: the slop decision
    /// stands down for a nested claimant or a scroll that can take the drag.
    defer_to_nested_drags: bool,
    /// [`GestureDetectorView::drag_cursor`].
    drag_cursor: Option<CursorIcon>,
}

impl GestureDetectorWidget {
    /// Whether any drag recognizer takes part in a press.
    fn drags_wired(&self) -> bool {
        self.vertical_drag.is_wired() || self.horizontal_drag.is_wired() || self.pan.is_wired()
    }

    /// The axes the wired drag recognizers take: a pan takes both.
    fn wired_axes(&self) -> DragAxes {
        let mut axes = DragAxes::NONE;
        if self.horizontal_drag.is_wired() {
            axes |= DragAxes::HORIZONTAL;
        }
        if self.vertical_drag.is_wired() {
            axes |= DragAxes::VERTICAL;
        }
        if self.pan.is_wired() {
            axes |= DragAxes::BOTH;
        }
        axes
    }

    fn drag_callbacks(&mut self, axis: DragAxis) -> &mut ErasedDragCallbacks {
        match axis {
            DragAxis::Vertical => &mut self.vertical_drag,
            DragAxis::Horizontal => &mut self.horizontal_drag,
            DragAxis::Pan => &mut self.pan,
        }
    }

    /// The wired recognizer `travel` (from the `Down`) has carried past its
    /// slop first, if any: the largest travel-to-slop ratio above `1.0`, ties
    /// going to vertical, then horizontal, then pan.
    fn drag_winner(&self, travel: Vec2) -> Option<DragAxis> {
        let mut winner: Option<(DragAxis, f64)> = None;
        for (axis, callbacks) in [
            (DragAxis::Vertical, &self.vertical_drag),
            (DragAxis::Horizontal, &self.horizontal_drag),
            (DragAxis::Pan, &self.pan),
        ] {
            if !callbacks.is_wired() {
                continue;
            }
            let ratio = axis.slop_ratio(travel);
            if ratio > 1.0 && winner.is_none_or(|(_, best)| ratio > best) {
                winner = Some((axis, ratio));
            }
        }
        winner.map(|(axis, _)| axis)
    }

    /// Forward a primary `Down` to the child, returning what a scroll surface
    /// below reported into the ambient scroll claim on the way
    /// ([`Self::forward_down_scroll`]). A detector with any drag wired also
    /// hosts a fresh drag-claim cell around the forward, keeps it for the
    /// press, and then claims what was collected in it plus its own wired
    /// axes from the drag host enclosing it. One with no drag wired hosts
    /// nothing and claims nothing, so claims below it pass straight through
    /// and the ambient cell stays the one the widgets below see.
    ///
    /// The hosted cell tells the widgets below whether a host above defers
    /// to nested drags (`DragClaim::host_defers`): set when this detector
    /// opted in with [`GestureDetectorView::defer_to_nested_drags`], copied
    /// from the ambient cell otherwise, so it survives a detector without
    /// the opt-in.
    fn forward_down(
        &mut self,
        ctx: &mut EventCtx,
        event: &InputEvent,
    ) -> (InnerScrollState, Option<Rc<Cell<InnerScrollState>>>) {
        if !self.drags_wired() {
            self.drag_claim_cell = None;
            return self.forward_down_scroll(ctx, event);
        }
        let cell = Rc::new(Cell::new(DragClaim::for_host(self.defer_to_nested_drags)));
        let scroll = with_drag_claim(&cell, || self.forward_down_scroll(ctx, event));
        self.drag_claim_cell = Some(cell);
        if let Some(cell) = &self.drag_claim_cell {
            // The marks collected below pass on as they are; this
            // detector's own axes are plain ones.
            let collected = cell.get();
            claim_drag_up(collected.axes | self.wired_axes(), collected.exclusive);
        }
        scroll
    }

    /// The scroll-claim half of [`Self::forward_down`]. Only a detector with
    /// a vertical drag wired, or a pan wired under
    /// [`GestureDetectorView::defer_to_nested_drags`], listens: it reads the
    /// cell of an enclosing scroll surface when one is forwarding this `Down`
    /// (that surface reads the same report back afterwards, so nested-scroll
    /// arbitration is untouched), and otherwise provides a cell of its own
    /// around the forward, the way an outer scroll surface does for an inner
    /// one.
    fn forward_down_scroll(
        &mut self,
        ctx: &mut EventCtx,
        event: &InputEvent,
    ) -> (InnerScrollState, Option<Rc<Cell<InnerScrollState>>>) {
        let listens =
            self.vertical_drag.is_wired() || (self.defer_to_nested_drags && self.pan.is_wired());
        if !listens {
            self.child.event_child(ctx, event);
            return (InnerScrollState::default(), None);
        }
        if let Some(host) = ambient_scroll_claim() {
            self.child.event_child(ctx, event);
            return (host.get(), Some(host));
        }
        let claim = Rc::new(Cell::new(InnerScrollState::default()));
        with_scroll_claim(&claim, || self.child.event_child(ctx, event));
        (claim.get(), Some(claim))
    }

    /// Whether the vertical recognizer must not start on a drag of `dy` finger
    /// px: a scroll surface below opted into yielding at its edge, registered
    /// on this press's `Down`, and will take a drag in this direction itself.
    /// A surface without the opt-in never makes the detector stand down. Once
    /// such a surface has taken the drag over (`took_drag`, written into the
    /// press's claim cell at its takeover) the detector stays out for the
    /// rest of the press, whatever direction the finger turns.
    fn vertical_defers_to_scroll(&self, dy: f64) -> bool {
        let claim = self.scroll_claim;
        if claim.registered && claim.yields_at_edge && claim.defers(dy) {
            return true;
        }
        self.scroll_claim_cell
            .as_ref()
            .is_some_and(|cell| cell.get().took_drag)
    }

    /// Whether `winner` must not start on a drag of `travel` (from the
    /// `Down`) under [`GestureDetectorView::defer_to_nested_drags`]: a widget
    /// below claimed one of its axes on this press, or a scroll surface below
    /// can take the drag's vertical direction, flagged or not. The vertical
    /// recognizer and a pan read the scroll (a pan by the sign of its vertical
    /// travel, and not at all with none); the horizontal one never does.
    fn defers_to_nested_drag(&self, winner: DragAxis, travel: Vec2) -> bool {
        if !self.defer_to_nested_drags {
            return false;
        }
        let claimed = self
            .drag_claim_cell
            .as_ref()
            .map_or(DragAxes::NONE, |cell| cell.get().axes);
        if winner.contested_by(claimed) {
            return true;
        }
        match winner {
            DragAxis::Vertical => self.scroll_claim.defers(travel.y),
            DragAxis::Pan => travel.y != 0.0 && self.scroll_claim.defers(travel.y),
            DragAxis::Horizontal => false,
        }
    }

    /// Whether the press is one whose `Move`s feed the velocity trackers.
    fn tracks_velocity(&self) -> bool {
        self.drags_wired()
            && matches!(
                self.state,
                Recognizer::Pressed { .. }
                    | Recognizer::DragArmed { .. }
                    | Recognizer::Dragging { .. }
            )
    }

    /// Record `position` in both velocity trackers at the stashed raw clock.
    fn record_velocity(&mut self, position: Point) {
        let t_ms = self.last_input_time.as_secs_f64() * 1000.0;
        self.velocity_x.record(t_ms, position.x);
        self.velocity_y.record(t_ms, position.y);
    }

    /// Whether any of the long-press follow-up callbacks is wired.
    fn long_press_follow_wired(&self) -> bool {
        self.on_long_press_move_update.is_some()
            || self.on_long_press_end.is_some()
            || self.on_long_press_cancel.is_some()
    }

    /// Whether the long-press timer takes part in a press at all.
    fn long_press_wired(&self) -> bool {
        self.on_long_press.is_some() || self.long_press_follow_wired()
    }

    fn set_long_press_veto(&self, raised: bool) {
        for veto in &self.long_press.vetoes {
            veto.set(raised);
        }
    }

    /// The recognizer of `axis` just won the press: hold off the enclosing
    /// scroll surfaces that scroll across it. A pan holds off none.
    fn begin_drag_hold(&mut self, axis: DragAxis) {
        match axis {
            DragAxis::Vertical => self.drag_hold.raise(ScrollAxis::Horizontal),
            DragAxis::Horizontal => self.drag_hold.raise(ScrollAxis::Vertical),
            DragAxis::Pan => {}
        }
    }

    /// The press is over: the long-press lowers the vetoes it raised and the
    /// drag the holds it raised, neither touching the other's cells, and the
    /// captured cells are dropped.
    fn end_press_vetoes(&mut self) {
        self.end_long_press_tracking();
        self.drag_hold.end();
    }

    /// The state-free half of a `Cancel`: record every callback the cancel
    /// owes, stop long-press tracking, and return the recognizer to `Idle`.
    /// Returns whether any debt was newly recorded. Idempotent: a second call
    /// finds nothing live and records nothing.
    fn settle_cancel(&mut self) -> bool {
        let mut owed = false;
        if let Recognizer::Dragging { axis, .. } = self.state
            && self.drag_callbacks(axis).cancel.is_some()
        {
            self.owed_cancel = Some(axis);
            owed = true;
        }
        if self.long_press.live && self.on_long_press_cancel.is_some() {
            self.long_press.owed_cancel = true;
            owed = true;
        }
        self.end_press_vetoes();
        if std::mem::take(&mut self.press_active) {
            self.owed_tap_cancel = true;
            owed = true;
        }
        // A `Cancel` with a double-tap window open ends the window: the held
        // `on_tap` is owed like the `on_tap_cancel` above.
        if matches!(self.state, Recognizer::DoubleTapPending { .. }) {
            self.owed_single_tap = true;
            owed = true;
        }
        self.second_tap = false;
        self.state = Recognizer::Idle;
        self.primary = None;
        owed
    }

    /// Clear every owed flag and move the callbacks that pay them out of the
    /// widget, in flush order: held tap, drag cancel, tap cancel, long-press
    /// cancel. Used by teardown, which hands them to a final callback.
    fn take_owed_callbacks(&mut self) -> Vec<ErasedCallback> {
        let mut owed = Vec::new();
        if std::mem::take(&mut self.owed_single_tap)
            && let Some(cb) = self.on_tap.take()
        {
            owed.push(cb);
        }
        if let Some(axis) = self.owed_cancel.take()
            && let Some(cb) = self.drag_callbacks(axis).cancel.take()
        {
            owed.push(cb);
        }
        if std::mem::take(&mut self.owed_tap_cancel)
            && let Some(cb) = self.on_tap_cancel.take()
        {
            owed.push(cb);
        }
        if std::mem::take(&mut self.long_press.owed_cancel)
            && let Some(cb) = self.on_long_press_cancel.take()
        {
            owed.push(cb);
        }
        owed
    }

    /// Stop tracking a fired long-press and lower the scroll veto this
    /// detector raised. A press that never fired raised nothing, so it writes
    /// no cell.
    fn end_long_press_tracking(&mut self) {
        self.long_press.live = false;
        if std::mem::take(&mut self.long_press.raised) {
            self.set_long_press_veto(false);
        }
        self.long_press.vetoes.clear();
    }

    /// The long-press just fired at `origin`: start reporting its follow-up
    /// callbacks and veto the enclosing scroll surfaces.
    fn begin_long_press_tracking(&mut self, origin: Point) {
        if self.long_press_follow_wired() {
            self.long_press.live = true;
            self.long_press.origin = origin;
            self.set_long_press_veto(true);
            self.long_press.raised = true;
        }
    }

    /// Run an owed `on_long_press_cancel`. Called only from passes that carry
    /// real application state — never from the `Cancel` arm.
    fn flush_owed_long_press_cancel(&mut self, ctx: &mut EventCtx) {
        if std::mem::take(&mut self.long_press.owed_cancel)
            && let Some(cb) = self.on_long_press_cancel.as_mut()
        {
            cb(ctx);
            ctx.request_redraw();
        }
    }

    /// Whether any press-state callback is wired.
    fn press_wired(&self) -> bool {
        self.on_tap_down.is_some() || self.on_tap_up.is_some() || self.on_tap_cancel.is_some()
    }

    /// End the active press with its `on_tap_cancel`. Only from passes that
    /// carry real application state.
    fn fire_tap_cancel(&mut self, ctx: &mut EventCtx) {
        self.press_active = false;
        if let Some(cb) = self.on_tap_cancel.as_mut() {
            cb(ctx);
            ctx.request_redraw();
        }
    }

    /// Fire the `on_tap` a closed double-tap window held. Only from passes
    /// that carry real application state.
    fn fire_single_tap(&mut self, ctx: &mut EventCtx) {
        if let Some(cb) = self.on_tap.as_mut() {
            cb(ctx);
            ctx.request_redraw();
        }
    }

    /// Run an owed held `on_tap` (see the `owed_single_tap` field). Called only
    /// from passes that carry real application state — never from the
    /// `Cancel` arm. Always the oldest debt: a later press's `Down` pays it
    /// before anything of its own.
    fn flush_owed_single_tap(&mut self, ctx: &mut EventCtx) {
        if std::mem::take(&mut self.owed_single_tap) {
            self.fire_single_tap(ctx);
        }
    }

    /// Run an owed `on_tap_cancel`. Called only from passes that carry real
    /// application state — never from the `Cancel` arm.
    fn flush_owed_tap_cancel(&mut self, ctx: &mut EventCtx) {
        if std::mem::take(&mut self.owed_tap_cancel)
            && let Some(cb) = self.on_tap_cancel.as_mut()
        {
            cb(ctx);
            ctx.request_redraw();
        }
    }

    /// Run an owed drag `cancel` callback. Called only from passes that carry
    /// real application state — never from the `Cancel` arm.
    fn flush_owed_cancel(&mut self, ctx: &mut EventCtx) {
        if let Some(axis) = self.owed_cancel.take()
            && let Some(cb) = self.drag_callbacks(axis).cancel.as_mut()
        {
            cb(ctx);
            ctx.request_redraw();
        }
    }

    /// End the press a non-primary release interrupted: `on_tap_cancel` for an
    /// active press, the drag `cancel` for a started drag, then back to `Idle`.
    /// The release is immediate, not owed, because the `Up` arm carries real
    /// application state. Called only from that arm.
    fn end_press_on_secondary_release(&mut self, ctx: &mut EventCtx) {
        let cancelled_drag = match self.state {
            Recognizer::Dragging { axis, .. } => Some(axis),
            _ => None,
        };
        let cancelled_long_press = std::mem::take(&mut self.long_press.live);
        self.end_press_vetoes();
        self.state = Recognizer::Idle;
        self.primary = None;
        self.second_tap = false;
        if self.press_active {
            self.fire_tap_cancel(ctx);
        }
        if cancelled_long_press && let Some(cb) = self.on_long_press_cancel.as_mut() {
            cb(ctx);
            ctx.request_redraw();
        }
        if let Some(axis) = cancelled_drag
            && let Some(cb) = self.drag_callbacks(axis).cancel.as_mut()
        {
            cb(ctx);
            ctx.request_redraw();
        }
    }

    /// Whether `event` is another contact of the gesture walking past this
    /// detector: the inert carrier the root hands every container above the
    /// widget that opted into the other contacts (an `OutsideDown` overlay
    /// broadcast), dispatched for a contact other than the one whose `Down`
    /// armed the press in flight.
    fn is_other_contact(&self, ctx: &EventCtx, event: &InputEvent) -> bool {
        matches!(
            event,
            InputEvent::Overlay(OverlayEvent {
                kind: OverlayEventKind::OutsideDown,
                ..
            })
        ) && self
            .primary
            .is_some_and(|primary| primary != ctx.pointer_id())
    }

    /// End a pending press because another contact landed (see the [module
    /// docs](self#several-contacts)): `on_tap_cancel` at once for an active
    /// press, and tap, long-press, hold-progress and a second tap disarmed, so
    /// the press's own `Up` fires nothing. A drag recognizer stays armed: the
    /// first contact may still start one. Only from passes that carry real
    /// application state.
    fn cancel_press_for_other_contact(&mut self, ctx: &mut EventCtx) {
        if self.press_active {
            self.fire_tap_cancel(ctx);
        }
        // A fired long-press ends with its cancel (never an end), and the
        // scroll veto lifts.
        if self.long_press.live {
            self.end_long_press_tracking();
            if let Some(cb) = self.on_long_press_cancel.as_mut() {
                cb(ctx);
                ctx.request_redraw();
            }
        }
        if let Recognizer::Pressed { down_pos, .. } = self.state {
            self.state = if self.drags_wired() {
                Recognizer::DragArmed { down_pos }
            } else {
                Recognizer::Dragged
            };
            self.second_tap = false;
            self.hold.cancel();
            // The hold ends short of the threshold: a final `0.0`, as for a
            // drag past the slop.
            if let Some(cb) = self.on_hold_progress.as_mut() {
                cb(ctx, 0.0);
                ctx.request_redraw();
            }
        }
    }
}

impl<State: 'static> View<State> for GestureDetectorView<State> {
    type Element = GestureDetectorWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> GestureDetectorWidget {
        GestureDetectorWidget {
            child: crate::authoring::build_child(&self.child, ctx),
            state: Recognizer::Idle,
            on_tap: self.on_tap.as_ref().map(erase_callback),
            on_tap_down: self.on_tap_down.as_ref().map(erase_callback_arg),
            on_tap_up: self.on_tap_up.as_ref().map(erase_callback_arg),
            on_tap_cancel: self.on_tap_cancel.as_ref().map(erase_callback),
            on_secondary_tap: self.on_secondary_tap.as_ref().map(erase_callback_arg),
            secondary_down: None,
            press_active: false,
            press_origin: Point::ZERO,
            down_pointer: PointerDetails::new(PointerTool::Mouse),
            owed_tap_cancel: false,
            primary: None,
            on_double_tap: self.on_double_tap.as_ref().map(erase_callback_arg),
            owed_single_tap: false,
            second_tap: false,
            on_long_press: self.on_long_press.as_ref().map(erase_callback),
            on_long_press_move_update: self
                .on_long_press_move_update
                .as_ref()
                .map(erase_callback_arg),
            on_long_press_end: self.on_long_press_end.as_ref().map(erase_callback_arg),
            on_long_press_cancel: self.on_long_press_cancel.as_ref().map(erase_callback),
            long_press: LongPressTrack::default(),
            drag_hold: DragHoldTrack::default(),
            window_origin: Point::ZERO,
            press_last_pos: Point::ZERO,
            on_hold_progress: self.on_hold_progress.as_ref().map(erase_callback_arg),
            // `.max(1)` guards against a 0ms override: `f64::clamp` passes
            // NaN through unchanged, so an unguarded `0.0 / 0.0` divisor in
            // paint's progress computation would poison every subsequent
            // observation. See `hold_threshold_ms`'s doc comment.
            hold: HoldTracker::new(
                self.hold_threshold_ms
                    .map(|ms| ms.max(1) as f64)
                    .unwrap_or(LONG_PRESS_MS),
            ),
            vertical_drag: self.vertical_drag.erase(),
            horizontal_drag: self.horizontal_drag.erase(),
            pan: self.pan.erase(),
            velocity_x: VelocityTracker::new(),
            velocity_y: VelocityTracker::new(),
            last_input_time: FrameTime::ZERO,
            owed_cancel: None,
            drag_start_behavior: self.drag_start_behavior,
            scroll_claim: InnerScrollState::default(),
            scroll_claim_cell: None,
            drag_claim_cell: None,
            defer_to_nested_drags: self.defer_to_nested_drags,
            drag_cursor: self.drag_cursor,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GestureDetectorWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.on_tap = self.on_tap.as_ref().map(erase_callback);
        element.on_long_press = self.on_long_press.as_ref().map(erase_callback);
        element.on_long_press_move_update = self
            .on_long_press_move_update
            .as_ref()
            .map(erase_callback_arg);
        element.on_long_press_end = self.on_long_press_end.as_ref().map(erase_callback_arg);
        element.on_long_press_cancel = self.on_long_press_cancel.as_ref().map(erase_callback);
        element.on_tap_down = self.on_tap_down.as_ref().map(erase_callback_arg);
        element.on_tap_up = self.on_tap_up.as_ref().map(erase_callback_arg);
        element.on_tap_cancel = self.on_tap_cancel.as_ref().map(erase_callback);
        element.on_secondary_tap = self.on_secondary_tap.as_ref().map(erase_callback_arg);
        if element.on_secondary_tap.is_none() {
            element.secondary_down = None;
        }
        element.on_double_tap = self.on_double_tap.as_ref().map(erase_callback_arg);
        element.on_hold_progress = self.on_hold_progress.as_ref().map(erase_callback_arg);
        // Same NaN guard as `build` above — see `hold_threshold_ms`'s doc comment.
        element.hold.set_threshold_ms(
            self.hold_threshold_ms
                .map(|ms| ms.max(1) as f64)
                .unwrap_or(LONG_PRESS_MS),
        );
        element.vertical_drag = self.vertical_drag.erase();
        element.horizontal_drag = self.horizontal_drag.erase();
        element.pan = self.pan.erase();
        element.drag_start_behavior = self.drag_start_behavior;
        element.defer_to_nested_drags = self.defer_to_nested_drags;
        element.drag_cursor = self.drag_cursor;
        crate::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut GestureDetectorWidget, ctx: &mut BuildCtx<'_>) {
        // Removal delivers what a `Cancel` at this moment would have. No
        // application state is in scope here, so the owed callbacks ride one
        // final callback that runs against the enclosing state after the diff.
        // `settle_cancel` also lowers the scroll vetoes, and is idempotent
        // after a `Cancel` the child pod already synthesized.
        element.settle_cancel();
        let mut owed = element.take_owed_callbacks();
        if !owed.is_empty() {
            ctx.defer_final::<State>(move |e| {
                for cb in &mut owed {
                    cb(e);
                }
                e.request_redraw();
            });
        }
        crate::authoring::teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for GestureDetectorWidget {
    fn baseline(&self) -> Option<f64> {
        self.child.baseline_in_parent()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        bc.constrain(size)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.window_origin = ctx.origin();
        // Measure the long-press/hold-progress across paints (the only pass
        // with a clock). Record the press epoch on the first paint, mark
        // `elapsed` once the hold exceeds the threshold, refresh the
        // `0.0..=1.0` progress observation every paint, and — while the timer
        // is still pending — request another frame so the dirty-driven desktop
        // shell keeps painting with no input (mobile keeps the FrameGate alive
        // via pointer capture).
        //
        // Only run the timer when an `on_long_press`/`on_hold_progress` handler
        // is wired: a tap-only detector has no long-press to mark and no
        // progress to observe, so it neither flips `elapsed` (which would
        // otherwise swallow the release, since a held press resolves as a
        // would-be long-press that fires nothing) nor request_frame's
        // pointlessly during the hold — a small battery win.
        if (self.long_press_wired() || self.on_hold_progress.is_some())
            && let Recognizer::Pressed {
                elapsed, progress, ..
            } = &mut self.state
        {
            let now = ctx.input_time();
            *progress = self.hold.progress(now);
            if !*elapsed {
                if self.hold.fired(now) {
                    *elapsed = true;
                    // Threshold-time firing (see the module docs' "Long-press
                    // firing semantics"): paint can't call `on_long_press`
                    // itself (no `EventCtx` here), so latch the same
                    // deferred-callback flush `nav::navigator` uses for a
                    // queued pop-result, and request one more frame so a
                    // dirty-driven desktop shell actually reaches the
                    // `RenderRoot::rebuild` that drains it — every shell runs
                    // rebuild (with a real `EventCtx`-bearing `Housekeeping`
                    // dispatch) before its own paint, so the very next frame
                    // fires this at the threshold, in wall time, with no
                    // pointer event required. Gated on `on_long_press` being
                    // wired: an `on_hold_progress`-only detector has its
                    // delivery deferred to the next pointer event instead.
                    if self.long_press_wired() {
                        frust_core::mark_pending_result_flush();
                        ctx.request_frame();
                    }
                } else {
                    ctx.request_frame();
                }
            }
        }
        // Stash the raw clock on every paint: the event pass has none, and it
        // dates the drag velocity samples and the double-tap window. The
        // animation-scaled `frame_time` would stretch both under a time scale.
        let now = ctx.input_time();
        self.last_input_time = now;
        // The double-tap window, on the same raw clock. While it is open, ask
        // for a frame on every paint whatever else is wired, so the clock keeps
        // advancing on a dirty-driven shell with no input. The paint that sees
        // it lapse cannot fire the held `on_tap` (no `EventCtx` here): it owes
        // it, latches the deferred-callback flush the long-press uses, and
        // requests one more frame so the next rebuild's `Housekeeping`
        // broadcast pays it.
        if let Recognizer::DoubleTapPending { first_up_at, .. } = self.state {
            if elapsed_ms(now, first_up_at) > DOUBLE_TAP_MS {
                self.state = Recognizer::Idle;
                self.owed_single_tap = true;
                frust_core::mark_pending_result_flush();
            }
            ctx.request_frame();
        }
        self.child.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if let InputEvent::Pointer(p) = event {
            let modifiers = ctx.modifiers();
            let pointer = ctx.pointer_details();
            // A `Cancel` that ended a started drag owes its `cancel` callback;
            // any other pointer phase carries real state, so pay it first.
            if p.phase != PointerPhase::Cancel {
                self.flush_owed_single_tap(ctx);
                self.flush_owed_cancel(ctx);
                self.flush_owed_tap_cancel(ctx);
                self.flush_owed_long_press_cancel(ctx);
            }
            match p.phase {
                PointerPhase::Down => {
                    // Only a primary press arms a recognizer. A secondary press
                    // is a context gesture — it starts neither a tap nor a
                    // long-press and opens no capture — but it still reaches the
                    // child, whose own context handling (if any) owns it.
                    if !presses(p) {
                        if p.button == frust_core::PointerButton::Secondary
                            && self.on_secondary_tap.is_some()
                            && !outside(p.position, ctx.size())
                        {
                            self.secondary_down = Some((p.position, ctx.pointer_press_seq()));
                        }
                        return self.child.event_child(ctx, event);
                    }
                    // An open double-tap window: a press inside it and the
                    // slop (measured from the first release, on the last
                    // paint's clock) is the second tap; any other press ends
                    // the window, and the held `on_tap` fires before this
                    // press's own `on_tap_down`.
                    self.second_tap = false;
                    if let Recognizer::DoubleTapPending { first_up_at, at } = self.state {
                        if self.on_double_tap.is_some()
                            && (p.position - at).hypot() <= DOUBLE_TAP_SLOP
                            && elapsed_ms(self.last_input_time, first_up_at) <= DOUBLE_TAP_MS
                        {
                            self.second_tap = true;
                        } else {
                            self.fire_single_tap(ctx);
                        }
                    }
                    // A press that never saw its `Up`/`Cancel` ends before the
                    // next one starts.
                    if self.press_active {
                        self.fire_tap_cancel(ctx);
                    }
                    if self.press_wired() {
                        self.press_active = true;
                        self.press_origin = p.position;
                        if let Some(cb) = self.on_tap_down.as_mut() {
                            cb(
                                ctx,
                                TapDownDetails {
                                    local_position: p.position,
                                    modifiers,
                                    pointer,
                                },
                            );
                            ctx.request_redraw();
                        }
                    }
                    self.down_pointer = pointer;
                    self.state = Recognizer::Pressed {
                        down_pos: p.position,
                        elapsed: false,
                        progress: 0.0,
                    };
                    self.primary = Some(ctx.pointer_id());
                    // A press that never saw its `Up`/`Cancel` stops tracking
                    // before the next one starts; the new press captures the
                    // veto cells and drag holds of the surfaces forwarding
                    // this `Down`.
                    self.end_press_vetoes();
                    if self.long_press_follow_wired() {
                        self.long_press.vetoes = crate::scroll::ambient_scroll_vetoes();
                    }
                    if self.vertical_drag.is_wired() || self.horizontal_drag.is_wired() {
                        self.drag_hold.capture();
                    }
                    self.press_last_pos = p.position;
                    self.hold.cancel();
                    self.velocity_x.clear();
                    self.velocity_y.clear();
                    ctx.capture_pointer();
                    // Prompt a paint so the long-press/progress timer starts promptly.
                    ctx.request_redraw();
                    (self.scroll_claim, self.scroll_claim_cell) = self.forward_down(ctx, event);
                    return EventResult::Handled;
                }
                PointerPhase::Move => {
                    // Only the primary button's moves belong to a primary press;
                    // a chorded secondary move passes on without cancelling it.
                    if !presses(p) {
                        return self.child.event_child(ctx, event);
                    }
                    self.press_last_pos = p.position;
                    // A fired long-press reports every move, at any distance.
                    if self.long_press.live && matches!(self.state, Recognizer::Fired) {
                        self.child.event_child(ctx, event);
                        // A multi-contact recognizer below rewrites the shared
                        // cell on its own events; the press holds the veto
                        // until its own `Up` or `Cancel`.
                        if self.long_press.raised {
                            self.set_long_press_veto(true);
                        }
                        let origin = self.long_press.origin;
                        let global = self.window_origin + p.position.to_vec2();
                        if let Some(cb) = self.on_long_press_move_update.as_mut() {
                            cb(
                                ctx,
                                LongPressMoveDetails {
                                    local_position: p.position,
                                    global_position: global,
                                    offset_from_origin: p.position - origin,
                                    modifiers,
                                    pointer,
                                },
                            );
                        }
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                    // The press ends the moment the pointer passes the slop or
                    // leaves the bounds; `on_tap` and the other recognizers
                    // below keep their own rules.
                    if self.press_active
                        && (outside(p.position, ctx.size())
                            || (p.position - self.press_origin).hypot() > TOUCH_SLOP)
                    {
                        self.fire_tap_cancel(ctx);
                    }
                    // A second tap that leaves the bounds is an ordinary press
                    // from here on (past the slop it is no tap at all).
                    if self.second_tap && outside(p.position, ctx.size()) {
                        self.second_tap = false;
                    }
                    // Feed the release-velocity trackers on every `Move` of a
                    // press a drag recognizer takes part in.
                    let tracking = self.tracks_velocity();
                    if tracking {
                        self.record_velocity(p.position);
                    }
                    if let Recognizer::Pressed {
                        down_pos,
                        elapsed,
                        progress,
                        ..
                    } = self.state
                    {
                        if (p.position - down_pos).hypot() > TOUCH_SLOP {
                            // Became a drag — disarms both. A mid-hold progress
                            // observation resets to exactly 0.0 (never a stale
                            // >0 value left behind); this is the Move arm, not
                            // Cancel, so it's allowed to touch state. With a drag
                            // recognizer wired the press stays armed for it (its
                            // own slop is checked below, on this same `Move`).
                            self.state = if tracking {
                                Recognizer::DragArmed { down_pos }
                            } else {
                                Recognizer::Dragged
                            };
                            if let Some(cb) = self.on_hold_progress.as_mut() {
                                cb(ctx, 0.0);
                                ctx.request_redraw();
                            }
                        } else {
                            // Deliver the latest paint-observed progress: paint has
                            // no EventCtx, so this in-slop Move is the deferred-fire
                            // opportunity (mirrors on_long_press's fire-on-move-arrival
                            // below — this also delivers the final 1.0 once `elapsed`).
                            if let Some(cb) = self.on_hold_progress.as_mut() {
                                cb(ctx, progress);
                                ctx.request_redraw();
                            }
                            if elapsed {
                                // Threshold already passed and a pointer event arrived:
                                // fire the long-press now (fire-on-move-arrival). If the
                                // handler was unwired mid-gesture (rebuild between the
                                // marking paint and this Move), fall through to on_tap
                                // so the press still resolves rather than silently dying.
                                self.state = Recognizer::Fired;
                                self.child.event_child(ctx, event);
                                self.begin_long_press_tracking(p.position);
                                if let Some(cb) = self.on_long_press.as_mut() {
                                    cb(ctx);
                                    ctx.request_redraw();
                                } else if !self.long_press_follow_wired()
                                    && let Some(cb) = self.on_tap.as_mut()
                                {
                                    cb(ctx);
                                    ctx.request_redraw();
                                }
                                return EventResult::Handled;
                            }
                        }
                    }
                    match self.state {
                        Recognizer::DragArmed { down_pos } => {
                            let travel = p.position - down_pos;
                            let winner = self.drag_winner(travel);
                            let stands_down = winner.is_some_and(|axis| {
                                (axis == DragAxis::Vertical
                                    && self.vertical_defers_to_scroll(travel.y))
                                    || self.defers_to_nested_drag(axis, travel)
                            });
                            if stands_down {
                                // A scroll surface or a claimant below takes
                                // this drag: the press is theirs, and no
                                // recognizer starts for the rest of it.
                                self.state = Recognizer::Dragged;
                            } else if let Some(axis) = winner {
                                // Under `Start` the start point is where the slop
                                // was crossed and the first update measures from
                                // here, so the slop travel is never replayed.
                                // Under `Down` the start is the `Down` and this
                                // same `Move` replays the travel from it in one
                                // update. The velocity trackers already hold this
                                // `Move` (recorded above), so the replay adds no
                                // sample. Later updates measure from here either way.
                                self.state = Recognizer::Dragging {
                                    axis,
                                    last_pos: p.position,
                                };
                                self.child.event_child(ctx, event);
                                self.begin_drag_hold(axis);
                                let from_down = self.drag_start_behavior == DragStartBehavior::Down;
                                let start_pointer = if from_down {
                                    self.down_pointer
                                } else {
                                    pointer
                                };
                                let callbacks = self.drag_callbacks(axis);
                                if let Some(cb) = callbacks.start.as_mut() {
                                    cb(
                                        ctx,
                                        DragStartDetails {
                                            position: if from_down { down_pos } else { p.position },
                                            modifiers,
                                            pointer: start_pointer,
                                        },
                                    );
                                }
                                if from_down && let Some(cb) = callbacks.update.as_mut() {
                                    let (delta, primary_delta) =
                                        axis.project(p.position - down_pos);
                                    cb(
                                        ctx,
                                        DragUpdateDetails {
                                            position: p.position,
                                            delta,
                                            primary_delta,
                                            modifiers,
                                            pointer,
                                        },
                                    );
                                }
                                if let Some(icon) = self.drag_cursor {
                                    ctx.set_cursor(icon);
                                }
                                ctx.request_redraw();
                                return EventResult::Handled;
                            }
                        }
                        Recognizer::Dragging { axis, last_pos } => {
                            self.state = Recognizer::Dragging {
                                axis,
                                last_pos: p.position,
                            };
                            let (delta, primary_delta) = axis.project(p.position - last_pos);
                            self.child.event_child(ctx, event);
                            if let Some(cb) = self.drag_callbacks(axis).update.as_mut() {
                                cb(
                                    ctx,
                                    DragUpdateDetails {
                                        position: p.position,
                                        delta,
                                        primary_delta,
                                        modifiers,
                                        pointer,
                                    },
                                );
                            }
                            if let Some(icon) = self.drag_cursor {
                                ctx.set_cursor(icon);
                            }
                            ctx.request_redraw();
                            return EventResult::Handled;
                        }
                        _ => {}
                    }
                    if tracking {
                        // Keep painting through the press so the next sample's
                        // stashed raw clock is fresh, even on a dirty-driven
                        // desktop shell.
                        ctx.request_redraw();
                    }
                    self.child.event_child(ctx, event);
                    return EventResult::Handled;
                }
                PointerPhase::Up => {
                    // The primary button's own release ends a primary press. A
                    // chorded secondary release also ends one in progress: the root
                    // drops the pointer capture on any release, so the primary's
                    // `Up` never reaches this detector. An idle detector passes it on.
                    if !presses(p) {
                        let secondary_down = if p.button == frust_core::PointerButton::Secondary {
                            self.secondary_down.take()
                        } else {
                            None
                        };
                        // No press is in flight in an open double-tap window
                        // either, and the window stays open.
                        if matches!(
                            self.state,
                            Recognizer::Idle | Recognizer::DoubleTapPending { .. }
                        ) {
                            // A secondary click: fires whatever the child did
                            // with the events, and never during a primary press.
                            // Only the record of this very press fires: one a
                            // newer `Down` anywhere outdated is dropped.
                            let this_press = ctx.pointer_press_seq();
                            let result = self.child.event_child(ctx, event);
                            if secondary_down.is_some_and(|(_, seq)| seq == this_press)
                                && !outside(p.position, ctx.size())
                                && let Some(cb) = self.on_secondary_tap.as_mut()
                            {
                                let details = SecondaryTapDetails::new(p.position, modifiers);
                                cb(ctx, details.with_pointer(pointer));
                                ctx.request_redraw();
                            }
                            return result;
                        }
                        self.end_press_on_secondary_release(ctx);
                        let result = self.child.event_child(ctx, event);
                        self.child.set_active(false);
                        return result;
                    }
                    // A stray primary `Up` with no press in flight fires nothing
                    // and leaves an open double-tap window open.
                    if matches!(self.state, Recognizer::DoubleTapPending { .. }) {
                        self.child.event_child(ctx, event);
                        self.child.set_active(false);
                        return EventResult::Handled;
                    }
                    // Resolve at most one recogniser: a held-past-threshold press
                    // releases as a long-press, otherwise a within-slop press is
                    // a tap. Never both.
                    let fire_long = matches!(self.state, Recognizer::Pressed { elapsed: true, .. });
                    let fire_tap = matches!(self.state, Recognizer::Pressed { elapsed: false, .. });
                    // A final hold-progress observation, only if the press was
                    // still `Pressed` at Up (a `Fired`/`Dragged` state already
                    // delivered its final call from the Move arm above): 1.0 if
                    // the threshold was reached, else a clean 0.0 (early lift).
                    let final_progress = match self.state {
                        Recognizer::Pressed { elapsed: true, .. } => Some(1.0),
                        Recognizer::Pressed { elapsed: false, .. } => Some(0.0),
                        _ => None,
                    };
                    // A started drag ends here; nothing else fires for it.
                    let drag_end = match self.state {
                        Recognizer::Dragging { axis, .. } => Some(axis),
                        _ => None,
                    };
                    let second_tap = std::mem::take(&mut self.second_tap);
                    let inside = !outside(p.position, ctx.size());
                    let long_end =
                        self.long_press.live || (fire_long && self.long_press_follow_wired());
                    self.end_press_vetoes();
                    self.state = Recognizer::Idle;
                    self.primary = None;
                    self.child.event_child(ctx, event);
                    self.child.set_active(false);
                    if let Some(progress) = final_progress
                        && let Some(cb) = self.on_hold_progress.as_mut()
                    {
                        cb(ctx, progress);
                        ctx.request_redraw();
                    }
                    // A press that resolves as a long-press fires on_long_press
                    // before on_tap_up, so the order is always down, long, up —
                    // the same order as when the Housekeeping pass fires it first.
                    let mut long_pressed = false;
                    if fire_long && self.long_press_wired() {
                        if let Some(cb) = self.on_long_press.as_mut() {
                            cb(ctx);
                            ctx.request_redraw();
                        }
                        long_pressed = true;
                    }
                    if std::mem::take(&mut self.press_active)
                        && let Some(cb) = self.on_tap_up.as_mut()
                    {
                        cb(
                            ctx,
                            TapUpDetails {
                                local_position: p.position,
                                modifiers,
                                pointer,
                            },
                        );
                        ctx.request_redraw();
                    }
                    // A held-past-threshold press prefers on_long_press, but falls
                    // through to on_tap when no long-press handler is wired — a
                    // tap-only detector must still fire the tap on an in-bounds
                    // release (the paint timer never marks `elapsed` for it, but
                    // stay robust to a handler unwired mid-gesture).
                    //
                    // With `on_double_tap` wired, a tap released inside the
                    // bounds is either the second of a double tap (which fires
                    // instead of `on_tap`) or the first of one, whose `on_tap`
                    // is held for the window. A release outside the bounds
                    // cannot start one and taps at once.
                    let taps = !long_pressed && (fire_tap || fire_long);
                    let double_wired = self.on_double_tap.is_some();
                    if taps && inside && double_wired && second_tap {
                        if let Some(cb) = self.on_double_tap.as_mut() {
                            cb(
                                ctx,
                                DoubleTapDetails {
                                    local_position: p.position,
                                    modifiers,
                                    pointer,
                                },
                            );
                            ctx.request_redraw();
                        }
                    } else if taps && inside && double_wired && !second_tap {
                        self.state = Recognizer::DoubleTapPending {
                            first_up_at: self.last_input_time,
                            at: p.position,
                        };
                        // Prompt a paint so the window's frame keepalive starts.
                        ctx.request_redraw();
                    } else if taps && let Some(cb) = self.on_tap.as_mut() {
                        cb(ctx);
                        ctx.request_redraw();
                    }
                    if long_end && let Some(cb) = self.on_long_press_end.as_mut() {
                        cb(
                            ctx,
                            LongPressEndDetails {
                                local_position: p.position,
                                global_position: self.window_origin + p.position.to_vec2(),
                                modifiers,
                                pointer,
                            },
                        );
                        ctx.request_redraw();
                    }
                    if let Some(axis) = drag_end {
                        let velocity =
                            Vec2::new(self.velocity_x.velocity(), self.velocity_y.velocity());
                        let (velocity, primary_velocity) = axis.project(velocity);
                        if let Some(cb) = self.drag_callbacks(axis).end.as_mut() {
                            cb(
                                ctx,
                                DragEndDetails {
                                    velocity,
                                    primary_velocity,
                                    modifiers,
                                    pointer,
                                },
                            );
                        }
                        ctx.request_redraw();
                    }
                    return EventResult::Handled;
                }
                PointerPhase::Cancel => {
                    self.secondary_down = None;
                    // Cancel only clears internal flags — never touches app state
                    // (no callback), per the interaction-semantics contract. A
                    // started drag's `cancel` is owed instead: latch the
                    // deferred-callback flush so the next rebuild's Housekeeping
                    // broadcast (real state in scope) pays it.
                    if self.settle_cancel() {
                        frust_core::mark_pending_result_flush();
                        ctx.request_redraw();
                    }
                    self.child.event_child(ctx, event);
                    self.child.set_active(false);
                    return EventResult::Handled;
                }
            }
        }
        if event.is_broadcast() {
            // An owed drag `cancel` (see the Cancel arm) rides the first
            // broadcast after it: the Housekeeping pass carries real state.
            // A held `on_tap` whose double-tap window lapsed (see paint) or
            // was cancelled rides it too, first: it is always the oldest debt.
            self.flush_owed_single_tap(ctx);
            self.flush_owed_cancel(ctx);
            self.flush_owed_tap_cancel(ctx);
            self.flush_owed_long_press_cancel(ctx);
            // Another contact of the gesture walking past to the widget below
            // that opted into it (a nested pinch or pan/zoom): it cancels a
            // pending press before the long-press check below can fire it.
            if self.is_other_contact(ctx, event) {
                self.cancel_press_for_other_contact(ctx);
            }
            // `InputEvent::Housekeeping` today: the delivery vehicle for a
            // threshold-time long-press latched during an earlier paint (see
            // the module docs' "Long-press firing semantics") — the soonest
            // pass carrying a real `EventCtx` when no pointer event arrived
            // first. Gated on `on_long_press` being wired, mirroring paint's
            // own gate: an `on_hold_progress`-only press never reaches this
            // arm, so it keeps its original fire-on-move/up-arrival delivery
            // untouched.
            if self.long_press_wired()
                && let Recognizer::Pressed {
                    elapsed: true,
                    progress,
                    ..
                } = self.state
            {
                // Whichever of this broadcast or a live pointer event reaches
                // the widget first wins the fire; the other finds `state` no
                // longer `Pressed` and is a no-op (fire-exactly-once).
                self.state = Recognizer::Fired;
                self.begin_long_press_tracking(self.press_last_pos);
                if let Some(cb) = self.on_long_press.as_mut() {
                    cb(ctx);
                    ctx.request_redraw();
                }
                // `on_hold_progress`'s paired final observation (already
                // pinned at 1.0 by `elapsed`) rides along in the same pass,
                // exactly as the Move-arrival path always delivered them
                // together.
                if let Some(cb) = self.on_hold_progress.as_mut() {
                    cb(ctx, progress);
                    ctx.request_redraw();
                }
            }
            // A broadcast is never consumed and always forwarded to the
            // child unconditionally, reporting Ignored regardless of what it
            // returns (`docs/CODE_STANDARDS.md`'s interaction-semantics
            // convention).
            self.child.event_child(ctx, event);
            return EventResult::Ignored;
        }
        // Non-broadcast, non-pointer events (scroll/key/IME) pass straight
        // through to the child, reporting whatever it returns.
        self.child.event_child(ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // Transparent gesture-recognizer wrapper: forward to the single child.
        self.child.semantics_child(ctx);
    }

    /// A detector is a sliver exactly when its child is: the transparent layout
    /// runs through the child pod, so the sliver face is the detector itself
    /// and the pod stays sized for this wrapper's own paint and hit test (the
    /// [`ComponentWidget`](frust_core::ComponentWidget) pattern).
    fn as_sliver(&mut self) -> Option<&mut dyn SliverWidget> {
        if self.child.is_sliver() {
            Some(self)
        } else {
            None
        }
    }

    // Paints nothing of its own: the child is the content, and a press a
    // handler takes is already `Handled`.
    fn hit_test_self(&self) -> bool {
        false
    }

    crate::authoring::visit_children!(child);
}

impl SliverWidget for GestureDetectorWidget {
    /// Pass-through, like [`Widget::layout`]: the child sits at the origin and
    /// receives `sc` unchanged, under the child pod's layout skip. The box
    /// layout does nothing beyond the child layout and origin, so the sliver
    /// layout preserves it exactly; every gesture and event path is untouched.
    fn layout_sliver(&mut self, ctx: &mut LayoutCtx, sc: &SliverConstraints) -> SliverGeometry {
        self.child.set_origin(Point::ZERO);
        // A viewport reaches this only through `ChildPod::layout_sliver_child`,
        // which asks `as_sliver` first, so `None` here means a caller invoked
        // `layout_sliver` on a wrapper whose `as_sliver` answered `None`: a
        // contract breach that fails in debug builds; release builds fall back
        // to an empty sliver.
        self.child
            .layout_sliver_child(ctx, sc)
            .unwrap_or_else(|| {
                debug_assert!(
                    false,
                    "GestureDetectorWidget::layout_sliver called on a wrapper whose as_sliver answered None"
                );
                SliverGeometry::ZERO
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drag_claim::claim_drag;
    use frust_core::RenderRoot;
    use std::any::Any;

    #[derive(Default)]
    struct TapState {
        taps: u32,
        long_presses: u32,
    }

    /// A trivial full-bleed child that ignores events. Generic over `State` so
    /// it's reusable across both `TapState` and `HoldState` test fixtures.
    struct Blank;
    struct BlankWidget;
    impl<State: 'static> View<State> for Blank {
        type Element = BlankWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> BlankWidget {
            BlankWidget
        }
        fn rebuild(
            &self,
            _prev: &Self,
            _element: &mut BlankWidget,
            _ctx: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }
    impl Widget for BlankWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    }

    fn widget(with_tap: bool) -> GestureDetectorWidget {
        let mut view = GestureDetector::<TapState, _>(Blank);
        if with_tap {
            view = view.on_tap(|s: &mut TapState| s.taps += 1);
        }
        let mut counter = 0u64;
        View::<TapState>::build(&view, &mut BuildCtx::new(&mut counter))
    }

    fn ev(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: Point::new(x, y),
            button: frust_core::PointerButton::Primary,
        })
    }

    fn dispatch(w: &mut GestureDetectorWidget, state: &mut TapState, event: &InputEvent) {
        let state_any: &mut dyn Any = state;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(100.0, 100.0));
        w.event(&mut ctx, event);
    }

    #[test]
    fn press_release_within_slop_is_a_tap() {
        let mut w = widget(true);
        let mut state = TapState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 15.0, 12.0));
        assert_eq!(state.taps, 1);
    }

    #[test]
    fn drag_past_slop_disarms_the_tap() {
        let mut w = widget(true);
        let mut state = TapState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        // 30 px down: well past TOUCH_SLOP (18).
        dispatch(&mut w, &mut state, &ev(PointerPhase::Move, 10.0, 40.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 10.0, 40.0));
        assert_eq!(state.taps, 0);
    }

    #[test]
    fn cancel_disarms_the_tap() {
        let mut w = widget(true);
        let mut state = TapState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Cancel, 10.0, 10.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(state.taps, 0);
    }

    #[test]
    fn no_tap_callback_is_a_benign_noop() {
        let mut w = widget(false);
        let mut state = TapState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(state.taps, 0);
    }

    // --- Long-press ------------------------------------------------------------
    //
    // The long-press timer is measured across paints, so these tests drive the
    // real paint path through `RenderRoot` (the only place a `FrameTime` is
    // threaded in) with an advancing injected frame clock, exactly like the
    // scroll/textinput clock tests.

    /// A no-op paint sink for the clock-driven tests.
    struct NullScene;
    impl PaintScene for NullScene {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: peniko::Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
    }

    /// A frame time `ms` milliseconds from an arbitrary origin.
    fn ft(ms: f64) -> FrameTime {
        FrameTime::from_nanos((ms * 1_000_000.0) as u64)
    }

    /// A `RenderRoot` over a `GestureDetector` wired with both callbacks.
    fn root() -> RenderRoot<TapState, GestureDetectorView<TapState>> {
        fn logic(_: &mut TapState) -> GestureDetectorView<TapState> {
            GestureDetector::<TapState, _>(Blank)
                .on_tap(|s: &mut TapState| s.taps += 1)
                .on_long_press(|s: &mut TapState| s.long_presses += 1)
        }
        let mut root = RenderRoot::new();
        let mut state = TapState::default();
        root.rebuild(&mut logic, &mut state);
        root.layout(Size::new(100.0, 100.0));
        root
    }

    #[test]
    fn hold_past_threshold_then_up_fires_long_press_only() {
        let mut root = root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0)); // records press_start = 0
        root.paint(&mut sink, ft(600.0)); // 600ms >= 500ms → elapsed marked
        root.event(&mut state, &ev(PointerPhase::Up, 11.0, 11.0));
        assert_eq!(state.long_presses, 1, "held press releases as a long-press");
        assert_eq!(state.taps, 0, "a long-press must not also fire on_tap");
    }

    /// The same view `root()` builds, standalone — for a test that needs to
    /// call `RenderRoot::rebuild` a second time against the same retained
    /// widget (simulating a real shell's next per-frame rebuild).
    fn long_press_logic(_: &mut TapState) -> GestureDetectorView<TapState> {
        GestureDetector::<TapState, _>(Blank)
            .on_tap(|s: &mut TapState| s.taps += 1)
            .on_long_press(|s: &mut TapState| s.long_presses += 1)
    }

    #[test]
    fn stationary_hold_fires_on_long_press_at_the_threshold_with_no_pointer_event() {
        // The regression this task fixes: before it, a perfectly stationary
        // finger got nothing until `Up` — paint only *marked* `elapsed`, and
        // the callback fired on the next pointer event (`Move`/`Up`). Now
        // paint latches a Housekeeping flush the instant it crosses the
        // threshold, and the very next `RenderRoot::rebuild` (which every
        // shell runs before its own paint) drains it and fires — with zero
        // pointer events anywhere in this test.
        let mut root = root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0)); // records press_start = 0
        let crossing = root.paint(&mut sink, ft(600.0)); // 600ms >= 500ms → elapsed marked, flush latched
        assert!(
            crossing.needs_frame,
            "the threshold-crossing paint requests a follow-up frame so a \
             dirty-driven desktop shell actually reaches the rebuild that fires"
        );
        // Paint alone never fires — there is no `EventCtx` in that pass.
        assert_eq!(state.long_presses, 0, "paint only latches; it never fires");

        // The follow-up frame: every shell runs `rebuild` before `paint`,
        // and `rebuild` is what drains the flush and dispatches the
        // `Housekeeping` broadcast this widget fires from.
        let flags = root.rebuild(&mut long_press_logic, &mut state);
        assert_eq!(
            state.long_presses, 1,
            "a stationary hold fires on_long_press at the threshold, in \
             wall time, with no pointer event"
        );
        assert_eq!(state.taps, 0);

        // End-to-end wake: this consumer mutates only a counter the view never
        // reads, so the re-diff inside `rebuild` sees nothing — the repaint the
        // fire asked for exists only because `RenderRoot::rebuild` propagates
        // the Housekeeping dispatch's `EventOutcome` (see the module docs'
        // "Long-press firing semantics" and `frust-core`'s flush loop).
        assert!(
            flags.needs_paint(),
            "the fire's `request_redraw` folds into the rebuild's flags, which \
             is what the mobile frame gate reads"
        );
        let after = root.paint(&mut sink, ft(620.0));
        assert!(
            after.needs_frame,
            "and surfaces as `needs_frame` for the desktop `Wait` loop — the \
             widget itself stops requesting frames once it has fired"
        );
    }

    #[test]
    fn long_press_fires_on_wall_time_under_slow_motion() {
        // At quarter speed 510 ms of raw time is ~128 ms of animation time: a
        // hold read off the animation clock would still be pending.
        frust_core::anim::with_thread_animation_time_scale(0.25, || {
            let mut root = root();
            let mut state = TapState::default();
            let mut sink = NullScene;
            root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
            root.paint(&mut sink, ft(1000.0));
            root.paint(&mut sink, ft(1490.0));
            root.rebuild(&mut long_press_logic, &mut state);
            assert_eq!(state.long_presses, 0, "490 ms raw is under the threshold");
            root.paint(&mut sink, ft(1510.0));
            root.rebuild(&mut long_press_logic, &mut state);
            assert_eq!(state.long_presses, 1, "500 ms of raw hold fires");
        });
    }

    #[test]
    fn housekeeping_fire_wins_the_race_and_a_later_move_or_up_is_inert() {
        // If the Housekeeping broadcast reaches the widget before any
        // further pointer event does, it fires there — and a `Move`/`Up`
        // arriving afterwards finds `state` already `Fired`, so neither may
        // double-fire (fire-exactly-once, regardless of which delivery path
        // won the race).
        let mut root = root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(600.0)); // elapsed marked, flush latched
        root.rebuild(&mut long_press_logic, &mut state); // Housekeeping fires here
        assert_eq!(state.long_presses, 1);

        root.event(&mut state, &ev(PointerPhase::Move, 11.0, 11.0));
        assert_eq!(
            state.long_presses, 1,
            "a post-fire Move must not double-fire"
        );
        assert_eq!(state.taps, 0);

        root.event(&mut state, &ev(PointerPhase::Up, 11.0, 11.0));
        assert_eq!(state.long_presses, 1, "a post-fire Up must not double-fire");
        assert_eq!(
            state.taps, 0,
            "a post-fire Up must not fall through to on_tap"
        );
    }

    #[test]
    fn drag_before_threshold_then_rebuild_never_fires_via_housekeeping() {
        // A slop-cancel before the threshold must stay disarmed even across
        // a later rebuild — the flush is only latched at the
        // threshold-crossing paint, which a pre-threshold drag never
        // reaches.
        let mut root = root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(100.0)); // short of the 500ms threshold
        root.event(&mut state, &ev(PointerPhase::Move, 10.0, 40.0)); // past slop -> Dragged
        root.event(&mut state, &ev(PointerPhase::Up, 10.0, 40.0));
        root.rebuild(&mut long_press_logic, &mut state);
        assert_eq!(
            state.long_presses, 0,
            "a pre-threshold drag never fires via Housekeeping"
        );
        assert_eq!(state.taps, 0, "a dragged press is not a tap either");
    }

    #[test]
    fn quick_tap_before_threshold_fires_tap_only() {
        let mut root = root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(100.0)); // 100ms < 500ms → not elapsed
        root.event(&mut state, &ev(PointerPhase::Up, 12.0, 12.0));
        assert_eq!(state.taps, 1, "a quick release is a tap");
        assert_eq!(state.long_presses, 0, "under threshold must not long-press");
    }

    #[test]
    fn quick_tap_then_rebuild_never_retroactively_long_presses() {
        // A quick release before the threshold resolves as a tap; a later
        // rebuild (which would dispatch Housekeeping if anything were
        // pending) must not retroactively promote it to a long-press.
        let mut root = root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(100.0)); // short of the threshold
        root.event(&mut state, &ev(PointerPhase::Up, 12.0, 12.0));
        root.rebuild(&mut long_press_logic, &mut state);
        assert_eq!(state.taps, 1, "the tap already resolved on Up");
        assert_eq!(
            state.long_presses, 0,
            "a subsequent rebuild must not retroactively long-press a released tap"
        );
    }

    #[test]
    fn move_after_threshold_fires_long_press_before_release() {
        let mut root = root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(600.0)); // elapsed
        // A tiny jitter (within slop) after the threshold fires immediately.
        root.event(&mut state, &ev(PointerPhase::Move, 12.0, 11.0));
        assert_eq!(state.long_presses, 1, "fires on the post-threshold move");
        // A following Up must not double-fire (long or tap).
        root.event(&mut state, &ev(PointerPhase::Up, 12.0, 11.0));
        assert_eq!(
            state.long_presses, 1,
            "Up after a fired long-press is inert"
        );
        assert_eq!(state.taps, 0);
    }

    #[test]
    fn hold_then_drag_then_up_fires_neither() {
        let mut root = root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(600.0)); // elapsed
        // Drag past the slop wins over the elapsed timer.
        root.event(&mut state, &ev(PointerPhase::Move, 10.0, 40.0));
        root.event(&mut state, &ev(PointerPhase::Up, 10.0, 40.0));
        assert_eq!(state.long_presses, 0, "a drag disarms the long-press");
        assert_eq!(state.taps, 0, "a drag disarms the tap");
    }

    #[test]
    fn cancel_mid_hold_fires_neither_and_leaves_state_untouched() {
        let mut root = root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(600.0)); // elapsed
        root.event(&mut state, &ev(PointerPhase::Cancel, 10.0, 10.0));
        root.event(&mut state, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(state.long_presses, 0, "Cancel fires no long-press");
        assert_eq!(state.taps, 0, "Cancel fires no tap");
    }

    #[test]
    fn paint_requests_frames_while_pressed_and_stops_after_up() {
        let mut root = root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        // The timer is pending: paint asks the shell to keep painting.
        assert!(
            root.paint(&mut sink, ft(0.0)).needs_frame,
            "a pending long-press timer requests continuation frames"
        );
        root.event(&mut state, &ev(PointerPhase::Up, 10.0, 10.0));
        // Released: no timer, no continuation frame.
        assert!(
            !root.paint(&mut sink, ft(16.0)).needs_frame,
            "the timer stops requesting frames after Up"
        );
    }

    #[test]
    fn only_on_tap_still_behaves_as_before() {
        // Regression: a detector with no long-press wired taps exactly as v1.
        let mut w = widget(true);
        let mut state = TapState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 12.0, 12.0));
        assert_eq!(state.taps, 1);
        assert_eq!(state.long_presses, 0);
    }

    // --- Tap-only held press --------------------------------------------------
    //
    // The event-only `only_on_tap_still_behaves_as_before` above never paints, so
    // its clock never crosses the threshold. These drive the real paint path with
    // an advancing clock (like the both-handlers tests above) but wire ONLY
    // `on_tap`, pinning that a tap-only detector never marks `elapsed` — marking
    // it would resolve the press as a would-be long-press with no handler and
    // fire NOTHING, swallowing the release.

    /// A `RenderRoot` over a `GestureDetector` wired with ONLY `on_tap`.
    fn tap_only_root() -> RenderRoot<TapState, GestureDetectorView<TapState>> {
        fn logic(_: &mut TapState) -> GestureDetectorView<TapState> {
            GestureDetector::<TapState, _>(Blank).on_tap(|s: &mut TapState| s.taps += 1)
        }
        let mut root = RenderRoot::new();
        let mut state = TapState::default();
        root.rebuild(&mut logic, &mut state);
        root.layout(Size::new(100.0, 100.0));
        root
    }

    #[test]
    fn tap_only_hold_past_threshold_then_up_still_fires_tap() {
        // (a) hold past the threshold, release in-bounds → on_tap fires.
        let mut root = tap_only_root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0)); // records press_start = 0
        root.paint(&mut sink, ft(600.0)); // 600ms >= 500ms, but no long-press wired
        root.event(&mut state, &ev(PointerPhase::Up, 11.0, 11.0));
        assert_eq!(
            state.taps, 1,
            "a held press with no on_long_press still taps on release"
        );
        assert_eq!(state.long_presses, 0);
    }

    #[test]
    fn tap_only_hold_then_within_slop_move_taps_on_release_not_on_move() {
        // (b) hold past the threshold, a within-slop Move arrives after elapsed →
        // nothing at the Move; on_tap still fires on release.
        let mut root = tap_only_root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(600.0));
        root.event(&mut state, &ev(PointerPhase::Move, 12.0, 11.0));
        assert_eq!(
            state.taps, 0,
            "a tap-only detector fires nothing on the move"
        );
        assert_eq!(state.long_presses, 0);
        root.event(&mut state, &ev(PointerPhase::Up, 12.0, 11.0));
        assert_eq!(state.taps, 1, "the tap fires on the in-bounds release");
        assert_eq!(state.long_presses, 0);
    }

    #[test]
    fn tap_only_press_requests_no_continuation_frames() {
        // The battery win: a tap-only detector runs no long-press timer, so a
        // pending press must not keep the dirty-driven shell painting.
        let mut root = tap_only_root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        assert!(
            !root.paint(&mut sink, ft(0.0)).needs_frame,
            "a tap-only press has no timer, so it requests no continuation frames"
        );
    }

    #[test]
    fn both_handlers_long_press_behavior_unchanged() {
        // (c) with both handlers wired, a held-past-threshold release is still a
        // long-press and never also a tap — the fix must not regress this.
        let mut root = root();
        let mut state = TapState::default();
        let mut sink = NullScene;
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(600.0));
        root.event(&mut state, &ev(PointerPhase::Up, 11.0, 11.0));
        assert_eq!(state.long_presses, 1, "both wired: hold still long-presses");
        assert_eq!(state.taps, 0, "both wired: a long-press never also taps");
    }

    // --- Hold-progress observation ---------------------------------------------
    //
    // `on_hold_progress` rides the same paint-clock timer as `on_long_press`:
    // paint records the latest 0.0..=1.0 observation, and it's delivered on the
    // next pointer event carrying a mutable `EventCtx` — an in-slop `Move` (the
    // same fire-on-move-arrival opportunity `on_long_press` uses) or `Up`.

    #[derive(Default)]
    struct HoldState {
        taps: u32,
        long_presses: u32,
        progress: Vec<f64>,
    }

    fn hold_ev(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: Point::new(x, y),
            button: frust_core::PointerButton::Primary,
        })
    }

    /// A `RenderRoot` over a `GestureDetector` wired with all three callbacks,
    /// at the default [`LONG_PRESS_MS`] threshold.
    fn progress_root() -> RenderRoot<HoldState, GestureDetectorView<HoldState>> {
        fn logic(_: &mut HoldState) -> GestureDetectorView<HoldState> {
            GestureDetector::<HoldState, _>(Blank)
                .on_tap(|s: &mut HoldState| s.taps += 1)
                .on_long_press(|s: &mut HoldState| s.long_presses += 1)
                .on_hold_progress(|s: &mut HoldState, p| s.progress.push(p))
        }
        let mut root = RenderRoot::new();
        let mut state = HoldState::default();
        root.rebuild(&mut logic, &mut state);
        root.layout(Size::new(100.0, 100.0));
        root
    }

    /// Like [`progress_root`], but with an overridden `hold_threshold_ms`.
    fn progress_root_with_threshold(
        ms: u64,
    ) -> RenderRoot<HoldState, GestureDetectorView<HoldState>> {
        fn logic(state: &mut HoldState, ms: u64) -> GestureDetectorView<HoldState> {
            let _ = state;
            GestureDetector::<HoldState, _>(Blank)
                .on_long_press(|s: &mut HoldState| s.long_presses += 1)
                .on_hold_progress(|s: &mut HoldState, p| s.progress.push(p))
                .hold_threshold_ms(ms)
        }
        let mut root = RenderRoot::new();
        let mut state = HoldState::default();
        root.rebuild(&mut |s: &mut HoldState| logic(s, ms), &mut state);
        root.layout(Size::new(100.0, 100.0));
        root
    }

    #[test]
    fn hold_progress_increases_monotonically_and_long_press_still_fires() {
        // Criterion 1: progress observations increase monotonically 0->1;
        // on_long_press still fires per its existing contract.
        let mut root = progress_root();
        let mut state = HoldState::default();
        let mut sink = NullScene;
        root.event(&mut state, &hold_ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.event(&mut state, &hold_ev(PointerPhase::Move, 10.0, 10.0)); // in-slop jitter
        root.paint(&mut sink, ft(150.0));
        root.event(&mut state, &hold_ev(PointerPhase::Move, 11.0, 10.0));
        root.paint(&mut sink, ft(300.0));
        root.event(&mut state, &hold_ev(PointerPhase::Move, 10.0, 11.0));
        root.paint(&mut sink, ft(500.0)); // elapsed marked (500ms threshold)
        root.event(&mut state, &hold_ev(PointerPhase::Move, 11.0, 11.0)); // fires long-press

        assert_eq!(
            state.progress,
            vec![0.0, 0.3, 0.6, 1.0],
            "progress observations increase monotonically 0..1"
        );
        assert_eq!(state.long_presses, 1, "threshold reached: long-press fires");
        assert_eq!(state.taps, 0);

        // A following Up must not double-fire anything.
        root.event(&mut state, &hold_ev(PointerPhase::Up, 11.0, 11.0));
        assert_eq!(state.long_presses, 1);
        assert_eq!(
            state.progress.len(),
            4,
            "Up after a fired long-press adds no observation"
        );
    }

    /// The same view [`progress_root`] builds, standalone — for a test that
    /// needs to call `RenderRoot::rebuild` a second time against the same
    /// retained widget (simulating a real shell's next per-frame rebuild).
    fn progress_logic(_: &mut HoldState) -> GestureDetectorView<HoldState> {
        GestureDetector::<HoldState, _>(Blank)
            .on_tap(|s: &mut HoldState| s.taps += 1)
            .on_long_press(|s: &mut HoldState| s.long_presses += 1)
            .on_hold_progress(|s: &mut HoldState, p| s.progress.push(p))
    }

    #[test]
    fn housekeeping_fire_delivers_the_paired_final_progress_and_a_later_drag_is_inert() {
        // A perfectly stationary hold with both `on_long_press` and
        // `on_hold_progress` wired: the Housekeeping-triggered fire delivers
        // both in the same pass (matching the paired delivery the
        // Move-arrival path has always given), and — since `state` is
        // `Fired`, not `Pressed`, afterwards — a subsequent Move past the
        // slop must not be mistaken for the Pressed→Dragged transition
        // (which would otherwise re-deliver a spurious final `0.0`); it just
        // forwards to the child, e.g. so an underlying scrollable can keep
        // tracking the drag.
        let mut root = progress_root();
        let mut state = HoldState::default();
        let mut sink = NullScene;
        root.event(&mut state, &hold_ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(500.0)); // elapsed marked, flush latched
        root.rebuild(&mut progress_logic, &mut state); // Housekeeping fires here
        assert_eq!(state.long_presses, 1);
        assert_eq!(
            state.progress,
            vec![1.0],
            "the paired final progress observation rides the same fire"
        );

        root.event(&mut state, &hold_ev(PointerPhase::Move, 10.0, 40.0)); // past TOUCH_SLOP
        assert_eq!(state.long_presses, 1, "no double-fire on a post-fire drag");
        assert_eq!(
            state.progress,
            vec![1.0],
            "a post-fire Move delivers no further progress observation"
        );
    }

    #[test]
    fn early_lift_delivers_a_final_zero_observation_and_no_long_press() {
        // Criterion 2: early lift at ~50% -> a final 0.0 observation; no long-press.
        let mut root = progress_root();
        let mut state = HoldState::default();
        let mut sink = NullScene;
        root.event(&mut state, &hold_ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(250.0)); // ~50% of the 500ms threshold, not elapsed
        root.event(&mut state, &hold_ev(PointerPhase::Up, 11.0, 11.0));

        assert_eq!(
            state.progress.last().copied(),
            Some(0.0),
            "an early lift's final observation resets to exactly 0.0"
        );
        assert_eq!(state.long_presses, 0, "early lift never long-presses");
    }

    #[test]
    fn move_past_slop_mid_hold_delivers_a_final_zero_and_no_long_press() {
        // Criterion 3: move past slop mid-hold -> cancel + 0.0; no long-press fire.
        let mut root = progress_root();
        let mut state = HoldState::default();
        let mut sink = NullScene;
        root.event(&mut state, &hold_ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(300.0)); // 60% held, not elapsed
        // 30px move: well past TOUCH_SLOP (18) -> becomes a drag.
        root.event(&mut state, &hold_ev(PointerPhase::Move, 10.0, 40.0));
        root.event(&mut state, &hold_ev(PointerPhase::Up, 10.0, 40.0));

        assert_eq!(
            state.progress.last().copied(),
            Some(0.0),
            "a drag past slop delivers a final 0.0 observation"
        );
        assert_eq!(state.long_presses, 0);
        assert_eq!(state.taps, 0);
    }

    #[test]
    fn hold_threshold_ms_override_is_respected_by_both_callbacks() {
        // Criterion 4: hold_threshold_ms(700) respected by both callbacks.
        let mut root = progress_root_with_threshold(700);
        let mut state = HoldState::default();
        let mut sink = NullScene;
        root.event(&mut state, &hold_ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(600.0)); // past the default 500ms, short of 700ms
        root.event(&mut state, &hold_ev(PointerPhase::Move, 10.0, 10.0));
        assert_eq!(
            state.long_presses, 0,
            "the 700ms override must not fire long-press at 600ms"
        );
        assert!(
            (state.progress.last().copied().unwrap() - 600.0 / 700.0).abs() < 1e-9,
            "progress reflects the overridden 700ms threshold, not the 500ms default"
        );

        root.paint(&mut sink, ft(700.0)); // now past the overridden threshold
        root.event(&mut state, &hold_ev(PointerPhase::Move, 11.0, 10.0));
        assert_eq!(
            state.long_presses, 1,
            "the 700ms override still fires long-press once reached"
        );
        assert_eq!(state.progress.last().copied(), Some(1.0));
    }

    #[test]
    fn no_hold_progress_handler_is_a_benign_noop() {
        // Criterion 5: on_tap/on_long_press-only users unaffected.
        let mut w = widget(true);
        let mut state = TapState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Move, 11.0, 11.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 12.0, 12.0));
        assert_eq!(state.taps, 1);
        assert_eq!(state.long_presses, 0);
    }

    // --- Cancel staleness gap + zero-threshold NaN guard ---------------------

    #[test]
    fn cancel_leaves_progress_stale_until_fresh_down_cycle_delivers_clean_value() {
        // Regression for the Cancel staleness gap (see gesture.rs module
        // docs): a platform Cancel delivers NO final observation, so the
        // consumer's last-observed progress stays whatever it was mid-hold.
        // A fresh Down-cycle's first observation must start low again, never
        // resuming from the stale value Cancel left behind — the reset idiom
        // works at the widget contract level.
        let mut root = progress_root();
        let mut state = HoldState::default();
        let mut sink = NullScene;

        // Cycle 1: hold to ~30% progress, then Cancel (gesture steal).
        root.event(&mut state, &hold_ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.event(&mut state, &hold_ev(PointerPhase::Move, 10.0, 10.0)); // delivers 0.0
        root.paint(&mut sink, ft(150.0)); // 30% of the 500ms default threshold
        root.event(&mut state, &hold_ev(PointerPhase::Move, 11.0, 10.0)); // delivers 0.3
        let before_cancel_len = state.progress.len();
        let stale_value = *state.progress.last().unwrap();
        assert!(
            stale_value > 0.0,
            "sanity: mid-hold progress is non-zero before Cancel"
        );

        root.event(&mut state, &hold_ev(PointerPhase::Cancel, 11.0, 10.0));
        assert_eq!(
            state.progress.len(),
            before_cancel_len,
            "Cancel delivers no observation — the Cancel-never-mutates-state convention"
        );

        // Cycle 2: a fresh Down cycle. The first delivered observation must
        // be a low, fresh value — never the stale value Cancel left behind.
        root.event(&mut state, &hold_ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(150.0)); // press_start re-anchors here; elapsed_ms = 0
        root.event(&mut state, &hold_ev(PointerPhase::Move, 10.0, 10.0));
        let fresh_value = *state.progress.last().unwrap();
        assert!(
            fresh_value < stale_value,
            "a fresh Down-cycle's first observation starts low, self-correcting the stale \
             ring (fresh={fresh_value}, stale={stale_value})"
        );
        assert_eq!(
            fresh_value, 0.0,
            "a fresh press-start yields exactly 0.0 progress"
        );
    }

    #[test]
    fn zero_threshold_guard_yields_finite_progress_never_nan() {
        // Regression: `hold_threshold_ms(0)` must resolve to a floor of 1ms
        // (`ms.max(1)`), never dividing progress by zero — `f64::clamp`
        // passes a NaN numerator/zero-denominator result straight through
        // rather than clamping it away, which would otherwise poison every
        // subsequent observation.
        let mut root = progress_root_with_threshold(0);
        let mut state = HoldState::default();
        let mut sink = NullScene;

        root.event(&mut state, &hold_ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.event(&mut state, &hold_ev(PointerPhase::Move, 10.0, 10.0)); // first observation
        let p0 = state.progress[0];
        assert!(!p0.is_nan(), "zero threshold must never yield NaN progress");
        assert!(
            (0.0..=1.0).contains(&p0),
            "progress stays in the defined [0.0, 1.0] range"
        );

        // The 1ms floor is reached almost immediately: elapsed marks, and
        // the long-press fires on the very next deliverable event, per the
        // existing fire-on-move-arrival convention.
        root.paint(&mut sink, ft(1.0));
        root.event(&mut state, &hold_ev(PointerPhase::Move, 11.0, 10.0));
        assert_eq!(
            state.long_presses, 1,
            "long-press fires almost immediately at the 1ms floor"
        );
    }

    // --- HoldTracker -------------------------------------------------------------

    #[test]
    fn a_hold_tracker_anchors_on_its_first_observation() {
        let mut hold = HoldTracker::new(500.0);
        // The first read records the epoch, whatever the clock says.
        assert_eq!(hold.progress(ft(1_000.0)), 0.0);
        assert!(!hold.fired(ft(1_000.0)));
        assert_eq!(hold.progress(ft(1_250.0)), 0.5);
        assert!(!hold.fired(ft(1_499.0)));
        assert!(hold.fired(ft(1_500.0)), "fires at the threshold, inclusive");
        assert_eq!(hold.progress(ft(9_000.0)), 1.0, "progress clamps at 1.0");
    }

    #[test]
    fn cancelling_a_hold_tracker_re_anchors_the_next_press() {
        let mut hold = HoldTracker::new(500.0);
        assert!(!hold.fired(ft(0.0)));
        assert!(hold.fired(ft(600.0)));
        hold.cancel();
        assert!(!hold.fired(ft(700.0)), "a fresh epoch, not the old one");
        assert!(hold.fired(ft(1_200.0)));
    }

    #[test]
    fn a_threshold_change_mid_hold_keeps_the_epoch() {
        let mut hold = HoldTracker::new(500.0);
        assert!(!hold.fired(ft(0.0)));
        hold.set_threshold_ms(200.0);
        assert!(hold.fired(ft(250.0)));
    }

    // --- Drag recognition ------------------------------------------------------
    //
    // The velocity tests drive the real paint path through `RenderRoot`, the
    // only place a clock is threaded in: each paint stashes the raw input clock
    // that stamps the following `Move`.

    #[derive(Default)]
    struct DragLog {
        taps: u32,
        starts: Vec<(&'static str, DragStartDetails)>,
        updates: Vec<(&'static str, DragUpdateDetails)>,
        ends: Vec<(&'static str, DragEndDetails)>,
        cancels: Vec<&'static str>,
    }

    type DragView = GestureDetectorView<DragLog>;

    fn tap_detector() -> DragView {
        GestureDetector::<DragLog, _>(Blank).on_tap(|s: &mut DragLog| s.taps += 1)
    }

    fn wire_vertical(view: DragView) -> DragView {
        view.on_vertical_drag_start(|s: &mut DragLog, d| s.starts.push(("v", d)))
            .on_vertical_drag_update(|s: &mut DragLog, d| s.updates.push(("v", d)))
            .on_vertical_drag_end(|s: &mut DragLog, d| s.ends.push(("v", d)))
            .on_vertical_drag_cancel(|s: &mut DragLog| s.cancels.push("v"))
    }

    fn wire_horizontal(view: DragView) -> DragView {
        view.on_horizontal_drag_start(|s: &mut DragLog, d| s.starts.push(("h", d)))
            .on_horizontal_drag_update(|s: &mut DragLog, d| s.updates.push(("h", d)))
            .on_horizontal_drag_end(|s: &mut DragLog, d| s.ends.push(("h", d)))
            .on_horizontal_drag_cancel(|s: &mut DragLog| s.cancels.push("h"))
    }

    fn wire_pan(view: DragView) -> DragView {
        view.on_pan_start(|s: &mut DragLog, d| s.starts.push(("pan", d)))
            .on_pan_update(|s: &mut DragLog, d| s.updates.push(("pan", d)))
            .on_pan_end(|s: &mut DragLog, d| s.ends.push(("pan", d)))
            .on_pan_cancel(|s: &mut DragLog| s.cancels.push("pan"))
    }

    fn vertical_logic(_: &mut DragLog) -> DragView {
        wire_vertical(tap_detector())
    }

    fn both_axes_logic(_: &mut DragLog) -> DragView {
        wire_horizontal(wire_vertical(tap_detector()))
    }

    fn pan_logic(_: &mut DragLog) -> DragView {
        wire_pan(tap_detector())
    }

    fn drag_root(logic: fn(&mut DragLog) -> DragView) -> RenderRoot<DragLog, DragView> {
        let mut root = RenderRoot::new();
        let mut log = DragLog::default();
        root.rebuild(&mut { logic }, &mut log);
        root.layout(Size::new(100.0, 100.0));
        root
    }

    fn assert_close(actual: f64, expected: f64, what: &str) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "{what}: expected {expected}, got {actual}"
        );
    }

    #[test]
    fn vertical_drag_starts_only_past_its_own_axis_slop() {
        let mut root = drag_root(vertical_logic);
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 50.0, 40.0));
        // 30 px of horizontal travel alone never starts a vertical drag.
        root.event(&mut log, &ev(PointerPhase::Move, 80.0, 40.0));
        assert!(log.starts.is_empty(), "horizontal travel does not start it");
        // Exactly the slop is not past it.
        root.event(&mut log, &ev(PointerPhase::Move, 80.0, 58.0));
        assert!(log.starts.is_empty(), "18 px is not past the slop");
        root.event(&mut log, &ev(PointerPhase::Move, 80.0, 59.0));
        assert_eq!(log.starts.len(), 1, "19 px of vertical travel starts it");
        assert_eq!(log.starts[0].0, "v");
        assert_eq!(
            log.starts[0].1.position,
            Point::new(80.0, 59.0),
            "the start point is where the slop was crossed"
        );
        assert!(log.updates.is_empty(), "the crossing move is not an update");
    }

    #[test]
    fn vertical_drag_update_deltas_sum_to_the_travel_after_the_start_point() {
        let mut root = drag_root(vertical_logic);
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 50.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Move, 50.0, 30.0)); // starts at y = 30
        root.event(&mut log, &ev(PointerPhase::Move, 52.0, 40.0));
        root.event(&mut log, &ev(PointerPhase::Move, 47.0, 55.0));
        root.event(&mut log, &ev(PointerPhase::Move, 49.0, 70.0));
        assert_eq!(log.starts.len(), 1);
        assert_eq!(log.updates.len(), 3);
        let primary: f64 = log
            .updates
            .iter()
            .map(|(_, d)| d.primary_delta.unwrap())
            .sum();
        let dy: f64 = log.updates.iter().map(|(_, d)| d.delta.y).sum();
        assert_close(
            primary,
            40.0,
            "primary deltas sum to the travel past the start",
        );
        assert_close(dy, 40.0, "delta.y sums to the same travel");
        assert!(
            log.updates.iter().all(|(_, d)| d.delta.x == 0.0),
            "a vertical drag zeroes the cross-axis delta"
        );
        assert_eq!(log.updates[2].1.position, Point::new(49.0, 70.0));
    }

    /// Down at the top, then ten moves at 8 px per 16 ms of raw clock
    /// (500 px/s), each preceded by the paint that stamps it, then `Up`.
    fn scripted_constant_speed_drag(root: &mut RenderRoot<DragLog, DragView>, log: &mut DragLog) {
        let mut sink = NullScene;
        root.event(log, &ev(PointerPhase::Down, 50.0, 0.0));
        root.paint(&mut sink, ft(1_000.0));
        for i in 1..=10 {
            root.paint(&mut sink, ft(1_000.0 + 16.0 * f64::from(i)));
            root.event(log, &ev(PointerPhase::Move, 50.0, 8.0 * f64::from(i)));
        }
        root.event(log, &ev(PointerPhase::Up, 50.0, 80.0));
    }

    #[test]
    fn vertical_drag_end_reports_the_scripted_release_velocity() {
        let mut root = drag_root(vertical_logic);
        let mut log = DragLog::default();
        scripted_constant_speed_drag(&mut root, &mut log);
        assert_eq!(log.ends.len(), 1, "the release ends the drag");
        let end = log.ends[0].1;
        assert!(
            (end.velocity.y - 500.0).abs() < 1.0,
            "velocity.y matches the scripted 500 px/s, got {}",
            end.velocity.y
        );
        assert_eq!(end.velocity.x, 0.0, "a vertical drag zeroes the cross axis");
        let primary = end
            .primary_velocity
            .expect("an axis drag reports a primary velocity");
        assert!(
            (primary - 500.0).abs() < 1.0,
            "primary velocity, got {primary}"
        );
        assert_eq!(log.taps, 0);
    }

    #[test]
    fn drag_velocity_uses_the_raw_input_clock_under_an_animation_time_scale() {
        // At quarter speed the animation clock advances 4 ms per 16 ms of raw
        // time: a velocity read off it would come out at 2000 px/s.
        frust_core::anim::with_thread_animation_time_scale(0.25, || {
            let mut root = drag_root(vertical_logic);
            let mut log = DragLog::default();
            scripted_constant_speed_drag(&mut root, &mut log);
            let primary = log.ends[0].1.primary_velocity.unwrap();
            assert!(
                (primary - 500.0).abs() < 1.0,
                "the time scale leaves the velocity at 500 px/s, got {primary}"
            );
        });
    }

    #[test]
    fn pan_starts_only_past_twice_the_touch_slop() {
        let mut root = drag_root(pan_logic);
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        // hypot(25, 25) ≈ 35.4: past the tap slop, short of the pan slop.
        root.event(&mut log, &ev(PointerPhase::Move, 35.0, 35.0));
        assert!(log.starts.is_empty(), "a pan needs 36 px");
        // hypot(26, 26) ≈ 36.8.
        root.event(&mut log, &ev(PointerPhase::Move, 36.0, 36.0));
        assert_eq!(log.starts.len(), 1, "past 36 px the pan starts");
        assert_eq!(log.starts[0].0, "pan");
        root.event(&mut log, &ev(PointerPhase::Move, 40.0, 33.0));
        let update = log.updates[0].1;
        assert_eq!(update.delta, Vec2::new(4.0, -3.0), "a pan keeps both axes");
        assert_eq!(update.primary_delta, None, "a pan has no primary axis");
        root.event(&mut log, &ev(PointerPhase::Up, 40.0, 33.0));
        assert_eq!(log.ends[0].1.primary_velocity, None);
        assert_eq!(log.taps, 0, "the press past the tap slop is no tap");
    }

    #[test]
    fn with_both_axes_wired_the_first_axis_to_cross_wins() {
        let mut root = drag_root(both_axes_logic);
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 50.0, 50.0));
        root.event(&mut log, &ev(PointerPhase::Move, 60.0, 69.0)); // vertical crosses first
        // A later horizontal sweep stays a vertical drag: the winner locks.
        root.event(&mut log, &ev(PointerPhase::Move, 95.0, 70.0));
        root.event(&mut log, &ev(PointerPhase::Up, 95.0, 70.0));
        assert_eq!(log.starts.len(), 1);
        assert_eq!(log.starts[0].0, "v");
        assert_eq!(log.updates.len(), 1);
        assert_eq!(log.updates[0].0, "v");
        assert_eq!(log.updates[0].1.delta, Vec2::new(0.0, 1.0));
        assert_eq!(log.ends.len(), 1);
        assert_eq!(log.ends[0].0, "v");

        // Both slops crossed by one move: the larger travel-to-slop ratio wins.
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 50.0, 50.0));
        root.event(&mut log, &ev(PointerPhase::Move, 75.0, 70.0));
        assert_eq!(log.starts.len(), 1);
        assert_eq!(log.starts[0].0, "h", "25 px across beats 20 px down");
    }

    fn pan_down_logic(_: &mut DragLog) -> DragView {
        wire_pan(tap_detector()).drag_start_behavior(DragStartBehavior::Down)
    }

    fn vertical_beside_pan_logic(_: &mut DragLog) -> DragView {
        wire_pan(wire_vertical(tap_detector()))
    }

    fn vertical_beside_pan_down_logic(_: &mut DragLog) -> DragView {
        vertical_beside_pan_logic(&mut DragLog::default())
            .drag_start_behavior(DragStartBehavior::Down)
    }

    /// Down at (50, 50), then moves to x = 60, 70 and 90 at y = 50; the last
    /// crosses the 36 px pan slop.
    fn scripted_pan_past_the_slop(root: &mut RenderRoot<DragLog, DragView>, log: &mut DragLog) {
        root.event(log, &ev(PointerPhase::Down, 50.0, 50.0));
        root.event(log, &ev(PointerPhase::Move, 60.0, 50.0));
        root.event(log, &ev(PointerPhase::Move, 70.0, 50.0));
        root.event(log, &ev(PointerPhase::Move, 90.0, 50.0));
    }

    #[test]
    fn drag_start_behavior_defaults_to_start() {
        assert_eq!(DragStartBehavior::default(), DragStartBehavior::Start);
        let view = pan_logic(&mut DragLog::default());
        assert_eq!(view.drag_start_behavior, DragStartBehavior::Start);
    }

    #[test]
    fn deferring_to_nested_drags_is_opt_in() {
        let view = pan_logic(&mut DragLog::default());
        assert!(!view.defer_to_nested_drags);
        assert!(view.defer_to_nested_drags().defer_to_nested_drags);
    }

    fn drag_cursor_logic(_: &mut DragLog) -> DragView {
        wire_pan(tap_detector()).drag_cursor(CursorIcon::Grabbing)
    }

    #[test]
    fn drag_cursor_is_requested_on_the_starting_and_each_dragged_move() {
        let mut root = drag_root(drag_cursor_logic);
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 50.0, 50.0));
        root.event(&mut log, &ev(PointerPhase::Move, 55.0, 50.0));
        assert_eq!(
            root.cursor(),
            CursorIcon::Default,
            "an armed press asks for nothing"
        );
        root.event(&mut log, &ev(PointerPhase::Move, 90.0, 50.0));
        assert_eq!(log.starts.len(), 1);
        assert_eq!(root.cursor(), CursorIcon::Grabbing, "the starting move");
        root.event(&mut log, &ev(PointerPhase::Move, 95.0, 55.0));
        assert_eq!(root.cursor(), CursorIcon::Grabbing, "a dragged move");
        root.event(&mut log, &ev(PointerPhase::Up, 95.0, 55.0));
    }

    #[test]
    fn drag_cursor_is_not_requested_for_a_press_within_the_slop() {
        let mut root = drag_root(drag_cursor_logic);
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 50.0, 50.0));
        root.event(&mut log, &ev(PointerPhase::Move, 56.0, 52.0));
        root.event(&mut log, &ev(PointerPhase::Move, 52.0, 49.0));
        assert!(log.starts.is_empty());
        assert_eq!(root.cursor(), CursorIcon::Default);
        root.event(&mut log, &ev(PointerPhase::Up, 52.0, 49.0));
    }

    #[test]
    fn no_drag_cursor_requests_nothing_during_a_drag() {
        let mut root = drag_root(pan_logic);
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 50.0, 50.0));
        root.event(&mut log, &ev(PointerPhase::Move, 90.0, 50.0));
        root.event(&mut log, &ev(PointerPhase::Move, 95.0, 55.0));
        assert_eq!(log.starts.len(), 1);
        assert_eq!(root.cursor(), CursorIcon::Default);
    }

    #[test]
    fn a_down_start_pan_reports_the_down_and_replays_the_slop_travel() {
        // The default: the start is the crossing move, which is no update.
        let mut root = drag_root(pan_logic);
        let mut log = DragLog::default();
        scripted_pan_past_the_slop(&mut root, &mut log);
        assert_eq!(log.starts.len(), 1);
        assert_eq!(log.starts[0].1.position, Point::new(90.0, 50.0));
        assert!(log.updates.is_empty(), "the crossing move is not an update");
        root.event(&mut log, &ev(PointerPhase::Move, 100.0, 50.0));
        assert_eq!(log.updates.len(), 1);
        assert_eq!(log.updates[0].1.delta, Vec2::new(10.0, 0.0));
        root.event(&mut log, &ev(PointerPhase::Up, 100.0, 50.0));

        // A rebuild switches the same detector to `Down`.
        root.rebuild(&mut pan_down_logic, &mut log);
        let mut log = DragLog::default();
        scripted_pan_past_the_slop(&mut root, &mut log);
        assert_eq!(log.starts.len(), 1);
        assert_eq!(log.starts[0].0, "pan");
        assert_eq!(
            log.starts[0].1.position,
            Point::new(50.0, 50.0),
            "a down-start drag begins at the Down"
        );
        assert_eq!(log.updates.len(), 1, "the crossing move replays the travel");
        let replay = log.updates[0].1;
        assert_eq!(
            replay.delta,
            Vec2::new(40.0, 0.0),
            "the slop and its overshoot"
        );
        assert_eq!(replay.position, Point::new(90.0, 50.0));
        assert_eq!(replay.primary_delta, None, "a pan has no primary axis");
        root.event(&mut log, &ev(PointerPhase::Move, 100.0, 50.0));
        assert_eq!(log.updates.len(), 2);
        assert_eq!(
            log.updates[1].1.delta,
            Vec2::new(10.0, 0.0),
            "later moves are unchanged"
        );
        root.event(&mut log, &ev(PointerPhase::Up, 100.0, 50.0));
        assert_eq!(log.ends.len(), 1);
        assert_eq!(log.taps, 0);
    }

    #[test]
    fn a_down_start_axis_drag_replays_only_its_axis_and_still_wins_beside_a_pan() {
        // A near-straight downward move: past the vertical slop (20 > 18), well
        // short of the pan slop, so the vertical drag wins under both behaviours.
        let script = |root: &mut RenderRoot<DragLog, DragView>, log: &mut DragLog| {
            root.event(log, &ev(PointerPhase::Down, 50.0, 20.0));
            root.event(log, &ev(PointerPhase::Move, 52.0, 30.0));
            root.event(log, &ev(PointerPhase::Move, 53.0, 40.0));
        };

        let mut root = drag_root(vertical_beside_pan_logic);
        let mut log = DragLog::default();
        script(&mut root, &mut log);
        assert_eq!(log.starts.len(), 1);
        assert_eq!(log.starts[0].0, "v", "the axis drag wins under Start");
        assert_eq!(log.starts[0].1.position, Point::new(53.0, 40.0));
        assert!(log.updates.is_empty());

        let mut root = drag_root(vertical_beside_pan_down_logic);
        let mut log = DragLog::default();
        script(&mut root, &mut log);
        assert_eq!(log.starts.len(), 1);
        assert_eq!(log.starts[0].0, "v", "the axis drag wins under Down");
        assert_eq!(log.starts[0].1.position, Point::new(50.0, 20.0));
        assert_eq!(log.updates.len(), 1);
        let (label, replay) = log.updates[0];
        assert_eq!(label, "v");
        assert_eq!(
            replay.delta,
            Vec2::new(0.0, 20.0),
            "only the vertical component of the crossing travel"
        );
        assert_eq!(replay.primary_delta, Some(20.0));
        assert_eq!(replay.position, Point::new(53.0, 40.0));
        assert!(
            log.updates.iter().all(|(l, _)| *l == "v"),
            "the pan stays silent"
        );
    }

    #[test]
    fn a_down_start_drag_released_on_the_crossing_move_ends_with_the_start_velocity() {
        // Down, then two moves 16 ms of raw clock apart (the second crosses the
        // pan slop), then Up: under each behaviour.
        let run = |logic: fn(&mut DragLog) -> DragView| {
            let mut root = drag_root(logic);
            let mut log = DragLog::default();
            let mut sink = NullScene;
            root.event(&mut log, &ev(PointerPhase::Down, 50.0, 50.0));
            root.paint(&mut sink, ft(1_000.0));
            root.paint(&mut sink, ft(1_016.0));
            root.event(&mut log, &ev(PointerPhase::Move, 70.0, 50.0));
            root.paint(&mut sink, ft(1_032.0));
            root.event(&mut log, &ev(PointerPhase::Move, 90.0, 50.0));
            root.event(&mut log, &ev(PointerPhase::Up, 90.0, 50.0));
            log
        };
        let start = run(pan_logic);
        let down = run(pan_down_logic);
        assert_eq!(down.starts.len(), 1);
        assert_eq!(down.updates.len(), 1, "start, one update, end");
        assert_eq!(down.ends.len(), 1);
        let velocity = down.ends[0].1.velocity;
        assert!(
            velocity.x.is_finite() && velocity.y.is_finite(),
            "a finite release velocity, got {velocity:?}"
        );
        assert_eq!(start.ends.len(), 1);
        assert_eq!(
            velocity, start.ends[0].1.velocity,
            "the replay adds no velocity sample"
        );
    }

    #[test]
    fn a_started_drag_suppresses_the_tap() {
        let mut root = drag_root(vertical_logic);
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 50.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Move, 50.0, 40.0));
        root.event(&mut log, &ev(PointerPhase::Up, 50.0, 40.0));
        assert_eq!(log.taps, 0, "a drag never also taps");
        assert_eq!(log.ends.len(), 1);

        // A press that stays inside the slop is still a tap with drags wired.
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 50.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Move, 52.0, 20.0));
        root.event(&mut log, &ev(PointerPhase::Up, 52.0, 20.0));
        assert_eq!(log.taps, 1);
        assert!(log.starts.is_empty() && log.ends.is_empty());
    }

    #[test]
    fn cancel_after_the_start_fires_cancel_and_before_it_fires_nothing() {
        let mut root = drag_root(vertical_logic);
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 50.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Move, 50.0, 40.0));
        root.event(&mut log, &ev(PointerPhase::Cancel, 50.0, 40.0));
        assert!(
            log.cancels.is_empty(),
            "the Cancel arm itself touches no state"
        );
        // The next rebuild's Housekeeping broadcast pays the owed cancel.
        root.rebuild(&mut vertical_logic, &mut log);
        assert_eq!(log.cancels, vec!["v"], "a cancelled drag fires its cancel");
        assert!(log.ends.is_empty(), "a cancelled drag never ends");
        root.rebuild(&mut vertical_logic, &mut log);
        assert_eq!(log.cancels.len(), 1, "the cancel fires once");

        // Before the start — inside the tap slop, then past it but short of the
        // vertical slop — a Cancel stays silent.
        for (x, y) in [(55.0, 15.0), (80.0, 15.0)] {
            let mut log = DragLog::default();
            root.event(&mut log, &ev(PointerPhase::Down, 50.0, 10.0));
            root.event(&mut log, &ev(PointerPhase::Move, x, y));
            root.event(&mut log, &ev(PointerPhase::Cancel, x, y));
            root.rebuild(&mut vertical_logic, &mut log);
            assert!(log.cancels.is_empty(), "no drag started, no cancel");
            assert!(log.starts.is_empty());
            assert_eq!(log.taps, 0);
        }
    }

    #[test]
    fn a_cancel_over_throwaway_state_defers_the_drag_cancel_to_housekeeping() {
        // A structural rebuild cancels a captured child over `()` state; the
        // Cancel arm must not reach for application state there.
        let view = vertical_logic(&mut DragLog::default());
        let mut counter = 0u64;
        let mut w: GestureDetectorWidget =
            View::<DragLog>::build(&view, &mut BuildCtx::new(&mut counter));
        let mut log = DragLog::default();
        let send = |w: &mut GestureDetectorWidget, log: &mut DragLog, event: &InputEvent| {
            let state_any: &mut dyn Any = log;
            let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(100.0, 100.0));
            w.event(&mut ctx, event);
        };
        send(&mut w, &mut log, &ev(PointerPhase::Down, 50.0, 10.0));
        send(&mut w, &mut log, &ev(PointerPhase::Move, 50.0, 40.0));
        assert_eq!(log.starts.len(), 1);
        let mut unit = ();
        let mut ctx = EventCtx::new(&mut unit, Point::ZERO, Size::new(100.0, 100.0));
        w.event(&mut ctx, &ev(PointerPhase::Cancel, 50.0, 40.0));
        assert!(
            frust_core::take_pending_result_flush(),
            "the owed cancel latches the deferred-callback flush"
        );
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log.cancels, vec!["v"], "Housekeeping pays the owed cancel");
    }

    #[test]
    fn a_detector_without_drag_callbacks_keeps_its_unarmed_drag_state() {
        // No drag recognizer wired: past the slop the press is plain `Dragged`,
        // tracks no velocity and stashes no clock.
        let mut w = widget(true);
        let mut state = TapState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        assert!(!w.tracks_velocity());
        dispatch(&mut w, &mut state, &ev(PointerPhase::Move, 10.0, 60.0));
        assert!(matches!(w.state, Recognizer::Dragged));
        assert!(w.velocity_y.is_empty());
    }

    /// A fixed 100×400 child, tall enough to scroll in a 100×100 viewport.
    struct Tall;
    struct TallWidget;
    impl<State: 'static> View<State> for Tall {
        type Element = TallWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> TallWidget {
            TallWidget
        }
        fn rebuild(
            &self,
            _prev: &Self,
            _element: &mut TallWidget,
            _ctx: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }
    impl Widget for TallWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(100.0, 400.0))
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    }

    type ScrolledDrag = crate::scroll::ScrollView<DragLog>;

    fn scrolled_root(logic: fn(&mut DragLog) -> ScrolledDrag) -> RenderRoot<DragLog, ScrolledDrag> {
        let mut root = RenderRoot::new();
        let mut log = DragLog::default();
        root.rebuild(&mut { logic }, &mut log);
        root.layout(Size::new(100.0, 100.0));
        root
    }

    #[test]
    fn inside_a_vertical_scroll_view_a_cross_axis_drag_starts_and_a_same_axis_one_does_not() {
        fn horizontal_in_scroll(_: &mut DragLog) -> ScrolledDrag {
            crate::scroll::scroll_view(wire_horizontal(GestureDetector::<DragLog, _>(Tall)))
        }
        fn vertical_in_scroll(_: &mut DragLog) -> ScrolledDrag {
            crate::scroll::scroll_view(wire_vertical(GestureDetector::<DragLog, _>(Tall)))
        }

        let mut root = scrolled_root(horizontal_in_scroll);
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 20.0, 50.0));
        root.event(&mut log, &ev(PointerPhase::Move, 50.0, 52.0));
        root.event(&mut log, &ev(PointerPhase::Move, 60.0, 53.0));
        root.event(&mut log, &ev(PointerPhase::Up, 60.0, 53.0));
        assert_eq!(
            log.starts.len(),
            1,
            "a cross-axis drag starts inside the scroll"
        );
        assert_eq!(log.starts[0].0, "h");
        assert_eq!(log.updates[0].1.primary_delta, Some(10.0));
        assert_eq!(log.ends.len(), 1);

        let mut root = scrolled_root(vertical_in_scroll);
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 50.0, 80.0));
        root.event(&mut log, &ev(PointerPhase::Move, 50.0, 50.0));
        root.event(&mut log, &ev(PointerPhase::Move, 50.0, 30.0));
        root.event(&mut log, &ev(PointerPhase::Up, 50.0, 30.0));
        root.rebuild(&mut vertical_in_scroll, &mut log);
        assert!(
            log.starts.is_empty(),
            "the scroll claims the same-axis drag first"
        );
        assert!(
            log.cancels.is_empty(),
            "a press cancelled before its start is silent"
        );
        assert!(log.ends.is_empty());
    }

    // --- Press state -----------------------------------------------------------

    #[derive(Default)]
    struct PressLog {
        events: Vec<String>,
    }

    type PressView = GestureDetectorView<PressLog>;

    fn press_detector<V: View<PressLog>>(child: V) -> PressView {
        GestureDetector::<PressLog, _>(child)
            .on_tap_down(|s: &mut PressLog, d| {
                s.events.push(format!(
                    "down {} {}",
                    d.local_position.x as i32, d.local_position.y as i32
                ))
            })
            .on_tap_up(|s: &mut PressLog, d| {
                s.events.push(format!(
                    "up {} {}",
                    d.local_position.x as i32, d.local_position.y as i32
                ))
            })
            .on_tap_cancel(|s: &mut PressLog| s.events.push("cancel".into()))
            .on_tap(|s: &mut PressLog| s.events.push("tap".into()))
            .on_long_press(|s: &mut PressLog| s.events.push("long".into()))
    }

    fn press_logic(_: &mut PressLog) -> PressView {
        press_detector(Blank)
    }

    fn press_root() -> RenderRoot<PressLog, PressView> {
        let mut root = RenderRoot::new();
        let mut log = PressLog::default();
        root.rebuild(&mut { press_logic }, &mut log);
        root.layout(Size::new(100.0, 100.0));
        root
    }

    fn press_widget() -> GestureDetectorWidget {
        let view = press_logic(&mut PressLog::default());
        let mut counter = 0u64;
        View::<PressLog>::build(&view, &mut BuildCtx::new(&mut counter))
    }

    fn send_sized(
        w: &mut GestureDetectorWidget,
        log: &mut PressLog,
        size: Size,
        event: &InputEvent,
    ) {
        let state_any: &mut dyn Any = log;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, size);
        w.event(&mut ctx, event);
    }

    fn send(w: &mut GestureDetectorWidget, log: &mut PressLog, event: &InputEvent) {
        send_sized(w, log, Size::new(100.0, 100.0), event);
    }

    /// A pointer event from a non-primary button, for the chorded-press tests.
    fn ev_button(
        phase: PointerPhase,
        x: f64,
        y: f64,
        button: frust_core::PointerButton,
    ) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: Point::new(x, y),
            button,
        })
    }

    #[test]
    fn a_still_press_delivers_down_then_up_with_nothing_between() {
        let mut root = press_root();
        let mut log = PressLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 20.0));
        root.rebuild(&mut { press_logic }, &mut log);
        root.rebuild(&mut { press_logic }, &mut log);
        assert_eq!(log.events, vec!["down 10 20"], "down fires immediately");
        root.event(&mut log, &ev(PointerPhase::Up, 10.0, 20.0));
        assert_eq!(log.events, vec!["down 10 20", "up 10 20", "tap"]);
    }

    #[test]
    fn a_move_past_the_slop_cancels_at_once_and_the_up_delivers_no_tap_up() {
        let mut root = press_root();
        let mut log = PressLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Move, 10.0, 29.0));
        assert_eq!(log.events, vec!["down 10 10", "cancel"]);
        root.event(&mut log, &ev(PointerPhase::Up, 10.0, 29.0));
        assert_eq!(log.events, vec!["down 10 10", "cancel"], "no up, no tap");
    }

    #[test]
    fn leaving_the_bounds_within_the_slop_cancels_the_press_but_not_a_later_tap() {
        let mut w = press_widget();
        let mut log = PressLog::default();
        let small = Size::new(20.0, 20.0);
        send_sized(&mut w, &mut log, small, &ev(PointerPhase::Down, 10.0, 10.0));
        // 11 px from the Down: inside the slop, outside the 20 px bounds.
        send_sized(&mut w, &mut log, small, &ev(PointerPhase::Move, 21.0, 10.0));
        assert_eq!(log.events, vec!["down 10 10", "cancel"]);
        send_sized(&mut w, &mut log, small, &ev(PointerPhase::Up, 12.0, 10.0));
        assert_eq!(
            log.events,
            vec!["down 10 10", "cancel", "tap"],
            "the tap rule is untouched"
        );
    }

    #[test]
    fn a_scroll_steal_cancels_the_press_after_the_next_housekeeping() {
        fn logic(_: &mut PressLog) -> crate::scroll::ScrollView<PressLog> {
            crate::scroll::scroll_view(press_detector(Tall))
        }
        let mut root = RenderRoot::new();
        let mut log = PressLog::default();
        root.rebuild(&mut { logic }, &mut log);
        root.layout(Size::new(100.0, 100.0));
        root.event(&mut log, &ev(PointerPhase::Down, 50.0, 80.0));
        root.event(&mut log, &ev(PointerPhase::Move, 50.0, 50.0));
        root.event(&mut log, &ev(PointerPhase::Move, 50.0, 30.0));
        root.event(&mut log, &ev(PointerPhase::Up, 50.0, 30.0));
        root.rebuild(&mut { logic }, &mut log);
        assert_eq!(log.events.first().map(String::as_str), Some("down 50 80"));
        assert_eq!(
            log.events.iter().filter(|e| *e == "cancel").count(),
            1,
            "{:?}",
            log.events
        );
        assert!(
            !log.events.iter().any(|e| e.starts_with("up") || e == "tap"),
            "a stolen press never releases: {:?}",
            log.events
        );
    }

    #[test]
    fn a_system_cancel_delivers_the_cancel_via_housekeeping() {
        let mut root = press_root();
        let mut log = PressLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Cancel, 10.0, 10.0));
        assert_eq!(
            log.events,
            vec!["down 10 10"],
            "the Cancel arm is state-free"
        );
        root.rebuild(&mut { press_logic }, &mut log);
        assert_eq!(log.events, vec!["down 10 10", "cancel"]);
        root.rebuild(&mut { press_logic }, &mut log);
        assert_eq!(log.events.len(), 2, "the cancel fires once");
    }

    #[test]
    fn a_cancel_over_throwaway_state_defers_the_tap_cancel_to_housekeeping() {
        let mut w = press_widget();
        let mut log = PressLog::default();
        send(&mut w, &mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        let mut unit = ();
        let mut ctx = EventCtx::new(&mut unit, Point::ZERO, Size::new(100.0, 100.0));
        w.event(&mut ctx, &ev(PointerPhase::Cancel, 10.0, 10.0));
        assert!(
            frust_core::take_pending_result_flush(),
            "the owed cancel latches the deferred-callback flush"
        );
        assert_eq!(log.events, vec!["down 10 10"]);
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log.events, vec!["down 10 10", "cancel"]);
    }

    #[test]
    fn a_second_down_while_pressed_delivers_cancel_then_down() {
        let mut w = press_widget();
        let mut log = PressLog::default();
        send(&mut w, &mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        send(&mut w, &mut log, &ev(PointerPhase::Down, 30.0, 30.0));
        assert_eq!(log.events, vec!["down 10 10", "cancel", "down 30 30"]);
        // An owed cancel is paid before the next down, too.
        let mut w = press_widget();
        let mut log = PressLog::default();
        send(&mut w, &mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        send(&mut w, &mut log, &ev(PointerPhase::Cancel, 10.0, 10.0));
        send(&mut w, &mut log, &ev(PointerPhase::Down, 30.0, 30.0));
        assert_eq!(log.events, vec!["down 10 10", "cancel", "down 30 30"]);
    }

    #[test]
    fn a_long_hold_released_before_housekeeping_orders_down_long_up() {
        let mut root = press_root();
        let mut log = PressLog::default();
        let mut sink = NullScene;
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(600.0));
        // The Up lands before any Housekeeping pass fires the long-press.
        root.event(&mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(log.events, vec!["down 10 10", "long", "up 10 10"]);
    }

    #[test]
    fn a_long_hold_fired_by_housekeeping_then_released_orders_down_long_up() {
        let mut root = press_root();
        let mut log = PressLog::default();
        let mut sink = NullScene;
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(600.0));
        // A frame runs between the threshold paint and the release: the
        // Housekeeping pass fires the long-press before the Up arrives.
        root.rebuild(&mut { press_logic }, &mut log);
        assert_eq!(log.events, vec!["down 10 10", "long"]);
        root.event(&mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(log.events, vec!["down 10 10", "long", "up 10 10"]);
    }

    #[test]
    fn a_tap_orders_tap_up_before_tap() {
        let mut root = press_root();
        let mut log = PressLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(log.events, vec!["down 10 10", "up 10 10", "tap"]);
    }

    #[test]
    fn a_chorded_secondary_release_cancels_the_primary_press() {
        let mut w = press_widget();
        let mut log = PressLog::default();
        let secondary = frust_core::PointerButton::Secondary;
        send(&mut w, &mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        send(
            &mut w,
            &mut log,
            &ev_button(PointerPhase::Down, 12.0, 10.0, secondary),
        );
        send(
            &mut w,
            &mut log,
            &ev_button(PointerPhase::Up, 12.0, 10.0, secondary),
        );
        assert_eq!(
            log.events,
            vec!["down 10 10", "cancel"],
            "the secondary release ends the press with a cancel"
        );
        send(&mut w, &mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(
            log.events,
            vec!["down 10 10", "cancel"],
            "the primary's later up delivers no up and no tap"
        );
    }

    // --- Secondary tap ---------------------------------------------------------

    /// Records every secondary tap, and what a child saw of the clicks.
    #[derive(Default)]
    struct SecondaryLog {
        events: Vec<String>,
    }

    type SecondaryView = GestureDetectorView<SecondaryLog>;

    fn secondary_detector(with_callback: bool) -> SecondaryView {
        let view = GestureDetector::<SecondaryLog, _>(Blank)
            .on_tap_cancel(|s: &mut SecondaryLog| s.events.push("cancel".into()))
            .on_tap(|s: &mut SecondaryLog| s.events.push("tap".into()));
        if !with_callback {
            return view;
        }
        view.on_secondary_tap(|s: &mut SecondaryLog, d| {
            s.events.push(format!(
                "secondary {} {} {}",
                d.local_position.x as i32,
                d.local_position.y as i32,
                d.modifiers == Modifiers::CTRL
            ))
        })
    }

    fn secondary_widget(with_callback: bool) -> GestureDetectorWidget {
        let view = secondary_detector(with_callback);
        let mut counter = 0u64;
        View::<SecondaryLog>::build(&view, &mut BuildCtx::new(&mut counter))
    }

    fn send_secondary(
        w: &mut GestureDetectorWidget,
        log: &mut SecondaryLog,
        event: &InputEvent,
    ) -> EventResult {
        let state_any: &mut dyn Any = log;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(100.0, 100.0));
        w.event(&mut ctx, event)
    }

    #[test]
    fn a_secondary_click_fires_once_with_the_up_position_and_modifiers() {
        let mut root = RenderRoot::new();
        let mut log = SecondaryLog::default();
        root.rebuild(
            &mut |_: &mut SecondaryLog| secondary_detector(true),
            &mut log,
        );
        root.layout(Size::new(100.0, 100.0));
        let sec = frust_core::PointerButton::Secondary;
        root.set_modifiers(Modifiers::CTRL);
        root.event(&mut log, &ev_button(PointerPhase::Down, 10.0, 10.0, sec));
        assert!(log.events.is_empty(), "nothing fires on the down");
        let up = ev_button(PointerPhase::Up, 30.0, 40.0, sec);
        root.event(&mut log, &up);
        assert_eq!(log.events, vec!["secondary 30 40 true"]);
        root.event(&mut log, &up);
        assert_eq!(log.events.len(), 1, "an up with no recorded down is silent");
    }

    /// Two detectors side by side under a `Row`: `A` over x 0..50 and `B`
    /// over x 50..100, each logging its own name on a secondary tap.
    fn secondary_pair(_: &mut SecondaryLog) -> crate::flex::FlexView<SecondaryLog> {
        let detector = |name: &'static str| {
            crate::sized::SizedBox(Some(50.0), Some(100.0)).child(
                GestureDetector::<SecondaryLog, _>(Blank)
                    .on_secondary_tap(move |s: &mut SecondaryLog, _| s.events.push(name.into())),
            )
        };
        crate::flex::Row((detector("A"), detector("B")))
    }

    #[test]
    fn a_secondary_press_released_on_the_other_detector_fires_neither() {
        // Routed: an uncaptured `Up` reaches only the detector under it, so
        // the first press leaves A's record behind.
        let mut root = RenderRoot::new();
        let mut log = SecondaryLog::default();
        root.rebuild(&mut secondary_pair, &mut log);
        root.layout(Size::new(100.0, 100.0));
        let sec = frust_core::PointerButton::Secondary;
        let (a, b) = (Point::new(10.0, 10.0), Point::new(60.0, 10.0));
        let send = |root: &mut RenderRoot<_, _>, log: &mut SecondaryLog, phase, at: Point| {
            root.event(log, &ev_button(phase, at.x, at.y, sec));
        };
        send(&mut root, &mut log, PointerPhase::Down, a);
        send(&mut root, &mut log, PointerPhase::Up, b);
        send(&mut root, &mut log, PointerPhase::Down, b);
        send(&mut root, &mut log, PointerPhase::Up, a);
        assert!(
            log.events.is_empty(),
            "each press ended on the other detector: {:?}",
            log.events
        );
        // A plain right-click on either detector still fires it, once.
        send(&mut root, &mut log, PointerPhase::Down, a);
        send(&mut root, &mut log, PointerPhase::Up, a);
        assert_eq!(log.events, vec!["A"]);
        send(&mut root, &mut log, PointerPhase::Down, b);
        send(&mut root, &mut log, PointerPhase::Up, b);
        assert_eq!(log.events, vec!["A", "B"]);
    }

    #[test]
    fn a_secondary_up_outside_does_not_fire_and_clears_the_record() {
        let mut w = secondary_widget(true);
        let mut log = SecondaryLog::default();
        let sec = frust_core::PointerButton::Secondary;
        let down = ev_button(PointerPhase::Down, 10.0, 10.0, sec);
        send_secondary(&mut w, &mut log, &down);
        let out = ev_button(PointerPhase::Up, 150.0, 10.0, sec);
        send_secondary(&mut w, &mut log, &out);
        let inside = ev_button(PointerPhase::Up, 20.0, 10.0, sec);
        send_secondary(&mut w, &mut log, &inside);
        assert!(log.events.is_empty());
    }

    #[test]
    fn a_secondary_down_outside_is_not_recorded() {
        let mut w = secondary_widget(true);
        let mut log = SecondaryLog::default();
        let sec = frust_core::PointerButton::Secondary;
        let down = ev_button(PointerPhase::Down, 150.0, 10.0, sec);
        send_secondary(&mut w, &mut log, &down);
        let up = ev_button(PointerPhase::Up, 20.0, 10.0, sec);
        send_secondary(&mut w, &mut log, &up);
        assert!(log.events.is_empty());
    }

    #[test]
    fn a_cancel_between_secondary_down_and_up_does_not_fire() {
        let mut w = secondary_widget(true);
        let mut log = SecondaryLog::default();
        let sec = frust_core::PointerButton::Secondary;
        let down = ev_button(PointerPhase::Down, 10.0, 10.0, sec);
        send_secondary(&mut w, &mut log, &down);
        send_secondary(&mut w, &mut log, &ev(PointerPhase::Cancel, 10.0, 10.0));
        let up = ev_button(PointerPhase::Up, 10.0, 10.0, sec);
        send_secondary(&mut w, &mut log, &up);
        assert!(log.events.is_empty());
    }

    #[test]
    fn a_secondary_click_during_a_primary_press_cancels_it_and_does_not_fire() {
        let mut w = secondary_widget(true);
        let mut log = SecondaryLog::default();
        let sec = frust_core::PointerButton::Secondary;
        send_secondary(&mut w, &mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        send_secondary(
            &mut w,
            &mut log,
            &ev_button(PointerPhase::Down, 12.0, 10.0, sec),
        );
        send_secondary(
            &mut w,
            &mut log,
            &ev_button(PointerPhase::Up, 12.0, 10.0, sec),
        );
        assert_eq!(log.events, vec!["cancel"]);
        // The recorded down was consumed: a lone later secondary up is silent.
        send_secondary(
            &mut w,
            &mut log,
            &ev_button(PointerPhase::Up, 12.0, 10.0, sec),
        );
        assert_eq!(log.events, vec!["cancel"]);
    }

    /// A child that records the pointer events it sees into a shared log and
    /// answers every one with a fixed result.
    struct Probe {
        seen: Rc<std::cell::RefCell<Vec<PointerPhase>>>,
        result: EventResult,
    }
    struct ProbeWidget {
        seen: Rc<std::cell::RefCell<Vec<PointerPhase>>>,
        result: EventResult,
    }
    impl<State: 'static> View<State> for Probe {
        type Element = ProbeWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> ProbeWidget {
            ProbeWidget {
                seen: self.seen.clone(),
                result: self.result,
            }
        }
        fn rebuild(
            &self,
            _prev: &Self,
            _element: &mut ProbeWidget,
            _ctx: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }
    impl Widget for ProbeWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, _ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            if let InputEvent::Pointer(p) = event {
                self.seen.borrow_mut().push(p.phase);
            }
            self.result
        }
    }

    fn probe_widget(
        result: EventResult,
    ) -> (
        GestureDetectorWidget,
        Rc<std::cell::RefCell<Vec<PointerPhase>>>,
    ) {
        let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
        let view = GestureDetector::<SecondaryLog, _>(Probe {
            seen: seen.clone(),
            result,
        })
        .on_secondary_tap(|s: &mut SecondaryLog, _| s.events.push("secondary".into()));
        let mut counter = 0u64;
        (
            View::<SecondaryLog>::build(&view, &mut BuildCtx::new(&mut counter)),
            seen,
        )
    }

    #[test]
    fn the_child_still_receives_both_secondary_events() {
        let (mut w, seen) = probe_widget(EventResult::Ignored);
        let mut log = SecondaryLog::default();
        let sec = frust_core::PointerButton::Secondary;
        let down = ev_button(PointerPhase::Down, 10.0, 10.0, sec);
        let up = ev_button(PointerPhase::Up, 10.0, 10.0, sec);
        let r_down = send_secondary(&mut w, &mut log, &down);
        let r_up = send_secondary(&mut w, &mut log, &up);
        // The child saw both events, its unhandled result is passed through
        // unchanged on both, and the callback still fires.
        assert_eq!(*seen.borrow(), vec![PointerPhase::Down, PointerPhase::Up]);
        assert_eq!(r_down, EventResult::Ignored);
        assert_eq!(r_up, EventResult::Ignored);
        assert_eq!(log.events, vec!["secondary"]);
    }

    #[test]
    fn a_secondary_tap_fires_once_even_when_the_child_handles_the_click() {
        let (mut w, seen) = probe_widget(EventResult::Handled);
        let mut log = SecondaryLog::default();
        let sec = frust_core::PointerButton::Secondary;
        let down = ev_button(PointerPhase::Down, 10.0, 10.0, sec);
        let up = ev_button(PointerPhase::Up, 10.0, 10.0, sec);
        let r_down = send_secondary(&mut w, &mut log, &down);
        let r_up = send_secondary(&mut w, &mut log, &up);
        assert_eq!(*seen.borrow(), vec![PointerPhase::Down, PointerPhase::Up]);
        assert_eq!(log.events, vec!["secondary"], "fires exactly once");
        assert_eq!(r_down, EventResult::Handled);
        assert_eq!(
            r_up,
            EventResult::Handled,
            "the child's result passes through"
        );
    }

    #[test]
    fn a_secondary_down_does_not_request_pointer_capture() {
        let mut w = secondary_widget(true);
        let mut log = SecondaryLog::default();
        let sec = frust_core::PointerButton::Secondary;
        let down = ev_button(PointerPhase::Down, 10.0, 10.0, sec);
        let state_any: &mut dyn Any = &mut log;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(100.0, 100.0));
        w.event(&mut ctx, &down);
        assert!(!ctx.is_pointer_captured());
    }

    #[test]
    fn the_middle_button_never_fires_a_secondary_tap() {
        let mut w = secondary_widget(true);
        let mut log = SecondaryLog::default();
        let mid = frust_core::PointerButton::Middle;
        send_secondary(
            &mut w,
            &mut log,
            &ev_button(PointerPhase::Down, 10.0, 10.0, mid),
        );
        send_secondary(
            &mut w,
            &mut log,
            &ev_button(PointerPhase::Up, 10.0, 10.0, mid),
        );
        assert!(log.events.is_empty());
    }

    #[test]
    fn without_the_callback_a_secondary_click_changes_nothing() {
        let mut w = secondary_widget(false);
        let mut log = SecondaryLog::default();
        let sec = frust_core::PointerButton::Secondary;
        send_secondary(
            &mut w,
            &mut log,
            &ev_button(PointerPhase::Down, 10.0, 10.0, sec),
        );
        send_secondary(
            &mut w,
            &mut log,
            &ev_button(PointerPhase::Up, 10.0, 10.0, sec),
        );
        assert!(log.events.is_empty());
        send_secondary(&mut w, &mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        send_secondary(&mut w, &mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(log.events, vec!["tap"]);
    }

    #[test]
    fn a_chorded_secondary_release_with_no_press_in_flight_ends_nothing() {
        let mut w = press_widget();
        let mut log = PressLog::default();
        let secondary = frust_core::PointerButton::Secondary;
        send(
            &mut w,
            &mut log,
            &ev_button(PointerPhase::Up, 12.0, 10.0, secondary),
        );
        assert!(log.events.is_empty(), "an idle detector ignores it");
        send(&mut w, &mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        send(&mut w, &mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(log.events, vec!["down 10 10", "up 10 10", "tap"]);
    }

    #[test]
    fn a_chorded_secondary_move_does_not_cancel_the_primary_press() {
        let mut w = press_widget();
        let mut log = PressLog::default();
        let secondary = frust_core::PointerButton::Secondary;
        send(&mut w, &mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        // Far outside the bounds: a primary move here would cancel the press.
        send(
            &mut w,
            &mut log,
            &ev_button(PointerPhase::Move, 150.0, 150.0, secondary),
        );
        assert_eq!(
            log.events,
            vec!["down 10 10"],
            "the secondary move cancels nothing"
        );
        send(&mut w, &mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(log.events, vec!["down 10 10", "up 10 10", "tap"]);
    }

    #[test]
    fn a_secondary_release_through_the_root_cancels_the_press() {
        // The order a shell can deliver: a secondary Down that nothing captures,
        // then the primary Down on the detector (which captures), a secondary Up
        // (the root drops the capture on any release), a primary Move and Up that
        // no longer reach the detector.
        let mut root = press_root();
        let mut log = PressLog::default();
        let mut sink = NullScene;
        let secondary = frust_core::PointerButton::Secondary;
        root.event(
            &mut log,
            &ev_button(PointerPhase::Down, 12.0, 10.0, secondary),
        );
        assert!(
            log.events.is_empty(),
            "an uncaptured secondary down is inert"
        );
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.event(
            &mut log,
            &ev_button(PointerPhase::Up, 12.0, 10.0, secondary),
        );
        assert_eq!(log.events, vec!["down 10 10", "cancel"]);
        root.event(&mut log, &ev(PointerPhase::Move, 150.0, 150.0));
        root.event(&mut log, &ev(PointerPhase::Up, 150.0, 150.0));
        // Frames past the long-press threshold must not resurrect the press.
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(600.0));
        root.rebuild(&mut { press_logic }, &mut log);
        assert_eq!(
            log.events,
            vec!["down 10 10", "cancel"],
            "no up, no tap, and no long press after the cancel"
        );
        // The detector is not stuck: a fresh primary press runs its own cycle.
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(
            log.events,
            vec!["down 10 10", "cancel", "down 10 10", "up 10 10", "tap"]
        );
    }

    #[test]
    fn a_secondary_release_ends_a_started_drag_with_one_cancel() {
        let mut root = drag_root(vertical_logic);
        let mut log = DragLog::default();
        let secondary = frust_core::PointerButton::Secondary;
        root.event(&mut log, &ev(PointerPhase::Down, 50.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Move, 50.0, 40.0));
        assert_eq!(log.starts.len(), 1, "the vertical drag has started");
        root.event(
            &mut log,
            &ev_button(PointerPhase::Up, 50.0, 40.0, secondary),
        );
        assert_eq!(log.cancels, vec!["v"], "the drag cancel fires at once");
        assert!(log.ends.is_empty(), "a cancelled drag never ends");
        // The primary's own release arrives uncaptured: it is inert, and the
        // cancel is not repeated by any later pass.
        root.event(&mut log, &ev(PointerPhase::Up, 50.0, 40.0));
        root.rebuild(&mut vertical_logic, &mut log);
        assert_eq!(log.cancels, vec!["v"], "the cancel fires exactly once");
        assert!(log.ends.is_empty());
        assert_eq!(log.taps, 0, "a dragged press never taps");
    }

    #[test]
    fn every_tap_down_is_followed_by_exactly_one_up_or_cancel() {
        // A deterministic generator over the six event kinds.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..200 {
            let mut w = press_widget();
            let mut log = PressLog::default();
            for _ in 0..40 {
                let event = match next() % 6 {
                    0 => ev(PointerPhase::Down, 50.0, 50.0),
                    1 => ev(PointerPhase::Move, 52.0, 52.0),
                    2 => ev(PointerPhase::Move, 150.0, 50.0),
                    3 => ev(PointerPhase::Up, 50.0, 50.0),
                    4 => ev(PointerPhase::Cancel, 50.0, 50.0),
                    _ => InputEvent::Housekeeping,
                };
                send(&mut w, &mut log, &event);
            }
            // End any press still held, then let the owed cancel flush.
            send(&mut w, &mut log, &ev(PointerPhase::Cancel, 50.0, 50.0));
            send(&mut w, &mut log, &InputEvent::Housekeeping);
            let mut open = false;
            for e in &log.events {
                if e.starts_with("down") {
                    assert!(!open, "down while open: {:?}", log.events);
                    open = true;
                } else if e == "cancel" || e.starts_with("up") {
                    assert!(open, "up/cancel without a down: {:?}", log.events);
                    open = false;
                }
            }
            assert!(!open, "a down was left open: {:?}", log.events);
        }
    }

    // --- Double tap ------------------------------------------------------------

    fn double_logic(_: &mut PressLog) -> PressView {
        press_detector(Blank).on_double_tap(|s: &mut PressLog, d| {
            s.events.push(format!(
                "double {} {}",
                d.local_position.x as i32, d.local_position.y as i32
            ))
        })
    }

    /// A 300 px square detector wired with every press callback and
    /// `on_double_tap`, so a press can land well outside the double-tap slop.
    fn double_root() -> RenderRoot<PressLog, PressView> {
        let mut root = RenderRoot::new();
        let mut log = PressLog::default();
        root.rebuild(&mut { double_logic }, &mut log);
        root.layout(Size::new(300.0, 300.0));
        root
    }

    fn double_widget() -> GestureDetectorWidget {
        let view = double_logic(&mut PressLog::default());
        let mut counter = 0u64;
        View::<PressLog>::build(&view, &mut BuildCtx::new(&mut counter))
    }

    /// A still press and release at `(x, y)` through the root.
    fn tap_at(root: &mut RenderRoot<PressLog, PressView>, log: &mut PressLog, x: f64, y: f64) {
        root.event(log, &ev(PointerPhase::Down, x, y));
        root.event(log, &ev(PointerPhase::Up, x, y));
    }

    /// One frame as a shell drives it: rebuild (draining any deferred-callback
    /// flush through `Housekeeping`), then paint at `ms`.
    fn frame(root: &mut RenderRoot<PressLog, PressView>, log: &mut PressLog, ms: f64) -> bool {
        root.rebuild(&mut { double_logic }, log);
        root.paint(&mut NullScene, ft(ms)).needs_frame
    }

    #[test]
    fn without_on_double_tap_a_tap_still_fires_at_the_up_with_no_window() {
        let mut root = press_root();
        let mut log = PressLog::default();
        let mut sink = NullScene;
        root.paint(&mut sink, ft(0.0));
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.paint(&mut sink, ft(16.0));
        root.event(&mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(log.events, vec!["down 10 10", "up 10 10", "tap"]);
        assert!(
            !root.paint(&mut sink, ft(32.0)).needs_frame,
            "no double-tap window keeps a plain detector painting"
        );
        root.rebuild(&mut { press_logic }, &mut log);
        root.paint(&mut sink, ft(400.0));
        root.rebuild(&mut { press_logic }, &mut log);
        assert_eq!(
            log.events.len(),
            3,
            "nothing fires after the window would lapse"
        );
    }

    #[test]
    fn a_second_tap_inside_the_window_fires_double_tap_and_never_tap() {
        let mut root = double_root();
        let mut log = PressLog::default();
        frame(&mut root, &mut log, 0.0);
        tap_at(&mut root, &mut log, 10.0, 10.0);
        assert_eq!(
            log.events,
            vec!["down 10 10", "up 10 10"],
            "the first tap's on_tap is held for the window"
        );
        frame(&mut root, &mut log, 100.0);
        tap_at(&mut root, &mut log, 14.0, 12.0);
        assert_eq!(
            log.events,
            vec![
                "down 10 10",
                "up 10 10",
                "down 14 12",
                "up 14 12",
                "double 14 12"
            ],
            "both presses keep the press-state contract; up precedes double"
        );
        for ms in [200.0, 500.0, 900.0] {
            frame(&mut root, &mut log, ms);
        }
        assert_eq!(log.events.len(), 5, "no tap follows a double tap");
    }

    #[test]
    fn a_second_tap_at_exactly_the_window_still_counts() {
        let mut root = double_root();
        let mut log = PressLog::default();
        frame(&mut root, &mut log, 0.0);
        tap_at(&mut root, &mut log, 10.0, 10.0);
        frame(&mut root, &mut log, DOUBLE_TAP_MS);
        tap_at(&mut root, &mut log, 10.0, 10.0);
        assert_eq!(log.events.last().map(String::as_str), Some("double 10 10"));
        assert!(!log.events.iter().any(|e| e == "tap"), "{:?}", log.events);
    }

    #[test]
    fn a_lone_tap_fires_its_held_tap_once_after_the_window_lapses() {
        let mut root = double_root();
        let mut log = PressLog::default();
        frame(&mut root, &mut log, 0.0);
        tap_at(&mut root, &mut log, 10.0, 10.0);
        frame(&mut root, &mut log, 100.0);
        frame(&mut root, &mut log, 300.0);
        frame(&mut root, &mut log, 300.0);
        assert_eq!(
            log.events,
            vec!["down 10 10", "up 10 10"],
            "300 ms is inside"
        );
        // The paint at 301 ms sees the lapse; the next frame's Housekeeping
        // pass pays the held tap.
        frame(&mut root, &mut log, 301.0);
        assert_eq!(
            log.events,
            vec!["down 10 10", "up 10 10"],
            "paint only owes it"
        );
        frame(&mut root, &mut log, 317.0);
        assert_eq!(log.events, vec!["down 10 10", "up 10 10", "tap"]);
        for ms in [333.0, 600.0, 1000.0] {
            frame(&mut root, &mut log, ms);
        }
        assert_eq!(log.events.len(), 3, "the held tap fires exactly once");
    }

    #[test]
    fn a_press_outside_the_double_tap_slop_fires_the_held_tap_before_its_down() {
        let mut root = double_root();
        let mut log = PressLog::default();
        frame(&mut root, &mut log, 0.0);
        tap_at(&mut root, &mut log, 10.0, 10.0);
        frame(&mut root, &mut log, 100.0);
        // 150 px away: past the 100 px double-tap slop.
        root.event(&mut log, &ev(PointerPhase::Down, 160.0, 10.0));
        assert_eq!(
            log.events,
            vec!["down 10 10", "up 10 10", "tap", "down 160 10"],
            "the owed tap fires before the new press's down"
        );
        root.event(&mut log, &ev(PointerPhase::Up, 160.0, 10.0));
        assert_eq!(
            log.events.len(),
            5,
            "the new tap opens its own window: {:?}",
            log.events
        );
    }

    #[test]
    fn a_press_after_the_window_lapsed_pays_the_held_tap_first() {
        // The lapse is observed by a paint, but the press arrives before any
        // rebuild ran the Housekeeping pass that would have paid it.
        let mut root = double_root();
        let mut log = PressLog::default();
        frame(&mut root, &mut log, 0.0);
        tap_at(&mut root, &mut log, 10.0, 10.0);
        root.paint(&mut NullScene, ft(400.0));
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        assert_eq!(
            log.events,
            vec!["down 10 10", "up 10 10", "tap", "down 10 10"]
        );
        root.event(&mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert!(!log.events.iter().any(|e| e.starts_with("double")));
    }

    #[test]
    fn a_second_press_past_the_touch_slop_cancels_and_fires_neither() {
        let mut root = double_root();
        let mut log = PressLog::default();
        frame(&mut root, &mut log, 0.0);
        tap_at(&mut root, &mut log, 10.0, 10.0);
        frame(&mut root, &mut log, 100.0);
        root.event(&mut log, &ev(PointerPhase::Down, 12.0, 12.0));
        root.event(&mut log, &ev(PointerPhase::Move, 12.0, 40.0));
        root.event(&mut log, &ev(PointerPhase::Up, 12.0, 40.0));
        for ms in [150.0, 500.0, 900.0] {
            frame(&mut root, &mut log, ms);
        }
        assert_eq!(
            log.events,
            vec!["down 10 10", "up 10 10", "down 12 12", "cancel"],
            "no double tap, and the first tap is dropped"
        );
    }

    #[test]
    fn a_second_press_that_long_presses_drops_both_taps() {
        let mut root = double_root();
        let mut log = PressLog::default();
        frame(&mut root, &mut log, 0.0);
        tap_at(&mut root, &mut log, 10.0, 10.0);
        frame(&mut root, &mut log, 100.0);
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        frame(&mut root, &mut log, 150.0);
        frame(&mut root, &mut log, 700.0);
        frame(&mut root, &mut log, 716.0);
        root.event(&mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        for ms in [800.0, 1200.0] {
            frame(&mut root, &mut log, ms);
        }
        assert_eq!(
            log.events,
            vec!["down 10 10", "up 10 10", "down 10 10", "long", "up 10 10"]
        );
    }

    #[test]
    fn the_double_tap_window_requests_frames_until_it_lapses() {
        let mut root = double_root();
        let mut log = PressLog::default();
        frame(&mut root, &mut log, 0.0);
        tap_at(&mut root, &mut log, 10.0, 10.0);
        let mut outcomes = Vec::new();
        for ms in [16.0, 150.0, 300.0, 301.0] {
            outcomes.push(frame(&mut root, &mut log, ms));
        }
        assert_eq!(
            outcomes,
            vec![true; 4],
            "an open window, and the paint that sees it lapse, request frames"
        );
        assert_eq!(log.events, vec!["down 10 10", "up 10 10"]);
        // The Housekeeping pass that pays the held tap owes one frame of its
        // own; after it the detector is at rest.
        frame(&mut root, &mut log, 317.0);
        assert_eq!(log.events, vec!["down 10 10", "up 10 10", "tap"]);
        assert!(
            !frame(&mut root, &mut log, 333.0),
            "after the deferred fire nothing keeps painting"
        );
    }

    #[test]
    fn the_double_tap_window_runs_on_raw_input_time_under_an_animation_time_scale() {
        // At quarter speed 301 ms of raw time is ~75 ms of animation time: a
        // window read off the animation clock would still be open.
        frust_core::anim::with_thread_animation_time_scale(0.25, || {
            let mut root = double_root();
            let mut log = PressLog::default();
            frame(&mut root, &mut log, 1000.0);
            tap_at(&mut root, &mut log, 10.0, 10.0);
            frame(&mut root, &mut log, 1300.0);
            frame(&mut root, &mut log, 1300.0);
            assert_eq!(log.events.len(), 2, "300 ms of raw time is inside");
            frame(&mut root, &mut log, 1301.0);
            frame(&mut root, &mut log, 1317.0);
            assert_eq!(log.events, vec!["down 10 10", "up 10 10", "tap"]);
        });
    }

    #[test]
    fn a_cancel_while_the_window_is_open_owes_the_held_tap_to_housekeeping() {
        let mut w = double_widget();
        let mut log = PressLog::default();
        send(&mut w, &mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        send(&mut w, &mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        let _ = frust_core::take_pending_result_flush();
        let mut unit = ();
        let mut ctx = EventCtx::new(&mut unit, Point::ZERO, Size::new(100.0, 100.0));
        w.event(&mut ctx, &ev(PointerPhase::Cancel, 10.0, 10.0));
        assert!(
            frust_core::take_pending_result_flush(),
            "the owed tap latches the deferred-callback flush"
        );
        assert_eq!(log.events, vec!["down 10 10", "up 10 10"]);
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log.events, vec!["down 10 10", "up 10 10", "tap"]);
        // The window is closed: the next press is a fresh first tap.
        send(&mut w, &mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        send(&mut w, &mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log.events.len(), 5, "{:?}", log.events);
    }

    #[test]
    fn a_stray_up_while_the_window_is_open_fires_nothing_and_keeps_it_open() {
        let mut w = double_widget();
        let mut log = PressLog::default();
        let secondary = frust_core::PointerButton::Secondary;
        send(&mut w, &mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        send(&mut w, &mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        send(&mut w, &mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        send(
            &mut w,
            &mut log,
            &ev_button(PointerPhase::Up, 10.0, 10.0, secondary),
        );
        assert_eq!(log.events, vec!["down 10 10", "up 10 10"]);
        send(&mut w, &mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        send(&mut w, &mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(
            log.events,
            vec![
                "down 10 10",
                "up 10 10",
                "down 10 10",
                "up 10 10",
                "double 10 10"
            ]
        );
    }

    #[test]
    fn a_release_outside_the_bounds_taps_at_once_with_double_tap_wired() {
        let mut w = double_widget();
        let mut log = PressLog::default();
        let small = Size::new(20.0, 20.0);
        send_sized(&mut w, &mut log, small, &ev(PointerPhase::Down, 10.0, 10.0));
        send_sized(&mut w, &mut log, small, &ev(PointerPhase::Up, 21.0, 10.0));
        assert_eq!(
            log.events,
            vec!["down 10 10", "up 21 10", "tap"],
            "an out-of-bounds release cannot start a double tap"
        );
    }

    #[test]
    fn a_second_press_that_leaves_the_bounds_is_no_second_tap() {
        let mut w = double_widget();
        let mut log = PressLog::default();
        let small = Size::new(20.0, 20.0);
        send_sized(&mut w, &mut log, small, &ev(PointerPhase::Down, 10.0, 10.0));
        send_sized(&mut w, &mut log, small, &ev(PointerPhase::Up, 10.0, 10.0));
        send_sized(&mut w, &mut log, small, &ev(PointerPhase::Down, 10.0, 10.0));
        send_sized(&mut w, &mut log, small, &ev(PointerPhase::Move, 21.0, 10.0));
        send_sized(&mut w, &mut log, small, &ev(PointerPhase::Up, 12.0, 10.0));
        assert_eq!(
            log.events,
            vec!["down 10 10", "up 10 10", "down 10 10", "cancel"],
            "the press cancels and fires no double tap; the first tap is dropped"
        );
        // Released back inside, it is a fresh first tap whose window is open.
        send_sized(&mut w, &mut log, small, &ev(PointerPhase::Down, 10.0, 10.0));
        send_sized(&mut w, &mut log, small, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(log.events.last().map(String::as_str), Some("double 10 10"));
    }

    #[test]
    fn with_double_tap_wired_every_tap_down_is_followed_by_exactly_one_up_or_cancel() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..100 {
            let mut root = double_root();
            let mut log = PressLog::default();
            let mut ms = 0.0;
            for _ in 0..40 {
                let event = match next() % 8 {
                    0 => ev(PointerPhase::Down, 50.0, 50.0),
                    1 => ev(PointerPhase::Down, 250.0, 50.0),
                    2 => ev(PointerPhase::Move, 52.0, 52.0),
                    3 => ev(PointerPhase::Up, 50.0, 50.0),
                    4 => ev(PointerPhase::Cancel, 50.0, 50.0),
                    5 => ev(PointerPhase::Move, 50.0, 120.0),
                    _ => {
                        ms += (next() % 200) as f64;
                        frame(&mut root, &mut log, ms);
                        continue;
                    }
                };
                root.event(&mut log, &event);
            }
            root.event(&mut log, &ev(PointerPhase::Cancel, 50.0, 50.0));
            frame(&mut root, &mut log, ms + 1000.0);
            frame(&mut root, &mut log, ms + 1016.0);
            let mut open = false;
            for (i, e) in log.events.iter().enumerate() {
                if e.starts_with("down") {
                    assert!(!open, "down while open: {:?}", log.events);
                    open = true;
                } else if e == "cancel" || e.starts_with("up") {
                    assert!(open, "up/cancel without a down: {:?}", log.events);
                    open = false;
                } else if e.starts_with("double") {
                    assert!(
                        i > 0 && log.events[i - 1].starts_with("up"),
                        "a double tap follows its up: {:?}",
                        log.events
                    );
                }
            }
            assert!(!open, "a down was left open: {:?}", log.events);
        }
    }

    // --- Several contacts ------------------------------------------------------

    /// Contact `slot`'s primary-button `phase` at `(x, y)`, as a touch shell sends it.
    fn touch(slot: u32, phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        InputEvent::PointerContact {
            pointer_id: frust_core::event::PointerId::touch(slot),
            event: frust_core::PointerEvent {
                phase,
                position: Point::new(x, y),
                button: frust_core::PointerButton::Primary,
            },
        }
    }

    /// Every press callback around a pinch detector that logs each scale phase.
    fn nested_pinch_logic(_: &mut PressLog) -> PressView {
        press_detector(crate::pinch::pinch_detector(Blank).on_scale(
            |s: &mut PressLog, e: frust_core::event::ScaleEvent| {
                s.events.push(format!("scale {:?}", e.phase))
            },
        ))
    }

    /// Every press callback around a pan/zoom view that logs each scale it reaches.
    fn nested_pan_zoom_logic(_: &mut PressLog) -> PressView {
        press_detector(
            crate::pan_zoom::pan_zoom(Blank)
                .on_transform(|s: &mut PressLog, t| s.events.push(format!("zoom {:.2}", t.scale))),
        )
    }

    /// A 400 px square root over `logic`.
    fn contact_root(logic: fn(&mut PressLog) -> PressView) -> RenderRoot<PressLog, PressView> {
        let mut root = RenderRoot::new();
        let mut log = PressLog::default();
        root.rebuild(&mut { logic }, &mut log);
        root.layout(Size::new(400.0, 400.0));
        root
    }

    /// One shell frame over `logic`: rebuild (draining a deferred flush through
    /// `Housekeeping`), then paint at `ms`.
    fn contact_frame(
        root: &mut RenderRoot<PressLog, PressView>,
        logic: fn(&mut PressLog) -> PressView,
        log: &mut PressLog,
        ms: f64,
    ) {
        root.rebuild(&mut { logic }, log);
        root.paint(&mut NullScene, ft(ms));
    }

    /// The press-state entries of `log`, without the nested recogniser's own.
    fn press_events(log: &PressLog) -> Vec<&str> {
        log.events
            .iter()
            .map(String::as_str)
            .filter(|e| !e.starts_with("scale") && !e.starts_with("zoom"))
            .collect()
    }

    #[test]
    fn a_nested_pinch_keeps_its_second_finger_and_the_press_is_cancelled() {
        use PointerPhase::{Down, Move, Up};
        let logic = nested_pinch_logic;
        let mut root = contact_root(logic);
        let mut log = PressLog::default();
        contact_frame(&mut root, logic, &mut log, 0.0);
        root.event(&mut log, &touch(0, Down, 100.0, 100.0));
        contact_frame(&mut root, logic, &mut log, 16.0);
        root.event(&mut log, &touch(1, Down, 120.0, 100.0));
        assert_eq!(press_events(&log), ["down 100 100", "cancel"]);
        // The pinch below still owns the second finger: it scales as before.
        contact_frame(&mut root, logic, &mut log, 32.0);
        root.event(&mut log, &touch(1, Move, 160.0, 100.0));
        contact_frame(&mut root, logic, &mut log, 48.0);
        root.event(&mut log, &touch(1, Move, 220.0, 100.0));
        root.event(&mut log, &touch(1, Up, 220.0, 100.0));
        // Frames past the threshold never long-press the cancelled press.
        for ms in [300.0, 600.0, 616.0] {
            contact_frame(&mut root, logic, &mut log, ms);
        }
        root.event(&mut log, &touch(0, Up, 100.0, 100.0));
        contact_frame(&mut root, logic, &mut log, 632.0);
        assert_eq!(
            log.events,
            [
                "down 100 100",
                "cancel",
                "scale Begin",
                "scale Update",
                "scale End"
            ]
        );
    }

    #[test]
    fn a_second_finger_before_the_threshold_on_a_nested_pan_zoom_cancels_the_press() {
        use PointerPhase::{Down, Move, Up};
        fn logic(_: &mut PressLog) -> PressView {
            nested_pan_zoom_logic(&mut PressLog::default())
                .on_hold_progress(|s: &mut PressLog, v| s.events.push(format!("progress {v:.1}")))
        }
        let mut root = contact_root(logic);
        let mut log = PressLog::default();
        contact_frame(&mut root, logic, &mut log, 0.0);
        root.event(&mut log, &touch(0, Down, 100.0, 100.0));
        for ms in [16.0, 200.0, 400.0] {
            contact_frame(&mut root, logic, &mut log, ms);
        }
        root.event(&mut log, &touch(1, Down, 140.0, 100.0));
        assert_eq!(
            press_events(&log),
            ["down 100 100", "cancel", "progress 0.0"],
            "the second finger is no press of its own"
        );
        // The pan/zoom view below still zooms on the two fingers.
        contact_frame(&mut root, logic, &mut log, 416.0);
        root.event(&mut log, &touch(1, Move, 200.0, 100.0));
        contact_frame(&mut root, logic, &mut log, 432.0);
        root.event(&mut log, &touch(1, Move, 260.0, 100.0));
        assert!(
            log.events
                .iter()
                .any(|e| e.starts_with("zoom") && e != "zoom 1.00"),
            "{:?}",
            log.events
        );
        for ms in [500.0, 600.0, 616.0] {
            contact_frame(&mut root, logic, &mut log, ms);
        }
        root.event(&mut log, &touch(1, Up, 260.0, 100.0));
        root.event(&mut log, &touch(0, Up, 100.0, 100.0));
        contact_frame(&mut root, logic, &mut log, 632.0);
        assert_eq!(
            press_events(&log),
            ["down 100 100", "cancel", "progress 0.0"],
            "no long press, and the first finger's release fires nothing"
        );
    }

    #[test]
    fn one_finger_held_on_a_nested_pinch_still_long_presses() {
        use PointerPhase::{Down, Up};
        let logic = nested_pinch_logic;
        let mut root = contact_root(logic);
        let mut log = PressLog::default();
        contact_frame(&mut root, logic, &mut log, 0.0);
        root.event(&mut log, &touch(0, Down, 100.0, 100.0));
        for ms in [16.0, 300.0, 600.0, 616.0] {
            contact_frame(&mut root, logic, &mut log, ms);
        }
        assert_eq!(log.events, ["down 100 100", "long"]);
        root.event(&mut log, &touch(0, Up, 100.0, 100.0));
        assert_eq!(log.events, ["down 100 100", "long", "up 100 100"]);
    }

    #[test]
    fn a_second_finger_after_a_long_press_ends_the_press_with_a_cancel() {
        use PointerPhase::{Down, Up};
        let logic = nested_pinch_logic;
        let mut root = contact_root(logic);
        let mut log = PressLog::default();
        contact_frame(&mut root, logic, &mut log, 0.0);
        root.event(&mut log, &touch(0, Down, 100.0, 100.0));
        for ms in [16.0, 600.0, 616.0] {
            contact_frame(&mut root, logic, &mut log, ms);
        }
        root.event(&mut log, &touch(1, Down, 120.0, 100.0));
        root.event(&mut log, &touch(1, Up, 120.0, 100.0));
        root.event(&mut log, &touch(0, Up, 100.0, 100.0));
        assert_eq!(
            log.events,
            ["down 100 100", "long", "cancel"],
            "exactly one of up or cancel follows the down"
        );
    }

    #[test]
    fn the_first_finger_may_still_pan_after_a_second_finger_cancels_the_press() {
        use PointerPhase::{Down, Move, Up};
        fn logic(_: &mut PressLog) -> PressView {
            nested_pinch_logic(&mut PressLog::default())
                .on_pan_start(|s: &mut PressLog, _| s.events.push("pan start".into()))
                .on_pan_end(|s: &mut PressLog, _| s.events.push("pan end".into()))
        }
        let mut root = contact_root(logic);
        let mut log = PressLog::default();
        contact_frame(&mut root, logic, &mut log, 0.0);
        root.event(&mut log, &touch(0, Down, 100.0, 100.0));
        root.event(&mut log, &touch(1, Down, 120.0, 100.0));
        root.event(&mut log, &touch(1, Up, 120.0, 100.0));
        root.event(&mut log, &touch(0, Move, 100.0, 160.0));
        root.event(&mut log, &touch(0, Up, 100.0, 160.0));
        assert_eq!(
            press_events(&log),
            ["down 100 100", "cancel", "pan start", "pan end"]
        );
    }

    /// A component whose subtree is a pinch detector logging into `0`: its
    /// opt-in into the other contacts sits behind a component boundary.
    struct PinchComp(std::rc::Rc<std::cell::RefCell<Vec<String>>>);
    impl frust_core::Component for PinchComp {
        type State = ();
        fn init(&self) {}
        fn build(&self, _state: &mut ()) -> impl View<()> {
            let log = self.0.clone();
            crate::pinch::pinch_detector(Blank).on_scale(
                move |_: &mut (), e: frust_core::event::ScaleEvent| {
                    log.borrow_mut().push(format!("scale {:?}", e.phase))
                },
            )
        }
    }

    #[test]
    fn a_pinch_behind_a_component_boundary_still_cancels_the_press_and_scales() {
        use PointerPhase::{Down, Move, Up};
        let scales = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let comp_scales = scales.clone();
        let mut logic = move |_: &mut PressLog| {
            press_detector(frust_core::component(PinchComp(comp_scales.clone())))
        };
        let mut root = RenderRoot::new();
        let mut log = PressLog::default();
        root.rebuild(&mut logic, &mut log);
        root.layout(Size::new(400.0, 400.0));
        root.paint(&mut NullScene, ft(0.0));
        root.event(&mut log, &touch(0, Down, 100.0, 100.0));
        root.event(&mut log, &touch(1, Down, 120.0, 100.0));
        root.paint(&mut NullScene, ft(16.0));
        root.event(&mut log, &touch(1, Move, 160.0, 100.0));
        root.paint(&mut NullScene, ft(32.0));
        root.event(&mut log, &touch(1, Move, 220.0, 100.0));
        root.event(&mut log, &touch(1, Up, 220.0, 100.0));
        for ms in [600.0, 616.0] {
            root.rebuild(&mut logic, &mut log);
            root.paint(&mut NullScene, ft(ms));
        }
        root.rebuild(&mut logic, &mut log);
        root.event(&mut log, &touch(0, Up, 100.0, 100.0));
        assert_eq!(log.events, ["down 100 100", "cancel"]);
        assert_eq!(
            *scales.borrow(),
            ["scale Begin", "scale Update", "scale End"]
        );
    }

    #[test]
    fn a_bare_detector_does_not_hear_a_second_finger() {
        // Nothing below opts into the gesture's other contacts, so the root
        // drops the second finger before any widget sees it: the press runs on.
        use PointerPhase::{Down, Up};
        let mut root = contact_root(press_logic);
        let mut log = PressLog::default();
        contact_frame(&mut root, press_logic, &mut log, 0.0);
        root.event(&mut log, &touch(0, Down, 100.0, 100.0));
        root.event(&mut log, &touch(1, Down, 120.0, 100.0));
        for ms in [16.0, 600.0, 616.0] {
            contact_frame(&mut root, press_logic, &mut log, ms);
        }
        root.event(&mut log, &touch(1, Up, 120.0, 100.0));
        root.event(&mut log, &touch(0, Up, 100.0, 100.0));
        assert_eq!(log.events, ["down 100 100", "long", "up 100 100"]);
    }

    #[test]
    fn a_pan_only_detector_never_sees_a_second_finger() {
        use PointerPhase::{Down, Move, Up};
        let mut root = drag_root(|_| wire_pan(GestureDetector::<DragLog, _>(Blank)));
        let mut log = DragLog::default();
        root.event(&mut log, &touch(0, Down, 10.0, 10.0));
        root.event(&mut log, &touch(1, Down, 60.0, 60.0));
        root.event(&mut log, &touch(1, Move, 90.0, 90.0));
        root.event(&mut log, &touch(0, Move, 10.0, 60.0));
        root.event(&mut log, &touch(1, Up, 90.0, 90.0));
        root.event(&mut log, &touch(0, Up, 10.0, 60.0));
        assert_eq!(log.starts.len(), 1);
        assert_eq!(log.starts[0].1.position, Point::new(10.0, 60.0));
        assert!(
            log.updates.is_empty(),
            "only the first finger's moves count: {:?}",
            log.updates.len()
        );
        assert_eq!(log.ends.len(), 1);
        assert!(log.cancels.is_empty());
    }

    /// Logs the long-press and its follow-ups, with the global position.
    fn follow_detector(child: Blank) -> PressView {
        GestureDetector::<PressLog, _>(child)
            .on_long_press(|s: &mut PressLog| s.events.push("long".into()))
            .on_long_press_move_update(|s: &mut PressLog, d: LongPressMoveDetails| {
                s.events.push(format!(
                    "move {} {} g{} {} o{} {}",
                    d.local_position.x as i32,
                    d.local_position.y as i32,
                    d.global_position.x as i32,
                    d.global_position.y as i32,
                    d.offset_from_origin.x as i32,
                    d.offset_from_origin.y as i32
                ))
            })
            .on_long_press_end(|s: &mut PressLog, d: LongPressEndDetails| {
                s.events.push(format!(
                    "end {} {} g{} {}",
                    d.local_position.x as i32,
                    d.local_position.y as i32,
                    d.global_position.x as i32,
                    d.global_position.y as i32
                ))
            })
            .on_long_press_cancel(|s: &mut PressLog| s.events.push("cancel".into()))
    }

    fn follow_logic(_: &mut PressLog) -> PressView {
        follow_detector(Blank)
    }

    #[test]
    fn a_fired_long_press_reports_moves_then_the_end() {
        use PointerPhase::{Down, Move, Up};
        fn padded(_: &mut PressLog) -> crate::PaddingView<PressLog> {
            crate::Padding(crate::EdgeInsets::all(20.0), follow_detector(Blank))
        }
        let mut root = RenderRoot::new();
        let mut log = PressLog::default();
        root.rebuild(&mut { padded }, &mut log);
        root.layout(Size::new(400.0, 400.0));
        let frame = |root: &mut RenderRoot<PressLog, crate::PaddingView<PressLog>>,
                     log: &mut PressLog,
                     ms: f64| {
            root.rebuild(&mut { padded }, log);
            root.paint(&mut NullScene, ft(ms));
        };
        frame(&mut root, &mut log, 0.0);
        root.event(&mut log, &touch(0, Down, 100.0, 100.0));
        for ms in [16.0, 600.0, 616.0] {
            frame(&mut root, &mut log, ms);
        }
        for (x, y) in [(110.0, 100.0), (150.0, 160.0), (60.0, 90.0)] {
            root.event(&mut log, &touch(0, Move, x, y));
        }
        root.event(&mut log, &touch(0, Up, 60.0, 90.0));
        assert_eq!(
            log.events,
            [
                "long",
                "move 90 80 g110 100 o10 0",
                "move 130 140 g150 160 o50 60",
                "move 40 70 g60 90 o-40 -10",
                "end 40 70 g60 90",
            ]
        );
    }

    #[test]
    fn a_second_contact_after_the_fire_cancels_without_an_end() {
        use PointerPhase::{Down, Move, Up};
        // The pinch detector below opts into the second contact so it reaches
        // the detector's broadcast path.
        fn pinch_logic(_: &mut PressLog) -> PressView {
            GestureDetector::<PressLog, _>(
                crate::pinch::pinch_detector(Blank)
                    .on_scale(|_: &mut PressLog, _: frust_core::event::ScaleEvent| {}),
            )
            .on_long_press(|s: &mut PressLog| s.events.push("long".into()))
            .on_long_press_move_update(|s: &mut PressLog, _| s.events.push("move".into()))
            .on_long_press_end(|s: &mut PressLog, _| s.events.push("end".into()))
            .on_long_press_cancel(|s: &mut PressLog| s.events.push("cancel".into()))
        }
        let logic = pinch_logic;
        let mut root = contact_root(logic);
        let mut log = PressLog::default();
        contact_frame(&mut root, logic, &mut log, 0.0);
        root.event(&mut log, &touch(0, Down, 100.0, 100.0));
        for ms in [16.0, 600.0, 616.0] {
            contact_frame(&mut root, logic, &mut log, ms);
        }
        root.event(&mut log, &touch(0, Move, 105.0, 100.0));
        root.event(&mut log, &touch(1, Down, 120.0, 100.0));
        root.event(&mut log, &touch(0, Move, 140.0, 100.0));
        root.event(&mut log, &touch(1, Up, 120.0, 100.0));
        root.event(&mut log, &touch(0, Up, 140.0, 100.0));
        assert_eq!(log.events, ["long", "move", "cancel"]);
    }

    #[test]
    fn a_system_cancel_after_the_fire_owes_the_cancel_callback_once() {
        use PointerPhase::{Cancel, Down};
        let logic = follow_logic;
        let mut root = contact_root(logic);
        let mut log = PressLog::default();
        contact_frame(&mut root, logic, &mut log, 0.0);
        root.event(&mut log, &touch(0, Down, 100.0, 100.0));
        for ms in [16.0, 600.0, 616.0] {
            contact_frame(&mut root, logic, &mut log, ms);
        }
        root.event(&mut log, &touch(0, Cancel, 100.0, 100.0));
        contact_frame(&mut root, logic, &mut log, 632.0);
        assert_eq!(log.events, ["long", "cancel"]);
    }

    // --- Long-press window position and scroll veto -----------------------------

    #[test]
    fn follow_up_details_report_the_window_position_under_nested_offsets() {
        use PointerPhase::{Down, Move, Up};
        type Nested = crate::PaddingView<PressLog>;
        fn nested(_: &mut PressLog) -> Nested {
            crate::Padding(
                crate::EdgeInsets::all(20.0),
                crate::Padding(crate::EdgeInsets::all(30.0), follow_detector(Blank)),
            )
        }
        let mut root: RenderRoot<PressLog, Nested> = RenderRoot::new();
        let mut log = PressLog::default();
        root.rebuild(&mut { nested }, &mut log);
        root.layout(Size::new(400.0, 400.0));
        let frame = |root: &mut RenderRoot<PressLog, Nested>, log: &mut PressLog, ms: f64| {
            root.rebuild(&mut { nested }, log);
            root.paint(&mut NullScene, ft(ms));
        };
        frame(&mut root, &mut log, 0.0);
        root.event(&mut log, &touch(0, Down, 100.0, 100.0));
        for ms in [16.0, 600.0, 616.0] {
            frame(&mut root, &mut log, ms);
        }
        root.event(&mut log, &touch(0, Move, 150.0, 160.0));
        root.event(&mut log, &touch(0, Up, 160.0, 170.0));
        assert_eq!(
            log.events,
            [
                "long",
                "move 100 110 g150 160 o50 60",
                "end 110 120 g160 170"
            ]
        );
    }

    /// Records the ambient scroll veto on the `Down` and resets it on every
    /// `Move`, as a multi-contact recognizer does on its own events.
    struct VetoReset;
    struct VetoResetWidget(Option<Rc<Cell<bool>>>);
    impl<State: 'static> View<State> for VetoReset {
        type Element = VetoResetWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> VetoResetWidget {
            VetoResetWidget(None)
        }
        fn rebuild(
            &self,
            _prev: &Self,
            _element: &mut VetoResetWidget,
            _ctx: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }
    impl Widget for VetoResetWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, _ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            if let InputEvent::PointerContact { event: p, .. } = event {
                match p.phase {
                    PointerPhase::Down => self.0 = crate::scroll::ambient_scroll_veto(),
                    PointerPhase::Move => {
                        if let Some(cell) = &self.0 {
                            cell.set(false);
                        }
                    }
                    _ => {}
                }
            }
            EventResult::Handled
        }
    }

    fn veto_logic(_: &mut PressLog) -> PressView {
        follow_detector(Blank)
    }

    fn veto_reset_logic(_: &mut PressLog) -> PressView {
        GestureDetector::<PressLog, _>(VetoReset)
            .on_long_press_move_update(|s: &mut PressLog, _| s.events.push("move".into()))
    }

    fn pinch_follow_logic(_: &mut PressLog) -> PressView {
        GestureDetector::<PressLog, _>(
            crate::pinch::pinch_detector(Blank)
                .on_scale(|_: &mut PressLog, _: frust_core::event::ScaleEvent| {}),
        )
        .on_long_press_end(|s: &mut PressLog, _| s.events.push("end".into()))
        .on_long_press_cancel(|s: &mut PressLog| s.events.push("cancel".into()))
    }

    /// Press at (100, 100) inside a scroll surface whose veto is `cell`, then
    /// run the frames that fire the long-press.
    fn fire_under_veto(
        logic: fn(&mut PressLog) -> PressView,
        cell: &Rc<Cell<bool>>,
    ) -> (RenderRoot<PressLog, PressView>, PressLog) {
        let mut root = contact_root(logic);
        let mut log = PressLog::default();
        contact_frame(&mut root, logic, &mut log, 0.0);
        crate::scroll::with_scroll_veto(cell, || {
            root.event(&mut log, &touch(0, PointerPhase::Down, 100.0, 100.0))
        });
        for ms in [16.0, 600.0, 616.0] {
            contact_frame(&mut root, logic, &mut log, ms);
        }
        (root, log)
    }

    #[test]
    fn the_veto_is_raised_at_the_fire_and_lowered_after_up() {
        let cell = Rc::new(Cell::new(false));
        let logic = veto_logic;
        let (mut root, mut log) = fire_under_veto(logic, &cell);
        assert!(cell.get(), "raised once the long-press fired");
        root.event(&mut log, &touch(0, PointerPhase::Up, 100.0, 100.0));
        assert!(!cell.get(), "lowered by the press's own Up");
    }

    #[test]
    fn the_veto_is_lowered_after_cancel() {
        let cell = Rc::new(Cell::new(false));
        let (mut root, mut log) = fire_under_veto(veto_logic, &cell);
        assert!(cell.get());
        root.event(&mut log, &touch(0, PointerPhase::Cancel, 100.0, 100.0));
        assert!(!cell.get(), "lowered by the press's own Cancel");
    }

    #[test]
    fn the_veto_is_lowered_once_a_second_contact_has_come_and_gone() {
        use PointerPhase::{Down, Up};
        let cell = Rc::new(Cell::new(false));
        let (mut root, mut log) = fire_under_veto(pinch_follow_logic, &cell);
        assert!(cell.get());
        root.event(&mut log, &touch(1, Down, 120.0, 100.0));
        root.event(&mut log, &touch(1, Up, 120.0, 100.0));
        root.event(&mut log, &touch(0, Up, 100.0, 100.0));
        assert_eq!(log.events, ["cancel"]);
        assert!(!cell.get());
    }

    #[test]
    fn a_press_that_never_fires_leaves_a_raised_veto_untouched() {
        let cell = Rc::new(Cell::new(true));
        let logic = veto_logic;
        let mut root = contact_root(logic);
        let mut log = PressLog::default();
        contact_frame(&mut root, logic, &mut log, 0.0);
        crate::scroll::with_scroll_veto(&cell, || {
            root.event(&mut log, &touch(0, PointerPhase::Down, 100.0, 100.0))
        });
        root.event(&mut log, &touch(0, PointerPhase::Up, 100.0, 100.0));
        assert!(cell.get(), "an early Up writes no cell");
        crate::scroll::with_scroll_veto(&cell, || {
            root.event(&mut log, &touch(0, PointerPhase::Down, 100.0, 100.0))
        });
        root.event(&mut log, &touch(0, PointerPhase::Cancel, 100.0, 100.0));
        assert!(cell.get(), "an early Cancel writes no cell");
    }

    #[test]
    fn a_detector_torn_down_mid_press_leaves_no_veto_raised() {
        let cell = Rc::new(Cell::new(false));
        let view = follow_detector(Blank);
        let mut counter = 0u64;
        let mut w: GestureDetectorWidget =
            View::<PressLog>::build(&view, &mut BuildCtx::new(&mut counter));
        let mut log = PressLog::default();
        let state_any: &mut dyn Any = &mut log;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(100.0, 100.0));
        crate::scroll::with_scroll_veto(&cell, || {
            w.event(&mut ctx, &ev(PointerPhase::Down, 10.0, 10.0));
        });
        w.begin_long_press_tracking(Point::new(10.0, 10.0));
        assert!(cell.get());
        View::<PressLog>::teardown(&view, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(!cell.get(), "teardown lowers the veto the press raised");
        assert!(
            log.events.is_empty(),
            "teardown delivers no terminal callback"
        );
    }

    /// A detector pressed at (50, 50) under a horizontal surface inside a
    /// vertical one, those surfaces' drag holds, and the veto cell both share.
    /// The cells outlive the press, unlike a real surface's, which every
    /// `Down` replaces: only here does a cell left raised show.
    struct DragUnderHolds {
        w: GestureDetectorWidget,
        view: RmView,
        state: Rm,
        across_vertical: DragHold,
        across_horizontal: DragHold,
        live_veto: Rc<Cell<bool>>,
    }

    impl DragUnderHolds {
        fn pressed(view: RmView) -> Self {
            let mut it = Self {
                w: rm_widget(&view),
                view,
                state: Rm::default(),
                across_vertical: DragHold::default(),
                across_horizontal: DragHold::default(),
                live_veto: Rc::default(),
            };
            it.press();
            it
        }

        fn press(&mut self) {
            use crate::scroll::with_axis_scroll_veto;
            let (outer, inner) = (&self.across_horizontal, &self.across_vertical);
            let veto = &self.live_veto;
            with_axis_scroll_veto(ScrollAxis::Vertical, outer, veto, || {
                with_axis_scroll_veto(ScrollAxis::Horizontal, inner, veto, || {
                    let down = ev(PointerPhase::Down, 50.0, 50.0);
                    rm_send(&mut self.w, &mut self.state, &down)
                })
            });
        }

        fn send(&mut self, phase: PointerPhase, x: f64, y: f64) {
            rm_send(&mut self.w, &mut self.state, &ev(phase, x, y));
        }

        /// Whether the horizontal and the vertical surface are held off.
        fn raised(&self) -> (bool, bool) {
            (
                self.across_vertical.is_held(),
                self.across_horizontal.is_held(),
            )
        }
    }

    #[test]
    fn a_recognised_drag_raises_only_the_holds_across_its_axis() {
        for (axis, to, expected) in [
            ("v", (50.0, 80.0), (true, false)),
            ("h", (80.0, 50.0), (false, true)),
            ("pan", (90.0, 90.0), (false, false)),
        ] {
            let mut it = DragUnderHolds::pressed(rm_drag(axis));
            assert_eq!(it.raised(), (false, false), "{axis}: nothing at the Down");
            it.send(PointerPhase::Move, to.0, to.1);
            assert!(matches!(it.w.state, Recognizer::Dragging { .. }), "{axis}");
            assert_eq!(it.raised(), expected, "{axis}: once recognised");
        }
    }

    #[test]
    fn every_end_of_a_drag_lowers_its_holds_and_drops_them() {
        type End = fn(&mut DragUnderHolds);
        let ends: [(&str, End, usize); 5] = [
            ("up", |it| it.send(PointerPhase::Up, 50.0, 80.0), 0),
            ("cancel", |it| it.send(PointerPhase::Cancel, 50.0, 80.0), 0),
            // The new press captures the surfaces afresh.
            ("a second down", DragUnderHolds::press, 2),
            (
                "a secondary release",
                |it| {
                    let up = InputEvent::Pointer(frust_core::PointerEvent {
                        phase: PointerPhase::Up,
                        position: Point::new(50.0, 80.0),
                        button: frust_core::PointerButton::Secondary,
                    });
                    rm_send(&mut it.w, &mut it.state, &up)
                },
                0,
            ),
            (
                "removal",
                |it| {
                    rm_remove(&it.view, &mut it.w, &mut it.state);
                },
                0,
            ),
        ];
        for (name, end, captured) in ends {
            let mut it = DragUnderHolds::pressed(rm_drag("v"));
            it.send(PointerPhase::Move, 50.0, 80.0);
            assert_eq!(it.raised(), (true, false), "{name}");
            end(&mut it);
            assert_eq!(it.raised(), (false, false), "{name} lowers the hold");
            assert_eq!(it.w.drag_hold.surfaces.len(), captured, "{name}");
            assert_eq!(it.w.drag_hold.raised, None, "{name}");
        }
    }

    #[test]
    fn a_drags_hold_and_another_recognizers_veto_are_independent() {
        for left_by_the_other in [false, true] {
            let mut it = DragUnderHolds::pressed(rm_drag("v"));
            it.live_veto.set(true);
            it.send(PointerPhase::Move, 50.0, 80.0);
            it.live_veto.set(false);
            assert_eq!(it.raised(), (true, false), "the other lowers its own");
            it.live_veto.set(left_by_the_other);
            it.send(PointerPhase::Move, 50.0, 85.0);
            assert_eq!(it.live_veto.get(), left_by_the_other, "after a Move");
            it.send(PointerPhase::Up, 50.0, 85.0);
            assert_eq!(it.raised(), (false, false));
            assert_eq!(it.live_veto.get(), left_by_the_other, "after the Up");
        }
    }

    #[test]
    fn a_detector_lowers_only_the_hold_it_raised() {
        let mut it = DragUnderHolds::pressed(rm_drag("v"));
        // Another drag's hold on each surface.
        it.across_vertical.raise();
        it.across_horizontal.raise();
        it.send(PointerPhase::Move, 50.0, 80.0);
        // Two ends in a row: the second has nothing left to lower.
        it.send(PointerPhase::Cancel, 50.0, 80.0);
        rm_remove(&it.view, &mut it.w, &mut it.state);
        assert_eq!(it.raised(), (true, true), "the other's holds stay");
        it.across_vertical.lower();
        it.across_horizontal.lower();
        assert_eq!(it.raised(), (false, false), "and nothing is left over");
    }

    #[test]
    fn a_press_without_a_recognised_drag_writes_no_drag_hold() {
        for view in [rm_drag("v"), rm_press()] {
            let mut it = DragUnderHolds::pressed(view);
            it.across_vertical.raise();
            it.send(PointerPhase::Move, 55.0, 50.0);
            it.send(PointerPhase::Up, 55.0, 50.0);
            assert_eq!(it.raised(), (true, false), "another's hold is left alone");
        }
        let tap_only = DragUnderHolds::pressed(rm_press());
        assert!(tap_only.w.drag_hold.surfaces.is_empty());
    }

    #[test]
    fn an_unwinding_forward_leaves_no_drag_hold_listed() {
        let (hold, veto) = (DragHold::default(), Rc::default());
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crate::scroll::with_axis_scroll_veto(ScrollAxis::Horizontal, &hold, &veto, || {
                assert_eq!(ambient_drag_holds_by_axis().len(), 1);
                assert_eq!(crate::scroll::ambient_scroll_vetoes().len(), 1);
                std::panic::resume_unwind(Box::new(()))
            })
        }));
        assert!(unwound.is_err());
        assert!(ambient_drag_holds_by_axis().is_empty());
        assert!(crate::scroll::ambient_scroll_vetoes().is_empty());
    }

    #[test]
    fn the_veto_survives_a_recognizer_that_resets_it_between_moves() {
        use PointerPhase::{Move, Up};
        let cell = Rc::new(Cell::new(false));
        let (mut root, mut log) = fire_under_veto(veto_reset_logic, &cell);
        assert!(cell.get());
        for x in [105.0, 110.0, 115.0] {
            root.event(&mut log, &touch(0, Move, x, 100.0));
            assert!(
                cell.get(),
                "the scroll surface sees the veto at the next Move"
            );
        }
        root.event(&mut log, &touch(0, Up, 115.0, 100.0));
        assert!(!cell.get());
    }

    #[test]
    fn a_fired_long_press_with_a_follow_up_callback_does_not_fall_back_to_tap() {
        fn logic(_: &mut PressLog) -> PressView {
            GestureDetector::<PressLog, _>(Blank)
                .on_tap(|s: &mut PressLog| s.events.push("tap".into()))
                .on_long_press_end(|s: &mut PressLog, _| s.events.push("end".into()))
        }
        let mut root = contact_root(logic);
        let mut log = PressLog::default();
        contact_frame(&mut root, logic, &mut log, 0.0);
        root.event(&mut log, &touch(0, PointerPhase::Down, 100.0, 100.0));
        for ms in [16.0, 600.0, 616.0] {
            contact_frame(&mut root, logic, &mut log, ms);
        }
        root.event(&mut log, &touch(0, PointerPhase::Up, 100.0, 100.0));
        assert_eq!(log.events, ["end"], "no on_tap after the fired long-press");
    }

    // --- Held modifiers on details ---------------------------------------------

    const ALT_SHIFT: Modifiers = Modifiers {
        alt: true,
        shift: true,
        ..Modifiers::NONE
    };

    #[test]
    fn drag_details_carry_the_held_modifiers() {
        let mut root = drag_root(pan_logic);
        let mut log = DragLog::default();
        root.set_modifiers(Modifiers::ALT);
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Move, 60.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Move, 70.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Up, 70.0, 10.0));
        assert_eq!(log.starts.len(), 1);
        assert_eq!(log.updates.len(), 1);
        assert_eq!(log.ends.len(), 1);
        assert_eq!(log.starts[0].1.modifiers, Modifiers::ALT);
        assert_eq!(log.updates[0].1.modifiers, Modifiers::ALT);
        assert_eq!(log.ends[0].1.modifiers, Modifiers::ALT);
    }

    #[test]
    fn a_chord_change_mid_drag_shows_on_the_next_update() {
        let mut root = drag_root(pan_logic);
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Move, 60.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Move, 65.0, 10.0));
        root.set_modifiers(Modifiers::ALT);
        root.event(&mut log, &ev(PointerPhase::Move, 70.0, 10.0));
        root.set_modifiers(ALT_SHIFT);
        root.event(&mut log, &ev(PointerPhase::Up, 70.0, 10.0));
        assert_eq!(log.starts[0].1.modifiers, Modifiers::NONE);
        assert_eq!(log.updates.len(), 2);
        assert_eq!(log.updates[0].1.modifiers, Modifiers::NONE);
        assert_eq!(log.updates[1].1.modifiers, Modifiers::ALT);
        assert_eq!(
            log.ends[0].1.modifiers, ALT_SHIFT,
            "the end carries the Up's chord"
        );
    }

    #[derive(Default)]
    struct ChordLog {
        seen: Vec<(&'static str, Modifiers)>,
    }

    fn chord_logic(_: &mut ChordLog) -> GestureDetectorView<ChordLog> {
        GestureDetector::<ChordLog, _>(Blank)
            .on_tap_down(|s: &mut ChordLog, d| s.seen.push(("down", d.modifiers)))
            .on_tap_up(|s: &mut ChordLog, d| s.seen.push(("up", d.modifiers)))
            .on_double_tap(|s: &mut ChordLog, d| s.seen.push(("double", d.modifiers)))
    }

    fn chord_root() -> RenderRoot<ChordLog, GestureDetectorView<ChordLog>> {
        let mut root = RenderRoot::new();
        let mut log = ChordLog::default();
        root.rebuild(&mut { chord_logic }, &mut log);
        root.layout(Size::new(100.0, 100.0));
        root
    }

    #[test]
    fn tap_details_carry_the_held_modifiers() {
        let mut root = chord_root();
        let mut log = ChordLog::default();
        root.set_modifiers(Modifiers::SHIFT);
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.set_modifiers(Modifiers::CTRL);
        root.event(&mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(
            log.seen,
            [("down", Modifiers::SHIFT), ("up", Modifiers::CTRL)]
        );
        log.seen.clear();
        root.set_modifiers(Modifiers::ALT);
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(
            log.seen,
            [
                ("down", Modifiers::ALT),
                ("up", Modifiers::ALT),
                ("double", Modifiers::ALT)
            ]
        );
    }

    #[test]
    fn long_press_follow_up_details_carry_the_held_modifiers() {
        use PointerPhase::{Down, Move, Up};
        fn logic(_: &mut ChordLog) -> GestureDetectorView<ChordLog> {
            GestureDetector::<ChordLog, _>(Blank)
                .on_long_press(|_: &mut ChordLog| {})
                .on_long_press_move_update(|s: &mut ChordLog, d: LongPressMoveDetails| {
                    s.seen.push(("move", d.modifiers))
                })
                .on_long_press_end(|s: &mut ChordLog, d: LongPressEndDetails| {
                    s.seen.push(("end", d.modifiers))
                })
        }
        let mut root = RenderRoot::new();
        let mut log = ChordLog::default();
        root.rebuild(&mut { logic }, &mut log);
        root.layout(Size::new(400.0, 400.0));
        let frame = |root: &mut RenderRoot<ChordLog, GestureDetectorView<ChordLog>>,
                     log: &mut ChordLog,
                     ms: f64| {
            root.rebuild(&mut { logic }, log);
            root.paint(&mut NullScene, ft(ms));
        };
        frame(&mut root, &mut log, 0.0);
        root.event(&mut log, &touch(0, Down, 100.0, 100.0));
        for ms in [16.0, 600.0, 616.0] {
            frame(&mut root, &mut log, ms);
        }
        root.set_modifiers(Modifiers::ALT);
        root.event(&mut log, &touch(0, Move, 110.0, 100.0));
        root.set_modifiers(Modifiers::SHIFT);
        root.event(&mut log, &touch(0, Up, 110.0, 100.0));
        assert_eq!(
            log.seen,
            [("move", Modifiers::ALT), ("end", Modifiers::SHIFT)]
        );
    }

    #[test]
    fn details_report_no_modifiers_by_default() {
        let mut root = drag_root(pan_logic);
        let mut log = DragLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Move, 60.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Move, 70.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Up, 70.0, 10.0));
        assert!(
            log.starts
                .iter()
                .all(|(_, d)| d.modifiers == Modifiers::NONE)
        );
        assert!(
            log.updates
                .iter()
                .all(|(_, d)| d.modifiers == Modifiers::NONE)
        );
        assert!(log.ends.iter().all(|(_, d)| d.modifiers == Modifiers::NONE));
        let mut root = chord_root();
        let mut log = ChordLog::default();
        root.event(&mut log, &ev(PointerPhase::Down, 10.0, 10.0));
        root.event(&mut log, &ev(PointerPhase::Up, 10.0, 10.0));
        assert!(log.seen.iter().all(|(_, m)| *m == Modifiers::NONE));
    }

    // --- Removal ---------------------------------------------------------------

    #[derive(Default)]
    struct Rm {
        show: bool,
        log: Vec<&'static str>,
    }

    type RmView = GestureDetectorView<Rm>;

    fn rm_drag(axis: &str) -> RmView {
        let d = GestureDetector::<Rm, _>(Blank);
        match axis {
            "v" => d
                .on_vertical_drag_end(|s: &mut Rm, _| s.log.push("end v"))
                .on_vertical_drag_cancel(|s: &mut Rm| s.log.push("cancel v")),
            "h" => d
                .on_horizontal_drag_end(|s: &mut Rm, _| s.log.push("end h"))
                .on_horizontal_drag_cancel(|s: &mut Rm| s.log.push("cancel h")),
            _ => d
                .on_pan_end(|s: &mut Rm, _| s.log.push("end pan"))
                .on_pan_cancel(|s: &mut Rm| s.log.push("cancel pan")),
        }
    }

    fn rm_press() -> RmView {
        GestureDetector::<Rm, _>(Blank)
            .on_tap_down(|s: &mut Rm, _| s.log.push("down"))
            .on_tap_up(|s: &mut Rm, _| s.log.push("up"))
            .on_tap_cancel(|s: &mut Rm| s.log.push("tap cancel"))
    }

    fn rm_widget(view: &RmView) -> GestureDetectorWidget {
        let mut counter = 0u64;
        View::<Rm>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn rm_send(w: &mut GestureDetectorWidget, state: &mut Rm, event: &InputEvent) {
        let state_any: &mut dyn Any = state;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(100.0, 100.0));
        w.event(&mut ctx, event);
    }

    /// Tear the detector down as a reconciler does, then run what it queued
    /// over `state`, as the owning root or component does after its diff.
    fn rm_remove(
        view: &RmView,
        w: &mut GestureDetectorWidget,
        state: &mut Rm,
    ) -> frust_core::FinalOutcome {
        let mut counter = 0u64;
        let mut ctx = BuildCtx::new(&mut counter);
        View::<Rm>::teardown(view, w, &mut ctx);
        ctx.take_finals().run(state)
    }

    #[test]
    fn a_detector_removed_mid_drag_fires_cancel_once() {
        for (axis, to, expected) in [
            ("v", (50.0, 40.0), "cancel v"),
            ("h", (80.0, 10.0), "cancel h"),
            ("pan", (80.0, 40.0), "cancel pan"),
        ] {
            let view = rm_drag(axis);
            let mut w = rm_widget(&view);
            let mut state = Rm::default();
            rm_send(&mut w, &mut state, &ev(PointerPhase::Down, 50.0, 10.0));
            rm_send(&mut w, &mut state, &ev(PointerPhase::Move, to.0, to.1));
            assert!(state.log.is_empty());
            let outcome = rm_remove(&view, &mut w, &mut state);
            assert_eq!(outcome.ran, 1, "{axis}");
            assert_eq!(state.log, [expected]);
            rm_send(&mut w, &mut state, &InputEvent::Housekeeping);
            assert_eq!(state.log, [expected], "{axis}: paid once");
        }
    }

    #[test]
    fn removed_mid_press_fires_tap_cancel_once() {
        let view = rm_press();
        let mut w = rm_widget(&view);
        let mut state = Rm::default();
        rm_send(&mut w, &mut state, &ev(PointerPhase::Down, 50.0, 50.0));
        rm_remove(&view, &mut w, &mut state);
        assert_eq!(state.log, ["down", "tap cancel"]);
        rm_send(&mut w, &mut state, &InputEvent::Housekeeping);
        assert_eq!(state.log, ["down", "tap cancel"]);
    }

    #[test]
    fn removed_with_a_live_long_press_fires_long_press_cancel_and_lowers_the_veto() {
        let cell = Rc::new(Cell::new(false));
        let view = GestureDetector::<Rm, _>(Blank)
            .on_long_press_end(|s: &mut Rm, _| s.log.push("lp end"))
            .on_long_press_cancel(|s: &mut Rm| s.log.push("lp cancel"));
        let mut w = rm_widget(&view);
        let mut state = Rm::default();
        crate::scroll::with_scroll_veto(&cell, || {
            rm_send(&mut w, &mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        });
        w.begin_long_press_tracking(Point::new(10.0, 10.0));
        assert!(cell.get());
        rm_remove(&view, &mut w, &mut state);
        assert!(!cell.get(), "the veto is lowered");
        assert_eq!(state.log, ["lp cancel"], "no end callback");
    }

    #[test]
    fn removed_with_an_open_double_tap_window_fires_the_held_tap() {
        let view = GestureDetector::<Rm, _>(Blank)
            .on_tap(|s: &mut Rm| s.log.push("tap"))
            .on_double_tap(|s: &mut Rm, _| s.log.push("double"));
        let mut w = rm_widget(&view);
        let mut state = Rm::default();
        rm_send(&mut w, &mut state, &ev(PointerPhase::Down, 50.0, 50.0));
        rm_send(&mut w, &mut state, &ev(PointerPhase::Up, 50.0, 50.0));
        assert!(state.log.is_empty(), "the tap is held by the window");
        rm_remove(&view, &mut w, &mut state);
        assert_eq!(state.log, ["tap"]);
    }

    #[test]
    fn removed_before_the_drag_started_fires_no_drag_callback() {
        let view = rm_drag("v");
        let mut w = rm_widget(&view);
        let mut state = Rm::default();
        rm_send(&mut w, &mut state, &ev(PointerPhase::Down, 50.0, 10.0));
        rm_send(&mut w, &mut state, &ev(PointerPhase::Move, 50.0, 12.0));
        let outcome = rm_remove(&view, &mut w, &mut state);
        assert_eq!(outcome.ran, 0);
        assert!(state.log.is_empty());
    }

    fn rm_swap_logic(s: &mut Rm) -> AnyView<Rm> {
        if s.show {
            AnyView::new(rm_drag("v"))
        } else {
            AnyView::new(Blank)
        }
    }

    #[test]
    fn removed_through_an_any_view_type_swap_fires_cancel_once() {
        let mut root: RenderRoot<Rm, AnyView<Rm>> = RenderRoot::new();
        let mut state = Rm {
            show: true,
            ..Rm::default()
        };
        root.rebuild(&mut { rm_swap_logic }, &mut state);
        root.layout(Size::new(100.0, 100.0));
        root.event(&mut state, &ev(PointerPhase::Down, 50.0, 10.0));
        root.event(&mut state, &ev(PointerPhase::Move, 50.0, 40.0));
        state.show = false;
        root.rebuild(&mut { rm_swap_logic }, &mut state);
        assert_eq!(state.log, ["cancel v"]);
        root.rebuild(&mut { rm_swap_logic }, &mut state);
        assert_eq!(state.log, ["cancel v"], "delivered once");
    }

    #[test]
    fn removed_after_a_synthesized_cancel_fires_each_callback_once() {
        let view = rm_drag("v").on_tap_cancel(|s: &mut Rm| s.log.push("tap cancel"));
        let run = |cancel_first: bool| {
            let mut w = rm_widget(&view);
            let mut state = Rm::default();
            rm_send(&mut w, &mut state, &ev(PointerPhase::Down, 50.0, 10.0));
            rm_send(&mut w, &mut state, &ev(PointerPhase::Move, 50.0, 40.0));
            if cancel_first {
                // The pod's synthesized Cancel runs over throwaway state.
                let mut unit = ();
                let mut ctx = EventCtx::new(&mut unit, Point::ZERO, Size::new(100.0, 100.0));
                w.event(&mut ctx, &ev(PointerPhase::Cancel, 50.0, 40.0));
            }
            rm_remove(&view, &mut w, &mut state);
            rm_send(&mut w, &mut state, &InputEvent::Housekeeping);
            state.log
        };
        let direct = run(false);
        assert_eq!(direct.iter().filter(|e| **e == "cancel v").count(), 1);
        assert_eq!(run(true), direct);
    }

    #[test]
    fn removed_after_a_cancel_already_paid_fires_nothing() {
        let view = rm_drag("v").on_tap_cancel(|s: &mut Rm| s.log.push("tap cancel"));
        let mut w = rm_widget(&view);
        let mut state = Rm::default();
        rm_send(&mut w, &mut state, &ev(PointerPhase::Down, 50.0, 10.0));
        rm_send(&mut w, &mut state, &ev(PointerPhase::Move, 50.0, 40.0));
        rm_send(&mut w, &mut state, &ev(PointerPhase::Cancel, 50.0, 40.0));
        rm_send(&mut w, &mut state, &InputEvent::Housekeeping);
        let paid = state.log.clone();
        assert!(!paid.is_empty());
        let outcome = rm_remove(&view, &mut w, &mut state);
        assert_eq!(outcome.ran, 0);
        assert_eq!(state.log, paid);
    }

    /// A leaf that claims the axes in its shared cell on every pointer `Down`.
    struct ClaimOnDown(Rc<Cell<DragAxes>>);
    struct ClaimOnDownWidget(Rc<Cell<DragAxes>>);
    impl<State: 'static> View<State> for ClaimOnDown {
        type Element = ClaimOnDownWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> ClaimOnDownWidget {
            ClaimOnDownWidget(Rc::clone(&self.0))
        }
        fn rebuild(
            &self,
            _: &Self,
            _: &mut ClaimOnDownWidget,
            _: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }
    impl Widget for ClaimOnDownWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, _ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            match event {
                InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                    claim_drag(self.0.get());
                    EventResult::Handled
                }
                _ => EventResult::Ignored,
            }
        }
    }

    fn built(view: &GestureDetectorView<TapState>) -> GestureDetectorWidget {
        let mut counter = 0u64;
        View::<TapState>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn collected(w: &GestureDetectorWidget) -> DragAxes {
        w.drag_claim_cell
            .as_ref()
            .expect("a drag detector hosts a cell")
            .get()
            .axes
    }

    #[test]
    fn a_claim_below_lands_in_the_nearest_detectors_cell() {
        let axes = Rc::new(Cell::new(DragAxes::HORIZONTAL));
        let view = GestureDetector::<TapState, _>(ClaimOnDown(Rc::clone(&axes)))
            .on_vertical_drag_start(|_: &mut TapState, _| {});
        let mut w = built(&view);
        dispatch(
            &mut w,
            &mut TapState::default(),
            &ev(PointerPhase::Down, 10.0, 10.0),
        );
        assert_eq!(collected(&w), DragAxes::HORIZONTAL);
    }

    #[test]
    fn claims_from_two_claimants_union_in_the_cell() {
        let axes = Rc::new(Cell::new(DragAxes::VERTICAL));
        let inner = GestureDetector::<TapState, _>(ClaimOnDown(Rc::clone(&axes)))
            .on_horizontal_drag_update(|_: &mut TapState, _| {});
        let view =
            GestureDetector::<TapState, _>(inner).on_vertical_drag_start(|_: &mut TapState, _| {});
        let mut w = built(&view);
        dispatch(
            &mut w,
            &mut TapState::default(),
            &ev(PointerPhase::Down, 10.0, 10.0),
        );
        assert_eq!(collected(&w), DragAxes::BOTH);
    }

    #[test]
    fn a_tap_only_detector_hosts_no_cell() {
        let axes = Rc::new(Cell::new(DragAxes::BOTH));
        let view = GestureDetector::<TapState, _>(ClaimOnDown(Rc::clone(&axes)))
            .on_tap(|s: &mut TapState| s.taps += 1);
        let mut w = built(&view);
        dispatch(
            &mut w,
            &mut TapState::default(),
            &ev(PointerPhase::Down, 10.0, 10.0),
        );
        assert!(w.drag_claim_cell.is_none());
    }

    #[test]
    fn the_cell_is_replaced_on_the_next_press() {
        let axes = Rc::new(Cell::new(DragAxes::HORIZONTAL));
        let view = GestureDetector::<TapState, _>(ClaimOnDown(Rc::clone(&axes)))
            .on_pan_update(|_: &mut TapState, _| {});
        let mut w = built(&view);
        let mut state = TapState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 10.0, 10.0));
        let first = Rc::clone(w.drag_claim_cell.as_ref().expect("first press cell"));
        axes.set(DragAxes::NONE);
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        let second = w.drag_claim_cell.as_ref().expect("second press cell");
        assert!(!Rc::ptr_eq(&first, second));
        assert!(collected(&w).is_empty());
        assert_eq!(first.get().axes, DragAxes::HORIZONTAL);
    }

    #[test]
    fn secondary_tap_details_new_stores_both_arguments() {
        let details = SecondaryTapDetails::new(Point::new(3.0, 4.0), Modifiers::ALT);
        assert_eq!(details.local_position, Point::new(3.0, 4.0));
        assert_eq!(details.modifiers, Modifiers::ALT);
    }

    // --- Pointer details -------------------------------------------------------

    #[derive(Default)]
    struct PenState {
        seen: Vec<(&'static str, PointerDetails)>,
        taps: u32,
    }

    impl PenState {
        fn take(&mut self) -> Vec<(&'static str, PointerDetails)> {
            std::mem::take(&mut self.seen)
        }
    }

    const TILT: frust_core::event::PenTilt = frust_core::event::PenTilt {
        tilt: 0.5,
        orientation: -1.0,
    };

    fn pen(pressure: f32) -> PointerDetails {
        PointerDetails::new(PointerTool::Pen)
            .with_pressure(pressure)
            .with_tilt(TILT)
    }

    fn finger() -> PointerDetails {
        PointerDetails::new(PointerTool::Finger)
    }

    fn mouse() -> PointerDetails {
        PointerDetails::new(PointerTool::Mouse)
    }

    fn primary(phase: PointerPhase, x: f64, y: f64) -> frust_core::PointerEvent {
        frust_core::PointerEvent {
            phase,
            position: Point::new(x, y),
            button: frust_core::PointerButton::Primary,
        }
    }

    fn pen_ev(phase: PointerPhase, x: f64, y: f64, pressure: f32) -> InputEvent {
        InputEvent::PointerContactDetailed {
            pointer_id: PointerId::touch(0),
            event: primary(phase, x, y),
            details: pen(pressure),
        }
    }

    fn finger_ev(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        InputEvent::PointerContact {
            pointer_id: PointerId::touch(0),
            event: primary(phase, x, y),
        }
    }

    type PenRoot = RenderRoot<PenState, GestureDetectorView<PenState>>;

    fn pen_root(
        mut logic: impl FnMut(&mut PenState) -> GestureDetectorView<PenState>,
    ) -> (PenRoot, PenState) {
        let mut root = RenderRoot::new();
        let mut state = PenState::default();
        root.rebuild(&mut logic, &mut state);
        root.layout(Size::new(100.0, 100.0));
        (root, state)
    }

    fn pen_pan_logic(behavior: DragStartBehavior) -> GestureDetectorView<PenState> {
        GestureDetector::<PenState, _>(Blank)
            .drag_start_behavior(behavior)
            .on_pan_start(|s: &mut PenState, d| s.seen.push(("start", d.pointer)))
            .on_pan_update(|s: &mut PenState, d| s.seen.push(("update", d.pointer)))
            .on_pan_end(|s: &mut PenState, d| s.seen.push(("end", d.pointer)))
    }

    #[test]
    fn a_pen_pan_reports_each_events_pressure_and_tilt() {
        let (mut root, mut state) = pen_root(|_| pen_pan_logic(DragStartBehavior::Start));
        root.event(&mut state, &pen_ev(PointerPhase::Down, 10.0, 10.0, 0.3));
        root.event(&mut state, &pen_ev(PointerPhase::Move, 10.0, 60.0, 0.7));
        root.event(&mut state, &pen_ev(PointerPhase::Move, 10.0, 70.0, 0.8));
        root.event(&mut state, &pen_ev(PointerPhase::Up, 10.0, 70.0, 0.1));
        assert_eq!(
            state.take(),
            vec![("start", pen(0.7)), ("update", pen(0.8)), ("end", pen(0.1))]
        );
    }

    #[test]
    fn a_start_reported_at_the_down_carries_the_downs_details() {
        let (mut root, mut state) = pen_root(|_| pen_pan_logic(DragStartBehavior::Down));
        root.event(&mut state, &pen_ev(PointerPhase::Down, 10.0, 10.0, 0.3));
        root.event(&mut state, &pen_ev(PointerPhase::Move, 10.0, 60.0, 0.7));
        root.event(&mut state, &pen_ev(PointerPhase::Up, 10.0, 60.0, 0.1));
        assert_eq!(
            state.take(),
            vec![("start", pen(0.3)), ("update", pen(0.7)), ("end", pen(0.1))]
        );
    }

    #[test]
    fn a_finger_pan_reports_no_pressure_or_tilt() {
        let (mut root, mut state) = pen_root(|_| pen_pan_logic(DragStartBehavior::Start));
        root.event(&mut state, &finger_ev(PointerPhase::Down, 10.0, 10.0));
        root.event(&mut state, &finger_ev(PointerPhase::Move, 10.0, 60.0));
        root.event(&mut state, &finger_ev(PointerPhase::Move, 10.0, 70.0));
        root.event(&mut state, &finger_ev(PointerPhase::Up, 10.0, 70.0));
        assert_eq!(
            state.take(),
            vec![("start", finger()), ("update", finger()), ("end", finger())]
        );
    }

    fn taps_logic(_: &mut PenState) -> GestureDetectorView<PenState> {
        GestureDetector::<PenState, _>(Blank)
            .on_tap(|s: &mut PenState| s.taps += 1)
            .on_tap_down(|s: &mut PenState, d| s.seen.push(("down", d.pointer)))
            .on_tap_up(|s: &mut PenState, d| s.seen.push(("up", d.pointer)))
            .on_double_tap(|s: &mut PenState, d| s.seen.push(("double", d.pointer)))
    }

    #[test]
    fn a_double_tap_reports_the_second_taps_up() {
        let (mut root, mut state) = pen_root(taps_logic);
        let mut sink = NullScene;
        root.paint(&mut sink, ft(0.0));
        root.event(&mut state, &pen_ev(PointerPhase::Down, 10.0, 10.0, 0.2));
        root.event(&mut state, &pen_ev(PointerPhase::Up, 10.0, 10.0, 0.4));
        root.paint(&mut sink, ft(100.0));
        root.event(&mut state, &pen_ev(PointerPhase::Down, 10.0, 10.0, 0.5));
        root.event(&mut state, &pen_ev(PointerPhase::Up, 10.0, 10.0, 0.6));
        assert_eq!(
            state.take(),
            vec![
                ("down", pen(0.2)),
                ("up", pen(0.4)),
                ("down", pen(0.5)),
                ("up", pen(0.6)),
                ("double", pen(0.6)),
            ]
        );
        assert_eq!(state.taps, 0);
    }

    #[test]
    fn a_delayed_tap_follows_the_details_of_its_own_up() {
        let (mut root, mut state) = pen_root(taps_logic);
        let mut sink = NullScene;
        root.paint(&mut sink, ft(0.0));
        root.event(&mut state, &pen_ev(PointerPhase::Down, 10.0, 10.0, 0.2));
        root.event(&mut state, &pen_ev(PointerPhase::Up, 10.0, 10.0, 0.4));
        root.paint(&mut sink, ft(400.0));
        root.rebuild(&mut taps_logic, &mut state);
        assert_eq!(state.taps, 1, "the window lapsed");
        assert_eq!(state.take(), vec![("down", pen(0.2)), ("up", pen(0.4))]);
    }

    #[test]
    fn a_tap_flushed_by_another_contact_leaves_each_contacts_details_apart() {
        fn logic(_: &mut PenState) -> GestureDetectorView<PenState> {
            GestureDetector::<PenState, _>(Blank)
                .on_tap(|s: &mut PenState| {
                    let last = s.seen.last().expect("an up came first").1;
                    s.seen.push(("tap", last));
                })
                .on_tap_down(|s: &mut PenState, d| s.seen.push(("down", d.pointer)))
                .on_tap_up(|s: &mut PenState, d| s.seen.push(("up", d.pointer)))
                .on_double_tap(|_: &mut PenState, _| {})
        }
        let (mut root, mut state) = pen_root(logic);
        root.event(&mut state, &pen_ev(PointerPhase::Down, 10.0, 10.0, 0.2));
        root.event(&mut state, &pen_ev(PointerPhase::Up, 10.0, 10.0, 0.4));
        // A mouse press past the double-tap slop pays the held tap first.
        root.event(&mut state, &ev(PointerPhase::Down, 90.0, 90.0));
        assert_eq!(
            state.take(),
            vec![
                ("down", pen(0.2)),
                ("up", pen(0.4)),
                ("tap", pen(0.4)),
                ("down", mouse()),
            ]
        );
    }

    #[test]
    fn long_press_move_and_end_report_their_own_events() {
        fn logic(_: &mut PenState) -> GestureDetectorView<PenState> {
            GestureDetector::<PenState, _>(Blank)
                .on_long_press_move_update(|s: &mut PenState, d| s.seen.push(("move", d.pointer)))
                .on_long_press_end(|s: &mut PenState, d| s.seen.push(("end", d.pointer)))
        }
        let (mut root, mut state) = pen_root(logic);
        let mut sink = NullScene;
        root.event(&mut state, &pen_ev(PointerPhase::Down, 10.0, 10.0, 0.3));
        root.paint(&mut sink, ft(0.0));
        root.paint(&mut sink, ft(600.0));
        root.rebuild(&mut logic, &mut state);
        root.event(&mut state, &pen_ev(PointerPhase::Move, 12.0, 10.0, 0.7));
        root.event(&mut state, &pen_ev(PointerPhase::Up, 12.0, 10.0, 0.1));
        assert_eq!(state.take(), vec![("move", pen(0.7)), ("end", pen(0.1))]);
    }

    #[test]
    fn a_mouse_press_reports_the_mouse() {
        let (mut root, mut state) = pen_root(taps_logic);
        root.event(&mut state, &ev(PointerPhase::Down, 10.0, 10.0));
        root.event(&mut state, &ev(PointerPhase::Up, 10.0, 10.0));
        assert_eq!(state.take(), vec![("down", mouse()), ("up", mouse())]);
    }

    #[test]
    fn a_secondary_tap_reports_its_contact() {
        fn logic(_: &mut PenState) -> GestureDetectorView<PenState> {
            GestureDetector::<PenState, _>(Blank)
                .on_secondary_tap(|s: &mut PenState, d| s.seen.push(("secondary", d.pointer)))
        }
        let (mut root, mut state) = pen_root(logic);
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            let event = frust_core::PointerEvent {
                button: frust_core::PointerButton::Secondary,
                ..primary(phase, 10.0, 10.0)
            };
            root.event(
                &mut state,
                &InputEvent::PointerContactDetailed {
                    pointer_id: PointerId::touch(0),
                    event,
                    details: pen(0.5),
                },
            );
        }
        assert_eq!(state.take(), vec![("secondary", pen(0.5))]);
    }

    #[test]
    fn secondary_tap_details_are_the_mouses_until_replaced() {
        let details = SecondaryTapDetails::new(Point::new(3.0, 4.0), Modifiers::ALT);
        assert_eq!(details.pointer, mouse());
        let replaced = details.with_pointer(pen(0.5));
        assert_eq!(replaced.pointer, pen(0.5));
        assert_eq!(replaced.local_position, details.local_position);
        assert_eq!(replaced.modifiers, details.modifiers);
    }
}
