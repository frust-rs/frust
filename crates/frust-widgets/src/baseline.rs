//! [`with_baseline(offset, child)`](with_baseline): declare a baseline for any view.
//!
//! A [`row`](crate::row) set to [`CrossAxisAlignment::Baseline`](crate::CrossAxisAlignment::Baseline)
//! lines up the children that report a baseline. Text reports one itself; a canvas, an image or a
//! foreign widget does not, so wrap it to say where its baseline sits.
//!
//! ```
//! use frust_core::View;
//! use frust_widgets::{CrossAxisAlignment, canvas, row, with_baseline};
//! # fn demo() -> impl View<()> {
//! row()
//!     .cross_axis(CrossAxisAlignment::Baseline)
//!     .child(with_baseline(18.0, canvas(|_, _, _| {})))
//! # }
//! ```
//!
//! The wrapper reports the offset and does not move its child: layout, paint, hit testing and
//! semantics are the child's own.

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, SemanticsCtx, View, Widget,
};
use std::marker::PhantomData;

use kurbo::{Point, Size};

/// A view that declares a baseline for its child. See the [module docs](self).
pub struct BaselineView<State, V> {
    offset: f64,
    child: V,
    _state: PhantomData<fn(&mut State)>,
}

/// Wrap `child` so it reports `offset` as its baseline: the distance from its top edge to the
/// alphabetic baseline. The answer replaces any baseline the child reports itself. A non-finite
/// offset reports no baseline.
pub fn with_baseline<State: 'static, V: View<State>>(
    offset: f64,
    child: V,
) -> BaselineView<State, V> {
    BaselineView {
        offset,
        child,
        _state: PhantomData,
    }
}

/// The retained widget for a [`BaselineView`].
pub struct BaselineWidget {
    offset: f64,
    child: ChildPod,
}

impl<State: 'static, V: View<State>> View<State> for BaselineView<State, V> {
    type Element = BaselineWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> BaselineWidget {
        BaselineWidget {
            offset: self.offset,
            child: crate::authoring::build_child(&self.child, ctx),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut BaselineWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.offset.to_bits() != self.offset.to_bits() {
            element.offset = self.offset;
            flags |= ChangeFlags::LAYOUT;
        }
        flags | crate::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut BaselineWidget, ctx: &mut BuildCtx<'_>) {
        crate::authoring::teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for BaselineWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        crate::authoring::route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    fn baseline(&self) -> Option<f64> {
        self.offset.is_finite().then_some(self.offset)
    }

    // Draws nothing of its own.
    fn hit_test_self(&self) -> bool {
        false
    }

    crate::authoring::visit_children!(child);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::leaf;

    fn build(view: &BaselineView<(), crate::test_support::Leaf>) -> BaselineWidget {
        let mut counter = 0u64;
        view.build(&mut BuildCtx::new(&mut counter))
    }

    #[test]
    fn with_baseline_reports_offset_and_is_layout_transparent() {
        let view = with_baseline(11.0, leaf(30.0, 14.0));
        let mut w = build(&view);
        let size = w.layout(
            &mut LayoutCtx::new(),
            &BoxConstraints::loose(Size::new(100.0, 100.0)),
        );
        assert_eq!(size, Size::new(30.0, 14.0));
        assert_eq!(w.child.origin(), Point::ZERO);
        assert_eq!(w.baseline(), Some(11.0));
        assert!(!w.hit_test_self());
    }

    #[test]
    fn offset_change_requests_layout() {
        let prev = with_baseline(11.0, leaf(30.0, 14.0));
        let next = with_baseline(12.0, leaf(30.0, 14.0));
        let mut w = build(&prev);
        let mut counter = 0u64;
        let flags = next.rebuild(&prev, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(flags.contains(ChangeFlags::LAYOUT));
        assert_eq!(w.baseline(), Some(12.0));

        let same = with_baseline(12.0, leaf(30.0, 14.0));
        let flags = same.rebuild(&next, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(!flags.contains(ChangeFlags::LAYOUT));
    }

    #[test]
    fn non_finite_offset_reports_none() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let view = with_baseline(bad, leaf(30.0, 14.0));
            assert_eq!(build(&view).baseline(), None);
        }
    }
}
