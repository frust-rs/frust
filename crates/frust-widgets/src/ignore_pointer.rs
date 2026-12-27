//! [`ignore_pointer`]: a wrapper that keeps pointer input away from its child, so a control can
//! stay visible and be inert.

use std::marker::PhantomData;

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, SemanticsCtx, SliverConstraints, SliverGeometry, SliverWidget, View,
    Widget,
};
use kurbo::{Point, Size};

/// Keep pointer input from reaching `child`, which still lays out and paints as it would alone.
///
/// ```
/// use frust_core::{Component, View};
/// use frust_widgets::motion::animated_opacity;
/// use frust_widgets::{button, ignore_pointer, semantics};
///
/// #[derive(Default)]
/// struct FormState {
///     sending: bool,
/// }
///
/// struct SendButton;
///
/// impl Component for SendButton {
///     type State = FormState;
///
///     fn init(&self) -> FormState {
///         FormState::default()
///     }
///
///     fn build(&self, state: &mut FormState) -> impl View<FormState> {
///         let opacity = if state.sending { 0.4 } else { 1.0 };
///         ignore_pointer(animated_opacity(
///             opacity,
///             semantics(button("Send", |state: &mut FormState| {
///                 if !state.sending {
///                     state.sending = true;
///                     // Send the form here.
///                 }
///             }))
///             .button()
///             .label("Send")
///             .disabled(state.sending),
///         ))
///         .ignoring(state.sending)
///     }
/// }
/// # let _ = SendButton;
/// ```
///
/// # While ignoring
///
/// - No press, move, hover, scroll wheel, pinch or file drag over the wrapper reaches the child.
///   What is painted beneath receives it instead, unless
///   [`absorb`](IgnorePointerView::absorb) is set.
/// - Turning [`ignoring`](IgnorePointerView::ignoring) on cancels a press or drag the child holds,
///   without firing it, and ends its hover. After it is turned off again, hover returns with the
///   next pointer move.
/// - A surface the child floats above the page (an open menu, say) is not part of the wrapper's
///   area and still takes input, so it can be dismissed.
///
/// # What it does not block
///
/// **Keyboard input and the accessibility actions a widget answers itself still reach the child**
/// (a step on a slider, a Click on a [`button`](crate::button)), and its semantics are unchanged.
///
/// The wrapper stops pointer input only and is not a way to prevent re-submission: the handler, as
/// above, or the control's own disabled state (where it has one) does that.
///
/// An accessibility Focus, and a Click the widget does not answer itself, are delivered as a press
/// at the control's centre (for Focus, a press cancelled at once). That is pointer input, so it is
/// withheld like any other: it falls to what is painted beneath, unless
/// [`absorb`](IgnorePointerView::absorb) is set.
///
/// An app making a control inert should therefore also mark it disabled for assistive technology,
/// with [`semantics`](crate::semantics)`(..).disabled(true)`: that, not this wrapper, stops a
/// screen reader offering the action. It covers the semantics wrapper's own node, so publish the
/// control as that one node, with `.button().label(..)` as above; otherwise a control inside keeps
/// its own node and still offers its action. The control may also be dimmed with
/// [`animated_opacity`](crate::motion::animated_opacity).
pub fn ignore_pointer<State: 'static, V: View<State>>(child: V) -> IgnorePointerView<State, V> {
    IgnorePointerView {
        scope: PointerScope { child },
        ignoring: true,
        absorb: false,
        _state: PhantomData,
    }
}

/// A view whose child receives no pointer input. See [`ignore_pointer`].
pub struct IgnorePointerView<State, V> {
    scope: PointerScope<V>,
    ignoring: bool,
    absorb: bool,
    _state: PhantomData<fn(&mut State)>,
}

impl<State: 'static, V: View<State>> IgnorePointerView<State, V> {
    /// Whether the child is inert to the pointer (default `true`). With `false` the wrapper behaves
    /// exactly as its bare child, so toggle this rather than adding and removing the wrapper: the
    /// child keeps its state.
    #[must_use]
    pub fn ignoring(mut self, ignoring: bool) -> Self {
        self.ignoring = ignoring;
        self
    }

    /// Whether the wrapper consumes the input it keeps from the child (default `false`).
    ///
    /// With `false` its area is transparent to the pointer. With `true` nothing beneath receives
    /// input over its bounds either; that includes the scroll wheel, so a scroll view around the
    /// wrapper does not scroll while the pointer is over it. An accessibility Focus or Click that
    /// is delivered as a press counts as pointer input here too. No effect while not ignoring.
    #[must_use]
    pub fn absorb(mut self, absorb: bool) -> Self {
        self.absorb = absorb;
        self
    }
}

/// The retained widget for an [`IgnorePointerView`].
pub struct IgnorePointerWidget {
    /// Holds a [`PointerScopeWidget`], never the child itself, so [`Self::end_hover`] can replace
    /// this pod and leave the child's own alone.
    scope: ChildPod,
    ignoring: bool,
    absorb: bool,
}

impl<State: 'static, V: View<State>> View<State> for IgnorePointerView<State, V> {
    type Element = IgnorePointerWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> IgnorePointerWidget {
        IgnorePointerWidget {
            scope: crate::authoring::build_child(&self.scope, ctx),
            ignoring: self.ignoring,
            absorb: self.absorb,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut IgnorePointerWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if self.ignoring && !element.ignoring {
            // Before the child's own rebuild, while the widget that took the press is still there.
            flags |= element.end_press();
            flags |= element.end_hover();
        }
        element.ignoring = self.ignoring;
        element.absorb = self.absorb;
        flags | crate::authoring::rebuild_child(&prev.scope, &self.scope, &mut element.scope, ctx)
    }

    fn teardown(&self, element: &mut IgnorePointerWidget, ctx: &mut BuildCtx<'_>) {
        crate::authoring::teardown_child(&self.scope, &mut element.scope, ctx);
    }
}

impl IgnorePointerWidget {
    /// Cancel the gesture the child holds, if any.
    fn end_press(&mut self) -> ChangeFlags {
        if !self.scope.is_active() {
            return ChangeFlags::NONE;
        }
        crate::authoring::cancel_pod(&mut self.scope);
        self.scope.set_active(false);
        ChangeFlags::PAINT
    }

    /// End a hover link that runs into the child.
    ///
    /// The link otherwise stands until the next pointer event, leaving an inert child hovered under
    /// a resting pointer. A rebuild cannot clear a link, but the root ends one whose pod is dropped,
    /// so the pod around the scope is replaced. The child's own pod moves across, keeping its focus
    /// link and its accessibility identity.
    fn end_hover(&mut self) -> ChangeFlags {
        // `0`: no hover claim ever passed through.
        if self.scope.hover_epoch() == 0 {
            return ChangeFlags::NONE;
        }
        let mut fresh = PointerScopeWidget {
            child: ChildPod::new(Box::new(Vacant)),
        };
        let Some(scope) = self
            .scope
            .widget_mut_for_rebuild()
            .downcast_mut::<PointerScopeWidget>()
        else {
            debug_assert!(false, "the pod holds the scope its view built");
            return ChangeFlags::NONE;
        };
        std::mem::swap(&mut scope.child, &mut fresh.child);
        let mut pod = ChildPod::new(Box::new(fresh));
        if self.scope.holds_live_focus() {
            pod.set_focused(true);
            // Moved, not lost: a pod dropped with a live link would end the focus session.
            self.scope.set_focused(false);
        }
        self.scope = pod;
        // The new pod has no size yet.
        ChangeFlags::LAYOUT | ChangeFlags::PAINT
    }

    /// Whether `event` is pointer input to keep from the child.
    fn blocks(&self, event: &InputEvent) -> bool {
        if !self.ignoring || event.is_broadcast() || event.is_focus_routed() {
            return false;
        }
        // Turning `ignoring` on ended the child's own gesture, so one held now began in a surface
        // the child floats, and its follow-ups arrive as plain pointer events.
        !(self.scope.is_active() && matches!(event, InputEvent::Pointer(_)))
    }
}

impl Widget for IgnorePointerWidget {
    fn baseline(&self) -> Option<f64> {
        self.scope.baseline_in_parent()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.scope.layout_child(ctx, bc);
        self.scope.set_origin(Point::ZERO);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.scope.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if !self.blocks(event) {
            return crate::authoring::route_event_single(&mut self.scope, ctx, event);
        }
        if self.absorb && ctx.size().to_rect().contains(event.position()) {
            EventResult::Handled
        } else {
            EventResult::Ignored
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.scope.semantics_child(ctx);
    }

    /// The wrapper is a sliver exactly when its child is.
    fn as_sliver(&mut self) -> Option<&mut dyn SliverWidget> {
        if self.scope.is_sliver() {
            Some(self)
        } else {
            None
        }
    }

    // Draws nothing of its own, but an absorbed press does land on it.
    fn hit_test_self(&self) -> bool {
        self.ignoring && self.absorb
    }

    crate::authoring::visit_children!(scope);
}

impl SliverWidget for IgnorePointerWidget {
    fn layout_sliver(&mut self, ctx: &mut LayoutCtx, sc: &SliverConstraints) -> SliverGeometry {
        layout_sliver_child(&mut self.scope, ctx, sc)
    }
}

fn layout_sliver_child(
    pod: &mut ChildPod,
    ctx: &mut LayoutCtx,
    sc: &SliverConstraints,
) -> SliverGeometry {
    pod.set_origin(Point::ZERO);
    pod.layout_sliver_child(ctx, sc).unwrap_or_else(|| {
        debug_assert!(false, "layout_sliver called around a box child");
        SliverGeometry::ZERO
    })
}

/// The transparent layer between the wrapper and its child, there for
/// [`IgnorePointerWidget::end_hover`].
struct PointerScope<V> {
    child: V,
}

struct PointerScopeWidget {
    child: ChildPod,
}

impl<State: 'static, V: View<State>> View<State> for PointerScope<V> {
    type Element = PointerScopeWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> PointerScopeWidget {
        PointerScopeWidget {
            child: crate::authoring::build_child(&self.child, ctx),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut PointerScopeWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        crate::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut PointerScopeWidget, ctx: &mut BuildCtx<'_>) {
        crate::authoring::teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for PointerScopeWidget {
    fn baseline(&self) -> Option<f64> {
        self.child.baseline_in_parent()
    }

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

    fn as_sliver(&mut self) -> Option<&mut dyn SliverWidget> {
        if self.child.is_sliver() {
            Some(self)
        } else {
            None
        }
    }

    fn hit_test_self(&self) -> bool {
        false
    }

    crate::authoring::visit_children!(child);
}

impl SliverWidget for PointerScopeWidget {
    fn layout_sliver(&mut self, ctx: &mut LayoutCtx, sc: &SliverConstraints) -> SliverGeometry {
        layout_sliver_child(&mut self.child, ctx, sc)
    }
}

/// Stands in for the child in a scope about to be dropped.
struct Vacant;

impl Widget for Vacant {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.min()
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
}
