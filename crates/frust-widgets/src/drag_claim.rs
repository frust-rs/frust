//! The nested drag claim: the drag axes the widgets below a primary `Down`
//! forward will take, collected per press like `scroll.rs`'s nested-scroll
//! claim. A host pushes a fresh cell around the forward ([`with_drag_claim`]),
//! a widget below ORs its axes into the nearest cell ([`claim_drag`]), and the
//! host reads it back once the forward returns.
//!
//! A `GestureDetector` with a drag wired hosts a cell and claims what it
//! collected plus its own axes from the host above; `pan_zoom` claims both
//! axes for a press its child ignores; a scroll surface passes its cell up
//! only while it has nothing to scroll. `edge_pan` and `draggable` write no
//! claim. See `docs/widgets/gestures.md`.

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

/// The union of the axes claimed below one host's `Down` forward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DragClaim {
    pub(crate) axes: DragAxes,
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
    if axes.is_empty() {
        return;
    }
    if let Some(cell) = ambient_drag_claim() {
        let claim = cell.get();
        cell.set(DragClaim {
            axes: claim.axes | axes,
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
    use crate::{GestureDetector, pan_zoom, scroll_view};

    #[test]
    fn axes_combine_as_a_set() {
        assert!(DragAxes::NONE.is_empty());
        assert_eq!(DragAxes::HORIZONTAL | DragAxes::VERTICAL, DragAxes::BOTH);
        let mut axes = DragAxes::default();
        axes |= DragAxes::VERTICAL;
        assert!(axes.vertical() && !axes.horizontal());
        assert_eq!(axes.union(DragAxes::NONE), DragAxes::VERTICAL);
    }

    #[test]
    fn a_claim_reaches_only_the_nearest_cell_and_unions_its_axes() {
        let outer = Rc::new(Cell::new(DragClaim::default()));
        let inner = Rc::new(Cell::new(DragClaim::default()));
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
    fn a_claim_with_no_host_is_a_no_op() {
        claim_drag(DragAxes::BOTH);
        assert!(ambient_drag_claim().is_none());
    }

    #[test]
    fn an_unwinding_forward_pops_its_cell() {
        let cell = Rc::new(Cell::new(DragClaim::default()));
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            with_drag_claim(&cell, || panic!("child dispatch panicked"))
        }));
        assert!(unwound.is_err());
        assert!(ambient_drag_claim().is_none());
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
    fn claimed_above<V: View<()>>(mut build: impl FnMut(&mut ()) -> V) -> DragAxes {
        let mut root: RenderRoot<(), V> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut build, &mut state);
        root.layout(Size::new(200.0, 400.0));
        root.paint(&mut NullScene, FrameTime::ZERO);
        let host = Rc::new(Cell::new(DragClaim::default()));
        let down = InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Down,
            position: Point::new(50.0, 50.0),
            button: PointerButton::Primary,
        });
        with_drag_claim(&host, || root.event(&mut state, &down));
        host.get().axes
    }

    /// Scroll-view content claiming the horizontal axis, `height` px tall.
    fn content(height: f64) -> Claimer {
        Claimer {
            height,
            ..Claimer::new(DragAxes::HORIZONTAL, true)
        }
    }

    #[test]
    fn a_scroll_surface_that_can_scroll_keeps_its_content_claims() {
        assert!(claimed_above(|_| scroll_view(content(1000.0))).is_empty());
    }

    #[test]
    fn a_scroll_surface_whose_content_fits_passes_the_claim_up() {
        let claimed = claimed_above(|_| scroll_view(content(200.0)));
        assert_eq!(claimed, DragAxes::HORIZONTAL);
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
