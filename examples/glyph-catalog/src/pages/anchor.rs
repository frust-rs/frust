//! Shared overlay-anchor helpers: [`anchor_reporter`] wraps a child and
//! records its painted window-coordinate rect into a shared cell, and
//! [`named_anchor`] hands out a process-wide cell per `(key, index)`.
//!
//! [`frust_glyph::show_glyph_menu`] and the popover helpers take a
//! caller-reported window rect as their anchor, and no facade widget reports a
//! child's painted bounds back to app code (see the
//! [`appbar`](super::appbar) module docs' "genuine framework gap" section).
//! The wrapper is a hand-rolled `View`/`Widget` pair reached entirely through
//! `frust::authoring`.

use std::cell::Cell;
use std::rc::Rc;

use frust::View;
use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, Point, Rect, SemanticsCtx, Size, Widget, build_child, rebuild_child,
    teardown_child,
};

/// Paints `child` unchanged but records its own window-coordinate rect into
/// `target` on every paint pass — see the [module docs](self)'s "genuine
/// framework gap" section. Mirrors `examples/huddle::ui::fill_box::FilledBox`'s
/// single-child `ChildPod` shape exactly.
pub(crate) struct AnchorReporter<V> {
    child: V,
    target: Rc<Cell<Rect>>,
}

/// Wrap `child` so its painted bounds land in `target` every paint pass.
pub(crate) fn anchor_reporter<State: 'static, V: View<State>>(
    child: V,
    target: Rc<Cell<Rect>>,
) -> AnchorReporter<V> {
    AnchorReporter { child, target }
}

/// The retained widget for an [`AnchorReporter`].
pub(crate) struct AnchorReporterWidget {
    child: ChildPod,
    target: Rc<Cell<Rect>>,
}

impl<State: 'static, V: View<State>> View<State> for AnchorReporter<V> {
    type Element = AnchorReporterWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> AnchorReporterWidget {
        AnchorReporterWidget {
            child: build_child(&self.child, ctx),
            target: self.target.clone(),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut AnchorReporterWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.target = self.target.clone();
        rebuild_child(&prev.child, &self.child, &mut element.child, ctx) | ChangeFlags::PAINT
    }

    fn teardown(&self, element: &mut AnchorReporterWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for AnchorReporterWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.target
            .set(Rect::from_origin_size(ctx.origin(), ctx.size()));
        self.child.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        self.child.event_child(ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    // Expose the wrapped child to the inspector and — through the default
    // `visit_focus_children` — to Tab traversal; without it the wrapped
    // control is not a focus stop. (`inspect_detail` is not forwarded: the
    // wrapped child pod is inspected as its own node through this
    // `visit_children` walk and reports its own detail there.)
    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(&self.child);
    }
}

/// A process-wide anchor cell per `(key, index)`, so a page that opens an
/// anchored menu or popover from several places (a row per index, say) reads
/// back the rect its [`AnchorReporter`] wrote, whichever rebuild's closure
/// runs. Shared by the other catalog pages that anchor an overlay.
pub(crate) fn named_anchor(key: &'static str, index: usize) -> Rc<Cell<Rect>> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    type Anchors = HashMap<(&'static str, usize), Rc<Cell<Rect>>>;
    thread_local! {
        static ANCHORS: RefCell<Anchors> = RefCell::new(HashMap::new());
    }
    ANCHORS.with(|map| {
        map.borrow_mut()
            .entry((key, index))
            .or_insert_with(|| Rc::new(Cell::new(Rect::ZERO)))
            .clone()
    })
}

#[cfg(test)]
mod tests {
    //! `anchor_reporter` is a transparent wrapper: the control inside it must
    //! stay a Tab stop (the root focus walk descends only through
    //! `visit_focus_children`).

    use std::any::Any;

    use frust_core::{ChildPod, RenderRoot};
    use frust_reactive::ReactiveRuntime;
    use frust_text::TextContext;
    use kurbo::Size;
    use reactive_graph::owner::Owner;

    use frust::{AnyView, any, button};

    use super::{Cell, Rc, Rect, anchor_reporter};
    use crate::CatalogState;

    /// Counts focusable pods reachable from `pod` the way root Tab traversal
    /// walks them: through `visit_focus_children` only.
    fn focus_stops(pod: &ChildPod) -> usize {
        let widget = pod.widget();
        let mut n = usize::from(widget.is_focusable());
        widget.visit_focus_children(&mut |child| n += focus_stops(child));
        n
    }

    #[test]
    fn anchor_reporter_keeps_wrapped_button_in_focus_traversal() {
        let _ = ReactiveRuntime::init(std::sync::Arc::new(|| {}));
        let ambient = Owner::new();
        ambient.set();
        let mut tcx = TextContext::new();
        let mut state = CatalogState::new();
        let anchor = Rc::new(Cell::new(Rect::ZERO));
        let mut root: RenderRoot<CatalogState, AnyView<CatalogState>> = RenderRoot::new();
        let mut logic = |_: &mut CatalogState| {
            // erasure: keep the RenderRoot root type is AnyView, shared by every page test
            any(anchor_reporter(
                button("Wrapped", |_: &mut CatalogState| {}),
                anchor.clone(),
            ))
        };
        root.rebuild(&mut logic, &mut state);
        let tcx_any: &mut dyn Any = &mut tcx;
        root.layout_with_text(Size::new(390.0, 200.0), tcx_any);

        let root_id = root.root_id().expect("root built");
        let top = root.tree().pod(root_id).expect("root pod");
        let mut stops = usize::from(top.widget().is_focusable());
        top.widget()
            .visit_focus_children(&mut |child| stops += focus_stops(child));
        assert_eq!(
            stops, 1,
            "the button inside anchor_reporter must be reachable by focus traversal"
        );
    }
}
