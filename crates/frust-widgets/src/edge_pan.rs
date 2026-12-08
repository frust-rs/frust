//! A screen-edge pan detector: [`edge_pan`] wraps one child and reports a drag
//! that starts in a thin zone along one of the child's edges and travels into
//! it, such as a swipe in from the leading edge that reveals a rail or a
//! drawer.
//!
//! # Recognition
//!
//! A primary `Down` inside the zone arms the detector. The zone is
//! [`zone`](EdgePanView::zone) logical px deep (20 by default), measured from
//! the chosen [`EdgePanEdge`] of the widget's own bounds, not the window's. A
//! mouse drag with the primary button works exactly like a touch.
//!
//! Until the drag is decided, every event passes through to the child
//! untouched, so a tap, a long press or a cross-axis scroll that begins in the
//! zone still reaches it. The detector **claims** the gesture on the first
//! `Move` that is past [`TOUCH_SLOP`] along the pan axis, into the child, and
//! further along that axis than across it. Claiming captures the pointer and
//! sends the child one synthesized `Cancel`; from then on the detector owns
//! the pointer until the `Up` or `Cancel`. A drag that first goes across the
//! axis or out toward the edge past the slop is left to the child for the
//! rest of the press. A second contact landing during a claimed pan is
//! ignored.
//!
//! On the claim, `on_start` fires, then `on_update` with the travel since the
//! `Down`, so the updates sum to the whole travel. Progress is that travel
//! divided by [`extent`](EdgePanView::extent) (the widget's size along the pan
//! axis by default), clamped to `0.0..=1.0`. A primary `Up` fires `on_end`
//! with the last progress and the release velocity. A `Cancel` owes
//! `on_cancel`: the `Cancel` arm itself never reaches application state (see
//! `docs/CODE_STANDARDS.md`), so the callback runs from the next pass that
//! carries real state, the `Housekeeping` broadcast of the next rebuild or an
//! earlier pointer event. A non-primary release while panning, or removing the
//! detector mid-pan, fires `on_cancel` too.
//!
//! # Edges and text direction
//!
//! [`EdgePanEdge::Leading`] is the left edge and [`EdgePanEdge::Trailing`] the
//! right edge. The widget crates have no text-direction notion, so the two do
//! not swap in a right-to-left locale.
//!
//! # Arbitration
//!
//! Dispatch is parent first, so whichever recogniser sits higher in the tree
//! sees each `Move` first.
//!
//! - **In-content drags.** The detector claims on its own slop, before its
//!   child sees the `Move`. A horizontal scroll view or a text selection that
//!   starts inside a horizontal zone therefore loses to it once the drag runs
//!   along the axis. A vertical scroll that starts in a leading-edge zone is
//!   unaffected: the drag goes across the axis and the detector stands down.
//! - **The navigator's pop swipe** (left edge only) always wins over a
//!   [`Leading`](EdgePanEdge::Leading) detector on the same press. Inside a
//!   navigator page, the navigator steals first whenever its swipe can arm;
//!   the detector then gets the `Cancel` and never starts. When the swipe
//!   cannot arm (a root page, a vetoed pop, `pop_swipe` off), the navigator
//!   leaves the stream alone and the detector claims. Wrapped around a
//!   navigator, the detector reads the navigator's arm through the same claim
//!   seam a navigator uses for a nested one and stays out of that press. It
//!   passes that arm on to any navigator enclosing it, so an outer navigator
//!   still defers to an inner one across an edge pan. Detectors on the other
//!   three edges ignore the pop swipe.
//! - **Nested detectors on the same edge:** the inner one wins; the outer one
//!   stays out of a press the inner one tracks.
//!
//! # Platform limits
//!
//! The operating system may take an edge swipe before the app sees it:
//! Android's gesture navigation claims swipes from the left and right screen
//! edges, and iOS reserves the screen edges for its own system gestures. A
//! detector whose zone touches a screen edge gets a `Cancel`, or nothing at
//! all, for those. Frust has no API to exclude a region from the system
//! gestures.

use std::cell::Cell;
use std::rc::Rc;

use frust_core::event::PointerId;
use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, PointerEvent, PointerPhase, SemanticsCtx, TOUCH_SLOP, VelocityTracker,
    View, Widget,
};
use kurbo::{Point, Size};

use crate::authoring::{
    ErasedArgCallback, ErasedCallback, TypedArgCallback, erase_callback, erase_callback_arg,
    presses,
};
use crate::nav::{
    EdgePanClaims, ambient_swipe_claim, enclosing_edge_pan_claims, with_edge_pan_claims,
    with_swipe_claim,
};

/// Zone depth when [`zone`](EdgePanView::zone) is not set, in logical px.
const DEFAULT_ZONE: f32 = 20.0;

/// The edge of an [`edge_pan`] widget a pan starts from. The pan travels away
/// from that edge, into the widget.
///
/// `Leading` is the left edge and `Trailing` the right edge, whatever the text
/// direction: the widget crates have no text-direction notion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EdgePanEdge {
    /// The left edge; the pan travels right.
    #[default]
    Leading,
    /// The right edge; the pan travels left.
    Trailing,
    /// The top edge; the pan travels down.
    Top,
    /// The bottom edge; the pan travels up.
    Bottom,
}

impl EdgePanEdge {
    /// This edge's slot in an [`EdgePanClaims`] group.
    fn index(self) -> usize {
        match self {
            Self::Leading => 0,
            Self::Trailing => 1,
            Self::Top => 2,
            Self::Bottom => 3,
        }
    }

    fn is_horizontal(self) -> bool {
        matches!(self, Self::Leading | Self::Trailing)
    }

    /// `+1.0` when travelling into the widget increases the coordinate.
    fn inward(self) -> f64 {
        match self {
            Self::Leading | Self::Top => 1.0,
            Self::Trailing | Self::Bottom => -1.0,
        }
    }

    /// `point` along the pan axis, signed so that larger is further in.
    fn along(self, point: Point) -> f64 {
        let raw = if self.is_horizontal() {
            point.x
        } else {
            point.y
        };
        raw * self.inward()
    }

    /// `point` across the pan axis.
    fn across(self, point: Point) -> f64 {
        if self.is_horizontal() {
            point.y
        } else {
            point.x
        }
    }

    /// The widget's size along the pan axis.
    fn length(self, size: Size) -> f64 {
        if self.is_horizontal() {
            size.width
        } else {
            size.height
        }
    }

    /// Whether `point` lies inside a `zone`-deep strip along this edge of
    /// `size`.
    fn in_zone(self, point: Point, size: Size, zone: f64) -> bool {
        let inside =
            point.x >= 0.0 && point.y >= 0.0 && point.x <= size.width && point.y <= size.height;
        inside
            && match self {
                Self::Leading => point.x <= zone,
                Self::Trailing => point.x >= size.width - zone,
                Self::Top => point.y <= zone,
                Self::Bottom => point.y >= size.height - zone,
            }
    }
}

/// One step of a claimed edge pan, handed to
/// [`on_update`](EdgePanView::on_update).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgePanUpdate {
    /// The travel since the `Down` over the extent, clamped to `0.0..=1.0`.
    pub progress: f32,
    /// The travel since the previous update, in logical px along the pan
    /// axis; positive into the widget.
    pub delta: f32,
    /// The finger velocity along the pan axis, in logical px/s; positive into
    /// the widget.
    pub velocity: f32,
}

/// The release of a claimed edge pan, handed to [`on_end`](EdgePanView::on_end).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgePanEnd {
    /// The progress at release, clamped to `0.0..=1.0`.
    pub progress: f32,
    /// The release velocity along the pan axis, in logical px/s; positive into
    /// the widget.
    pub velocity: f32,
}

/// A view-held app-state callback with no argument.
type StateCallback<State> = Rc<dyn Fn(&mut State)>;

/// A screen-edge pan detector over one child. See the [module docs](self).
pub struct EdgePanView<State: 'static, V> {
    child: V,
    edge: EdgePanEdge,
    zone: f32,
    extent: Option<f32>,
    enabled: bool,
    on_start: Option<StateCallback<State>>,
    on_update: Option<TypedArgCallback<State, EdgePanUpdate>>,
    on_end: Option<TypedArgCallback<State, EdgePanEnd>>,
    on_cancel: Option<StateCallback<State>>,
}

/// Wrap `child` in a screen-edge pan detector on the
/// [`Leading`](EdgePanEdge::Leading) edge with a 20 px zone. It reports nothing
/// until a callback is attached, but still claims the drags it recognises.
pub fn edge_pan<State: 'static, V: View<State>>(child: V) -> EdgePanView<State, V> {
    EdgePanView {
        child,
        edge: EdgePanEdge::Leading,
        zone: DEFAULT_ZONE,
        extent: None,
        enabled: true,
        on_start: None,
        on_update: None,
        on_end: None,
        on_cancel: None,
    }
}

impl<State: 'static, V: View<State>> EdgePanView<State, V> {
    /// The edge a pan starts from (default [`Leading`](EdgePanEdge::Leading),
    /// the left edge).
    pub fn edge(mut self, edge: EdgePanEdge) -> Self {
        self.edge = edge;
        self
    }

    /// The depth of the activation zone, in logical px from the edge of this
    /// widget's own bounds (default 20). A negative value is treated as `0`.
    pub fn zone(mut self, depth: f32) -> Self {
        self.zone = depth;
        self
    }

    /// The travel, in logical px, that maps to progress `1.0` (default: this
    /// widget's size along the pan axis). Values below 1 px are treated as 1.
    pub fn extent(mut self, travel: f32) -> Self {
        self.extent = Some(travel);
        self
    }

    /// Whether the detector arms at all (default `true`). Read at each press:
    /// a pan already claimed runs to its release.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Called once when the detector claims a drag.
    pub fn on_start<F: Fn(&mut State) + 'static>(mut self, f: F) -> Self {
        self.on_start = Some(Rc::new(f));
        self
    }

    /// Called on the claim and on every later move of a claimed pan.
    pub fn on_update<F: Fn(&mut State, EdgePanUpdate) + 'static>(mut self, f: F) -> Self {
        self.on_update = Some(Rc::new(f));
        self
    }

    /// Called when a claimed pan is released with the primary button.
    pub fn on_end<F: Fn(&mut State, EdgePanEnd) + 'static>(mut self, f: F) -> Self {
        self.on_end = Some(Rc::new(f));
        self
    }

    /// Called once when a claimed pan ends without a primary release: a
    /// `Cancel` (delivered on the next pass carrying application state), a
    /// non-primary release, or the detector's removal.
    pub fn on_cancel<F: Fn(&mut State) + 'static>(mut self, f: F) -> Self {
        self.on_cancel = Some(Rc::new(f));
        self
    }
}

/// Where the detector stands in the current press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// No press is being tracked.
    Idle,
    /// A `Down` in the zone; the slop is not crossed yet. Events pass through.
    Armed,
    /// The press is not this detector's: it went across the axis or out
    /// toward the edge, or a navigator or nested edge pan beneath took it.
    /// Events pass through until the release.
    Passing,
    /// The detector claimed the press and owns the pointer.
    Panning,
}

/// The retained widget for an [`EdgePanView`].
pub struct EdgePanWidget {
    child: ChildPod,
    /// The edge of the press being tracked.
    edge: EdgePanEdge,
    /// The configured edge, taken up at the next press.
    next_edge: EdgePanEdge,
    zone: f64,
    extent: Option<f64>,
    enabled: bool,
    on_start: Option<ErasedCallback>,
    on_update: Option<ErasedArgCallback<EdgePanUpdate>>,
    on_end: Option<ErasedArgCallback<EdgePanEnd>>,
    on_cancel: Option<ErasedCallback>,
    phase: Phase,
    /// The contact whose `Down` started the tracked press.
    claimant: PointerId,
    /// That `Down`'s position, which travel is measured from.
    down: Point,
    /// The travel already reported through `on_update`.
    reported: f64,
    /// The last progress reported.
    progress: f64,
    tracker: VelocityTracker,
    /// A `Cancel` ended a claimed pan; `on_cancel` runs on the next pass that
    /// carries application state.
    owes_cancel: bool,
}

impl<State: 'static, V: View<State>> View<State> for EdgePanView<State, V> {
    type Element = EdgePanWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> EdgePanWidget {
        let mut widget = EdgePanWidget {
            child: crate::authoring::build_child(&self.child, ctx),
            edge: self.edge,
            next_edge: self.edge,
            zone: 0.0,
            extent: None,
            enabled: true,
            on_start: None,
            on_update: None,
            on_end: None,
            on_cancel: None,
            phase: Phase::Idle,
            claimant: PointerId::MOUSE,
            down: Point::ZERO,
            reported: 0.0,
            progress: 0.0,
            tracker: VelocityTracker::new(),
            owes_cancel: false,
        };
        self.configure(&mut widget);
        widget
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut EdgePanWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        self.configure(element);
        crate::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut EdgePanWidget, ctx: &mut BuildCtx<'_>) {
        // Removal mid-pan delivers what a `Cancel` would have owed. No
        // application state is in scope here, so it rides a final callback
        // that runs against the enclosing state after the diff.
        if element.phase == Phase::Panning {
            element.owes_cancel = true;
        }
        if std::mem::take(&mut element.owes_cancel)
            && let Some(mut cb) = element.on_cancel.take()
        {
            ctx.defer_final::<State>(move |e| {
                cb(e);
                e.request_redraw();
            });
        }
        crate::authoring::teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl<State: 'static, V: View<State>> EdgePanView<State, V> {
    /// Copy the options and callbacks onto the retained widget. The edge
    /// takes effect at the next press, never mid-gesture.
    fn configure(&self, element: &mut EdgePanWidget) {
        element.next_edge = self.edge;
        element.zone = f64::from(self.zone.max(0.0));
        element.extent = self.extent.map(|e| f64::from(e).max(1.0));
        element.enabled = self.enabled;
        element.on_start = self.on_start.as_ref().map(erase_callback);
        element.on_update = self.on_update.as_ref().map(erase_callback_arg);
        element.on_end = self.on_end.as_ref().map(erase_callback_arg);
        element.on_cancel = self.on_cancel.as_ref().map(erase_callback);
    }
}

impl EdgePanWidget {
    /// The raw input clock in ms, which dates the velocity samples.
    fn now_ms(ctx: &EventCtx) -> f64 {
        ctx.input_time().as_secs_f64() * 1000.0
    }

    /// Pay an owed `on_cancel` from a pass that carries application state.
    fn flush_owed_cancel(&mut self, ctx: &mut EventCtx) {
        if std::mem::take(&mut self.owes_cancel)
            && let Some(cb) = self.on_cancel.as_mut()
        {
            cb(ctx);
            ctx.request_redraw();
        }
    }

    /// Fire `on_cancel` now; for passes that carry application state.
    fn cancel_now(&mut self, ctx: &mut EventCtx) {
        self.owes_cancel = true;
        self.flush_owed_cancel(ctx);
    }

    fn reset(&mut self) {
        self.phase = Phase::Idle;
        self.reported = 0.0;
        self.progress = 0.0;
        self.tracker.clear();
    }

    /// The travel since the `Down`: along the axis (positive into the widget)
    /// and the absolute distance across it.
    fn travel(&self, position: Point) -> (f64, f64) {
        let along = self.edge.along(position) - self.edge.along(self.down);
        let across = (self.edge.across(position) - self.edge.across(self.down)).abs();
        (along, across)
    }

    /// A press: arm when it lands in the zone, after letting a navigator or a
    /// nested edge pan beneath report whether it took the press.
    fn press(
        &mut self,
        ctx: &mut EventCtx,
        event: &InputEvent,
        p: &PointerEvent,
        id: PointerId,
    ) -> EventResult {
        if self.phase == Phase::Panning {
            // A fresh press while a pan is still open: its release never
            // came. The `Down` carries application state, so end it now.
            self.cancel_now(ctx);
        }
        self.reset();
        self.edge = self.next_edge;
        let tracking =
            self.enabled && presses(p) && self.edge.in_zone(p.position, ctx.size(), self.zone);
        if !tracking {
            return crate::authoring::route_event_single(&mut self.child, ctx, event);
        }
        // Read the nearest enclosing edge pan before installing our own group.
        let enclosing = enclosing_edge_pan_claims();
        let pans = EdgePanClaims::new();
        let nav = Rc::new(Cell::new(false));
        let child = &mut self.child;
        let result = with_edge_pan_claims(&pans, || {
            with_swipe_claim(&nav, || {
                crate::authoring::route_event_single(child, ctx, event)
            })
        });
        // A navigator's arm beneath passes on to whatever navigator (or edge
        // pan) encloses this one, as a nested navigator's would.
        if let Some(host) = ambient_swipe_claim() {
            host.set(host.get() || nav.get());
        }
        // This press is on our edge now, whoever below ends up with it.
        if let Some(outer) = &enclosing {
            outer.absorb(&pans);
            outer.edge(self.edge.index()).set(true);
        }
        let taken_below =
            pans.edge(self.edge.index()).get() || (self.edge == EdgePanEdge::Leading && nav.get());
        self.phase = if taken_below {
            Phase::Passing
        } else {
            Phase::Armed
        };
        self.claimant = id;
        self.down = p.position;
        self.tracker
            .record(Self::now_ms(ctx), self.edge.along(p.position));
        result
    }

    /// Take the press over: cancel the child, capture the pointer, start.
    fn claim(&mut self, ctx: &mut EventCtx, p: &PointerEvent, along: f64) {
        let cancel = InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Cancel,
            ..*p
        });
        self.child.event_child(ctx, &cancel);
        // A takeover, not the gesture's end: releasing through the context
        // also ends a contact opt-in held below.
        ctx.release_captured_child(&mut self.child);
        ctx.capture_pointer();
        self.phase = Phase::Panning;
        if let Some(cb) = self.on_start.as_mut() {
            cb(ctx);
        }
        self.report(ctx, along);
        ctx.request_redraw();
    }

    /// Report the pan's travel through `on_update` when it changed.
    fn report(&mut self, ctx: &mut EventCtx, along: f64) {
        let delta = along - self.reported;
        if delta == 0.0 {
            return;
        }
        self.reported = along;
        let extent = self
            .extent
            .unwrap_or_else(|| self.edge.length(ctx.size()))
            .max(1.0);
        self.progress = (along / extent).clamp(0.0, 1.0);
        let update = EdgePanUpdate {
            progress: self.progress as f32,
            delta: delta as f32,
            velocity: self.tracker.velocity() as f32,
        };
        if let Some(cb) = self.on_update.as_mut() {
            cb(ctx, update);
        }
        ctx.request_redraw();
    }

    fn moved(&mut self, ctx: &mut EventCtx, event: &InputEvent, p: &PointerEvent) -> EventResult {
        match self.phase {
            Phase::Idle | Phase::Passing => {
                crate::authoring::route_event_single(&mut self.child, ctx, event)
            }
            Phase::Armed => {
                self.tracker
                    .record(Self::now_ms(ctx), self.edge.along(p.position));
                let (along, across) = self.travel(p.position);
                if along > TOUCH_SLOP && along > across {
                    self.claim(ctx, p, along);
                    EventResult::Handled
                } else {
                    if across > TOUCH_SLOP || along < -TOUCH_SLOP {
                        // Across the axis or out toward the edge: the child's.
                        self.phase = Phase::Passing;
                    }
                    crate::authoring::route_event_single(&mut self.child, ctx, event)
                }
            }
            Phase::Panning => {
                self.tracker
                    .record(Self::now_ms(ctx), self.edge.along(p.position));
                let (along, _) = self.travel(p.position);
                self.report(ctx, along);
                EventResult::Handled
            }
        }
    }

    fn released(
        &mut self,
        ctx: &mut EventCtx,
        event: &InputEvent,
        p: &PointerEvent,
    ) -> EventResult {
        if self.phase != Phase::Panning {
            self.reset();
            return crate::authoring::route_event_single(&mut self.child, ctx, event);
        }
        match p.phase {
            PointerPhase::Up if presses(p) => {
                let (along, _) = self.travel(p.position);
                self.report(ctx, along);
                let end = EdgePanEnd {
                    progress: self.progress as f32,
                    velocity: self.tracker.velocity() as f32,
                };
                if let Some(cb) = self.on_end.as_mut() {
                    cb(ctx, end);
                }
                ctx.request_redraw();
            }
            // A non-primary release ends the capture too, and carries
            // application state: cancel now.
            PointerPhase::Up => self.cancel_now(ctx),
            _ => {
                // The `Cancel` arm never reaches application state: owe the
                // callback to the next pass that carries it.
                self.owes_cancel = true;
                frust_core::mark_pending_result_flush();
                ctx.request_redraw();
            }
        }
        self.reset();
        EventResult::Handled
    }
}

impl Widget for EdgePanWidget {
    fn baseline(&self) -> Option<f64> {
        self.child.baseline_in_parent()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        bc.constrain(size)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            // An owed `on_cancel` rides the first broadcast after its
            // `Cancel`: the `Housekeeping` pass carries application state.
            self.flush_owed_cancel(ctx);
            return crate::authoring::route_event_single(&mut self.child, ctx, event);
        }
        let InputEvent::Pointer(p) = event else {
            return crate::authoring::route_event_single(&mut self.child, ctx, event);
        };
        if p.phase != PointerPhase::Cancel {
            self.flush_owed_cancel(ctx);
        }
        let id = ctx.pointer_id();
        if self.phase != Phase::Idle && id != self.claimant {
            // Another contact: a claimed pan ignores it, otherwise it is the
            // child's.
            if self.phase == Phase::Panning {
                return EventResult::Handled;
            }
            return crate::authoring::route_event_single(&mut self.child, ctx, event);
        }
        match p.phase {
            PointerPhase::Down if self.phase == Phase::Idle || presses(p) => {
                self.press(ctx, event, p, id)
            }
            // A chorded non-primary press during a claimed pan is swallowed.
            PointerPhase::Down if self.phase == Phase::Panning => EventResult::Handled,
            PointerPhase::Down => crate::authoring::route_event_single(&mut self.child, ctx, event),
            PointerPhase::Move => self.moved(ctx, event, p),
            PointerPhase::Up | PointerPhase::Cancel => self.released(ctx, event, p),
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // Transparent wrapper: forward to the single child.
        self.child.semantics_child(ctx);
    }

    crate::authoring::visit_children!(child);
}
