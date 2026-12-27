//! [`bounds_probe`]: a transparent wrapper that tells app code where its child is in the window, and
//! when the child is first painted.

use std::cell::Cell;
use std::rc::Rc;

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, SemanticsCtx, SliverConstraints, SliverGeometry, SliverWidget, View,
    Widget,
};
use kurbo::{Point, Rect, Size};

use crate::authoring::{ErasedCallback, erase_callback};

/// A handle to the window rectangle of the view it is attached to with [`bounds_probe`].
///
/// Keep one per wrapped view in the component's state. A clone reads the same rectangle. It
/// belongs to the UI thread. See [`bounds_probe`] for what the rectangle covers.
#[derive(Clone, Debug, Default)]
pub struct BoundsProbe(Rc<Cell<Option<Rect>>>);

impl BoundsProbe {
    /// A probe attached to nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The wrapped view's rectangle in window logical coordinates, as of its last paint.
    ///
    /// `None` before the first paint, and again once the wrapper is removed. Not reactive: read it
    /// in an event handler, where it is at most one frame old.
    pub fn rect(&self) -> Option<Rect> {
        self.0.get()
    }
}

/// Wrap `child` so `probe` holds its window rectangle after every paint.
///
/// Transparent in every other respect: `child` lays out, paints, receives events and publishes
/// semantics as it would alone. Attach a probe to one view at a time.
///
/// ```
/// use frust_core::{Component, View};
/// use frust_widgets::{BoundsProbe, bounds_probe, button};
/// use kurbo::Rect;
///
/// #[derive(Default)]
/// struct ShareState {
///     button: BoundsProbe,
///     anchor: Option<Rect>,
///     shown: bool,
/// }
///
/// struct ShareButton;
///
/// impl Component for ShareButton {
///     type State = ShareState;
///
///     fn init(&self) -> ShareState {
///         ShareState::default()
///     }
///
///     fn build(&self, state: &mut ShareState) -> impl View<ShareState> {
///         bounds_probe(
///             &state.button,
///             button("Share", |state: &mut ShareState| {
///                 state.anchor = state.button.rect();
///             }),
///         )
///         .on_first_paint(|state: &mut ShareState| state.shown = true)
///     }
/// }
/// # let _ = ShareButton;
/// ```
///
/// # The rectangle
///
/// - **Not reactive.** Paint writes it, and writing it wakes no frame and re-runs no `build`. Read
///   it in an event handler, where it is at most one frame old.
/// - It is in window logical coordinates, with scroll offsets and the translations of the ancestors
///   included as painted. A scale or rotation an ancestor applies while painting is not included.
/// - It is the rectangle of the last paint: a view scrolled out of its painted range keeps the
///   last one it had.
/// - A subtree holding a probe is painted again on every frame, never replayed from a page kept by
///   [`repaint_boundary`](crate::repaint_boundary) or a page transition, because a replay could
///   move the view without the probe hearing of it.
///
/// # The first-paint callback
///
/// Paint has no access to the app state, so
/// [`on_first_paint`](BoundsProbeView::on_first_paint) arrives one frame after the paint it
/// reports.
///
/// The `overlay_anchor` wrappers of the design-system crates remain the way to anchor their
/// overlays; this one is for app code that needs the rectangle itself.
pub fn bounds_probe<State: 'static, V: View<State>>(
    probe: &BoundsProbe,
    child: V,
) -> BoundsProbeView<State, V> {
    BoundsProbeView {
        child,
        probe: probe.clone(),
        on_first_paint: None,
    }
}

/// A view-held, typed first-paint callback (erased on build).
type OnFirstPaint<State> = Rc<dyn Fn(&mut State)>;

/// A view that reports where its child was painted. See [`bounds_probe`].
pub struct BoundsProbeView<State, V> {
    child: V,
    probe: BoundsProbe,
    on_first_paint: Option<OnFirstPaint<State>>,
}

impl<State: 'static, V: View<State>> BoundsProbeView<State, V> {
    /// Run `callback` once, after the view is first painted with some part of it visible; for
    /// example to start the timer of a toast.
    ///
    /// It runs on the UI thread one frame after that paint. A view that is built but not painted
    /// (scrolled out of range, or on a covered page) gets no call until it is painted, and one
    /// painted with a zero width or height gets none until it has an area. A rebuild does not call
    /// it again; removing the view and adding it back does. A callback first added by a rebuild
    /// after that paint is not called.
    ///
    /// The call means that the view was painted with an area inside the scrolling viewports
    /// around it, not that a person can see it. Paint knows the viewports of
    /// [`scroll_view`](crate::scroll_view), [`custom_scroll_view`](crate::custom_scroll_view)
    /// and [`pan_zoom`](crate::pan_zoom()), and so of the widgets built on them:
    /// [`page_view`](crate::page_view()), [`item_strip`](crate::item_strip())
    /// and [`reorderable_list`](crate::reorderable_list). It runs, for example, for an unseen
    /// view that is:
    ///
    /// - inside an ancestor that paints it fully transparent, such as
    ///   [`animated_opacity`](crate::motion::animated_opacity) at 0;
    /// - covered by a later sibling or by an overlay;
    /// - shrunk or moved out of sight by a transform an ancestor applies while painting, such as a
    ///   scale toward zero;
    /// - beyond the edge of the window, or behind a clip that does not narrow what paint knows as
    ///   visible. [`list_view`](crate::list_view()) clips that way, so a row it keeps built just
    ///   outside its own viewport counts.
    ///
    /// The wrapped child's concrete type is part of this view's type. Under
    /// [`any`](frust_core::any), a change of that type rebuilds the probe, which then reports its
    /// first paint again.
    #[must_use]
    pub fn on_first_paint(mut self, callback: impl Fn(&mut State) + 'static) -> Self {
        self.on_first_paint = Some(Rc::new(callback));
        self
    }
}

/// How far the one first-paint report has come.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FirstPaint {
    /// Not painted with a visible area yet.
    Waiting,
    /// Painted; the next `Housekeeping` broadcast delivers the callback.
    Owed,
    Done,
}

/// The retained widget for a [`BoundsProbeView`].
pub struct BoundsProbeWidget {
    child: ChildPod,
    probe: BoundsProbe,
    on_first_paint: Option<ErasedCallback>,
    first_paint: FirstPaint,
}

impl<State: 'static, V: View<State>> View<State> for BoundsProbeView<State, V> {
    type Element = BoundsProbeWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> BoundsProbeWidget {
        BoundsProbeWidget {
            child: crate::authoring::build_child(&self.child, ctx),
            probe: self.probe.clone(),
            on_first_paint: self.on_first_paint.as_ref().map(erase_callback),
            first_paint: FirstPaint::Waiting,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut BoundsProbeWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if !Rc::ptr_eq(&element.probe.0, &self.probe.0) {
            // Nothing writes the old probe any more; the new one needs a paint.
            element.probe.0.set(None);
            element.probe = self.probe.clone();
            flags |= ChangeFlags::PAINT;
        }
        element.on_first_paint = self.on_first_paint.as_ref().map(erase_callback);
        flags | crate::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut BoundsProbeWidget, ctx: &mut BuildCtx<'_>) {
        element.probe.0.set(None);
        crate::authoring::teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl BoundsProbeWidget {
    /// Record a paint at `rect`, owing the callback on the first one with a visible area.
    fn note_first_paint(&mut self, ctx: &mut PaintCtx, rect: Rect) {
        if self.first_paint != FirstPaint::Waiting {
            return;
        }
        // `None` means no ancestor narrows the visible range, not that `rect` has an area.
        let visible = ctx
            .visible_rect()
            .map_or(rect, |visible| rect.intersect(visible));
        if visible.area() <= 0.0 {
            return;
        }
        if self.on_first_paint.is_some() {
            // Paint has no `&mut State`: the next frame's Housekeeping broadcast delivers it.
            self.first_paint = FirstPaint::Owed;
            frust_core::mark_pending_result_flush();
            ctx.request_frame();
        } else {
            self.first_paint = FirstPaint::Done;
        }
    }
}

impl Widget for BoundsProbeWidget {
    fn baseline(&self) -> Option<f64> {
        self.child.baseline_in_parent()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        // `PaintCtx::origin` is absolute window space.
        let rect = Rect::from_origin_size(ctx.origin(), ctx.size());
        self.probe.0.set(Some(rect));
        // A retained page drawn at another origin would leave the rectangle behind.
        ctx.note_live_paint();
        self.note_first_paint(ctx, rect);
        self.child.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if matches!(event, InputEvent::Housekeeping) && self.first_paint == FirstPaint::Owed {
            self.first_paint = FirstPaint::Done;
            if let Some(callback) = self.on_first_paint.as_mut() {
                callback(ctx);
            }
        }
        crate::authoring::route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    /// The wrapper is a sliver exactly when its child is.
    fn as_sliver(&mut self) -> Option<&mut dyn SliverWidget> {
        if self.child.is_sliver() {
            Some(self)
        } else {
            None
        }
    }

    // Draws nothing of its own.
    fn hit_test_self(&self) -> bool {
        false
    }

    crate::authoring::visit_children!(child);
}

impl SliverWidget for BoundsProbeWidget {
    fn layout_sliver(&mut self, ctx: &mut LayoutCtx, sc: &SliverConstraints) -> SliverGeometry {
        self.child.set_origin(Point::ZERO);
        self.child.layout_sliver_child(ctx, sc).unwrap_or_else(|| {
            debug_assert!(false, "layout_sliver called on a probe around a box child");
            SliverGeometry::ZERO
        })
    }
}
