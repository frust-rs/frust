//! [`mouse_region(child)`](mouse_region): hover callbacks and a cursor for any child, with no
//! hand-written widget.
//!
//! `on_enter` runs when the pointer first lands inside the region, `on_hover` on every uncaptured
//! move inside it (with the region-local position), and `on_exit` once the pointer is gone: it
//! moved off, left the window, or a click ended the hover link. `cursor` asks the host for a
//! shape while the pointer is over the region; a control inside that asks for its own shape wins.
//!
//! ```
//! use frust_core::{Component, View};
//! use frust_core::CursorIcon;
//! use frust_widgets::{button, mouse_region};
//!
//! struct Row;
//!
//! impl Component for Row {
//!     type State = bool;
//!
//!     fn init(&self) -> bool {
//!         false
//!     }
//!
//!     fn build(&self, _hovered: &mut bool) -> impl View<bool> {
//!         mouse_region(button("Open", |_: &mut bool| {}))
//!             .on_enter(|hovered: &mut bool| *hovered = true)
//!             .on_exit(|hovered: &mut bool| *hovered = false)
//!             .cursor(CursorIcon::Pointer)
//!     }
//! }
//! # let _ = Row;
//! ```
//!
//! # Semantics
//!
//! - Enter and exit strictly alternate: an exit is never delivered without a preceding enter, and
//!   an enter is never repeated before an exit. A move back in before an owed exit is delivered
//!   cancels that exit and fires no second enter.
//! - Exit is delivered on the next housekeeping pass after the hover link is seen to have left
//!   the region at paint, so a test pumps after the move. It is never run from paint itself.
//! - While a control inside the region holds a press, the region stays hovered, so a
//!   hover-revealed button is not unmounted between its press and release.
//! - A region removed while entered runs `on_exit` once, as a final callback after the diff that
//!   removed it. One that never entered, or whose exit already ran, owes nothing.
//! - A click ends the hover link: the region exits, and enters again on the next pointer move.
//! - A captured pointer (a drag in progress) never enters the region.

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, CursorIcon, EventCtx, EventResult, InputEvent,
    LayoutCtx, PaintCtx, PaintScene, PointerPhase, SemanticsCtx, View, Widget,
};
use std::marker::PhantomData;
use std::rc::Rc;

use kurbo::{Point, Size};

use crate::authoring::{
    ErasedArgCallback, ErasedCallback, TypedArgCallback, erase_callback, erase_callback_arg,
};

type StateCallback<State> = Rc<dyn Fn(&mut State)>;

/// A view that reports pointer enter, exit and hover over its child. See the
/// [module docs](self).
pub struct MouseRegionView<State, V> {
    child: V,
    on_enter: Option<StateCallback<State>>,
    on_exit: Option<StateCallback<State>>,
    on_hover: Option<TypedArgCallback<State, Point>>,
    cursor: Option<CursorIcon>,
    _state: PhantomData<fn(&mut State)>,
}

/// Wrap `child` in a region that reports the pointer entering, moving over and leaving it. Layout,
/// paint and semantics are the child's own.
pub fn mouse_region<State: 'static, V: View<State>>(child: V) -> MouseRegionView<State, V> {
    MouseRegionView {
        child,
        on_enter: None,
        on_exit: None,
        on_hover: None,
        cursor: None,
        _state: PhantomData,
    }
}

impl<State: 'static, V: View<State>> MouseRegionView<State, V> {
    /// Run `callback` when the pointer enters the region.
    #[must_use]
    pub fn on_enter(mut self, callback: impl Fn(&mut State) + 'static) -> Self {
        self.on_enter = Some(Rc::new(callback));
        self
    }

    /// Run `callback` once the pointer has left the region (moved off, left the window, or a
    /// click ended the hover link).
    #[must_use]
    pub fn on_exit(mut self, callback: impl Fn(&mut State) + 'static) -> Self {
        self.on_exit = Some(Rc::new(callback));
        self
    }

    /// Run `callback` on every uncaptured pointer move inside the region, with the region-local
    /// position.
    #[must_use]
    pub fn on_hover(mut self, callback: impl Fn(&mut State, Point) + 'static) -> Self {
        self.on_hover = Some(Rc::new(callback));
        self
    }

    /// Ask the host for `icon` while the pointer is over the region; a child's own request wins.
    #[must_use]
    pub fn cursor(mut self, icon: CursorIcon) -> Self {
        self.cursor = Some(icon);
        self
    }

    fn install(&self, element: &mut MouseRegionWidget) {
        element.on_enter = self.on_enter.as_ref().map(erase_callback);
        element.on_exit = self.on_exit.as_ref().map(erase_callback);
        element.on_hover = self.on_hover.as_ref().map(erase_callback_arg);
        element.cursor = self.cursor;
    }
}

/// The retained widget for a [`MouseRegionView`].
pub struct MouseRegionWidget {
    child: ChildPod,
    on_enter: Option<ErasedCallback>,
    on_exit: Option<ErasedCallback>,
    on_hover: Option<ErasedArgCallback<Point>>,
    cursor: Option<CursorIcon>,
    hovered: bool,
    exit_owed: bool,
}

impl<State: 'static, V: View<State>> View<State> for MouseRegionView<State, V> {
    type Element = MouseRegionWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> MouseRegionWidget {
        let mut element = MouseRegionWidget {
            child: crate::authoring::build_child(&self.child, ctx),
            on_enter: None,
            on_exit: None,
            on_hover: None,
            cursor: None,
            hovered: false,
            exit_owed: false,
        };
        self.install(&mut element);
        element
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut MouseRegionWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        self.install(element);
        crate::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut MouseRegionWidget, ctx: &mut BuildCtx<'_>) {
        // Removal while entered (hovered, or an exit still owed) closes the open `on_enter`:
        // housekeeping no longer reaches this widget, so the exit rides one final callback that
        // runs against the enclosing state after the diff. Both flags clear so it runs once.
        let entered = element.hovered || element.exit_owed;
        element.hovered = false;
        element.exit_owed = false;
        if entered && let Some(mut cb) = element.on_exit.take() {
            ctx.defer_final::<State>(move |e| cb(e));
        }
        crate::authoring::teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for MouseRegionWidget {
    fn baseline(&self) -> Option<f64> {
        self.child.baseline_in_parent()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        // The link can leave without this widget hearing of it (the pointer moved onto a sibling,
        // left the window, or a click ended it), so paint is the authority. A control inside
        // holding a press keeps the region hovered. The exit itself is owed to the next
        // housekeeping pass, which holds `&mut State`.
        if self.hovered && !ctx.is_hovered() && !self.child.is_active() {
            self.hovered = false;
            self.exit_owed = true;
            frust_core::mark_pending_result_flush();
            ctx.request_frame();
        }
        self.child.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Housekeeping => {
                if std::mem::take(&mut self.exit_owed)
                    && !self.hovered
                    && let Some(on_exit) = self.on_exit.as_mut()
                {
                    on_exit(ctx);
                }
                crate::authoring::route_event_single(&mut self.child, ctx, event)
            }
            InputEvent::Pointer(p)
                if p.phase == PointerPhase::Move && !ctx.is_pointer_captured() =>
            {
                if let Some(icon) = self.cursor {
                    ctx.set_cursor(icon);
                }
                let result = crate::authoring::route_event_single(&mut self.child, ctx, event);
                // A control inside that holds a captured press is told so by its pod, not by this
                // dispatch's own flag, so the pod's active path is read as well.
                let captured = ctx.is_pointer_captured() || self.child.is_active();
                if !captured && ctx.size().to_rect().contains(p.position) {
                    ctx.claim_hover();
                    if !self.hovered {
                        self.hovered = true;
                        // Back in before the owed exit ran: the app is still entered.
                        if !std::mem::take(&mut self.exit_owed)
                            && let Some(on_enter) = self.on_enter.as_mut()
                        {
                            on_enter(ctx);
                        }
                        ctx.request_redraw();
                    }
                    if let Some(on_hover) = self.on_hover.as_mut() {
                        on_hover(ctx, p.position);
                    }
                }
                result
            }
            _ => crate::authoring::route_event_single(&mut self.child, ctx, event),
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    crate::authoring::visit_children!(child);
}
