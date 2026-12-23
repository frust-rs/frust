//! The nested drag claim: the drag axes the widgets below a primary `Down`
//! forward will take, collected per press like `scroll.rs`'s nested-scroll
//! claim. A host pushes a fresh cell around the forward ([`with_drag_claim`]),
//! a widget below ORs its axes into the nearest cell ([`claim_drag`]), and the
//! host reads it back once the forward returns.
//!
//! A `GestureDetector` with a drag wired hosts a cell and claims what it
//! collected plus its own axes from the host above; `pan_zoom` claims both
//! axes for a press its child ignores. A scroll surface passes cross-axis
//! claims up, and own-axis ones only when its takeover will not fire on this
//! press; a direction-free snapshot, so a one-direction edge yield still
//! hides them. `edge_pan` and `draggable` write none. See `docs/widgets/gestures.md`.
//!
//! The cell also carries one fact downward: [`DragClaim::host_defers`], set
//! when a detector above opted into `defer_to_nested_drags()`. That detector
//! sets it on the cell it hosts; every other host (a detector with a drag
//! wired but no opt-in, a scroll surface) copies it from the ambient cell
//! into its own ([`DragClaim::for_host`]), so it survives intermediate hosts,
//! and [`claim_drag`] keeps it. A scroll surface whose content fits, at rest,
//! under such a host leaves a press whose content claimed the surface's own
//! axis to that content: it takes nothing over and passes the claim up.
//!
//! [`claim_drag_exclusive`] marks a claim so that scroll surfaces at rest
//! leave the press to the claimant: see its docs and `docs/widgets/gestures.md`.

use std::cell::Cell;
use std::ops::{BitOr, BitOrAssign};
use std::rc::Rc;

use crate::thread_state;

/// A set of drag axes (none, horizontal, vertical or both); combine with `|`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DragAxes {
    horizontal: bool,
    vertical: bool,
}

impl DragAxes {
    /// No axis.
    pub const NONE: Self = Self::new(false, false);
    /// The horizontal axis only.
    pub const HORIZONTAL: Self = Self::new(true, false);
    /// The vertical axis only.
    pub const VERTICAL: Self = Self::new(false, true);
    /// Both axes: a free pan.
    pub const BOTH: Self = Self::new(true, true);

    const fn new(horizontal: bool, vertical: bool) -> Self {
        Self {
            horizontal,
            vertical,
        }
    }

    /// Whether the set holds the horizontal axis.
    pub const fn horizontal(self) -> bool {
        self.horizontal
    }

    /// Whether the set holds the vertical axis.
    pub const fn vertical(self) -> bool {
        self.vertical
    }

    /// Whether the set holds no axis.
    pub const fn is_empty(self) -> bool {
        !self.horizontal && !self.vertical
    }

    /// Every axis in either set.
    pub const fn union(self, other: Self) -> Self {
        Self::new(
            self.horizontal || other.horizontal,
            self.vertical || other.vertical,
        )
    }

    /// The axes of this set that are not in `other`.
    pub(crate) const fn without(self, other: Self) -> Self {
        Self::new(
            self.horizontal && !other.horizontal,
            self.vertical && !other.vertical,
        )
    }

    /// Whether this set and `other` share an axis.
    pub(crate) const fn intersects(self, other: Self) -> bool {
        (self.horizontal && other.horizontal) || (self.vertical && other.vertical)
    }
}

impl BitOr for DragAxes {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        self.union(rhs)
    }
}

impl BitOrAssign for DragAxes {
    fn bitor_assign(&mut self, rhs: Self) {
        *self = self.union(rhs);
    }
}

/// The union of the axes claimed below one host's `Down` forward, and
/// whether a host above that one defers to nested drags. Hosts build it with
/// [`DragClaim::for_host`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DragClaim {
    pub(crate) axes: DragAxes,
    /// The subset of `axes` claimed exclusively ([`claim_drag_exclusive`]).
    pub(crate) exclusive: DragAxes,
    /// Whether a drag host at or above the one that pushed this cell opted
    /// into `defer_to_nested_drags()`: written by the host before its
    /// forward, read by the widgets below, never by the claims they write.
    pub(crate) host_defers: bool,
}

impl DragClaim {
    /// A fresh cell for a host about to forward a `Down`: no axes, and
    /// [`Self::host_defers`] set when `defers` (the host itself opted in) or
    /// when the ambient cell, if any, already carries it.
    pub(crate) fn for_host(defers: bool) -> Self {
        Self {
            axes: DragAxes::NONE,
            exclusive: DragAxes::NONE,
            host_defers: defers || ambient_host_defers(),
        }
    }
}

/// Whether the ambient cell, if any, says a host above defers to nested
/// drags ([`DragClaim::host_defers`]).
pub(crate) fn ambient_host_defers() -> bool {
    ambient_drag_claim().is_some_and(|cell| cell.get().host_defers)
}

/// Pops `drag_claim` on drop, so an unwinding forward leaves no stale cell.
struct DragClaimGuard;

impl Drop for DragClaimGuard {
    fn drop(&mut self) {
        let _ = thread_state::try_with(|locals| {
            locals.drag_claim.borrow_mut().pop();
        });
    }
}

/// Run `f` (a host's `Down` forward) with `claim` as the ambient cell; the
/// stack borrow is released before `f` runs, so `f` may nest another host.
pub(crate) fn with_drag_claim<R>(claim: &Rc<Cell<DragClaim>>, f: impl FnOnce() -> R) -> R {
    thread_state::with(|locals| locals.drag_claim.borrow_mut().push(Rc::clone(claim)));
    let _guard = DragClaimGuard;
    f()
}

/// The cell of the nearest host currently forwarding a `Down`, if any.
pub(crate) fn ambient_drag_claim() -> Option<Rc<Cell<DragClaim>>> {
    thread_state::with(|locals| locals.drag_claim.borrow().last().cloned())
}

/// Tell the nearest drag host above that this press will drag on `axes`.
///
/// Call it while handling a primary pointer `Down` the widget will turn into
/// a drag on those axes. The claim is a snapshot for the press, read when the
/// `Down` forward returns; claim only when the widget would really take the
/// drag (enabled, a drag callback wired). With no host above it does nothing.
pub fn claim_drag(axes: DragAxes) {
    claim_drag_up(axes, DragAxes::NONE);
}

/// Claim `axes` for this press exclusively: as [`claim_drag`], and a scroll
/// surface above whose scroll axis is among them leaves the press to the
/// caller. Call it on the primary `Down`, only for axes the widget handles.
///
/// The mark holds off scroll surfaces only. A `GestureDetector` above without
/// `defer_to_nested_drags()` still starts its drag (both act), and edge pan,
/// back swipe, sheet or dismissible drags and other drag engines do not read
/// it. A surface moving or displaced at the `Down` keeps its ordinary rule,
/// which normally takes the press, so handle `Cancel` (undo or recentre): it
/// can follow the first moves. It lasts one press, leaves wheel, trackpad and
/// keyboard scrolling alone, and does nothing with no host above.
pub fn claim_drag_exclusive(axes: DragAxes) {
    claim_drag_up(axes, axes);
}

/// Claim `axes` from the nearest host, of which `exclusive` are exclusive: the
/// form a host uses to pass on what it collected. `exclusive` joins `axes`, so
/// the cell's marks stay a subset of its axes.
pub(crate) fn claim_drag_up(axes: DragAxes, exclusive: DragAxes) {
    let axes = axes | exclusive;
    if axes.is_empty() {
        return;
    }
    if let Some(cell) = ambient_drag_claim() {
        let claim = cell.get();
        cell.set(DragClaim {
            axes: claim.axes | axes,
            exclusive: claim.exclusive | exclusive,
            ..claim
        });
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::rc::Rc;

    use frust_core::{
        BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, FrameTime, InputEvent,
        LayoutCtx, PaintCtx, PaintScene, PointerButton, PointerEvent, PointerPhase, RenderRoot,
        View, Widget,
    };
    use kurbo::{Point, Size};

    use super::*;
    use crate::{
        Bouncing, Clamping, GestureDetector, SizedBox, column, item_strip, pan_zoom, scroll_view,
    };

    #[test]
    fn axes_combine_as_a_set() {
        assert!(DragAxes::NONE.is_empty());
        assert_eq!(DragAxes::HORIZONTAL | DragAxes::VERTICAL, DragAxes::BOTH);
        let mut axes = DragAxes::default();
        axes |= DragAxes::VERTICAL;
        assert!(axes.vertical() && !axes.horizontal());
        assert_eq!(axes.union(DragAxes::NONE), DragAxes::VERTICAL);
        assert_eq!(
            DragAxes::BOTH.without(DragAxes::VERTICAL),
            DragAxes::HORIZONTAL
        );
        assert!(DragAxes::VERTICAL.without(DragAxes::BOTH).is_empty());
    }

    #[test]
    fn a_claim_reaches_only_the_nearest_cell_and_unions_its_axes() {
        let outer = Rc::new(Cell::new(DragClaim::for_host(false)));
        let inner = Rc::new(Cell::new(DragClaim::for_host(false)));
        with_drag_claim(&outer, || {
            with_drag_claim(&inner, || {
                claim_drag(DragAxes::HORIZONTAL);
                claim_drag(DragAxes::VERTICAL);
            });
        });
        assert_eq!(inner.get().axes, DragAxes::BOTH);
        assert!(outer.get().axes.is_empty());
        assert!(ambient_drag_claim().is_none());
    }

    #[test]
    fn the_deferring_flag_survives_claims_and_intermediate_hosts() {
        let outer = Rc::new(Cell::new(DragClaim::for_host(true)));
        let middle = Rc::new(Cell::new(DragClaim::for_host(false)));
        assert!(
            !middle.get().host_defers,
            "no ambient cell: nothing to copy"
        );
        with_drag_claim(&outer, || {
            let middle = Rc::new(Cell::new(DragClaim::for_host(false)));
            assert!(middle.get().host_defers, "copied from the ambient cell");
            with_drag_claim(&middle, || {
                claim_drag(DragAxes::VERTICAL);
                assert!(ambient_host_defers());
            });
            assert_eq!(middle.get().axes, DragAxes::VERTICAL);
            assert!(middle.get().host_defers, "a claim keeps the flag");
        });
        assert!(outer.get().host_defers);
        assert!(!ambient_host_defers());
    }

    #[test]
    fn a_claim_with_no_host_is_a_no_op() {
        claim_drag(DragAxes::BOTH);
        assert!(ambient_drag_claim().is_none());
    }

    #[test]
    fn an_unwinding_forward_pops_its_cell() {
        let cell = Rc::new(Cell::new(DragClaim::for_host(false)));
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            with_drag_claim(&cell, || panic!("child dispatch panicked"))
        }));
        assert!(unwound.is_err());
        assert!(ambient_drag_claim().is_none());
    }

    #[test]
    fn an_exclusive_claim_is_recorded_as_a_subset_of_the_axes() {
        let cell = Rc::new(Cell::new(DragClaim::for_host(false)));
        with_drag_claim(&cell, || {
            claim_drag(DragAxes::VERTICAL);
            assert!(cell.get().exclusive.is_empty(), "a plain claim is unmarked");
            claim_drag_exclusive(DragAxes::HORIZONTAL);
            claim_drag(DragAxes::HORIZONTAL);
        });
        assert_eq!(cell.get().axes, DragAxes::BOTH);
        assert_eq!(cell.get().exclusive, DragAxes::HORIZONTAL);
    }

    #[test]
    fn an_exclusive_mark_is_reset_per_host_and_forwarded_through_hosts() {
        claim_drag_exclusive(DragAxes::BOTH);
        assert!(ambient_drag_claim().is_none(), "no host: a no-op");
        let outer = Rc::new(Cell::new(DragClaim::for_host(true)));
        with_drag_claim(&outer, || {
            claim_drag_exclusive(DragAxes::VERTICAL);
            let middle = Rc::new(Cell::new(DragClaim::for_host(false)));
            assert!(middle.get().exclusive.is_empty(), "a fresh cell");
            with_drag_claim(&middle, || claim_drag_exclusive(DragAxes::HORIZONTAL));
            let collected = middle.get();
            claim_drag_up(collected.axes | DragAxes::VERTICAL, collected.exclusive);
        });
        assert_eq!(outer.get().axes, DragAxes::BOTH);
        assert_eq!(outer.get().exclusive, DragAxes::BOTH);
        assert!(outer.get().host_defers, "a claim keeps the flag");
    }

    /// A 200 x 200 leaf that claims `axes` on every primary `Down`,
    /// exclusively when `exclusive` is set, and records the phases it gets.
    #[derive(Clone, Copy)]
    struct Recorder {
        axes: DragAxes,
        exclusive: bool,
    }

    impl View<Vec<PointerPhase>> for Recorder {
        type Element = Recorder;

        fn build(&self, _ctx: &mut BuildCtx<'_>) -> Recorder {
            *self
        }

        fn rebuild(&self, _: &Self, element: &mut Recorder, _: &mut BuildCtx<'_>) -> ChangeFlags {
            *element = *self;
            ChangeFlags::NONE
        }
    }

    impl Widget for Recorder {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(200.0, 200.0))
        }

        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}

        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            let InputEvent::Pointer(p) = event else {
                return EventResult::Ignored;
            };
            if p.phase == PointerPhase::Down {
                ctx.capture_pointer();
                if self.exclusive {
                    claim_drag_exclusive(self.axes);
                } else {
                    claim_drag(self.axes);
                }
            }
            ctx.state_mut::<Vec<PointerPhase>>().push(p.phase);
            EventResult::Handled
        }
    }

    /// Press the view `build` returns under a host cell and drag 100 px by
    /// steps of `step`; returns the cell and the phases the leaf received.
    fn dragged_under_a_host<V: View<Vec<PointerPhase>>>(
        step: kurbo::Vec2,
        mut build: impl FnMut(&mut Vec<PointerPhase>) -> V,
    ) -> (DragClaim, Vec<PointerPhase>) {
        let mut root: RenderRoot<Vec<PointerPhase>, V> = RenderRoot::new();
        let mut phases = Vec::new();
        root.rebuild(&mut build, &mut phases);
        root.layout(Size::new(200.0, 400.0));
        root.paint(&mut NullScene, FrameTime::ZERO);
        let host = Rc::new(Cell::new(DragClaim::for_host(false)));
        let from = Point::new(50.0, 50.0);
        let pointer = |phase, position| {
            InputEvent::Pointer(PointerEvent {
                phase,
                position,
                button: PointerButton::Primary,
            })
        };
        with_drag_claim(&host, || {
            root.event(&mut phases, &pointer(PointerPhase::Down, from))
        });
        for n in 1..=10 {
            let to = from + step * f64::from(n);
            root.event(&mut phases, &pointer(PointerPhase::Move, to));
        }
        root.event(&mut phases, &pointer(PointerPhase::Up, from + step * 10.0));
        (host.get(), phases)
    }

    #[test]
    fn a_surface_whose_content_fits_leaves_an_exclusive_claim_and_passes_its_mark_up() {
        let mut whole = vec![PointerPhase::Down];
        whole.extend([PointerPhase::Move; 10]);
        whole.push(PointerPhase::Up);
        let leaf = |axes| Recorder {
            axes,
            exclusive: true,
        };
        let down = kurbo::Vec2::new(0.0, 10.0);
        let right = kurbo::Vec2::new(10.0, 0.0);
        let vertical = leaf(DragAxes::VERTICAL);
        let horizontal = leaf(DragAxes::HORIZONTAL);
        let strip = move || item_strip([(0u32, horizontal)]);
        for (claim, phases, axes) in [
            dragged_under_a_host(down, |_| scroll_view(vertical).physics(Clamping::new())),
            dragged_under_a_host(down, |_| scroll_view(vertical).physics(Bouncing::new())),
        ]
        .map(|(claim, phases)| (claim, phases, DragAxes::VERTICAL))
        .into_iter()
        .chain(
            [
                dragged_under_a_host(right, |_| strip().physics(Clamping::new())),
                dragged_under_a_host(right, |_| strip().physics(Bouncing::new())),
            ]
            .map(|(claim, phases)| (claim, phases, DragAxes::HORIZONTAL)),
        ) {
            assert_eq!(phases, whole, "{axes:?}: no Cancel");
            assert_eq!(claim.axes, axes);
            assert_eq!(claim.exclusive, axes, "the mark reaches the host");
        }

        // The control: unmarked, a fitting `Bouncing` surface takes the press.
        let plain = Recorder {
            axes: DragAxes::VERTICAL,
            exclusive: false,
        };
        let (claim, phases) =
            dragged_under_a_host(down, |_| scroll_view(plain).physics(Bouncing::new()));
        assert_eq!(phases.last(), Some(&PointerPhase::Cancel));
        assert!(claim.axes.is_empty());
    }

    /// A leaf `height` px tall that claims `axes` on every primary `Down` and
    /// handles it when `handles` is set.
    #[derive(Clone, Copy)]
    struct Claimer {
        axes: DragAxes,
        handles: bool,
        height: f64,
    }

    impl Claimer {
        fn new(axes: DragAxes, handles: bool) -> Self {
            Self {
                axes,
                handles,
                height: 100.0,
            }
        }
    }

    impl<State: 'static> View<State> for Claimer {
        type Element = Claimer;

        fn build(&self, _ctx: &mut BuildCtx<'_>) -> Claimer {
            *self
        }

        fn rebuild(&self, _: &Self, element: &mut Claimer, _: &mut BuildCtx<'_>) -> ChangeFlags {
            *element = *self;
            ChangeFlags::NONE
        }
    }

    impl Widget for Claimer {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(200.0, self.height))
        }

        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}

        fn event(&mut self, _ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            match event {
                InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                    claim_drag(self.axes);
                    if self.handles {
                        EventResult::Handled
                    } else {
                        EventResult::Ignored
                    }
                }
                _ => EventResult::Ignored,
            }
        }
    }

    struct NullScene;

    impl PaintScene for NullScene {
        fn fill_rect(&mut self, _origin: Point, _size: Size, _color: peniko::Color) {}
        fn draw_text(&mut self, _origin: Point, _text: &str) {}
    }

    /// Lay the view `build` returns out in a 200 x 400 window, press it once
    /// inside a host cell of the test's own, and return what reached that cell.
    fn claimed_above<V: View<()>>(build: impl FnMut(&mut ()) -> V) -> DragAxes {
        claimed_under(false, build)
    }

    /// [`claimed_above`] under a host cell whose [`DragClaim::host_defers`]
    /// is `host_defers`.
    fn claimed_under<V: View<()>>(
        host_defers: bool,
        mut build: impl FnMut(&mut ()) -> V,
    ) -> DragAxes {
        let mut root: RenderRoot<(), V> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut build, &mut state);
        root.layout(Size::new(200.0, 400.0));
        root.paint(&mut NullScene, FrameTime::ZERO);
        let host = Rc::new(Cell::new(DragClaim {
            axes: DragAxes::NONE,
            exclusive: DragAxes::NONE,
            host_defers,
        }));
        let down = InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Down,
            position: Point::new(50.0, 50.0),
            button: PointerButton::Primary,
        });
        with_drag_claim(&host, || root.event(&mut state, &down));
        host.get().axes
    }

    /// Scroll-view content claiming `axes`, `height` px tall.
    fn content(axes: DragAxes, height: f64) -> Claimer {
        Claimer {
            height,
            ..Claimer::new(axes, true)
        }
    }

    #[test]
    fn a_scroll_surface_that_can_take_the_drag_keeps_its_own_axis_claims() {
        let long = |axes: DragAxes| claimed_above(move |_| scroll_view(content(axes, 1000.0)));
        assert!(long(DragAxes::VERTICAL).is_empty());
        assert_eq!(long(DragAxes::BOTH), DragAxes::HORIZONTAL);
    }

    /// A surface that takes the press over an exclusive claimant drops its own
    /// axis, mark included, and still passes the cross-axis mark up.
    #[test]
    fn a_surface_that_takes_the_press_passes_no_own_axis_mark_up() {
        let claimant = Recorder {
            axes: DragAxes::BOTH,
            exclusive: true,
        };
        let unclaimed = Recorder {
            axes: DragAxes::NONE,
            exclusive: false,
        };
        // Flinging after a finger-up drag, and springing back after a
        // finger-down drag past the leading edge.
        for (travel, bouncing) in [(-10.0, false), (10.0, true)] {
            let leaf = Rc::new(Cell::new(unclaimed));
            let shown = Rc::clone(&leaf);
            let mut build = move |_: &mut Vec<PointerPhase>| {
                let leaf = shown.get();
                let view = scroll_view(column().child(leaf).child(leaf).child(leaf));
                if bouncing {
                    view.physics(Bouncing::new())
                } else {
                    view.physics(Clamping::new())
                }
            };
            let mut root: RenderRoot<Vec<PointerPhase>, _> = RenderRoot::new();
            let mut phases = Vec::new();
            let mut clock_ms = 0;
            let mut frame = |root: &mut RenderRoot<_, _>, phases: &mut Vec<PointerPhase>| {
                root.rebuild(&mut build, phases);
                root.layout(Size::new(200.0, 400.0));
                root.paint(&mut NullScene, FrameTime::from_nanos(clock_ms * 1_000_000));
                clock_ms += 16;
            };
            frame(&mut root, &mut phases);
            let pointer = |phase, y| {
                InputEvent::Pointer(PointerEvent {
                    phase,
                    position: Point::new(50.0, y),
                    button: PointerButton::Primary,
                })
            };
            root.event(&mut phases, &pointer(PointerPhase::Down, 200.0));
            for n in 1..=10 {
                let y = 200.0 + travel * f64::from(n);
                root.event(&mut phases, &pointer(PointerPhase::Move, y));
                frame(&mut root, &mut phases);
            }
            let y = 200.0 + travel * 10.0;
            root.event(&mut phases, &pointer(PointerPhase::Up, y));
            leaf.set(claimant);
            frame(&mut root, &mut phases);

            let host = Rc::new(Cell::new(DragClaim::for_host(false)));
            with_drag_claim(&host, || {
                root.event(&mut phases, &pointer(PointerPhase::Down, 200.0))
            });
            let claim = host.get();
            assert_eq!(claim.axes, DragAxes::HORIZONTAL, "bouncing {bouncing}");
            assert_eq!(claim.exclusive, DragAxes::HORIZONTAL, "bouncing {bouncing}");
        }
    }

    #[test]
    fn a_scroll_surface_always_passes_cross_axis_claims_up() {
        for height in [200.0, 1000.0] {
            let claimed = claimed_above(|_| scroll_view(content(DragAxes::HORIZONTAL, height)));
            assert_eq!(claimed, DragAxes::HORIZONTAL, "content {height} px tall");
        }
    }

    #[test]
    fn a_scroll_surface_passes_own_axis_claims_up_only_when_it_cannot_take_the_press() {
        let fitting = content(DragAxes::VERTICAL, 200.0);
        let clamping = claimed_above(|_| scroll_view(fitting).physics(Clamping::new()));
        assert_eq!(
            clamping,
            DragAxes::VERTICAL,
            "Clamping refuses content that fits"
        );
        let bouncing = claimed_above(|_| scroll_view(fitting).physics(Bouncing::new()));
        assert!(
            bouncing.is_empty(),
            "Bouncing rubber-bands content that fits"
        );
        let yielding = claimed_above(|_| {
            scroll_view(fitting)
                .physics(Bouncing::new())
                .yield_drag_at_edge()
        });
        assert_eq!(yielding, DragAxes::VERTICAL, "it yields both directions");
    }

    #[test]
    fn a_fitting_bouncing_surface_under_a_deferring_host_passes_own_axis_claims_up() {
        let fitting = content(DragAxes::VERTICAL, 200.0);
        let bouncing = |host_defers| {
            claimed_under(host_defers, |_| {
                scroll_view(fitting).physics(Bouncing::new())
            })
        };
        assert_eq!(bouncing(true), DragAxes::VERTICAL, "it leaves the press");
        assert!(
            bouncing(false).is_empty(),
            "no deferring host: it rubber-bands"
        );
        let long = claimed_under(true, |_| {
            scroll_view(content(DragAxes::VERTICAL, 1000.0)).physics(Bouncing::new())
        });
        assert!(long.is_empty(), "content that can scroll is the surface's");
        let cross = claimed_under(true, |_| {
            scroll_view(content(DragAxes::HORIZONTAL, 200.0)).physics(Bouncing::new())
        });
        assert_eq!(cross, DragAxes::HORIZONTAL, "no own-axis claim: unchanged");
    }

    /// A nested scroll that can take either direction makes the long scroll
    /// around it defer every drag, so the detector's claim between them
    /// passes on up.
    #[test]
    fn a_scroll_surface_deferring_every_direction_passes_own_axis_claims_up() {
        let claimed = claimed_above(|_| {
            let inner = scroll_view(content(DragAxes::NONE, 1000.0)).physics(Bouncing::new());
            let detector =
                GestureDetector::<(), _>(inner).on_vertical_drag_start(|_: &mut (), _| {});
            scroll_view(
                column()
                    .child(SizedBox(None, Some(300.0)).child(detector))
                    .child(content(DragAxes::NONE, 1000.0)),
            )
        });
        assert_eq!(claimed, DragAxes::VERTICAL);
    }

    #[test]
    fn pan_zoom_claims_both_axes_only_for_a_press_its_child_ignores() {
        let ignored = claimed_above(|_| pan_zoom(Claimer::new(DragAxes::NONE, false)));
        assert_eq!(ignored, DragAxes::BOTH);
        let owned = claimed_above(|_| pan_zoom(Claimer::new(DragAxes::NONE, true)));
        assert!(owned.is_empty());
    }

    #[test]
    fn a_tap_only_detector_adds_nothing_and_passes_claims_through() {
        let blank = claimed_above(|_| {
            GestureDetector::<(), _>(Claimer::new(DragAxes::NONE, false)).on_tap(|_: &mut ()| {})
        });
        assert!(blank.is_empty());
        let claimed = claimed_above(|_| {
            GestureDetector::<(), _>(Claimer::new(DragAxes::VERTICAL, true)).on_tap(|_: &mut ()| {})
        });
        assert_eq!(claimed, DragAxes::VERTICAL);
    }

    #[test]
    fn a_drag_detector_passes_its_own_axes_and_its_content_claims_up() {
        let vertical = claimed_above(|_| {
            GestureDetector::<(), _>(Claimer::new(DragAxes::HORIZONTAL, true))
                .on_vertical_drag_start(|_: &mut (), _| {})
        });
        assert_eq!(vertical, DragAxes::BOTH);
        let pan = claimed_above(|_| {
            GestureDetector::<(), _>(Claimer::new(DragAxes::NONE, false))
                .on_pan_update(|_: &mut (), _| {})
        });
        assert_eq!(pan, DragAxes::BOTH);
    }
}
