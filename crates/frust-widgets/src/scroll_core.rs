//! The scroll surface core: the drag, fling, overscroll, nested-claim and
//! programmatic-scroll machinery every scroll surface shares, written once.
//!
//! [`crate::ScrollView`]'s [`crate::ScrollWidget`] and [`crate::ListView`]'s
//! [`crate::ListViewWidget`] used to carry near-verbatim copies of this — the
//! per-move drag accumulator and its edge pull, the takeover at
//! [`TOUCH_SLOP`] with its innermost-wins claim and live multi-contact veto,
//! the legacy fling and release-settle, the generic ballistic driver, the
//! controller attach/drain/publish plumbing and the one-event-late `on_scroll`
//! rule — kept in step by hand. Now each surface is a thin owner of its own
//! geometry (viewport and content measurement, child origins, list windowing)
//! around one [`ScrollSurfaceCore`], and the logic lives here as
//! [`ScrollSurface`]'s provided methods.
//!
//! # State and logic, split
//!
//! [`ScrollSurfaceCore`] owns every piece of state the machinery needs except
//! the scroll *position* itself. The two surfaces store a past-edge pull
//! differently, and on purpose: a `ScrollWidget` lets its one `offset` run out
//! of range, while a `ListViewWidget` keeps its windowing offset clamped (it is
//! item-index math) and carries the displacement in a separate `overscroll`.
//! Unifying the two would change the floating-point arithmetic each one's
//! drag, settle and ballistic paths perform, so the position stays with its
//! owner and [`ScrollSurface`]'s required methods are the narrow seam the core
//! reads and writes it through — [`ScrollSurface::pixels`],
//! [`ScrollSurface::displacement`], [`ScrollSurface::set_allowed_position`],
//! [`ScrollSurface::decay_displacement`] and friends — each implemented with
//! exactly the operations that owner always used.
//!
//! The behavioral contract is unchanged and documented where it always was:
//! `scroll.rs`'s module docs (*Physics seam*, *Gesture takeover*, *Nested
//! scrolling*, *Multi-contact veto*, *Fling driver*, *Programmatic
//! scrolling*) and `docs/WIDGETS_ARCHITECTURE.md`'s *Scroll Physics*. The
//! nested drag claim a surface hosts around its `Down` forward is
//! `crate::drag_claim`'s: the cross-axis part always passes up, the part on
//! the surface's own axis only when its takeover will not fire on this press
//! ([`ScrollSurfaceCore::takes_no_drag`], one decision the takeover reads
//! too). That is a direction-free `Down` snapshot, so a surface that yields
//! only one direction at its edge still hides its own-axis claims. Under a
//! detector that opted into `defer_to_nested_drags()`, a surface with
//! nothing to scroll, at rest at the `Down`, whose content claimed its own
//! axis decides not to take the press even on a physics that would
//! rubber-band it. An exclusive claim on the surface's own axis
//! (`claim_drag_exclusive`) decides the same for any surface at rest at the
//! `Down`, whatever its content or the hosts above.
//!
//! # Programmatic notifications
//!
//! A controller command or tween moves the position from layout or paint,
//! which carry no [`EventCtx`] to fire `on_scroll` through. The notification is
//! recorded ([`ScrollSurfaceCore::pending_scroll_notify`]) and delivered on the
//! next event; a jump that moved anything, **and every frame a controller
//! tween advances, up to and including the frame it lands on**, also owes a
//! flush ([`ScrollSurfaceCore::scroll_notify_owed`]), so the paint that sees
//! it raises [`frust_core::mark_pending_result_flush`] and the very next
//! frame's `Housekeeping` event delivers it — a programmatic move has no user
//! event of its own to ride. A release fling or settle keeps the plain
//! one-event-late rule while it runs: the finger that started it is the event
//! stream it answers to. The frame it comes to rest on owes the same flush
//! ([`ScrollSurfaceCore::rest_notify_armed`]), since no further event may ever
//! arrive, so the rest of a motion that runs to its end is heard. A press that
//! interrupts one is not covered: its `Down` delivers the pending position and
//! halts the motion, and if that leaves the surface past an edge and the press
//! never drags, layout's clamp returns it to range with no `on_scroll`.

use std::cell::Cell;
use std::rc::Rc;

use frust_core::{
    EventCtx, EventResult, FLING_STOP, FrameTime, InputEvent, PaintCtx, PaintScene, PointerEvent,
    PointerPhase, ScrollAxis, ScrollDelta, TOUCH_SLOP, VelocityTracker, WHEEL_LINE_PX, fling_decay,
    fling_displacement,
};
use frust_theme::{MotionScheme, Theme};
use kurbo::{Affine, Point, Size, Vec2};

use crate::authoring::{ErasedArgCallback, ErasedCallback, presses};
use crate::drag_claim::{DragAxes, DragClaim, claim_drag_up, with_drag_claim};
use crate::physics::effect::OverscrollEffect;
use crate::physics::simulation::TweenSimulation;
use crate::physics::{
    MOMENTUM_RETAIN_VELOCITY_THRESHOLD_FACTOR, ScrollMetrics, ScrollPhysics, Simulation,
    default_overscroll_effect, default_physics,
};
use crate::scroll::{
    DragHold, InnerScrollState, METRICS_FALLBACK_DPR, SETTLE_DECAY, SETTLE_STOP_PX, ScrollInfo,
    ambient_scroll_claim, crossed_refresh_trigger, inner_claim_state, stretch_about_edge,
    with_axis_scroll_veto, with_scroll_claim,
};
use crate::scroll_controller::{
    AnimateTo, ControllerCommand, ItemAlignment, ScrollBinding, ScrollCommand, ScrollController,
    ScrollToItem,
};
use crate::scrollbar::{BarEvent, ScrollbarShow, ScrollbarState, ScrollbarStyle};

/// A running [`Simulation`] and the frame clock it is measured from — the
/// state behind the generic ballistic driver ([`ScrollSurface::drive_ballistic`])
/// a release fling, a release spring and a controller tween all run through.
pub(crate) struct BallisticState {
    /// The physics-built curve, in **seconds** from its own start.
    pub(crate) sim: Box<dyn Simulation>,
    /// The frame time the first paint-time pump seeded, or `None` before it —
    /// the same zero-delta seeding convention `last_anim` uses, so the release
    /// itself (which carries no clock) never has to guess a start.
    pub(crate) start: Option<FrameTime>,
}

impl BallisticState {
    /// Seconds elapsed at frame time `now`; `0.0` until the clock is seeded.
    pub(crate) fn elapsed_secs(&self, now: FrameTime) -> f64 {
        match self.start {
            Some(start) => now.saturating_sub(start).as_secs_f64(),
            None => 0.0,
        }
    }
}

/// The component of `point` along `axis` (event-space projection only — the
/// owner's geometry decides what the position means on screen).
fn axis_along(axis: ScrollAxis, point: Point) -> f64 {
    match axis {
        ScrollAxis::Vertical => point.y,
        ScrollAxis::Horizontal => point.x,
    }
}

/// The drag axis a surface scrolling along `axis` takes.
fn drag_axes_along(axis: ScrollAxis) -> DragAxes {
    match axis {
        ScrollAxis::Vertical => DragAxes::VERTICAL,
        ScrollAxis::Horizontal => DragAxes::HORIZONTAL,
    }
}

/// Report `moved` px of this pass's position change along `axis` as consumed
/// scroll ([`EventCtx::report_scroll_consumed`]); nothing when it is zero.
fn report_consumed(ctx: &mut EventCtx, axis: ScrollAxis, moved: f64) {
    if moved == 0.0 {
        return;
    }
    ctx.report_scroll_consumed(match axis {
        ScrollAxis::Vertical => Vec2::new(0.0, moved),
        ScrollAxis::Horizontal => Vec2::new(moved, 0.0),
    });
}

/// A wheel `delta`'s travel along `axis` in logical px (a line is
/// [`WHEEL_LINE_PX`]).
fn axis_wheel_delta(axis: ScrollAxis, delta: &ScrollDelta) -> f64 {
    match (axis, delta) {
        (ScrollAxis::Vertical, ScrollDelta::Lines(_, y)) => y * WHEEL_LINE_PX,
        (ScrollAxis::Vertical, ScrollDelta::Pixels(_, y)) => *y,
        (ScrollAxis::Horizontal, ScrollDelta::Lines(x, _)) => x * WHEEL_LINE_PX,
        (ScrollAxis::Horizontal, ScrollDelta::Pixels(x, _)) => *x,
    }
}

/// Every piece of scroll-surface state except the position itself (see the
/// [module docs](self)): the installed physics and overscroll effect, the
/// drag accumulator and edge pull, the per-gesture takeover/claim/veto state,
/// post-release motion, the frame clocks, the observation callbacks and the
/// controller binding.
///
/// `pub` only so an owner's test-build `Deref` can name it — the module is
/// private, so nothing outside this crate can reach the type, and every field
/// and method is crate-visible at most.
pub struct ScrollSurfaceCore {
    /// The axis pointer travel and wheel deltas are read along.
    axis: ScrollAxis,
    /// The installed scroll physics — [`crate::physics::default_physics`]'s
    /// platform-adaptive choice unless the view names one. `Rc`, not `Box`:
    /// every [`ScrollPhysics`] method takes `&self`, so a shared, immutable
    /// handle is both cheap to (re)install on rebuild (a `Rc::clone`, where
    /// `Box<dyn ScrollPhysics>` isn't `Clone`) and sufficient. Survives a
    /// rebuild whose view carries no `.physics(...)` call untouched (see
    /// [`ScrollSurfaceCore::install`]).
    pub(crate) physics: Rc<dyn ScrollPhysics>,
    /// How past-edge pull is visualized —
    /// [`crate::physics::default_overscroll_effect`]'s platform pairing unless
    /// the view names one. Read at paint alone, never by layout or the physics.
    pub(crate) effect: OverscrollEffect,
    /// The signed pull past an edge, in [`ScrollInfo::overscroll`]'s sense:
    /// **negative past the leading edge**, positive past the trailing one,
    /// `0.0` in range. The displacement the physics *allowed* plus whatever
    /// [`ScrollPhysics::apply_boundary_conditions`] *rejected* while the
    /// position was pinned at the edge — so a clamping physics, whose position
    /// never leaves range, still reports how hard the finger is pulling. Under
    /// a physics that rejects nothing (`Bouncing`,
    /// [`RubberBand`](crate::RubberBand)) it is exactly the displacement.
    ///
    /// Re-derived from [`ScrollSurfaceCore::drag_position`] on every drag move
    /// (never summed across moves, which would strand a rejected pull the
    /// finger has since eased back), re-seeded from the live displacement on
    /// `Down`, re-derived on every ballistic pump, decayed by the
    /// release-settle, and zeroed by the wheel/`Cancel` hard clamps and every
    /// controller command. A ballistic that ends with a pull outstanding hands
    /// it to the settle ([`ScrollSurface::settle_ballistic_residual`]).
    pub(crate) edge_pull: f64,
    /// The physics-mapped drag position accumulated during an active scroll
    /// drag, **before** boundary rejection, in the owner's
    /// [`ScrollSurface::pixels`] space: seeded from it at takeover (so a regrab
    /// mid-bounce continues from what is on screen), advanced by each move's
    /// mapped delta ([`ScrollSurface::apply_drag_offset`]), and re-seeded by
    /// every controller command. It runs off past the edge under a clamping
    /// physics — which is exactly what lets a pinned surface still report how
    /// hard the finger is pulling.
    pub(crate) drag_position: f64,
    /// The surface's pixels when the current scroll drag began, so a release
    /// can tell whether the drag moved the offset at all.
    pub(crate) drag_began_at: f64,
    /// Whether we have taken the gesture over as a scroll drag (past the slop).
    pub(crate) scrolling: bool,
    /// Whether a release-settle is easing an overscrolled surface back to its
    /// clamped edge (driven at paint via [`ScrollSurface::advance_settle`]).
    pub(crate) settling: bool,
    /// A generic ballistic simulation — a physics-built release fling/spring
    /// or a controller [`ScrollController::animate_to`] tween — or `None`.
    /// Always `None` after a release under [`RubberBand`](crate::RubberBand),
    /// which keeps the legacy [`ScrollSurfaceCore::fling`]/settle path.
    pub(crate) ballistic: Option<BallisticState>,
    /// Velocity (px/s of offset) of the motion a new `Down` interrupted, fed to
    /// [`ScrollPhysics::carried_momentum`] at the next fling start. `Down` is
    /// its only writer and always writes it (`0.0` on a resting surface), so it
    /// can never carry a stale value into a later gesture.
    pub(crate) carried_velocity: f64,
    /// Active legacy fling velocity, in px/s of *offset* (opposite the
    /// finger), or `None` when not flinging.
    pub(crate) fling: Option<f64>,
    /// Whether a `Down` has armed an active gesture (distinct from
    /// `scrolling`, which only becomes true past the slop). The slop/takeover
    /// math runs only while it is true, so a hover `Move` is never mistaken
    /// for a drag and can never take the gesture from a child.
    pub(crate) down_active: bool,
    /// What the nearest nested scroll surface claimed it could do with this
    /// gesture, read back out of the claim cell this surface pushed around the
    /// `Down`'s forward — the whole input to the innermost-wins decision at
    /// the takeover site (`scroll.rs`'s *Nested scrolling*). Reset on `Down`
    /// (before that forward) and on `Up`/`Cancel`.
    ///
    /// **Accepted staleness**: a `Down`-time snapshot. An inner revealed or
    /// re-pinned *during* the gesture never re-registers, and the decision
    /// taken from it is never revisited — the same limitation the navigator's
    /// edge-swipe claim accepts (one arbitration point per gesture).
    pub(crate) inner_at_down: InnerScrollState,
    /// Whether this gesture was handed to the nested surface at the takeover
    /// site — **sticky** for the rest of the gesture, so a mid-gesture
    /// direction reversal cannot steal the drag back. Cleared with
    /// [`ScrollSurfaceCore::inner_at_down`].
    pub(crate) deferring: bool,
    /// The view's `.yield_drag_at_edge()` opt-in (`scroll.rs`'s *Yielding at
    /// an edge*), carried down on every build and rebuild. Off by default.
    pub(crate) yield_drag_at_edge: bool,
    /// Whether this gesture's drag was yielded at the takeover site —
    /// **sticky** until the next `Down`: the surface stops arming and
    /// forwards the rest of the gesture to its content. Cleared with
    /// [`ScrollSurfaceCore::deferring`].
    pub(crate) yielding: bool,
    /// The one per-press decision that this press's takeover will not fire,
    /// taken once at the primary `Down` after its forward
    /// ([`ScrollSurface::takes_no_drag_at_down`], which holds every reason,
    /// an exclusive claim included) and **sticky** until the
    /// next one. The `Down`'s own-axis drag-claim pass-up and
    /// [`ScrollSurface::pointer_move`]'s takeover both read it, so the claim
    /// passed up and the surface's own behaviour cannot disagree. Cleared
    /// with [`ScrollSurfaceCore::deferring`].
    pub(crate) takes_no_drag: bool,
    /// Whether a fling, settle or simulation was running when this gesture's
    /// `Down` landed (and halted it): such a surface is not resting at an
    /// edge for the yield rule ([`ScrollSurface::resting_edges`]). Written by
    /// every primary `Down`, cleared with [`ScrollSurfaceCore::deferring`].
    pub(crate) moving_at_down: bool,
    /// The one decision a flagged surface takes per gesture, at its primary
    /// `Down`: `(takes_down_drag, takes_up_drag)` — whether it WILL take a
    /// drag whose finger moves down (+axis, scrolling the content back
    /// toward its leading edge) or up this gesture. A direction is taken
    /// unless the surface rests at the edge that direction pulls away from;
    /// a surface moving at the `Down` takes both, one with nothing to scroll
    /// neither (moving or not). Both [`ScrollSurface::claim_report`] and
    /// [`ScrollSurface::yields_drag`] read this, so the enclosing detector's
    /// decision and the surface's own can never disagree. `None` outside a
    /// gesture, where the same rule is evaluated live. Cleared with
    /// [`ScrollSurfaceCore::deferring`].
    pub(crate) takes_at_down: Option<(bool, bool)>,
    /// The claim cell this flagged surface reported into on this `Down`, kept
    /// so its takeover can mark the drag taken (`took_drag`) for an enclosing
    /// detector to read at its own slop. Cleared with
    /// [`ScrollSurfaceCore::deferring`].
    pub(crate) claim_host: Option<Rc<Cell<InnerScrollState>>>,
    /// The live multi-contact veto a nested recognizer (`pinch_detector`,
    /// [`crate::pan_zoom()`]'s child-owned-press branch) raises for the rest of
    /// this gesture while it tracks more than the claimant's own contact
    /// (`scroll.rs`'s *Multi-contact veto*), or a recognizer that owns the
    /// press with one contact, such as a followed long press, holds until the
    /// press ends. Checked on every `Move` at the takeover site. Replaced with
    /// a fresh, unset cell on every `Down` (and again on `Up`/`Cancel`) so a
    /// stale recognizer handle from a previous gesture can never veto this one.
    pub(crate) live_veto: Rc<Cell<bool>>,
    /// How many drags recognised across this surface's axis hold it off
    /// (`scroll.rs`'s *The drag hold*). Checked beside
    /// [`ScrollSurfaceCore::live_veto`] and replaced with it, so a hold cannot
    /// outlive its press; a cell of its own, so neither kind of recognizer can
    /// lower what the other raised.
    pub(crate) drag_hold: DragHold,
    /// Where this gesture's `Down` landed — the slop is measured from here.
    pub(crate) down_start: Point,
    /// The pointer position the previous drag `Move` was measured to.
    pub(crate) last_drag: Point,
    /// The release-velocity estimator, fed along [`ScrollSurfaceCore::axis`].
    pub(crate) tracker: VelocityTracker,
    /// The most recent paint's animation clock ([`PaintCtx::frame_time`]), the
    /// clock a [`BallisticState`] is started and sampled on.
    pub(crate) last_frame_time: FrameTime,
    /// The most recent paint's raw clock ([`PaintCtx::input_time`]), reused as
    /// the event-pass timestamp for velocity tracking (the event pass carries
    /// no clock of its own). Never differenced against `last_frame_time`.
    pub(crate) last_input_time: FrameTime,
    /// Last animation frame time for the paint-time pump; `None` seeds the
    /// clock (zero-delta) on the first paint after a release.
    pub(crate) last_anim: Option<FrameTime>,
    /// The scroll observation callback (`None` if the view set none).
    pub(crate) on_scroll: Option<ErasedArgCallback<ScrollInfo>>,
    /// A scroll notification produced by a pass with no [`EventCtx`] (the
    /// paint-time pump, a controller command); delivered to `on_scroll` on the
    /// next event and cleared by a `Cancel` without firing.
    pub(crate) pending_scroll_notify: bool,
    /// The pull-to-refresh release callback (`None` if the view set none).
    pub(crate) on_refresh_release: Option<ErasedCallback>,
    /// This surface's claim on an attached [`ScrollController`], or `None`.
    /// Dropping it (with the widget, or on a rebuild that names no handle)
    /// detaches the handle when this surface still holds it.
    pub(crate) controller: Option<ScrollBinding>,
    /// Whether a layout has run, so the extent a controller command clamps
    /// against (and the snapshot it publishes) is a measured one rather than
    /// the pre-layout zero.
    pub(crate) laid_out: bool,
    /// Whether a programmatic move since the last paint owes `on_scroll` a
    /// `Housekeeping` flush (the [module docs](self)' *Programmatic
    /// notifications*). Consumed by [`ScrollSurface::paint_motion`].
    pub(crate) scroll_notify_owed: bool,
    /// Whether the paint pump has advanced a release fling, spring or settle
    /// whose rest has not been seen yet. The pass that finds the surface still
    /// turns it into [`ScrollSurfaceCore::scroll_notify_owed`] if the last
    /// position is still undelivered.
    pub(crate) rest_notify_armed: bool,
    /// Whether [`ScrollSurfaceCore::ballistic`] is running a controller
    /// [`ScrollController::animate_to`] tween rather than a release
    /// fling/spring — this surface's own mirror of the attached
    /// [`ScrollController::is_animating`] flag, read back at the one tear-down
    /// site ([`ScrollSurfaceCore::stop_ballistic`]) so the controller is told
    /// the instant it actually ends.
    pub(crate) controller_animating: bool,
    /// The opt-in scrollbar (`crate::scrollbar`), or `None` — always `None`
    /// unless the view called `.scrollbar(..)` with a visible style.
    pub(crate) scrollbar: Option<ScrollbarState>,
    /// The handle the scrollbar drives when the view attached none; exists
    /// only while a scrollbar is enabled (see [`Self::attach_controller`]).
    implicit_controller: Option<ScrollController>,
}

impl Default for ScrollSurfaceCore {
    fn default() -> Self {
        Self {
            axis: ScrollAxis::default(),
            physics: default_physics(),
            effect: default_overscroll_effect(),
            edge_pull: 0.0,
            drag_position: 0.0,
            drag_began_at: 0.0,
            scrolling: false,
            settling: false,
            ballistic: None,
            carried_velocity: 0.0,
            fling: None,
            down_active: false,
            inner_at_down: InnerScrollState::default(),
            deferring: false,
            yield_drag_at_edge: false,
            yielding: false,
            takes_no_drag: false,
            moving_at_down: false,
            takes_at_down: None,
            claim_host: None,
            live_veto: Rc::new(Cell::new(false)),
            drag_hold: DragHold::default(),
            down_start: Point::ZERO,
            last_drag: Point::ZERO,
            tracker: VelocityTracker::new(),
            last_frame_time: FrameTime::ZERO,
            last_input_time: FrameTime::ZERO,
            last_anim: None,
            on_scroll: None,
            pending_scroll_notify: false,
            on_refresh_release: None,
            controller: None,
            laid_out: false,
            scroll_notify_owed: false,
            rest_notify_armed: false,
            controller_animating: false,
            scrollbar: None,
            implicit_controller: None,
        }
    }
}

impl ScrollSurfaceCore {
    /// A core that reads pointer travel and wheel deltas along `axis`, with
    /// every other field at its [`Default`] (a vertical surface's core is
    /// `with_axis(ScrollAxis::Vertical)`).
    pub(crate) fn with_axis(axis: ScrollAxis) -> Self {
        Self {
            axis,
            ..Self::default()
        }
    }

    /// The axis pointer travel and wheel deltas are read along.
    pub(crate) fn axis(&self) -> ScrollAxis {
        self.axis
    }

    /// Follow a view's axis change on rebuild. Everything bound to the old
    /// axis is dropped: the live gesture (its anchors, edge pull, takeover,
    /// claim and veto state), the velocity estimator, and any fling, settle or
    /// simulation running along it. `drag_position` is left alone: nothing
    /// reads it until the next takeover or controller command re-seeds it
    /// from the live position. A pending controller command, the installed
    /// physics and the callbacks survive. A no-op for an unchanged axis.
    pub(crate) fn set_axis(&mut self, axis: ScrollAxis) {
        if self.axis == axis {
            return;
        }
        self.axis = axis;
        self.halt_motion();
        self.reset_gesture();
        self.edge_pull = 0.0;
        self.carried_velocity = 0.0;
        self.down_start = Point::ZERO;
        self.last_drag = Point::ZERO;
        self.tracker = VelocityTracker::new();
    }

    /// Carry a view's physics and overscroll effect down on build/rebuild: a
    /// `.physics(...)`-carrying view reinstalls it every time (a trait object
    /// isn't comparable, so this never diffs), a view with no opinion
    /// (`None`) leaves whatever is installed alone, and the effect — plain
    /// view-owned data — is always carried down.
    pub(crate) fn install(
        &mut self,
        physics: Option<&Rc<dyn ScrollPhysics>>,
        effect: OverscrollEffect,
    ) {
        if let Some(physics) = physics {
            self.physics = Rc::clone(physics);
        }
        self.effect = effect;
    }

    /// Whether post-release motion is in flight — the legacy fling, or a
    /// [`Simulation`] the generic driver is running (never both).
    pub(crate) fn is_flinging(&self) -> bool {
        self.fling.is_some() || self.ballistic.is_some()
    }

    /// Whether anything the paint pump drives is live: a fling, a settle or a
    /// simulation.
    fn is_moving(&self) -> bool {
        self.fling.is_some() || self.settling || self.ballistic.is_some()
    }

    /// The velocity (px/s of offset) of whatever post-release motion is live
    /// right now — the legacy fling's own, or a running simulation's at the
    /// last painted frame — and `0.0` at rest.
    fn live_velocity(&self) -> f64 {
        if let Some(v) = self.fling {
            return v;
        }
        match self.ballistic.as_ref() {
            Some(state) => state.sim.dx(state.elapsed_secs(self.last_frame_time)),
            None => 0.0,
        }
    }

    /// A new fling's starting velocity: the `release` velocity plus whatever
    /// [`ScrollPhysics::carried_momentum`] carries over from the motion this
    /// gesture's `Down` interrupted ([`RubberBand`](crate::RubberBand)
    /// carries `0.0`, leaving `release` untouched).
    ///
    /// **Momentum is carried only onto a release that plainly continues the
    /// interrupted motion**: same sign, and faster than
    /// [`MOMENTUM_RETAIN_VELOCITY_THRESHOLD_FACTOR`] of the physics' own
    /// **mapped** share of the interrupted velocity —
    /// `physics.carried_momentum(carried)`, the exact value the release is
    /// about to add, not the raw interrupted speed. Flutter's two
    /// `ScrollDragController.end` guards compare against `carriedMomentum` the
    /// same way; `Bouncing`'s fitted power curve sits below the raw speed under
    /// ~1563 px/s and above it beyond, so gating on the mapped value changes
    /// where the threshold actually sits. Both guards are load-bearing: the
    /// carried term is comparable in magnitude to an ordinary release, so
    /// adding it to a flick back the other way cancels the finger's own
    /// velocity out or reverses it outright.
    ///
    /// **Accepted gap**: Flutter drops the carried velocity a third way, when
    /// the finger held still before letting go (`_maybeLoseMomentum`); that
    /// guard is not ported. A press that stalls live motion, pauses, then
    /// releases slowly in the same direction still carries momentum here.
    ///
    /// The single carry site for both release branches — the generic
    /// ballistic driver ([`ScrollSurface::release_simulation`]) and the legacy
    /// fling — so neither can grow a rule of its own.
    fn fling_start_velocity(&self, release: f64) -> f64 {
        let mapped = self.physics.carried_momentum(self.carried_velocity);
        let continues_it = release.signum() == mapped.signum()
            && release.abs() > MOMENTUM_RETAIN_VELOCITY_THRESHOLD_FACTOR * mapped.abs();
        if continues_it {
            release + mapped
        } else {
            release
        }
    }

    /// The last painted raw clock as milliseconds — the event-pass timestamp
    /// source for velocity tracking (see [`ScrollSurfaceCore::last_input_time`]).
    pub(crate) fn event_time_ms(&self) -> f64 {
        self.last_input_time.as_secs_f64() * 1000.0
    }

    /// End any live [`ScrollSurfaceCore::ballistic`] simulation — a release
    /// fling/spring, or a controller [`ScrollController::animate_to`] tween —
    /// telling the attached controller the animation stopped if it was one.
    ///
    /// The single tear-down path for every place user input or a command
    /// interrupts motion (`Down`, wheel, `Cancel`, a jump or animate, and the
    /// driver's own completion), **and every start goes through it too**: the
    /// `Up` release tears every motion down before it starts a simulation,
    /// settle or fling of its own, and a controller tween is only ever
    /// installed after the same tear-down — so a fling, a settle and a
    /// simulation are never live at once, and
    /// [`ScrollController::is_animating`] cannot outlive the tween it reports
    /// *while this surface stays current on the handle*. A tween whose surface
    /// is dropped, taken over, or rebound to a different handle mid-flight
    /// never reaches this — that case is reconciled on the handle's own side
    /// ([`ScrollController::bind`] and `impl Drop for ScrollBinding`), since
    /// the tween keeps running regardless of which binding, if any, is still
    /// current to report it.
    pub(crate) fn stop_ballistic(&mut self) {
        self.ballistic = None;
        if std::mem::take(&mut self.controller_animating)
            && let Some(binding) = self.controller.as_ref()
        {
            binding.set_animating(false);
        }
    }

    /// Called once nothing is moving: owe the flush for the at-rest position
    /// if post-release motion led here and its notification is still pending
    /// (a `Cancel`, or an event that already delivered it, leaves nothing to
    /// owe).
    fn owe_rest_notify(&mut self) {
        if std::mem::take(&mut self.rest_notify_armed) && self.pending_scroll_notify {
            self.scroll_notify_owed = true;
        }
    }

    /// Tear every post-release motion down — the fling, the settle and (through
    /// [`ScrollSurfaceCore::stop_ballistic`]) any simulation.
    fn halt_motion(&mut self) {
        self.fling = None;
        self.settling = false;
        self.stop_ballistic();
    }

    /// Clear every per-gesture flag a `Down` arms: the drag/armed flags, the
    /// `Down`-time claim snapshot, the sticky defer, yield and no-takeover
    /// decisions, and a fresh, unset multi-contact veto cell and drag hold
    /// (never the previous ones, which a since-torn-down recognizer may still
    /// hold a clone of).
    fn reset_gesture(&mut self) {
        self.scrolling = false;
        self.down_active = false;
        self.inner_at_down = InnerScrollState::default();
        self.deferring = false;
        self.yielding = false;
        self.takes_no_drag = false;
        self.moving_at_down = false;
        self.takes_at_down = None;
        self.claim_host = None;
        self.live_veto = Rc::new(Cell::new(false));
        self.drag_hold = DragHold::default();
    }

    /// End a live drag because a controller command just took the position
    /// over — Flutter's `animateTo`/`jumpTo` semantics, where a programmatic
    /// command replaces the user's drag rather than running alongside it.
    /// Resets exactly the per-gesture state the `Down` arm resets, so the rest
    /// of the gesture's `Move`s take the unarmed child/hover path and its `Up`
    /// the non-scrolling forward branch — the finger can no longer write the
    /// offset and the release starts no fling or settle.
    ///
    /// Only an *established* drag ends here. A gesture armed but still inside
    /// [`TOUCH_SLOP`] is left as it is: a pre-slop finger writes no offset, and
    /// the child under it holds an uncancelled `Down` whose slop takeover (and
    /// the child `Cancel` it sends) must still happen — Flutter's `jumpTo`
    /// during a hold behaves the same way. A no-op when nothing is scrolling.
    ///
    /// Pointer capture is deliberately left alone: the drain that calls this
    /// runs in layout/paint (or a list's rebuild), which carry no
    /// [`EventCtx`], and the shell clears capture on the physical
    /// `Up`/`Cancel` whatever this flag says. The caller re-seeds
    /// [`ScrollSurfaceCore::drag_position`] from the position it applies.
    fn end_live_drag(&mut self) {
        if !self.scrolling {
            return;
        }
        self.reset_gesture();
    }

    /// Reconcile the attached [`ScrollController`] with the one a view names
    /// (the owner's `controller(..)` build/rebuild semantics), returning
    /// whether the binding changed. A rebuild with the same handle keeps the
    /// binding — and leaves it with another surface that has since taken it
    /// over, re-binding only once the handle is unattached again. Every fresh
    /// [`ScrollController::bind`] resets the handle's `is_animating` to
    /// `false`; a tween that is genuinely still running
    /// (`controller_animating`) belongs to this surface, not the handle, so it
    /// is republished onto the new binding right after binding rather than
    /// stopped. With no handle named and a scrollbar enabled, an internal
    /// handle is bound instead, dropped once either changes.
    pub(crate) fn attach_controller(&mut self, requested: Option<&ScrollController>) -> bool {
        if requested.is_none() && self.scrollbar.is_some() {
            self.implicit_controller
                .get_or_insert_with(ScrollController::new);
        } else {
            self.implicit_controller = None;
        }
        let implicit = self.implicit_controller.clone();
        let requested = requested.or(implicit.as_ref());
        match (requested, self.controller.as_ref()) {
            (None, None) => false,
            (None, Some(_)) => {
                self.controller = None;
                true
            }
            (Some(handle), Some(binding)) if binding.controller().same(handle) => {
                if binding.is_current() || handle.is_attached() {
                    false
                } else {
                    let binding = handle.bind();
                    binding.set_animating(self.controller_animating);
                    self.controller = Some(binding);
                    true
                }
            }
            (Some(handle), _) => {
                let binding = handle.bind();
                binding.set_animating(self.controller_animating);
                self.controller = Some(binding);
                true
            }
        }
    }

    /// Carry a view's scrollbar style down, returning whether the bar changed.
    /// [`ScrollbarShow::Never`] is no bar at all. Runs before
    /// [`Self::attach_controller`], which reads the result.
    pub(crate) fn install_scrollbar(&mut self, style: Option<ScrollbarStyle>) -> bool {
        let style = style.filter(|style| style.show != ScrollbarShow::Never);
        match (style, self.scrollbar.as_mut()) {
            (None, None) => false,
            (None, Some(_)) => {
                self.scrollbar = None;
                true
            }
            (Some(style), Some(bar)) => bar.set_style(style),
            (Some(style), None) => {
                self.scrollbar = Some(ScrollbarState::new(style));
                true
            }
        }
    }

    /// Whether the attached handle holds commands this surface has yet to
    /// drain (and this surface still holds it).
    pub(crate) fn has_pending_commands(&self) -> bool {
        self.controller
            .as_ref()
            .is_some_and(ScrollBinding::has_pending)
    }

    /// The paint-side affine [`OverscrollEffect::Stretch`] wraps the
    /// viewport's content in for the current [`ScrollSurfaceCore::edge_pull`]
    /// (see `scroll.rs`'s [`stretch_about_edge`]), or `None` under every other
    /// effect or with nothing to stretch. Paint-only, by contract: no layout
    /// pass reads the pull.
    pub(crate) fn stretch_transform(&self, origin: Point, size: Size) -> Option<Affine> {
        match self.effect {
            OverscrollEffect::Stretch => stretch_about_edge(origin, size, self.edge_pull),
            OverscrollEffect::Translate | OverscrollEffect::None => None,
        }
    }
}

/// A scroll surface built on a [`ScrollSurfaceCore`]: the owner supplies its
/// position and geometry through the required methods, and inherits the
/// whole drag/fling/overscroll/claim/controller machinery as the provided
/// ones (see the [module docs](self)).
///
/// The **pixels** the core reasons in are the owner's raw scroll position,
/// past-edge displacement included — `0.0` is the leading edge,
/// [`ScrollSurface::max_scroll_extent`] the trailing one.
///
/// A surface whose offset changes outside a rebuild (drag, fling, wheel,
/// controller) must request a semantics refresh
/// ([`frust_core::request_semantics_refresh`]) when that motion comes to rest, so
/// the published accessibility tree catches up with the live positions.
pub(crate) trait ScrollSurface {
    // --- Required: the owner's state and geometry. ---

    /// The shared core.
    fn core(&self) -> &ScrollSurfaceCore;

    /// The shared core, mutably.
    fn core_mut(&mut self) -> &mut ScrollSurfaceCore;

    /// The largest in-range position (`content − viewport`, never negative),
    /// read fresh on every call.
    fn max_scroll_extent(&self) -> f64;

    /// The viewport's extent along the scroll axis.
    fn viewport_extent(&self) -> f64;

    /// The position the hard-clamped paths — wheel and the legacy fling —
    /// advance from.
    fn base_offset(&self) -> f64;

    /// Hard-clamp the base position to `value` within `[0,
    /// max_scroll_extent]`, leaving any separately stored displacement alone.
    fn set_base_offset(&mut self, value: f64);

    /// The position the physics reasons about: the base position plus any
    /// live past-edge displacement.
    fn pixels(&self) -> f64;

    /// The signed distance the surface currently sits past an edge (negative
    /// past the leading edge, `0.0` in range) — what
    /// [`ScrollInfo::overscroll`] reports, and the allowed half of
    /// [`ScrollSurfaceCore::edge_pull`].
    fn displacement(&self) -> f64;

    /// Store `allowed` — a position the physics accepted, possibly past an
    /// edge — as the surface's position.
    fn set_allowed_position(&mut self, allowed: f64);

    /// Ease the displacement toward the edge, keeping `retained` of it.
    fn decay_displacement(&mut self, retained: f64);

    /// Drop any displacement, putting the surface exactly at its clamped edge.
    fn settle_to_edge(&mut self);

    /// Re-place the content for the current position (paint geometry only).
    fn sync_origins(&mut self);

    /// The current position as a [`ScrollInfo`] snapshot.
    fn scroll_info(&self) -> ScrollInfo;

    /// Deliver a pointer `event` to the content, returning the content's
    /// answer.
    fn forward_pointer(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult;

    /// Drop from `inner_at_down` what `pointer_move` must not read. Runs
    /// right after a primary `Down`'s forward, before anything decides on it.
    fn settle_inner_at_down(&mut self) {}

    /// Deliver a wheel `event` to the content under its position — hit-tested,
    /// so only what the pointer is over sees it — returning the content's
    /// answer. `Handled` means a nested surface (or any other wheel consumer)
    /// took the notch and this surface must not move on it.
    fn forward_wheel(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult;

    /// The drag just crossed the slop and this surface takes it over: cancel
    /// the content's armed `Down` at `position` and release its capture.
    fn take_over_from_content(&mut self, ctx: &mut EventCtx, position: Point);

    // --- Hooks an owner may override (all default to doing nothing). ---

    /// User input (a primary `Down`, wheel, or `Cancel`) is taking the
    /// position: end anything owner-side that a user gesture supersedes.
    fn on_user_input(&mut self) {}

    /// Input just moved the position (a drag `Move` or a wheel step) and
    /// `on_scroll` has been told; fire any owner-side position callback.
    fn after_input_scroll(&mut self, _ctx: &mut EventCtx) {}

    /// The paint pump just advanced the position by one frame (`tween`: the
    /// motion was a controller tween); record any owner-side notification it
    /// owes.
    fn after_motion_frame(&mut self, _tween: bool) {}

    /// A controller jump just moved the position.
    fn after_jump(&mut self) {}

    /// A pointer `Cancel` just snapped the surface back into range: drop any
    /// owner-side notification owed, without firing it.
    fn on_cancel(&mut self) {}

    /// The gesture ended (`Up`/`Cancel`): clear the content's active state.
    fn release_content(&mut self) {}

    /// Hard-clamp to `target` for a controller jump, displacement and all.
    fn jump_position(&mut self, target: f64) {
        self.settle_to_edge();
        self.set_base_offset(target);
    }

    /// A controller animate is about to start (or collapse to a jump).
    fn prepare_animate(&mut self) {}

    /// The position a controller tween starts from (and the drag accumulator
    /// re-seeds to); an owner with an uncommitted correction commits it here.
    fn tween_origin(&mut self) -> f64 {
        self.base_offset()
    }

    /// Whether this surface resolves [`ScrollController::scroll_to_item`]
    /// itself. A surface that does not drops item commands at drain time with
    /// a debug-build log.
    fn handles_item_commands(&self) -> bool {
        false
    }

    /// An offset command is about to apply.
    fn before_offset_command(&mut self) {}

    /// Apply a [`ScrollController::scroll_to_item`] request (only reached
    /// when [`ScrollSurface::handles_item_commands`]).
    fn apply_item_command(&mut self, _request: ScrollToItem) {}

    /// A [`ScrollController::jump_to_end`] (`animated == false`) or
    /// [`ScrollController::animate_to_end`] just applied against the maximum
    /// this pass resolved; an owner that follows its end as it is measured
    /// (a stick-to-end list) takes over from here.
    fn after_end_command(&mut self, _animated: bool) {}

    /// A jump this surface's own scrollbar recorded for the user just
    /// applied (after [`ScrollSurface::after_jump`]): the move is the user's,
    /// not a program's.
    fn after_user_jump(&mut self) {}

    // --- Provided: the shared machinery. ---

    /// This surface's extent/position snapshot for the physics, reading
    /// `pixels` from a caller-supplied position.
    fn metrics_at(&self, pixels: f64) -> ScrollMetrics {
        ScrollMetrics {
            pixels,
            min_scroll_extent: 0.0,
            max_scroll_extent: self.max_scroll_extent(),
            viewport_dimension: self.viewport_extent(),
            device_pixel_ratio: METRICS_FALLBACK_DPR,
        }
    }

    /// This surface's extent/position snapshot at its live
    /// [`ScrollSurface::pixels`].
    fn metrics(&self) -> ScrollMetrics {
        self.metrics_at(self.pixels())
    }

    /// Which edges — `(leading, trailing)` — this surface rests against for
    /// the yield rule (`scroll.rs`'s *Yielding at an edge*): its
    /// [`ScrollSurface::pixels`] within [`SETTLE_STOP_PX`] (the distance the
    /// settle calls settled) of that edge, and no motion running when this
    /// gesture's `Down` landed. A surface displaced past an edge by more than
    /// that, or caught mid-fling or mid-settle, rests against neither; one
    /// with nothing to scroll rests against both, moving or not (its claim
    /// is not `registered`, so an enclosing detector does not stand down for
    /// it: taking a direction here would leave both acting).
    fn resting_edges(&self) -> (bool, bool) {
        let max = self.max_scroll_extent().max(0.0);
        if max <= 0.0 {
            return (true, true);
        }
        if self.core().moving_at_down {
            return (false, false);
        }
        let pixels = self.pixels();
        (
            pixels.abs() <= SETTLE_STOP_PX,
            (pixels - max).abs() <= SETTLE_STOP_PX,
        )
    }

    /// The yield rule evaluated against the live state: `(takes a finger-down
    /// drag, takes a finger-up drag)`. A direction is taken unless the surface
    /// rests at the edge it pulls away from.
    fn live_takes(&self) -> (bool, bool) {
        let (leading, trailing) = self.resting_edges();
        (!leading, !trailing)
    }

    /// The decision for this gesture: the answer stored at its `Down`, or the
    /// live rule outside a gesture.
    fn takes_drag_at(&self) -> (bool, bool) {
        self.core()
            .takes_at_down
            .unwrap_or_else(|| self.live_takes())
    }

    /// Whether a drag of `travel` finger px along the axis (positive = the
    /// finger moved in the +axis direction, which scrolls the content back
    /// toward its leading edge) is one this surface yields: the view opted in
    /// and the drag is a direction it decided at the `Down` not to take.
    ///
    /// Invariant, shared with [`ScrollSurface::claim_report`]: for a flagged
    /// surface, `claim_report`'s `can_consume_*` for a direction is exactly
    /// `!yields_drag` for it, in every state.
    fn yields_drag(&self, travel: f64) -> bool {
        if !self.core().yield_drag_at_edge {
            return false;
        }
        let (down, up) = self.takes_drag_at();
        if travel > 0.0 { !down } else { !up }
    }

    /// What this surface reports into its host's claim cell on a primary
    /// `Down`: [`inner_claim_state`], and for a surface that opted into the
    /// yield the direction it would yield taken out of `can_consume_*` and
    /// [`InnerScrollState::yields_at_edge`] set. A flagged surface reports
    /// exactly its stored takeover decision ([`ScrollSurface::takes_drag_at`])
    /// as `can_consume_*`, whatever the physics says about free edges.
    fn claim_report(&self) -> InnerScrollState {
        let core = self.core();
        let mut state = inner_claim_state(core.physics.as_ref(), &self.metrics());
        if core.yield_drag_at_edge {
            let (down, up) = self.takes_drag_at();
            state.can_consume_down_drag = down;
            state.can_consume_up_drag = up;
            state.yields_at_edge = true;
        }
        state
    }

    /// The per-press decision stored in [`ScrollSurfaceCore::takes_no_drag`]:
    /// whether this press's takeover will not fire, judged once at the
    /// primary `Down` after its forward. `host_defers` is the ambient cell's
    /// flag as the `Down` arrived; `collected` and `exclusive` are the axes
    /// claimed, and claimed exclusively, below this surface's forward. The
    /// surface leaves the press to an exclusive claimant
    /// ([`ScrollSurface::leaves_press_to_exclusive_claimant`]) or to one under
    /// a deferring host ([`ScrollSurface::leaves_press_to_claimant`]), or its
    /// takeover cannot fire ([`ScrollSurface::cannot_take_drag_this_press`]).
    fn takes_no_drag_at_down(
        &self,
        host_defers: bool,
        collected: DragAxes,
        exclusive: DragAxes,
    ) -> bool {
        self.leaves_press_to_exclusive_claimant(exclusive)
            || self.leaves_press_to_claimant(host_defers, collected)
            || self.cannot_take_drag_this_press()
    }

    /// Whether this surface leaves the press to content that claimed its own
    /// axis, even though its physics would take the drag over (`Bouncing`
    /// and `RubberBand` rubber-band content that fits): a drag host above
    /// opted into `defer_to_nested_drags()` (`host_defers`), the surface has
    /// nothing to scroll and was neither moving nor displaced past
    /// [`SETTLE_STOP_PX`] at the `Down`, and `collected` holds its own axis.
    /// With no opted-in host, content that can scroll, or no own-axis claim,
    /// the surface takes the press as it always has.
    fn leaves_press_to_claimant(&self, host_defers: bool, collected: DragAxes) -> bool {
        host_defers
            && collected.intersects(drag_axes_along(self.core().axis))
            && self.max_scroll_extent() <= 0.0
            && self.rests_at_down()
    }

    /// Whether the press landed on a surface at rest: neither moving at the
    /// `Down` nor displaced past [`SETTLE_STOP_PX`].
    fn rests_at_down(&self) -> bool {
        !self.core().moving_at_down && self.displacement().abs() <= SETTLE_STOP_PX
    }

    /// Whether this surface leaves the press to content that claimed its own
    /// axis exclusively (`exclusive`,
    /// [`claim_drag_exclusive`](crate::claim_drag_exclusive)): it does when at
    /// rest at the `Down`, however long its content and whatever sits above.
    fn leaves_press_to_exclusive_claimant(&self, exclusive: DragAxes) -> bool {
        exclusive.intersects(drag_axes_along(self.core().axis)) && self.rests_at_down()
    }

    /// Whether this press's takeover cannot fire whichever way the finger
    /// goes, judged at the `Down` with the same gates `pointer_move` applies:
    /// the physics refuses a user offset, or each direction is deferred to a
    /// nested scroll (`inner_at_down`) or yielded at an edge.
    fn cannot_take_drag_this_press(&self) -> bool {
        let metrics = self.metrics();
        if !self.core().physics.should_accept_user_offset(&metrics) {
            return true;
        }
        let inner = self.core().inner_at_down;
        [1.0, -1.0]
            .into_iter()
            .all(|travel| inner.defers(travel) || self.yields_drag(travel))
    }

    /// Ask the installed physics for post-release motion at the release
    /// velocity its own bounds allow: under
    /// [`ScrollPhysics::min_fling_velocity`] the release is not a fling at all
    /// (the physics may still spring an overscrolled surface back, from rest),
    /// and over [`ScrollPhysics::max_fling_velocity`] it clamps. **Those bounds
    /// govern the generic driver only** — the legacy fling keeps its own pinned
    /// [`FLING_STOP`] threshold and no upper clamp, so a physics that returns
    /// `None` here (as [`RubberBand`](crate::RubberBand) does) cannot change a
    /// single shipped fling.
    fn release_simulation(&self) -> Option<Box<dyn Simulation>> {
        let core = self.core();
        // The offset moves opposite the finger, like every other release path.
        let released = core.fling_start_velocity(-core.tracker.velocity());
        let max = core.physics.max_fling_velocity();
        let velocity = if released.abs() < core.physics.min_fling_velocity() {
            0.0
        } else {
            released.clamp(-max, max)
        };
        core.physics
            .create_ballistic_simulation(&self.metrics(), velocity)
    }

    /// Fire `on_scroll` (if set) with the current [`ScrollInfo`] — from an
    /// event pass, after an input-driven position change.
    fn notify_scroll(&mut self, ctx: &mut EventCtx) {
        let info = self.scroll_info();
        if let Some(cb) = self.core_mut().on_scroll.as_mut() {
            cb(ctx, info);
        }
    }

    /// Deliver a notification recorded by a pass with no [`EventCtx`] on the
    /// next event — one event of latency, the controlled-component convention.
    fn deliver_pending_scroll(&mut self, ctx: &mut EventCtx) {
        if self.core().pending_scroll_notify {
            self.core_mut().pending_scroll_notify = false;
            self.notify_scroll(ctx);
        }
    }

    /// Advance the drag by `delta` px of raw finger travel in offset space
    /// (positive = the content scrolls toward its end), asking the physics what
    /// that delta is worth from where the surface actually sits —
    /// `scroll.rs`'s *Drag convention*.
    ///
    /// Three steps, in order: the physics maps the raw delta at metrics
    /// reporting the **live** position (so a depth-aware curve reads a real
    /// overscroll depth); the mapped delta accumulates into
    /// [`ScrollSurfaceCore::drag_position`]; and the boundary rule decides how
    /// much of that accumulated position the surface may actually hold. What
    /// it rejects never reaches the position but is still reported through
    /// [`ScrollSurfaceCore::edge_pull`], which is what lets a clamping surface
    /// drive pull-to-refresh and a stretch effect.
    fn apply_drag_offset(&mut self, delta: f64) {
        let metrics = self.metrics();
        let core = self.core_mut();
        let mapped = core.physics.apply_physics_to_user_offset(&metrics, delta);
        core.drag_position += mapped;
        let rejected = core
            .physics
            .apply_boundary_conditions(&metrics, core.drag_position);
        let allowed = core.drag_position - rejected;
        self.set_allowed_position(allowed);
        // Read the allowed half back off the stored position rather than
        // reusing the term above, so this is the *same* number `scroll_info`
        // reports and the two can never disagree by a rounding step.
        let pull = self.displacement() + rejected;
        self.core_mut().edge_pull = pull;
    }

    /// Advance a release-settle by `dt_ms`, easing the displacement back to
    /// the clamped edge on [`SETTLE_DECAY`] and returning whether it is still
    /// animating. Pure and deterministic; the paint pump and the tests both
    /// drive it.
    fn advance_settle(&mut self, dt_ms: f64) -> bool {
        if !self.core().settling {
            return false;
        }
        let displacement = self.displacement();
        // `edge_pull`'s boundary-rejected half (always `0.0` under
        // `RubberBand`, where the pull *is* the displacement) has no position
        // to ride back, so it decays on the same curve of its own — otherwise a
        // clamping physics' stretch would snap off at release.
        let rejected = self.core().edge_pull - displacement;
        if displacement.abs() <= SETTLE_STOP_PX && rejected.abs() <= SETTLE_STOP_PX {
            self.settle_to_edge();
            let core = self.core_mut();
            core.settling = false;
            core.edge_pull = 0.0;
            self.sync_origins();
            return false;
        }
        let retained = SETTLE_DECAY.powf(dt_ms);
        self.decay_displacement(retained);
        let pull = self.displacement() + rejected * retained;
        self.core_mut().edge_pull = pull;
        self.sync_origins();
        true
    }

    /// Advance an in-flight legacy fling by `dt_ms`, returning whether it is
    /// still animating. Hard-clamped: it stops at rest (`|velocity|` below
    /// [`FLING_STOP`]) or the instant it reaches a bound. Pure and
    /// deterministic; the paint pump and the tests both drive it.
    fn advance_fling(&mut self, dt_ms: f64) -> bool {
        let Some(v) = self.core().fling else {
            return false;
        };
        self.set_base_offset(self.base_offset() + fling_displacement(v, dt_ms));
        self.sync_origins();
        let next_v = fling_decay(v, dt_ms);
        let offset = self.base_offset();
        let at_bound = offset <= 0.0 || offset >= self.max_scroll_extent();
        if next_v.abs() < FLING_STOP || at_bound {
            self.core_mut().fling = None;
            false
        } else {
            self.core_mut().fling = Some(next_v);
            true
        }
    }

    /// Whether the running simulation can no longer move anything on screen:
    /// the position it proposed sits outside the range, the physics rejected
    /// **all** of that excess (so the position is already pinned at the edge),
    /// and the curve is still travelling further out. Nothing it reports after
    /// that can reach the position, so the driver ends it rather than asking
    /// the shell for the rest of the spline's worth of frames.
    ///
    /// **Deliberately conservative.** A *partial* rejection and an inward
    /// velocity each keep the simulation running, because either can still
    /// bring the position back in range; only the fully-rejected-and-outward
    /// case is one-way for every curve in [`crate::physics::simulation`]. The
    /// comparison against the raw excess is exact rather than tolerant for the
    /// same reason. On a list, `max_scroll_extent` may be a converging
    /// estimate, so a fling stopped against an under-estimated end stays
    /// stopped — the position was already pinned there for as long as the
    /// estimate held.
    fn ballistic_is_pinned_outward(&self, proposed: f64, rejected: f64, velocity: f64) -> bool {
        let excess = proposed - proposed.clamp(0.0, self.max_scroll_extent());
        excess != 0.0 && rejected == excess && velocity * excess > 0.0
    }

    /// Hand a residual [`ScrollSurfaceCore::edge_pull`] left behind by a
    /// finished ballistic to the release-settle, so it decays on
    /// [`SETTLE_DECAY`] exactly as a drag release's pull does. A simulation
    /// that ends in range leaves nothing to settle: the guard is
    /// [`SETTLE_STOP_PX`], the distance the settle itself calls settled, so a
    /// spring's sub-pixel float residue never arms an animation that would
    /// stop on its first tick.
    fn settle_ballistic_residual(&mut self) {
        let core = self.core_mut();
        if core.edge_pull.abs() > SETTLE_STOP_PX {
            core.settling = true;
        }
    }

    /// Advance the running [`Simulation`] to frame time `now`: the position it
    /// reports, minus whatever [`ScrollPhysics::apply_boundary_conditions`]
    /// rejects of it. Subtracting the rejection is what keeps the driver honest
    /// for **any** physics — a clamping one can never paint an out-of-range
    /// position even if its simulation overshoots, while a bouncing one
    /// (rejecting nothing) is free to run past the edge and back.
    ///
    /// Clears the simulation once it reports itself done — or once it is
    /// [pinned outward](ScrollSurface::ballistic_is_pinned_outward) — and hands
    /// any pull the rejection left behind to the settle.
    fn drive_ballistic(&mut self, now: FrameTime) {
        let Some((proposed, velocity, done)) = self.core().ballistic.as_ref().map(|state| {
            let t = state.elapsed_secs(now);
            (state.sim.x(t), state.sim.dx(t), state.sim.is_done(t))
        }) else {
            return;
        };
        let rejected = self
            .core()
            .physics
            .apply_boundary_conditions(&self.metrics(), proposed);
        self.set_allowed_position(proposed - rejected);
        let pull = self.displacement() + rejected;
        self.core_mut().edge_pull = pull;
        self.sync_origins();
        if done || self.ballistic_is_pinned_outward(proposed, rejected, velocity) {
            self.core_mut().stop_ballistic();
            self.settle_ballistic_residual();
        }
    }

    /// Advance the ballistic simulation, the legacy fling, *or* the
    /// release-settle by the delta since the last paint, and signal
    /// [`PaintCtx::request_frame`] while any of them is still running (the
    /// desktop `ControlFlow::Wait` loop would otherwise idle). The first paint
    /// after a start seeds both clocks with a zero-delta frame.
    ///
    /// Because this path carries no [`EventCtx`], a frame that moved the
    /// position records a pending `on_scroll` for the next event — and, when
    /// the motion is a controller tween, owes the flush that delivers it on
    /// the very next frame (the [module docs](self)' *Programmatic
    /// notifications*), including the frame the tween lands on. A release
    /// fling, spring or settle owes that flush once, on the frame it is found
    /// at rest.
    ///
    /// The three are mutually exclusive at any one instant — a release picks
    /// one after tearing every one down through
    /// [`ScrollSurfaceCore::stop_ballistic`], and a controller command ends the
    /// drag a release would come from — though a simulation ending against an
    /// edge hands the pull it left behind to the settle for the frames after
    /// it. Under [`RubberBand`](crate::RubberBand) the simulation arm is never
    /// taken at all.
    fn pump_fling(&mut self, ctx: &mut PaintCtx) {
        if !self.core().is_moving() {
            let core = self.core_mut();
            core.last_anim = None;
            // Motion ended outside this pump (a layout correction, say).
            core.owe_rest_notify();
            return;
        }
        let now = ctx.frame_time();
        let core = self.core_mut();
        let dt = match core.last_anim {
            Some(t) => now.saturating_sub(t).as_secs_f64() * 1000.0,
            None => 0.0,
        };
        core.last_anim = Some(now);
        // A simulation measures time from its own start, so the first pump
        // after the release seeds it — the same zero-delta seeding frame
        // `last_anim` takes, so neither clock ever jumps on frame one.
        if let Some(state) = core.ballistic.as_mut() {
            state.start.get_or_insert(now);
        }
        if dt > 0.0 {
            // Read before advancing: the frame a tween lands on tears it down.
            let tween = core.controller_animating;
            if core.ballistic.is_some() {
                self.drive_ballistic(now);
            } else if core.fling.is_some() {
                self.advance_fling(dt);
            } else {
                self.advance_settle(dt);
            }
            let core = self.core_mut();
            core.pending_scroll_notify = true;
            if tween {
                core.scroll_notify_owed = true;
            }
            core.rest_notify_armed = !tween;
            self.after_motion_frame(tween);
        }
        if self.core().is_moving() {
            ctx.request_frame();
        } else {
            self.core_mut().owe_rest_notify();
            if dt > 0.0 {
                // The frame the motion came to rest on: the published tree still holds
                // the positions of the last frame it was pushed on.
                frust_core::request_semantics_refresh();
            }
        }
    }

    /// Apply every command queued on the attached [`ScrollController`], in
    /// recording order — once this surface has laid out (a command queued
    /// earlier waits for the first measured extent) and only while it still
    /// holds the handle. Returns whether any command was drained.
    fn drain_controller(&mut self, reduce_motion: bool) -> bool {
        if !self.core().laid_out {
            return false;
        }
        let commands: Vec<ControllerCommand> = match self.core().controller.as_ref() {
            Some(binding) if self.handles_item_commands() => binding.take_all_commands(),
            Some(binding) => binding
                .take_commands()
                .into_iter()
                .map(ControllerCommand::Offset)
                .collect(),
            None => return false,
        };
        let drained = !commands.is_empty();
        for command in commands {
            match command {
                ControllerCommand::Offset(command) => {
                    self.before_offset_command();
                    match command {
                        ScrollCommand::JumpTo(target) => self.apply_jump(target),
                        ScrollCommand::AnimateTo(target, options) => {
                            self.apply_animate_to(target, options, reduce_motion);
                        }
                        ScrollCommand::UserJumpTo(target) => {
                            self.apply_jump(target);
                            self.after_user_jump();
                        }
                        // The end is resolved here, against the extent this
                        // pass knows — never a value fixed at record time.
                        ScrollCommand::JumpToEnd => {
                            let end = self.max_scroll_extent();
                            self.apply_jump(end);
                            self.after_end_command(false);
                        }
                        ScrollCommand::AnimateToEnd(options) => {
                            let end = self.max_scroll_extent();
                            self.apply_animate_to(end, options, reduce_motion);
                            self.after_end_command(true);
                        }
                    }
                }
                ControllerCommand::ScrollToItem(request) => self.apply_item_command(request),
            }
        }
        drained
    }

    /// Move straight to `target`, clamped to `[0, max_scroll_extent]`, ending
    /// any fling, release-settle or ballistic simulation (and the pull it
    /// rode) in flight. A live drag ends here
    /// ([`ScrollSurfaceCore::end_live_drag`]). `NaN` is ignored. A jump that
    /// stopped motion or changed the [`ScrollInfo`] owes `on_scroll` a
    /// notification and the flush that delivers it.
    fn apply_jump(&mut self, target: f64) {
        if target.is_nan() {
            return;
        }
        self.core_mut().end_live_drag();
        let before = self.scroll_info();
        let core = self.core_mut();
        let was_moving = core.is_flinging() || core.settling;
        core.halt_motion();
        core.edge_pull = 0.0;
        core.last_anim = None;
        self.jump_position(target);
        let landed = self.base_offset();
        self.core_mut().drag_position = landed;
        self.sync_origins();
        if was_moving || self.scroll_info() != before {
            let core = self.core_mut();
            core.pending_scroll_notify = true;
            core.scroll_notify_owed = true;
        }
        self.after_jump();
    }

    /// Start (or replace) a controller-driven tween to `target`, clamped to
    /// `[0, max_scroll_extent]`, ending any fling, release-settle or ballistic
    /// simulation in flight first — the same replace semantics a jump has.
    /// Drives the tween through a [`TweenSimulation`] in
    /// [`ScrollSurfaceCore::ballistic`], the exact field and pump
    /// ([`ScrollSurface::drive_ballistic`]) a release fling runs through, so
    /// paint cadence, `request_frame` and the installed physics' boundary
    /// handling are shared rather than duplicated. `reduce_motion` (or a
    /// non-positive/non-finite `duration_ms`) collapses this to
    /// [`ScrollSurface::apply_jump`]. A live drag ends here, so the tween is
    /// the only writer of the position until it finishes or user input
    /// interrupts it. `NaN` is ignored.
    fn apply_animate_to(&mut self, target: f64, options: AnimateTo, reduce_motion: bool) {
        if target.is_nan() {
            return;
        }
        let core = self.core_mut();
        core.end_live_drag();
        core.halt_motion();
        self.prepare_animate();
        let core = self.core_mut();
        core.edge_pull = 0.0;
        core.last_anim = None;
        if reduce_motion || !options.duration_ms.is_finite() || options.duration_ms <= 0.0 {
            self.apply_jump(target);
            return;
        }
        let origin = self.tween_origin();
        let clamped = target.clamp(0.0, self.max_scroll_extent());
        let sim =
            TweenSimulation::new(origin, clamped, options.duration_ms / 1000.0, options.curve);
        let core = self.core_mut();
        core.drag_position = origin;
        core.ballistic = Some(BallisticState {
            sim: Box::new(sim),
            start: None,
        });
        core.controller_animating = true;
        if let Some(binding) = core.controller.as_ref() {
            binding.set_animating(true);
        }
    }

    /// End a controller tween in flight where it stands, leaving user-driven
    /// motion (a fling, a settle, a live drag) alone — what a controller
    /// command that resolves to no movement still owes the commands it
    /// supersedes.
    fn supersede_controller_tween(&mut self) {
        if self.core().controller_animating {
            self.core_mut().stop_ballistic();
        }
    }

    /// Publish the current position to the attached [`ScrollController`] (a
    /// no-op before the first layout, or once another surface took it over).
    fn publish_to_controller(&self) {
        let core = self.core();
        if !core.laid_out {
            return;
        }
        if let Some(binding) = core.controller.as_ref() {
            binding.publish(self.scroll_info(), self.viewport_extent());
        }
    }

    /// The motion half of a paint pass, run before the owner paints anything:
    /// record both clocks, apply any command recorded since layout (so a
    /// jump ends a fling before it advances), pump post-release motion,
    /// publish, raise the owed `on_scroll` flush, and ask for the frame that
    /// applies a command recorded during this paint (a listener reacting to
    /// the publish).
    fn paint_motion(&mut self, ctx: &mut PaintCtx, reduce_motion: bool) {
        let core = self.core_mut();
        core.last_frame_time = ctx.frame_time();
        core.last_input_time = ctx.input_time();
        self.drain_controller(reduce_motion);
        self.pump_fling(ctx);
        self.publish_to_controller();
        let core = self.core_mut();
        if std::mem::take(&mut core.scroll_notify_owed) && core.on_scroll.is_some() {
            // Paint has no `&mut State`: owe the notification to the next
            // frame's Housekeeping flush (the `pan_zoom` precedent).
            frust_core::mark_pending_result_flush();
            ctx.request_frame();
        }
        if core.has_pending_commands() {
            ctx.request_frame();
        }
    }

    /// The wheel entry every owner routes [`InputEvent::Scroll`] through: the
    /// content under the pointer is offered the wheel first, so the innermost
    /// surface that can still move takes the notch; only an unconsumed wheel
    /// steps this surface, and one it cannot move on either passes outward
    /// unhandled ([`ScrollSurface::handle_wheel`]). A horizontal surface
    /// nested in a vertical page, or an inner list already at the edge the
    /// wheel pushes toward, thus lets the page scroll instead of swallowing
    /// the notch. A notch the content took leaves this surface entirely
    /// alone — motion of its own in flight keeps going, as Flutter's
    /// pointer-signal resolver leaves an enclosing `Scrollable` alone.
    fn route_wheel(
        &mut self,
        ctx: &mut EventCtx,
        event: &InputEvent,
        delta: &ScrollDelta,
    ) -> EventResult {
        if self.forward_wheel(ctx, event) == EventResult::Handled {
            return EventResult::Handled;
        }
        self.handle_wheel(ctx, delta)
    }

    /// A wheel step: a physics-independent hard clamp (no overscroll, no
    /// physics consulted — the clamp is a property of the input device, not of
    /// the installed feel), ending any motion in flight. A wheel that cannot
    /// move this surface — no travel along its axis, or the effective
    /// position already resting at the edge it pushes toward — is answered
    /// `Ignored` and this surface changes nothing of its own, so an enclosing
    /// surface gets to scroll on it. The test is Flutter's
    /// (`Scrollable._targetScrollOffsetForPointerScroll`): the notch is this
    /// surface's iff it changes the clamped position, so a surface displaced
    /// past an edge still takes one — it snaps back on it — whichever way it
    /// points.
    fn handle_wheel(&mut self, ctx: &mut EventCtx, delta: &ScrollDelta) -> EventResult {
        let travel = axis_wheel_delta(self.core().axis, delta);
        let position = self.pixels();
        let reachable = (position + travel)
            .max(0.0)
            .min(self.max_scroll_extent().max(0.0));
        if travel == 0.0 || reachable == position {
            return EventResult::Ignored;
        }
        self.core_mut().halt_motion();
        self.on_user_input();
        self.core_mut().edge_pull = 0.0;
        let target = self.base_offset() + travel;
        self.settle_to_edge();
        self.set_base_offset(target);
        report_consumed(ctx, self.core().axis, self.pixels() - position);
        self.sync_origins();
        self.notify_scroll(ctx);
        self.after_input_scroll(ctx);
        ctx.request_redraw();
        EventResult::Handled
    }

    /// The pointer entry both owners route through: an enabled scrollbar sees
    /// the event first (a press on it writes through the bound handle's
    /// `jump_to`), then the gesture machinery, then the bar latches hover from
    /// an uncaptured `Move`. Without a scrollbar this is
    /// [`ScrollSurface::handle_pointer`] alone.
    fn route_pointer(
        &mut self,
        ctx: &mut EventCtx,
        event: &InputEvent,
        p: &PointerEvent,
        t_ms: f64,
    ) -> EventResult {
        if self.core().scrollbar.is_none() {
            return self.handle_pointer(ctx, event, p, t_ms);
        }
        let info = self.scroll_info();
        let handle = self
            .core()
            .controller
            .as_ref()
            .filter(|binding| binding.is_current())
            .map(|binding| binding.controller().clone());
        if let Some(bar) = self.core_mut().scrollbar.as_mut() {
            match bar.pointer(ctx, p, info, handle.is_some()) {
                BarEvent::Pass => {}
                BarEvent::Handled => return EventResult::Handled,
                BarEvent::JumpTo(target) => {
                    // Applied exactly like `jump_to`, but drained as the
                    // user's move (`ScrollSurface::after_user_jump`).
                    if let Some(handle) = handle {
                        handle.user_jump_to(target);
                    }
                    return EventResult::Handled;
                }
            }
        }
        let result = self.handle_pointer(ctx, event, p, t_ms);
        if p.phase == PointerPhase::Move && !self.core().down_active {
            let info = self.scroll_info();
            if let Some(bar) = self.core_mut().scrollbar.as_mut() {
                bar.hover(ctx, p.position, info);
            }
        }
        result
    }

    /// Paint an enabled scrollbar over the content (a no-op without one).
    fn paint_scrollbar(
        &mut self,
        ctx: &mut PaintCtx,
        scene: &mut dyn PaintScene,
        reduce_motion: bool,
    ) {
        let info = self.scroll_info();
        if let Some(bar) = self.core_mut().scrollbar.as_mut() {
            bar.paint(ctx, scene, info, reduce_motion);
        }
    }

    /// The pointer gesture machinery: a primary `Down` arms a gesture (and
    /// runs the innermost-wins claim around its forward), a `Move` past
    /// [`TOUCH_SLOP`] takes the drag over unless a nested surface claimed it,
    /// the live veto is up or the surface yields it at an edge
    /// ([`ScrollSurface::yields_drag`]), an established drag feeds
    /// [`ScrollSurface::apply_drag_offset`], and `Up` picks the release motion
    /// (firing pull-to-refresh past [`crate::scroll::REFRESH_TRIGGER_PX`]).
    /// `Cancel` snaps back into range and fires nothing.
    fn handle_pointer(
        &mut self,
        ctx: &mut EventCtx,
        event: &InputEvent,
        p: &PointerEvent,
        t_ms: f64,
    ) -> EventResult {
        match p.phase {
            PointerPhase::Down => self.pointer_down(ctx, event, p, t_ms),
            PointerPhase::Move => self.pointer_move(ctx, event, p, t_ms),
            PointerPhase::Up => self.pointer_up(ctx, event),
            PointerPhase::Cancel => self.pointer_cancel(ctx, event),
        }
    }

    /// The `Down` arm of [`ScrollSurface::handle_pointer`].
    fn pointer_down(
        &mut self,
        ctx: &mut EventCtx,
        event: &InputEvent,
        p: &PointerEvent,
        t_ms: f64,
    ) -> EventResult {
        // Only a primary press arms a drag. A secondary press is a context
        // gesture: it still reaches the content (a context-menu consumer must
        // see it), but opens no capture and can never start a scroll.
        if !presses(p) {
            return self.forward_pointer(ctx, event);
        }
        let core = self.core_mut();
        core.reset_gesture();
        core.down_active = true;
        // A surface caught in motion is not resting at an edge for the yield
        // rule, even once this press has halted it.
        core.moving_at_down = core.is_moving();
        // Remember what this press interrupted before killing it — the next
        // fling asks the physics how much of it to carry forward (`0.0` under
        // `RubberBand`, i.e. start cold).
        core.carried_velocity = core.live_velocity();
        core.halt_motion();
        self.on_user_input();
        // A `Down` deliberately leaves a mid-bounce displacement on screen
        // (the regrab continues from it), so the pull is re-seeded from that
        // displacement rather than zeroed — "reset" here means "carries
        // nothing stale from the previous gesture".
        let pull = self.displacement();
        let core = self.core_mut();
        core.edge_pull = pull;
        core.last_anim = None;
        core.down_start = p.position;
        core.last_drag = p.position;
        core.tracker.clear();
        core.tracker.record(t_ms, axis_along(core.axis, p.position));
        ctx.capture_pointer();
        // Innermost-wins arbitration, both halves in dispatch order. First
        // report THIS surface into whatever cell is ambient — the nearest
        // *enclosing* scrollable's, if any — while that is still the cell on
        // top; only then push this surface's own cell for the forward below,
        // so a nested scrollable's write lands here and never in the
        // grandparent's.
        if self.core().yield_drag_at_edge {
            // The one Down-time decision, shared by the claim reported below
            // and the takeover's own yield at the slop.
            let takes = self.live_takes();
            self.core_mut().takes_at_down = Some(takes);
        }
        let own = self.claim_report();
        if let Some(host) = ambient_scroll_claim() {
            host.set(own);
            if self.core().yield_drag_at_edge {
                self.core_mut().claim_host = Some(host);
            }
        }
        let claim = Rc::new(Cell::new(InnerScrollState::default()));
        let veto = Rc::clone(&self.core().live_veto);
        let hold = self.core().drag_hold.clone();
        let axis = self.core().axis;
        // This surface's own drag-claim cell copies the ambient cell's
        // `host_defers` (a detector above opted into deferring to nested
        // drags), so the opt-in also reaches surfaces nested below this one.
        let drag_claim = Rc::new(Cell::new(DragClaim::for_host(false)));
        let host_defers = drag_claim.get().host_defers;
        with_drag_claim(&drag_claim, || {
            with_scroll_claim(&claim, || {
                with_axis_scroll_veto(axis, &hold, &veto, || self.forward_pointer(ctx, event))
            })
        });
        self.core_mut().inner_at_down = claim.get();
        self.settle_inner_at_down();
        // A surface whose own report registered nothing (content that fits
        // under a physics with no pull to report) has nothing to tell the
        // scroll claim above it, so it hands up the same-axis state it
        // collected below (`inner_at_down`, already settled) instead: a
        // nested scroll's report is not lost behind a surface that would
        // never act on it. A surface whose own report is registered keeps
        // it, whatever it decides about the press.
        if !own.registered
            && self.core().inner_at_down.registered
            && let Some(host) = ambient_scroll_claim()
        {
            host.set(self.core().inner_at_down);
        }
        // The nested drag claim (`crate::drag_claim`): cross-axis claims
        // always pass up. Own-axis ones pass up only when the takeover will
        // not fire on this press; otherwise it would cancel that content, and
        // the scroll claim speaks for it. A one-direction yield still hides
        // them. "Will not fire" is one stored decision, read again by
        // `pointer_move`'s takeover: the physics refuses the drag, every
        // direction is deferred or yielded, or — under an opted-in detector
        // — the surface has nothing to scroll, is at rest, and its content
        // claimed its own axis, so it leaves the press to that content
        // instead of rubber-banding. An exclusive own-axis claim on a surface
        // at rest decides it too, whatever the content and the hosts above;
        // the mark passes up with the claim so surfaces above agree.
        let DragClaim {
            axes, exclusive, ..
        } = drag_claim.get();
        let takes_no_drag = self.takes_no_drag_at_down(host_defers, axes, exclusive);
        self.core_mut().takes_no_drag = takes_no_drag;
        if takes_no_drag {
            claim_drag_up(axes, exclusive);
        } else {
            let own = drag_axes_along(self.core().axis);
            claim_drag_up(axes.without(own), exclusive.without(own));
        }
        EventResult::Handled
    }

    /// The `Move` arm of [`ScrollSurface::handle_pointer`].
    fn pointer_move(
        &mut self,
        ctx: &mut EventCtx,
        event: &InputEvent,
        p: &PointerEvent,
        t_ms: f64,
    ) -> EventResult {
        // Without an armed `Down`, this is a hover move (the desktop shell
        // dispatches `Move` on every cursor motion): never run the
        // slop/takeover math against a stale `down_start`, just forward it.
        if !self.core().down_active {
            return self.forward_pointer(ctx, event);
        }
        let core = self.core_mut();
        let along = axis_along(core.axis, p.position);
        core.tracker.record(t_ms, along);
        if core.scrolling {
            let delta = along - axis_along(core.axis, core.last_drag);
            core.last_drag = p.position;
            // Hand the physics this move's raw delta (the offset moves
            // opposite the finger) and let it decide what reaches the
            // position past an edge. Only what the position took is
            // reported consumed; the rejected part feeds `edge_pull` alone.
            let before = self.pixels();
            self.apply_drag_offset(-delta);
            report_consumed(ctx, self.core().axis, self.pixels() - before);
            self.sync_origins();
            self.notify_scroll(ctx);
            self.after_input_scroll(ctx);
            ctx.request_redraw();
            return EventResult::Handled;
        }
        let travel = along - axis_along(core.axis, core.down_start);
        // Two cells keep this surface out live: the veto any recognizer may
        // write, and the hold that only drags across this axis raise. The hold
        // adds this one term to the takeover condition and nothing else: a
        // `Move` across both slops, seen here first, is still this surface's.
        let held_off = core.live_veto.get() || core.drag_hold.is_held();
        let armed = !core.deferring && !core.yielding && !held_off && travel.abs() > TOUCH_SLOP;
        let accepts = armed && {
            let metrics = self.metrics();
            self.core().physics.should_accept_user_offset(&metrics)
        };
        if !accepts {
            self.forward_pointer(ctx, event);
            return EventResult::Handled;
        }
        if self.core().inner_at_down.defers(travel) {
            // Innermost wins: a nested scrollable registered on this gesture's
            // `Down` and can consume this direction, so take nothing over — no
            // `Cancel`, no capture handover — and keep forwarding. The
            // decision is sticky (`deferring` gates this whole branch), and the
            // inner's own slop machinery cancels its own content from here.
            self.core_mut().deferring = true;
            self.forward_pointer(ctx, event);
        } else if self.yields_drag(travel) {
            // Yielding at an edge (`scroll.rs`'s *Yielding at an edge*): the
            // drag would only pull this surface past the edge it rests
            // against, and the view opted out of that. Take nothing over —
            // no takeover, no edge pull, no refresh — and stay out until the
            // next `Down` (`yielding` gates this whole branch), forwarding
            // the gesture to the content as when nothing is armed.
            self.core_mut().yielding = true;
            self.forward_pointer(ctx, event);
        } else if self.core().takes_no_drag {
            // The press's `Down` decided this takeover will not fire
            // (`ScrollSurfaceCore::takes_no_drag`) and passed this surface's
            // own-axis claims up on that basis: a surface with nothing to
            // scroll leaving the press to a claimant under an opted-in
            // detector, any surface at rest leaving it to an exclusive one,
            // or a physics that refused the drag at the `Down`.
            // Take nothing over — no `Cancel`, no rubber-band, no edge pull,
            // no refresh — and keep forwarding, as the yield does; the flag
            // holds until the next `Down`.
            self.forward_pointer(ctx, event);
        } else {
            // Take the gesture over: cancel the content, stop forwarding —
            // unless the physics refuses drags outright, in which case the
            // move kept flowing to the content above. `Bouncing`/`RubberBand`
            // accept unconditionally (even content that fits rubber-bands), so
            // that gate is inert on the bouncing-family default.
            let seed = self.pixels();
            let core = self.core_mut();
            core.scrolling = true;
            core.settling = false;
            core.last_drag = p.position;
            // Seed the drag accumulator from the live position — including a
            // mid-bounce displacement, so a regrab continues from what is on
            // screen.
            core.drag_position = seed;
            core.drag_began_at = seed;
            self.take_over_from_content(ctx, p.position);
            // Tell an enclosing detector whose drag has not started that the
            // press is the scroll's now, whichever way the finger turns.
            if let Some(host) = self.core().claim_host.as_ref() {
                host.set(InnerScrollState {
                    took_drag: true,
                    ..host.get()
                });
            }
            ctx.request_redraw();
        }
        EventResult::Handled
    }

    /// The `Up` arm of [`ScrollSurface::handle_pointer`].
    fn pointer_up(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if self.core().scrolling {
            let moved = self.pixels() != self.core().drag_began_at;
            let core = self.core_mut();
            // Pull-to-refresh: released past the leading trigger fires the app
            // hook (an Up, so mutating state is allowed). Measured on
            // `edge_pull`, so a clamping physics — which never lets the
            // position leave range — can still trigger it; under `RubberBand`
            // this is bit-for-bit the overscroll.
            if crossed_refresh_trigger(core.edge_pull)
                && let Some(cb) = core.on_refresh_release.as_mut()
            {
                cb(ctx);
            }
            // Whatever the release starts, it starts alone: tear every motion
            // down first, through the single tear-down path, so no fling,
            // settle or simulation (a controller tween included) survives
            // alongside the one picked below.
            core.halt_motion();
            core.last_anim = None;
            // Ask the physics for post-release motion first: one that hands
            // back a simulation owns the release outright, and one that does
            // not (`RubberBand`) falls through to the legacy settle/fling.
            if let Some(sim) = self.release_simulation() {
                self.core_mut().ballistic = Some(BallisticState { sim, start: None });
            } else if self.core().edge_pull != 0.0 {
                // Released while overscrolled: settle back to the edge, never
                // fling out of range.
                self.core_mut().settling = true;
            } else {
                // The legacy path keeps its own FLING_STOP threshold (the
                // trait's min/max fling bounds govern the generic driver only)
                // and takes carried momentum, which is `0.0` under
                // `RubberBand`.
                let core = self.core_mut();
                let finger_v = core.tracker.velocity();
                if finger_v.abs() > FLING_STOP {
                    // Offset moves opposite the finger.
                    core.fling = Some(core.fling_start_velocity(-finger_v));
                }
            }
            // A release that starts no motion and follows a drag that moved the offset is
            // itself the rest edge; one that does start motion is ended by the pump.
            if moved && !self.core().is_moving() {
                frust_core::request_semantics_refresh();
            }
            self.notify_scroll(ctx);
        } else {
            self.forward_pointer(ctx, event);
        }
        self.release_content();
        self.core_mut().reset_gesture();
        ctx.request_redraw();
        EventResult::Handled
    }

    /// The `Cancel` arm of [`ScrollSurface::handle_pointer`]: never mutates
    /// app state and never fires a callback — any pending notification is
    /// dropped and an overscrolled surface snaps back into range (no settle,
    /// no `on_scroll`/`on_refresh_release`), including any live simulation and
    /// the pull it was riding. A legacy fling in flight keeps running.
    fn pointer_cancel(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        self.forward_pointer(ctx, event);
        self.release_content();
        let core = self.core_mut();
        core.reset_gesture();
        core.pending_scroll_notify = false;
        core.settling = false;
        core.stop_ballistic();
        core.edge_pull = 0.0;
        self.on_cancel();
        self.on_user_input();
        self.settle_to_edge();
        self.sync_origins();
        ctx.request_redraw();
        EventResult::Handled
    }
}

/// The motion tokens a controller command is applied with, resolved from the
/// theme at every layout and paint and cached on the widget so the
/// rebuild-time drain (whose `BuildCtx` threads no theme) applies a command
/// with the same tokens the surrounding passes would.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ControllerMotion {
    /// The theme's `motion.reduce_motion`: collapses every tween to a jump.
    pub(crate) reduce_motion: bool,
    /// The tween an `animated` [`ScrollController::scroll_to_item`] runs:
    /// `motion.durations.slow` eased by `motion.easing.spatial` — a spatial
    /// move across possibly many items, so the slow spatial pair rather than
    /// a hand-rolled duration.
    pub(crate) item_animation: AnimateTo,
}

impl ControllerMotion {
    /// The tokens `theme` carries, or [`MotionScheme::neutral`]'s when no
    /// theme is threaded (the unthemed fallback, rather than a local constant).
    pub(crate) fn from_theme(theme: Option<&Theme>) -> Self {
        let motion = theme.map_or(MotionScheme::neutral(), |theme| theme.motion);
        Self {
            reduce_motion: motion.reduce_motion,
            item_animation: AnimateTo {
                duration_ms: motion.durations.slow,
                curve: motion.easing.spatial,
            },
        }
    }
}

impl Default for ControllerMotion {
    /// The unthemed tokens: [`ControllerMotion::from_theme`]`(None)`.
    fn default() -> Self {
        Self::from_theme(None)
    }
}

/// The offset that puts an item spanning `[start, start + extent)` at
/// `alignment` in a `viewport`-long window, clamped to `[0, max]`. `Nearest`
/// must be resolved first ([`nearest_item_alignment`]); passed here it reads
/// as `Start`.
pub(crate) fn aligned_item_offset(
    start: f64,
    extent: f64,
    viewport: f64,
    max: f64,
    alignment: ItemAlignment,
) -> f64 {
    let raw = match alignment {
        ItemAlignment::Start | ItemAlignment::Nearest => start,
        ItemAlignment::Center => start + (extent - viewport) / 2.0,
        ItemAlignment::End => start + extent - viewport,
    };
    raw.clamp(0.0, max.max(0.0))
}

/// How far (logical px) an item may sit from its aligned position and still
/// count as there — half a pixel, below anything a correction jump could
/// visibly improve. Both the `Nearest` decision ([`nearest_item_alignment`])
/// and a list's settling item request read it.
pub(crate) const ITEM_SETTLE_TOLERANCE_PX: f64 = 0.5;

/// What [`ItemAlignment::Nearest`] means for an item spanning
/// `[start, start + extent)` with the window at `position`: `None` when the
/// item is already fully inside it (within `tolerance`),
/// [`ItemAlignment::Start`] when it sits before it or is longer than it,
/// [`ItemAlignment::End`] when it sits after.
pub(crate) fn nearest_item_alignment(
    start: f64,
    extent: f64,
    position: f64,
    viewport: f64,
    tolerance: f64,
) -> Option<ItemAlignment> {
    if start >= position - tolerance && start + extent <= position + viewport + tolerance {
        None
    } else if start < position || extent > viewport {
        Some(ItemAlignment::Start)
    } else {
        Some(ItemAlignment::End)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::any::Any;

    use frust_core::{PointerButton, PointerEvent};
    use kurbo::Size;

    use crate::physics::rubber_band::RubberBand;

    /// A minimal owner: one clamped offset plus a separate displacement (the
    /// list's storage shape), over `content` px in a `viewport`-px window,
    /// with no content to forward to.
    struct Probe {
        core: ScrollSurfaceCore,
        offset: f64,
        overscroll: f64,
        content: f64,
        viewport: f64,
        /// What the content answers a forwarded wheel with.
        content_takes_wheel: bool,
    }

    impl Probe {
        fn new(axis: ScrollAxis) -> Self {
            let mut core = ScrollSurfaceCore {
                axis,
                ..ScrollSurfaceCore::default()
            };
            core.physics = Rc::new(RubberBand::new());
            Self {
                core,
                offset: 0.0,
                overscroll: 0.0,
                content: 1000.0,
                viewport: 200.0,
                content_takes_wheel: false,
            }
        }
    }

    impl ScrollSurface for Probe {
        fn core(&self) -> &ScrollSurfaceCore {
            &self.core
        }
        fn core_mut(&mut self) -> &mut ScrollSurfaceCore {
            &mut self.core
        }
        fn max_scroll_extent(&self) -> f64 {
            (self.content - self.viewport).max(0.0)
        }
        fn viewport_extent(&self) -> f64 {
            self.viewport
        }
        fn base_offset(&self) -> f64 {
            self.offset
        }
        fn set_base_offset(&mut self, value: f64) {
            self.offset = value.clamp(0.0, self.max_scroll_extent());
        }
        fn pixels(&self) -> f64 {
            self.offset + self.overscroll
        }
        fn displacement(&self) -> f64 {
            self.overscroll
        }
        fn set_allowed_position(&mut self, allowed: f64) {
            self.offset = allowed.clamp(0.0, self.max_scroll_extent());
            self.overscroll = allowed - self.offset;
        }
        fn decay_displacement(&mut self, retained: f64) {
            self.overscroll *= retained;
        }
        fn settle_to_edge(&mut self) {
            self.overscroll = 0.0;
        }
        fn sync_origins(&mut self) {}
        fn scroll_info(&self) -> ScrollInfo {
            ScrollInfo {
                offset: self.offset,
                max_offset: self.max_scroll_extent(),
                overscroll: self.overscroll,
            }
        }
        fn forward_pointer(&mut self, _ctx: &mut EventCtx, _event: &InputEvent) -> EventResult {
            EventResult::Ignored
        }
        fn forward_wheel(&mut self, _ctx: &mut EventCtx, _event: &InputEvent) -> EventResult {
            if self.content_takes_wheel {
                EventResult::Handled
            } else {
                EventResult::Ignored
            }
        }
        fn take_over_from_content(&mut self, _ctx: &mut EventCtx, _position: Point) {}
    }

    fn pointer(phase: PointerPhase, at: Point) -> (InputEvent, PointerEvent) {
        let p = PointerEvent {
            phase,
            position: at,
            button: PointerButton::Primary,
        };
        (InputEvent::Pointer(p), p)
    }

    fn send(probe: &mut Probe, phase: PointerPhase, at: Point, t_ms: f64) {
        let mut unit = ();
        let sa: &mut dyn Any = &mut unit;
        let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(200.0, 200.0));
        let (event, p) = pointer(phase, at);
        probe.handle_pointer(&mut ctx, &event, &p, t_ms);
    }

    fn wheel(probe: &mut Probe, delta: ScrollDelta) {
        let mut unit = ();
        let sa: &mut dyn Any = &mut unit;
        let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(200.0, 200.0));
        probe.handle_wheel(&mut ctx, &delta);
    }

    /// Route a wheel through the owner entry, as a widget's `Scroll` arm does.
    fn route(probe: &mut Probe, delta: ScrollDelta) -> EventResult {
        let mut unit = ();
        let sa: &mut dyn Any = &mut unit;
        let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(200.0, 200.0));
        let event = InputEvent::Scroll {
            position: Point::new(100.0, 100.0),
            delta,
        };
        probe.route_wheel(&mut ctx, &event, &delta)
    }

    /// The app-side `on_scroll` shape over `()` state.
    type ScrollCallback = std::rc::Rc<dyn Fn(&mut (), ScrollInfo)>;

    /// Count `on_scroll` fires on `probe`.
    fn count_scroll_notifications(probe: &mut Probe) -> std::rc::Rc<std::cell::Cell<u32>> {
        let fired = std::rc::Rc::new(std::cell::Cell::new(0u32));
        let cb: ScrollCallback = {
            let fired = fired.clone();
            std::rc::Rc::new(move |_: &mut (), _| fired.set(fired.get() + 1))
        };
        probe.core.on_scroll = Some(crate::authoring::erase_callback_arg(&cb));
        fired
    }

    #[test]
    fn a_wheel_the_surface_cannot_move_on_is_passed_outward_untouched() {
        let mut probe = Probe::new(ScrollAxis::Vertical);
        let fired = count_scroll_notifications(&mut probe);
        probe.core.edge_pull = 12.0;
        probe.core.settling = true;
        // No travel along the axis: a horizontal notch over a vertical surface.
        assert_eq!(
            route(&mut probe, ScrollDelta::Lines(2.0, 0.0)),
            EventResult::Ignored
        );
        // Already at the leading edge the wheel pushes toward.
        assert_eq!(
            route(&mut probe, ScrollDelta::Pixels(0.0, -40.0)),
            EventResult::Ignored
        );
        assert_eq!(probe.offset, 0.0);
        assert_eq!(fired.get(), 0, "a blocked wheel notifies nothing");
        assert_eq!(probe.core.edge_pull, 12.0, "and halts nothing");
        assert!(probe.core.settling);
        // A moving notch is taken, clamped and notified as before; at the far
        // edge the next one in the same direction is passed on, the opposite
        // one taken.
        assert_eq!(
            route(&mut probe, ScrollDelta::Pixels(0.0, 5000.0)),
            EventResult::Handled
        );
        assert_eq!(probe.offset, 800.0);
        assert_eq!(fired.get(), 1);
        assert_eq!(probe.core.edge_pull, 0.0);
        assert!(!probe.core.settling);
        assert_eq!(
            route(&mut probe, ScrollDelta::Pixels(0.0, 1.0)),
            EventResult::Ignored
        );
        assert_eq!(
            route(&mut probe, ScrollDelta::Lines(0.0, -1.0)),
            EventResult::Handled
        );
        assert_eq!(probe.offset, 800.0 - WHEEL_LINE_PX);
        assert_eq!(fired.get(), 2);
    }

    #[test]
    fn a_wheel_while_displaced_past_an_edge_is_taken_and_snaps_the_surface_back() {
        let mut probe = Probe::new(ScrollAxis::Vertical);
        probe.overscroll = -20.0;
        // Pushing further out still changes the clamped position (the
        // displacement snaps), so the notch is this surface's — Flutter's rule.
        assert_eq!(
            route(&mut probe, ScrollDelta::Pixels(0.0, -10.0)),
            EventResult::Handled
        );
        assert_eq!((probe.offset, probe.overscroll), (0.0, 0.0));
        probe.overscroll = -20.0;
        assert_eq!(
            route(&mut probe, ScrollDelta::Pixels(0.0, 10.0)),
            EventResult::Handled
        );
        assert_eq!((probe.offset, probe.overscroll), (10.0, 0.0));
    }

    #[test]
    fn a_wheel_the_content_takes_never_moves_the_surface() {
        let mut probe = Probe::new(ScrollAxis::Vertical);
        let fired = count_scroll_notifications(&mut probe);
        probe.content_takes_wheel = true;
        assert_eq!(
            route(&mut probe, ScrollDelta::Pixels(0.0, 40.0)),
            EventResult::Handled
        );
        assert_eq!(probe.offset, 0.0);
        assert_eq!(fired.get(), 0);
        probe.content_takes_wheel = false;
        assert_eq!(
            route(&mut probe, ScrollDelta::Pixels(0.0, 40.0)),
            EventResult::Handled
        );
        assert_eq!(probe.offset, 40.0);
        assert_eq!(fired.get(), 1);
    }

    #[test]
    fn a_vertical_core_reads_pointer_y_and_ignores_x() {
        let mut probe = Probe::new(ScrollAxis::Vertical);
        send(
            &mut probe,
            PointerPhase::Down,
            Point::new(100.0, 100.0),
            0.0,
        );
        // Sideways travel well past the slop never takes the drag over.
        send(
            &mut probe,
            PointerPhase::Move,
            Point::new(10.0, 100.0),
            16.0,
        );
        assert!(!probe.core.scrolling);
        send(&mut probe, PointerPhase::Move, Point::new(10.0, 60.0), 32.0);
        assert!(probe.core.scrolling, "vertical travel past the slop does");
        send(&mut probe, PointerPhase::Move, Point::new(10.0, 40.0), 48.0);
        assert_eq!(probe.offset, 20.0, "the finger moved up 20 px");
    }

    #[test]
    fn a_horizontal_core_reads_pointer_x_and_the_horizontal_wheel_delta() {
        let mut probe = Probe::new(ScrollAxis::Horizontal);
        send(
            &mut probe,
            PointerPhase::Down,
            Point::new(100.0, 100.0),
            0.0,
        );
        send(
            &mut probe,
            PointerPhase::Move,
            Point::new(100.0, 10.0),
            16.0,
        );
        assert!(!probe.core.scrolling, "vertical travel is off-axis");
        send(&mut probe, PointerPhase::Move, Point::new(60.0, 10.0), 32.0);
        assert!(probe.core.scrolling);
        send(&mut probe, PointerPhase::Move, Point::new(30.0, 10.0), 48.0);
        assert_eq!(probe.offset, 30.0);
        send(
            &mut probe,
            PointerPhase::Cancel,
            Point::new(30.0, 10.0),
            64.0,
        );

        wheel(&mut probe, ScrollDelta::Pixels(25.0, 400.0));
        assert_eq!(probe.offset, 55.0, "only the horizontal delta scrolls");
        wheel(&mut probe, ScrollDelta::Lines(1.0, -3.0));
        assert_eq!(probe.offset, 55.0 + WHEEL_LINE_PX);
    }

    /// Press at `y`, then move the finger to `to` (one move, past the slop).
    fn press_and_move(probe: &mut Probe, y: f64, to: f64) {
        send(probe, PointerPhase::Down, Point::new(100.0, y), 0.0);
        send(probe, PointerPhase::Move, Point::new(100.0, to), 16.0);
    }

    #[test]
    fn a_yielding_surface_resting_at_an_edge_stays_out_of_the_drag_that_pulls_away() {
        let mut probe = Probe::new(ScrollAxis::Vertical);
        probe.core.yield_drag_at_edge = true;
        // At the top, a finger-down drag is yielded, and stays yielded when
        // the finger turns back.
        press_and_move(&mut probe, 100.0, 140.0);
        assert!(!probe.core.scrolling);
        assert!(probe.core.yielding);
        send(
            &mut probe,
            PointerPhase::Move,
            Point::new(100.0, 40.0),
            32.0,
        );
        assert!(!probe.core.scrolling, "the yield is sticky for the gesture");
        assert_eq!(
            (probe.offset, probe.overscroll, probe.core.edge_pull),
            (0.0, 0.0, 0.0)
        );
        send(&mut probe, PointerPhase::Up, Point::new(100.0, 40.0), 48.0);
        assert!(!probe.core.yielding, "the next Down re-arms");
        // A finger-up drag at the top is taken as usual.
        press_and_move(&mut probe, 100.0, 60.0);
        assert!(probe.core.scrolling);
        send(
            &mut probe,
            PointerPhase::Cancel,
            Point::new(100.0, 60.0),
            32.0,
        );
        // At the end the directions swap.
        probe.offset = 800.0;
        press_and_move(&mut probe, 100.0, 60.0);
        assert!(probe.core.yielding && !probe.core.scrolling);
        send(&mut probe, PointerPhase::Up, Point::new(100.0, 60.0), 32.0);
        press_and_move(&mut probe, 100.0, 140.0);
        assert!(probe.core.scrolling);
        send(
            &mut probe,
            PointerPhase::Cancel,
            Point::new(100.0, 140.0),
            32.0,
        );
        // Nothing to scroll: both edges at once.
        probe.offset = 0.0;
        probe.content = 100.0;
        for to in [140.0, 60.0] {
            press_and_move(&mut probe, 100.0, to);
            assert!(probe.core.yielding && !probe.core.scrolling, "to {to}");
            send(&mut probe, PointerPhase::Up, Point::new(100.0, to), 32.0);
        }
    }

    #[test]
    fn a_surface_displaced_or_in_motion_at_its_down_is_not_resting_at_the_edge() {
        let mut probe = Probe::new(ScrollAxis::Vertical);
        probe.core.yield_drag_at_edge = true;
        // Displaced past the top: the regrab takes the drag.
        probe.overscroll = -20.0;
        press_and_move(&mut probe, 100.0, 140.0);
        assert!(
            probe.core.scrolling,
            "an overscrolled surface is not at the edge"
        );
        send(
            &mut probe,
            PointerPhase::Cancel,
            Point::new(100.0, 140.0),
            32.0,
        );
        // Within the settled tolerance it is.
        probe.overscroll = -SETTLE_STOP_PX / 2.0;
        press_and_move(&mut probe, 100.0, 140.0);
        assert!(probe.core.yielding && !probe.core.scrolling);
        send(&mut probe, PointerPhase::Up, Point::new(100.0, 140.0), 32.0);
        // Caught mid-settle at the edge: the press halts the settle, yet the
        // drag is taken.
        probe.overscroll = 0.0;
        probe.core.settling = true;
        press_and_move(&mut probe, 100.0, 140.0);
        assert!(!probe.core.settling);
        assert!(
            probe.core.scrolling,
            "a settling surface is not at the edge"
        );
        send(
            &mut probe,
            PointerPhase::Cancel,
            Point::new(100.0, 140.0),
            32.0,
        );
    }

    #[test]
    fn the_claim_report_leaves_out_the_yielded_direction_only_when_opted_in() {
        let mut probe = Probe::new(ScrollAxis::Vertical);
        // RubberBand holds a pull past either edge: unflagged, it claims both.
        let plain = probe.claim_report();
        assert!(plain.registered && !plain.yields_at_edge);
        assert!(plain.can_consume_down_drag && plain.can_consume_up_drag);
        probe.core.yield_drag_at_edge = true;
        let top = probe.claim_report();
        assert!(top.registered && top.yields_at_edge);
        assert!(!top.can_consume_down_drag && top.can_consume_up_drag);
        probe.offset = 400.0;
        let middle = probe.claim_report();
        assert!(middle.can_consume_down_drag && middle.can_consume_up_drag);
        probe.offset = 800.0;
        let end = probe.claim_report();
        assert!(end.can_consume_down_drag && !end.can_consume_up_drag);
    }

    /// The invariant a flagged, registered surface keeps in every state: the
    /// claim's `can_consume_*` for a direction is exactly `!yields_drag` for
    /// it, at the `Down` and still at the slop `Move`.
    fn assert_one_decision(probe: &Probe, what: &str) {
        let claim = probe.claim_report();
        assert!(claim.yields_at_edge, "{what}");
        // The detector stands down only for a `registered` claim, so a
        // surface that is not registered must take neither direction.
        if !claim.registered {
            assert!(
                probe.yields_drag(40.0) && probe.yields_drag(-40.0),
                "{what}: an unregistered surface must yield both ways"
            );
        }
        assert_eq!(
            claim.can_consume_down_drag,
            !probe.yields_drag(40.0),
            "{what}: finger down"
        );
        assert_eq!(
            claim.can_consume_up_drag,
            !probe.yields_drag(-40.0),
            "{what}: finger up"
        );
    }

    #[test]
    fn the_claim_and_the_yield_are_one_stored_decision_in_every_state() {
        use crate::physics::parity::{Bouncing, Clamping};
        let physics: [(&str, Rc<dyn ScrollPhysics>); 2] = [
            ("bouncing", Rc::new(Bouncing::new())),
            ("clamping", Rc::new(Clamping::new())),
        ];
        // (name, offset, overscroll, content, moving at the Down, takes (down, up))
        let states = [
            ("resting at the top", 0.0, 0.0, 1000.0, false, (false, true)),
            (
                "resting at the end",
                800.0,
                0.0,
                1000.0,
                false,
                (true, false),
            ),
            ("mid", 400.0, 0.0, 1000.0, false, (true, true)),
            ("nothing to scroll", 0.0, 0.0, 100.0, false, (false, false)),
            (
                "nothing to scroll, moving",
                0.0,
                0.0,
                100.0,
                true,
                (false, false),
            ),
            (
                "nothing to scroll, displaced",
                0.0,
                -30.0,
                100.0,
                false,
                (false, false),
            ),
            ("moving at an edge", 0.0, 0.0, 1000.0, true, (true, true)),
            ("moving mid", 400.0, 0.0, 1000.0, true, (true, true)),
            (
                "displaced past the top",
                0.0,
                -30.0,
                1000.0,
                false,
                (true, true),
            ),
        ];
        for (feel, physics) in &physics {
            for (name, offset, overscroll, content, moving, takes) in states {
                let what = format!("{feel}, {name}");
                let mut probe = Probe::new(ScrollAxis::Vertical);
                probe.core.physics = Rc::clone(physics);
                probe.core.yield_drag_at_edge = true;
                probe.offset = offset;
                probe.overscroll = overscroll;
                probe.content = content;
                if moving {
                    probe.core.fling = Some(500.0);
                }
                // Outside a gesture the rule is read live.
                assert_one_decision(&probe, &what);
                // At the Down it is decided and stored.
                send(
                    &mut probe,
                    PointerPhase::Down,
                    Point::new(100.0, 100.0),
                    0.0,
                );
                assert_eq!(probe.core.takes_at_down, Some(takes), "{what}");
                assert_one_decision(&probe, &what);
                // Whatever the surface does after, the answer holds.
                probe.offset = 300.0 - offset;
                probe.content = 5000.0;
                assert_eq!(probe.core.takes_at_down, Some(takes), "{what}");
                assert_one_decision(&probe, &what);
                let claim = probe.claim_report();
                assert_eq!(
                    (claim.can_consume_down_drag, claim.can_consume_up_drag),
                    takes,
                    "{what}: the claim is exactly the stored decision"
                );
            }
        }
    }

    #[test]
    fn a_flagged_surface_that_took_the_drag_marks_its_claim_cell() {
        let mut probe = Probe::new(ScrollAxis::Vertical);
        probe.core.yield_drag_at_edge = true;
        let cell = Rc::new(Cell::new(InnerScrollState::default()));
        with_scroll_claim(&cell, || {
            send(
                &mut probe,
                PointerPhase::Down,
                Point::new(100.0, 100.0),
                0.0,
            );
        });
        assert!(cell.get().yields_at_edge && !cell.get().took_drag);
        // At the top a finger-down drag is yielded: nothing is marked.
        send(
            &mut probe,
            PointerPhase::Move,
            Point::new(100.0, 140.0),
            16.0,
        );
        assert!(probe.core.yielding && !cell.get().took_drag);
        send(&mut probe, PointerPhase::Up, Point::new(100.0, 140.0), 32.0);
        // A taken drag marks the cell the Down reported into.
        let cell = Rc::new(Cell::new(InnerScrollState::default()));
        with_scroll_claim(&cell, || {
            send(
                &mut probe,
                PointerPhase::Down,
                Point::new(100.0, 100.0),
                0.0,
            );
        });
        send(
            &mut probe,
            PointerPhase::Move,
            Point::new(100.0, 60.0),
            16.0,
        );
        assert!(probe.core.scrolling && cell.get().took_drag);
        assert!(cell.get().registered, "the rest of the report is kept");
    }

    #[test]
    fn a_tween_frame_owes_the_on_scroll_flush_and_a_fling_frame_does_not() {
        let mut probe = Probe::new(ScrollAxis::Vertical);
        probe.core.laid_out = true;
        probe.apply_animate_to(
            300.0,
            AnimateTo {
                duration_ms: 100.0,
                curve: frust_core::Curve::Linear,
            },
            false,
        );
        let at = |ms: u64| {
            PaintCtx::for_test(
                Point::ZERO,
                Size::new(200.0, 200.0),
                FrameTime::from_nanos(ms * 1_000_000),
            )
        };
        probe.pump_fling(&mut at(0));
        assert!(
            !probe.core.scroll_notify_owed,
            "the seeding frame moves nothing"
        );
        probe.pump_fling(&mut at(50));
        assert!(std::mem::take(&mut probe.core.scroll_notify_owed));
        probe.pump_fling(&mut at(200));
        assert_eq!(probe.offset, 300.0);
        assert!(probe.core.ballistic.is_none(), "the tween landed");
        assert!(
            std::mem::take(&mut probe.core.scroll_notify_owed),
            "the landing frame owes it too"
        );

        probe.core.fling = Some(2000.0);
        probe.core.last_anim = None;
        probe.pump_fling(&mut at(300));
        probe.pump_fling(&mut at(316));
        assert!(probe.core.pending_scroll_notify);
        assert!(
            !probe.core.scroll_notify_owed,
            "a fling waits for the next event"
        );
    }

    #[test]
    fn aligned_item_offset_matches_each_alignment() {
        // A 100 px item at 1000 in a 400 px window over a 5000 px range.
        let at = |alignment| aligned_item_offset(1000.0, 100.0, 400.0, 5000.0, alignment);
        assert_eq!(at(ItemAlignment::Start), 1000.0);
        assert_eq!(at(ItemAlignment::Nearest), 1000.0);
        assert_eq!(at(ItemAlignment::Center), 850.0);
        assert_eq!(at(ItemAlignment::End), 700.0);
        // Clamped at both ends of the range.
        assert_eq!(
            aligned_item_offset(0.0, 100.0, 400.0, 5000.0, ItemAlignment::Center),
            0.0
        );
        assert_eq!(
            aligned_item_offset(4900.0, 100.0, 400.0, 4600.0, ItemAlignment::Start),
            4600.0
        );
    }

    #[test]
    fn nearest_item_alignment_three_way() {
        // Window [500, 900).
        let nearest = |start, extent| nearest_item_alignment(start, extent, 500.0, 400.0, 0.5);
        assert_eq!(nearest(600.0, 100.0), None, "fully visible");
        assert_eq!(nearest(499.6, 100.0), None, "inside the tolerance");
        assert_eq!(nearest(400.0, 200.0), Some(ItemAlignment::Start), "before");
        assert_eq!(nearest(850.0, 100.0), Some(ItemAlignment::End), "after");
        assert_eq!(
            nearest(600.0, 500.0),
            Some(ItemAlignment::Start),
            "longer than the window"
        );
    }
}
