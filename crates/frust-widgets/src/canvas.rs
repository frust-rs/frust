//! The `CanvasView`/`CanvasWidget` leaf: declarative custom painting over the
//! [`PaintScene`] trait object, for an app that wants to paint custom graphics
//! (a chart, a node-and-edge graph, a game board) without hand-rolling its own
//! `View`/`Widget` pair.
//!
//! [`canvas`] takes a paint closure, `Fn(&mut dyn PaintScene, Size, &PaintCtx)`,
//! that runs every time this widget actually paints. The widget pushes a
//! translation onto the scene's transform stack (its own absolute origin) and a
//! clip to its laid-out bounds before invoking the closure, then pops both —
//! so the closure paints entirely in **local space**: `(0, 0)` is this widget's
//! own top-left corner, regardless of where it sits in the tree, and a draw
//! call past its own `size` is simply clipped rather than bleeding into a
//! sibling.
//!
//! `.size(Size)`/`.expand()` choose the sizing policy — `.expand()` is the
//! default, mirroring [`crate::platform_view`]'s builder, so an app that
//! forgets to call either still gets a sensible full-bleed canvas rather than
//! a degenerate zero-size one. `.on_hit(..)` narrows pointer hit-testing to an
//! arbitrary shape (a circular node, a hex cell) — defaulted to the ordinary
//! "inside the rectangular bounds" test every other baseline leaf uses (see
//! `button.rs`'s own `inside` precedent) — consulted on `Down` (to decide
//! whether this canvas claims the gesture at all, so a press outside a narrow
//! hit-shape falls through to whatever sits beneath it) and again on `Up` (so
//! a drag that left the shape resolves as no-op, matching the "fire on
//! up-inside only" convention [`crate::Button`] already uses). `.on_tap(..)`/
//! `.on_pointer(..)` are the two optional callbacks [`CanvasView::on_hit`]
//! gates: `on_tap` fires once per up-inside release; `on_pointer` fires with
//! the raw [`frust_core::PointerEvent`] on every phase the hit-test admits,
//! for a caller that wants the full gesture (drag included) rather than just
//! the tap summary.
//!
//! [`CanvasView::on_contact`] is `on_pointer` plus the contact's identity and
//! its tool, pressure and tilt, as a [`CanvasContact`]; it fires on the same
//! phases under the same gating. With both set, both run, `on_pointer` first.
//!
//! # Repaint-on-rebuild only, by default
//!
//! `CanvasWidget` requests no frame and no redraw of its own; it repaints
//! exactly when the ordinary `View` diff already says so (a changed `.size`,
//! or an ancestor's own dirtying). A paint closure's *captured* data can
//! change from one rebuild to the next with nothing about the `CanvasView`
//! itself comparably different — closures aren't comparable, so the widget
//! can't detect that on its own. [`CanvasView::repaint_key`] is the escape
//! hatch: pass any [`Hash`] fingerprint of whatever the closure reads (a tick
//! counter, a node list's generation), and a changed hash across a rebuild
//! requests [`ChangeFlags::PAINT`] even though nothing else about the view
//! changed. Leaving it unset means the canvas repaints only when something
//! else already triggers one (e.g. the first build, or a `.size` change).
//!
//! # Accessibility nodes, opt in
//!
//! A canvas publishes no accessibility node unless it is given a builder.
//! [`CanvasView::semantics`] takes `Fn(&mut CanvasSemantics, Size)`, run with
//! the laid-out size on every semantics pass; each
//! [`CanvasSemantics::node`] call publishes one leaf node from a rect in the
//! same local space the paint closure uses (converted to absolute and clipped
//! to the canvas bounds), so a painted multi-part control (the points of a
//! tone curve, several wheels in one canvas) is reachable by a screen reader.
//! A node advertises its actions in its build closure (`add_action`), and
//! [`CanvasView::on_semantics_action`] receives a routed action with the
//! node's index, its position in declaration order. A node that advertises
//! `Click` is offered the `Click` through that callback first: returning
//! `true` answers it, and returning `false` falls back to a tap synthesized at
//! the node's center, which reaches [`CanvasView::on_tap`]/
//! [`CanvasView::on_pointer`] as usual. `Focus` is still pointer-synthesized.
//! A callback must return `true` only for actions it handled: one that returns
//! `true` for everything swallows `Click` and no tap is synthesized.
//!
//! The builder is no more comparable than the paint closure, so the tree
//! republishes on the same signal as paint: a changed `repaint_key` (or a
//! builder added or removed). Builder output that depends on data the key
//! does not cover goes stale until something else republishes the tree.
//!
//! ```
//! use frust_core::{PaintCtx, PaintScene, View};
//! use frust_widgets::canvas;
//! use kurbo::{Point, Size};
//! use peniko::Color;
//!
//! struct State {
//!     tick: u32,
//! }
//!
//! fn graph(state: &State) -> impl View<State> + use<> {
//!     let tick = state.tick;
//!     canvas(move |scene: &mut dyn PaintScene, size: Size, _ctx: &PaintCtx| {
//!         scene.fill_rect(Point::ZERO, size, Color::from_rgb8(0x20, 0x20, 0x20));
//!     })
//!     .expand()
//!     .repaint_key(tick)
//! }
//! # let _ = graph;
//! ```

use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use frust_core::accesskit::{Node, Rect as AccessRect, Role};
use frust_core::event::{PointerDetails, PointerId};
use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, InputEvent, LayoutCtx, PaintCtx,
    PaintScene, PointerEvent, PointerPhase, SemanticsAction, SemanticsCtx, View, Widget,
};
use kurbo::{Affine, Point, Rect, Size};

use crate::authoring::presses;

/// How a [`CanvasView`] resolves its layout size — the same shape
/// [`crate::platform_view::PlatformViewView`]'s `SlotSize` uses, with
/// `Expand` as the default for the same reason: a canvas most often wants to
/// fill whatever space its container gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum CanvasSize {
    /// Fill the incoming constraints' maximum.
    Expand,
    /// A fixed size, clamped into the incoming constraints.
    Explicit(Size),
}

/// The paint closure a [`CanvasView`] carries: renders into `&mut dyn
/// PaintScene` (local space — see the [module docs](self)), given the
/// widget's laid-out `Size` and the pass's own `&PaintCtx` (frame time, theme,
/// and the rest of the paint-time context a themed/animated canvas needs).
type CanvasPaint = Rc<dyn Fn(&mut dyn PaintScene, Size, &PaintCtx)>;

/// An optional custom hit-test: `Fn(local_point, widget_size) -> bool`. See
/// [`CanvasView::on_hit`].
type HitTest = Rc<dyn Fn(Point, Size) -> bool>;

/// A view-held tap callback (erased on build) — see [`CanvasView::on_tap`].
type TapCallback<State> = Rc<dyn Fn(&mut State)>;

/// A view-held pointer callback carrying the raw [`PointerEvent`] (erased on
/// build) — see [`CanvasView::on_pointer`].
type PointerCallback<State> = Rc<dyn Fn(&mut State, PointerEvent)>;

/// What a [`CanvasView::on_contact`] callback receives for one pointer event.
///
/// `#[non_exhaustive]` so fields can be added later; read the public fields.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CanvasContact {
    /// The event [`CanvasView::on_pointer`] receives, in canvas-local space.
    pub event: PointerEvent,
    /// Which contact it is ([`EventCtx::pointer_id`]).
    pub pointer_id: PointerId,
    /// The contact's tool, pressure and tilt at this event
    /// ([`EventCtx::pointer_details`]).
    pub details: PointerDetails,
}

/// A view-held contact callback (erased on build) — see
/// [`CanvasView::on_contact`].
type ContactCallback<State> = Rc<dyn Fn(&mut State, CanvasContact)>;

/// The accessibility-node builder — see [`CanvasView::semantics`].
type SemanticsBuilder = Rc<dyn Fn(&mut CanvasSemantics<'_>, Size)>;

/// A view-held accessibility-action callback, given the node index — see
/// [`CanvasView::on_semantics_action`].
type SemanticsActionCallback<State> = Rc<dyn Fn(&mut State, usize, &SemanticsAction) -> bool>;

/// [`SemanticsActionCallback`] with its state type erased on build.
type ErasedSemanticsAction = Box<dyn Fn(&mut EventCtx, usize, &SemanticsAction) -> bool>;

fn erase_semantics_action<State: 'static>(
    callback: &SemanticsActionCallback<State>,
) -> ErasedSemanticsAction {
    let callback = callback.clone();
    Box::new(move |ctx: &mut EventCtx, index, action| {
        callback(ctx.state_mut::<State>(), index, action)
    })
}

/// Publishes a canvas's accessibility nodes, handed to the
/// [`CanvasView::semantics`] builder. See the
/// [module docs](self#accessibility-nodes-opt-in).
pub struct CanvasSemantics<'a> {
    ctx: &'a mut SemanticsCtx,
    /// The canvas's absolute bounds: the local-to-absolute offset and the clip.
    bounds: Rect,
    /// The next declaration index: every [`CanvasSemantics::node`] call takes one.
    declared: usize,
    /// The declaration index of each published node, in push (slot) order.
    published: Vec<usize>,
}

impl CanvasSemantics<'_> {
    /// Publish a leaf node of `role` over `rect`, in canvas-local space (the
    /// paint closure's), clipped to the canvas bounds; `build` sets its label,
    /// value and actions, and runs after the bounds are set. Returns the
    /// node's declaration index (`0, 1, ..`, one per call), the one
    /// [`CanvasView::on_semantics_action`] receives. A rect that is not
    /// finite, has no area, or lies wholly outside the canvas is skipped: it
    /// still takes its index, so later nodes keep theirs, but publishes
    /// nothing and so answers no action.
    pub fn node(&mut self, role: Role, rect: Rect, build: impl FnOnce(&mut Node)) -> usize {
        let index = self.declared;
        self.declared += 1;
        let finite = [rect.x0, rect.y0, rect.x1, rect.y1]
            .iter()
            .all(|v| v.is_finite());
        if !finite || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return index;
        }
        let clipped = (rect + self.bounds.origin().to_vec2()).intersect(self.bounds);
        if clipped.width() <= 0.0 || clipped.height() <= 0.0 {
            return index;
        }
        self.ctx.push_node(role, |node| {
            node.set_bounds(AccessRect {
                x0: clipped.x0,
                y0: clipped.y0,
                x1: clipped.x1,
                y1: clipped.y1,
            });
            build(node);
        });
        // The canvas pushes nothing else into its pod, so the push order is the slot.
        self.published.push(index);
        index
    }
}

/// A declarative custom-painting canvas. See the [module docs](self).
pub struct CanvasView<State: 'static> {
    paint: CanvasPaint,
    hit: Option<HitTest>,
    on_tap: Option<TapCallback<State>>,
    on_pointer: Option<PointerCallback<State>>,
    on_contact: Option<ContactCallback<State>>,
    semantics: Option<SemanticsBuilder>,
    on_semantics_action: Option<SemanticsActionCallback<State>>,
    size: CanvasSize,
    /// A hashed fingerprint of whatever external data the paint closure
    /// reads — see [`CanvasView::repaint_key`].
    repaint_key: Option<u64>,
}

/// Create a canvas that paints by calling `paint(scene, size, ctx)` every time
/// it actually repaints — full-bleed by default (see [`CanvasView::expand`]).
/// See the [module docs](self) for the local-space/clip contract and the
/// builder methods that round out the declaration.
pub fn canvas<State: 'static, F>(paint: F) -> CanvasView<State>
where
    F: Fn(&mut dyn PaintScene, Size, &PaintCtx) + 'static,
{
    CanvasView {
        paint: Rc::new(paint),
        hit: None,
        on_tap: None,
        on_pointer: None,
        on_contact: None,
        semantics: None,
        on_semantics_action: None,
        size: CanvasSize::Expand,
        repaint_key: None,
    }
}

impl<State: 'static> CanvasView<State> {
    /// Force an explicit size, clamped into whatever constraints this
    /// widget's parent hands it. Overrides [`CanvasView::expand`] when called
    /// after it (last builder call wins, matching the crate's other
    /// size-mode builders — e.g. [`crate::platform_view`]).
    pub fn size(mut self, size: Size) -> Self {
        self.size = CanvasSize::Explicit(size);
        self
    }

    /// Fill the incoming constraints' maximum — the default (see the
    /// [module docs](self)), provided as an explicit builder call for
    /// readability at call sites that want to make the choice visible.
    pub fn expand(mut self) -> Self {
        self.size = CanvasSize::Expand;
        self
    }

    /// Narrow pointer hit-testing to `hit(local_point, size) -> bool`,
    /// consulted before [`CanvasView::on_tap`]/[`CanvasView::on_pointer`]
    /// dispatch (see the [module docs](self)). Unset, hit-testing falls back
    /// to the ordinary "inside the rectangular bounds" test every other
    /// baseline leaf uses.
    pub fn on_hit<F: Fn(Point, Size) -> bool + 'static>(mut self, hit: F) -> Self {
        self.hit = Some(Rc::new(hit));
        self
    }

    /// Fire `on_tap(state)` on an up-inside release (gated by
    /// [`CanvasView::on_hit`], see the [module docs](self)).
    pub fn on_tap<F: Fn(&mut State) + 'static>(mut self, on_tap: F) -> Self {
        self.on_tap = Some(Rc::new(on_tap));
        self
    }

    /// Fire `on_pointer(state, event)` with the raw [`PointerEvent`] on every
    /// phase the hit-test admits (gated by [`CanvasView::on_hit`], see the
    /// [module docs](self)) — the escape hatch for a caller that wants the
    /// full gesture (drag included) rather than just the tap summary.
    pub fn on_pointer<F: Fn(&mut State, PointerEvent) + 'static>(mut self, on_pointer: F) -> Self {
        self.on_pointer = Some(Rc::new(on_pointer));
        self
    }

    /// Fire `on_contact(state, contact)` wherever and whenever
    /// [`CanvasView::on_pointer`] would fire, with the same event plus the
    /// contact's id, tool, pressure and tilt. With both set, both run,
    /// `on_pointer` first.
    pub fn on_contact<F: Fn(&mut State, CanvasContact) + 'static>(mut self, f: F) -> Self {
        self.on_contact = Some(Rc::new(f));
        self
    }

    /// Opt into paint-only dirtying driven by a dependency outside the
    /// ordinary `View` diff: hash any [`Hash`] fingerprint of the data the
    /// paint closure reads, and a changed hash across a rebuild requests
    /// [`ChangeFlags::PAINT`] even when nothing else about the view changed.
    /// See the [module docs](self#repaint-on-rebuild-only-by-default).
    pub fn repaint_key(mut self, key: impl Hash) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut hasher);
        self.repaint_key = Some(hasher.finish());
        self
    }

    /// Publish accessibility nodes: `f(nodes, size)` runs with the laid-out
    /// size on every semantics pass and declares each node with
    /// [`CanvasSemantics::node`]. Without it the canvas publishes nothing.
    /// The tree republishes when [`CanvasView::repaint_key`] changes, so key
    /// whatever the builder reads. See the
    /// [module docs](self#accessibility-nodes-opt-in).
    pub fn semantics<F: Fn(&mut CanvasSemantics<'_>, Size) + 'static>(mut self, f: F) -> Self {
        self.semantics = Some(Rc::new(f));
        self
    }

    /// Answer a routed accessibility action (`SetValue`, `Increment`, ..) on
    /// one of the [`CanvasView::semantics`] nodes: `f(state, index, action)`
    /// gets the node's declaration index and returns `true` when it handled
    /// the action, which also requests a redraw. An action naming an index
    /// the last published tree did not declare is ignored.
    ///
    /// A `Click` on a node that advertises it is offered here first: `true`
    /// answers it, `false` falls back to a tap at the node's center reaching
    /// [`CanvasView::on_tap`]/[`CanvasView::on_pointer`]. `Focus` is still
    /// pointer-synthesized. Return `true` only for actions you handled: a
    /// callback that returns `true` for everything swallows `Click`.
    pub fn on_semantics_action<F>(mut self, f: F) -> Self
    where
        F: Fn(&mut State, usize, &SemanticsAction) -> bool + 'static,
    {
        self.on_semantics_action = Some(Rc::new(f));
        self
    }
}

/// `true` when `pos` falls within `size`'s rectangular bounds — the default
/// hit test when [`CanvasView::on_hit`] is unset (mirrors `button.rs`'s
/// `inside` helper, the same convention).
fn inside(pos: Point, size: Size) -> bool {
    pos.x >= 0.0 && pos.y >= 0.0 && pos.x < size.width && pos.y < size.height
}

/// The retained widget for a [`CanvasView`]. See the [module docs](self).
pub struct CanvasWidget {
    paint: CanvasPaint,
    hit: Option<HitTest>,
    on_tap: Option<crate::authoring::ErasedCallback>,
    on_pointer: Option<crate::authoring::ErasedArgCallback<PointerEvent>>,
    on_contact: Option<crate::authoring::ErasedArgCallback<CanvasContact>>,
    semantics: Option<SemanticsBuilder>,
    on_semantics_action: Option<ErasedSemanticsAction>,
    /// The declaration index of each node the last semantics pass published, by slot; a
    /// routed action on a slot past its end names no declared node.
    published: RefCell<Vec<usize>>,
    size: CanvasSize,
    repaint_key: Option<u64>,
    /// Armed by a hit-passing `Down` (alongside `capture_pointer`), cleared
    /// on `Up`/`Cancel` — mirrors [`crate::Slider`]/[`crate::Button`]'s own
    /// `captured` flag.
    captured: bool,
}

impl CanvasWidget {
    /// Consult [`Self::hit`] if set, else fall back to [`inside`].
    fn hit_test(&self, point: Point, size: Size) -> bool {
        match &self.hit {
            Some(hit) => hit(point, size),
            None => inside(point, size),
        }
    }

    /// Run `on_pointer`, then `on_contact`, for `event`; `false` with neither
    /// set.
    fn report(&mut self, ctx: &mut EventCtx, event: PointerEvent) -> bool {
        if let Some(cb) = self.on_pointer.as_mut() {
            cb(ctx, event);
        }
        if let Some(cb) = self.on_contact.as_mut() {
            let contact = CanvasContact {
                event,
                pointer_id: ctx.pointer_id(),
                details: ctx.pointer_details(),
            };
            cb(ctx, contact);
        }
        self.on_pointer.is_some() || self.on_contact.is_some()
    }

    /// Hand a routed action on one of this canvas's own nodes to the
    /// callback; an undeclared index or an unhandled action is `Ignored`.
    fn semantics_action(&mut self, ctx: &mut EventCtx, action: &SemanticsAction) -> EventResult {
        let Some(slot) = ctx.semantics_slot().map(usize::from) else {
            return EventResult::Ignored;
        };
        let Some(index) = self.published.borrow().get(slot).copied() else {
            return EventResult::Ignored;
        };
        let Some(callback) = &self.on_semantics_action else {
            return EventResult::Ignored;
        };
        if !callback(ctx, index, action) {
            return EventResult::Ignored;
        }
        ctx.request_redraw();
        EventResult::Handled
    }
}

impl<State: 'static> View<State> for CanvasView<State> {
    type Element = CanvasWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> CanvasWidget {
        CanvasWidget {
            paint: self.paint.clone(),
            hit: self.hit.clone(),
            on_tap: self.on_tap.as_ref().map(crate::authoring::erase_callback),
            on_pointer: self
                .on_pointer
                .as_ref()
                .map(crate::authoring::erase_callback_arg),
            on_contact: self
                .on_contact
                .as_ref()
                .map(crate::authoring::erase_callback_arg),
            semantics: self.semantics.clone(),
            on_semantics_action: self
                .on_semantics_action
                .as_ref()
                .map(erase_semantics_action),
            published: RefCell::new(Vec::new()),
            size: self.size,
            repaint_key: self.repaint_key,
            captured: false,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut CanvasWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;

        // The closure/hit/callbacks are reinstalled unconditionally every
        // rebuild — closures aren't comparable, matching every other
        // interactive widget's `erase_callback*` convention (see
        // `authoring::erase_callback`'s own doc comment).
        element.paint = self.paint.clone();
        element.hit = self.hit.clone();
        element.on_tap = self.on_tap.as_ref().map(crate::authoring::erase_callback);
        element.on_pointer = self
            .on_pointer
            .as_ref()
            .map(crate::authoring::erase_callback_arg);
        element.on_contact = self
            .on_contact
            .as_ref()
            .map(crate::authoring::erase_callback_arg);
        element.semantics = self.semantics.clone();
        element.on_semantics_action = self
            .on_semantics_action
            .as_ref()
            .map(erase_semantics_action);

        if prev.size != self.size {
            element.size = self.size;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }

        // See the module docs' "Repaint-on-rebuild only" section: a changed
        // (or newly set/cleared) repaint_key is the only signal that content
        // behind the otherwise-incomparable paint closure actually changed.
        // The same flag republishes the semantics nodes (any returned flag
        // bumps the root's semantics generation), as does a builder that came
        // or went.
        if prev.repaint_key != self.repaint_key
            || prev.semantics.is_some() != self.semantics.is_some()
        {
            flags |= ChangeFlags::PAINT;
        }
        element.repaint_key = self.repaint_key;

        flags
    }
}

impl Widget for CanvasWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        match self.size {
            CanvasSize::Explicit(size) => bc.constrain(size),
            CanvasSize::Expand => bc.max(),
        }
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let origin = ctx.origin();
        let size = ctx.size();
        // Local-space contract (see the module docs): translate so the
        // closure's own (0, 0) is this widget's top-left corner, and clip to
        // its bounds so an over-painting closure is clipped, not a bug to
        // chase.
        scene.push_transform(Affine::translate(origin.to_vec2()));
        scene.push_clip(Point::ZERO, size);
        (self.paint)(scene, size, ctx);
        scene.pop_clip();
        scene.pop_transform();
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let Some(builder) = &self.semantics else {
            self.published.borrow_mut().clear();
            return;
        };
        let size = ctx.size();
        let bounds = Rect::from_origin_size(ctx.origin(), size);
        let mut nodes = CanvasSemantics {
            ctx,
            bounds,
            declared: 0,
            published: Vec::new(),
        };
        builder(&mut nodes, size);
        *self.published.borrow_mut() = nodes.published;
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if let InputEvent::Semantics(action) = event {
            return self.semantics_action(ctx, action);
        }
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        match p.phase {
            PointerPhase::Down => {
                // A hit-failing Down claims nothing: it falls through so
                // whatever sits beneath a narrow hit-shape (a sibling in a
                // `Stack`, a `PanZoomView` ancestor) still sees it.
                if !presses(p) || !self.hit_test(p.position, ctx.size()) {
                    return EventResult::Ignored;
                }
                self.captured = true;
                ctx.capture_pointer();
                self.report(ctx, *p);
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Move => {
                if !self.captured {
                    return EventResult::Ignored;
                }
                if self.report(ctx, *p) {
                    ctx.request_redraw();
                }
                EventResult::Handled
            }
            PointerPhase::Up => {
                if !self.captured {
                    return EventResult::Ignored;
                }
                self.captured = false;
                // Fire on up-inside only (the same masonry semantics
                // `crate::Button` uses), "inside" being whatever hit-test is
                // active.
                if self.hit_test(p.position, ctx.size()) {
                    self.report(ctx, *p);
                    if let Some(cb) = self.on_tap.as_mut() {
                        cb(ctx);
                    }
                }
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                if !self.captured {
                    return EventResult::Ignored;
                }
                // Cancel only clears internal flags — never touches app
                // state (no callback), per the interaction-semantics
                // convention.
                self.captured = false;
                EventResult::Handled
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust_core::{BuildCtx, PointerButton};
    use peniko::Color;
    use std::any::Any;
    use std::cell::RefCell;

    fn build<State: 'static>(view: &CanvasView<State>) -> CanvasWidget {
        let mut counter = 0u64;
        View::<State>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn rebuild<State: 'static>(
        prev: &CanvasView<State>,
        next: &CanvasView<State>,
        element: &mut CanvasWidget,
    ) -> ChangeFlags {
        let mut counter = 0u64;
        View::<State>::rebuild(next, prev, element, &mut BuildCtx::new(&mut counter))
    }

    /// Records every `PaintScene` call relevant to the tests below, in order.
    #[derive(Default)]
    struct Recorder {
        ops: Vec<Op>,
    }

    #[derive(Debug, PartialEq)]
    enum Op {
        Transform(Affine),
        PopTransform,
        Clip(Point, Size),
        PopClip,
        Fill(Point, Size, Color),
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, origin: Point, size: Size, color: Color) {
            self.ops.push(Op::Fill(origin, size, color));
        }
        fn draw_text(&mut self, _origin: Point, _text: &str) {}
        fn push_transform(&mut self, transform: Affine) {
            self.ops.push(Op::Transform(transform));
        }
        fn pop_transform(&mut self) {
            self.ops.push(Op::PopTransform);
        }
        fn push_clip(&mut self, origin: Point, size: Size) {
            self.ops.push(Op::Clip(origin, size));
        }
        fn pop_clip(&mut self) {
            self.ops.push(Op::PopClip);
        }
    }

    fn pointer_ev(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: Point::new(x, y),
            button: PointerButton::Primary,
        })
    }

    // -- layout -------------------------------------------------------------

    #[test]
    fn expand_fills_the_incoming_constraints_max() {
        let view = canvas::<(), _>(|_scene, _size, _ctx| {});
        let mut w = build(&view);
        let mut lctx = LayoutCtx::new();
        let size = w.layout(&mut lctx, &BoxConstraints::loose(Size::new(300.0, 200.0)));
        assert_eq!(size, Size::new(300.0, 200.0));
    }

    #[test]
    fn explicit_size_is_clamped_into_constraints() {
        let view = canvas::<(), _>(|_scene, _size, _ctx| {}).size(Size::new(1000.0, 1000.0));
        let mut w = build(&view);
        let mut lctx = LayoutCtx::new();
        let size = w.layout(&mut lctx, &BoxConstraints::loose(Size::new(300.0, 200.0)));
        assert_eq!(size, Size::new(300.0, 200.0));
    }

    // -- paint: local space + laid-out size + clip ---------------------------

    #[test]
    fn paint_runs_the_closure_with_the_laid_out_size_translated_and_clipped() {
        let seen_size = Rc::new(RefCell::new(None));
        let seen_size_cb = seen_size.clone();
        let view = canvas::<(), _>(move |scene, size, _ctx| {
            *seen_size_cb.borrow_mut() = Some(size);
            scene.fill_rect(Point::new(1.0, 2.0), Size::new(3.0, 4.0), Color::BLACK);
        });
        let mut w = build(&view);
        let mut lctx = LayoutCtx::new();
        let laid_out = w.layout(&mut lctx, &BoxConstraints::tight(Size::new(80.0, 60.0)));
        assert_eq!(laid_out, Size::new(80.0, 60.0));

        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::new(10.0, 20.0), Size::new(80.0, 60.0));
        w.paint(&mut pctx, &mut rec);

        assert_eq!(
            *seen_size.borrow(),
            Some(Size::new(80.0, 60.0)),
            "the closure sees the laid-out size"
        );
        assert_eq!(
            rec.ops,
            vec![
                Op::Transform(Affine::translate((10.0, 20.0))),
                Op::Clip(Point::ZERO, Size::new(80.0, 60.0)),
                Op::Fill(Point::new(1.0, 2.0), Size::new(3.0, 4.0), Color::BLACK),
                Op::PopClip,
                Op::PopTransform,
            ],
            "the widget pushes its absolute origin as a transform and clips to \
             its bounds before the closure paints, then pops both"
        );
    }

    // -- repaint_key ----------------------------------------------------------

    #[test]
    fn unset_repaint_key_requests_no_paint_flag_on_an_otherwise_unchanged_rebuild() {
        let prev = canvas::<(), _>(|_scene, _size, _ctx| {});
        let mut w = build(&prev);
        let next = canvas::<(), _>(|_scene, _size, _ctx| {});
        let flags = rebuild(&prev, &next, &mut w);
        assert_eq!(
            flags,
            ChangeFlags::NONE,
            "no repaint_key set: an otherwise-unchanged rebuild requests nothing"
        );
    }

    #[test]
    fn a_changed_repaint_key_requests_paint() {
        let prev = canvas::<(), _>(|_scene, _size, _ctx| {}).repaint_key(1u32);
        let mut w = build(&prev);
        let next = canvas::<(), _>(|_scene, _size, _ctx| {}).repaint_key(2u32);
        let flags = rebuild(&prev, &next, &mut w);
        assert!(flags.needs_paint(), "a changed repaint_key requests PAINT");
    }

    #[test]
    fn an_unchanged_repaint_key_requests_no_paint() {
        let prev = canvas::<(), _>(|_scene, _size, _ctx| {}).repaint_key(7u32);
        let mut w = build(&prev);
        let next = canvas::<(), _>(|_scene, _size, _ctx| {}).repaint_key(7u32);
        let flags = rebuild(&prev, &next, &mut w);
        assert_eq!(
            flags,
            ChangeFlags::NONE,
            "an unchanged repaint_key requests nothing"
        );
    }

    // -- on_hit gates the tap callback ----------------------------------------

    #[derive(Default)]
    struct TapState {
        taps: u32,
        pointers: u32,
    }

    fn dispatch(w: &mut CanvasWidget, state: &mut TapState, event: &InputEvent, size: Size) {
        let state_any: &mut dyn Any = state;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, size);
        w.event(&mut ctx, event);
    }

    #[test]
    fn with_no_on_hit_a_tap_inside_the_rect_fires() {
        let view = canvas::<TapState, _>(|_scene, _size, _ctx| {}).on_tap(|s: &mut TapState| {
            s.taps += 1;
        });
        let mut w = build(&view);
        let mut state = TapState::default();
        let size = Size::new(100.0, 100.0);
        dispatch(
            &mut w,
            &mut state,
            &pointer_ev(PointerPhase::Down, 10.0, 10.0),
            size,
        );
        dispatch(
            &mut w,
            &mut state,
            &pointer_ev(PointerPhase::Up, 10.0, 10.0),
            size,
        );
        assert_eq!(state.taps, 1, "the default rectangular hit-test admits it");
    }

    #[test]
    fn on_hit_rejects_a_down_outside_its_shape_never_capturing() {
        // A circular hit-shape, radius 10, centered in a 100x100 box: a Down
        // at a corner (well outside the circle but inside the rect) must be
        // rejected, and no capture should ever open — the event is left for
        // whatever sits beneath this canvas.
        let view = canvas::<TapState, _>(|_scene, _size, _ctx| {})
            .on_hit(|p: Point, size: Size| {
                let center = Point::new(size.width / 2.0, size.height / 2.0);
                (p - center).hypot() <= 10.0
            })
            .on_tap(|s: &mut TapState| s.taps += 1)
            .on_pointer(|s: &mut TapState, _ev| s.pointers += 1);
        let mut w = build(&view);
        let mut state = TapState::default();
        let size = Size::new(100.0, 100.0);

        dispatch(
            &mut w,
            &mut state,
            &pointer_ev(PointerPhase::Down, 1.0, 1.0),
            size,
        );
        assert!(!w.captured, "a hit-failing Down must not open a capture");
        assert_eq!(state.pointers, 0);

        // A follow-up Up (as if this canvas somehow still saw it) is a no-op
        // too, since nothing captured.
        dispatch(
            &mut w,
            &mut state,
            &pointer_ev(PointerPhase::Up, 1.0, 1.0),
            size,
        );
        assert_eq!(state.taps, 0);
        assert_eq!(state.pointers, 0);
    }

    #[test]
    fn on_hit_admits_a_down_inside_its_shape_and_the_tap_fires_on_up() {
        let view = canvas::<TapState, _>(|_scene, _size, _ctx| {})
            .on_hit(|p: Point, size: Size| {
                let center = Point::new(size.width / 2.0, size.height / 2.0);
                (p - center).hypot() <= 10.0
            })
            .on_tap(|s: &mut TapState| s.taps += 1)
            .on_pointer(|s: &mut TapState, _ev| s.pointers += 1);
        let mut w = build(&view);
        let mut state = TapState::default();
        let size = Size::new(100.0, 100.0);
        let center = (50.0, 50.0);

        dispatch(
            &mut w,
            &mut state,
            &pointer_ev(PointerPhase::Down, center.0, center.1),
            size,
        );
        assert!(w.captured, "a hit-passing Down opens a capture");
        dispatch(
            &mut w,
            &mut state,
            &pointer_ev(PointerPhase::Up, center.0, center.1),
            size,
        );
        assert_eq!(state.taps, 1, "the up-inside release fires the tap");
        assert_eq!(state.pointers, 2, "on_pointer rides along on Down and Up");
    }

    #[test]
    fn a_captured_press_released_outside_the_hit_shape_does_not_tap() {
        // Down inside the circle (captures), drag/release outside it: the
        // "fire on up-inside only" convention means no tap fires, mirroring
        // `crate::Button`'s own up-inside semantics.
        let view = canvas::<TapState, _>(|_scene, _size, _ctx| {})
            .on_hit(|p: Point, size: Size| {
                let center = Point::new(size.width / 2.0, size.height / 2.0);
                (p - center).hypot() <= 10.0
            })
            .on_tap(|s: &mut TapState| s.taps += 1);
        let mut w = build(&view);
        let mut state = TapState::default();
        let size = Size::new(100.0, 100.0);

        dispatch(
            &mut w,
            &mut state,
            &pointer_ev(PointerPhase::Down, 50.0, 50.0),
            size,
        );
        assert!(w.captured);
        dispatch(
            &mut w,
            &mut state,
            &pointer_ev(PointerPhase::Move, 90.0, 90.0),
            size,
        );
        dispatch(
            &mut w,
            &mut state,
            &pointer_ev(PointerPhase::Up, 90.0, 90.0),
            size,
        );
        assert_eq!(state.taps, 0, "a release outside the hit-shape never taps");
        assert!(!w.captured, "capture still clears on Up regardless");
    }

    #[test]
    fn cancel_clears_captured_state_and_fires_nothing() {
        let view = canvas::<TapState, _>(|_scene, _size, _ctx| {}).on_tap(|s: &mut TapState| {
            s.taps += 1;
        });
        let mut w = build(&view);
        let mut state = TapState::default();
        let size = Size::new(100.0, 100.0);
        dispatch(
            &mut w,
            &mut state,
            &pointer_ev(PointerPhase::Down, 10.0, 10.0),
            size,
        );
        assert!(w.captured);
        dispatch(
            &mut w,
            &mut state,
            &pointer_ev(PointerPhase::Cancel, 10.0, 10.0),
            size,
        );
        assert!(!w.captured, "Cancel disarms the press");
        dispatch(
            &mut w,
            &mut state,
            &pointer_ev(PointerPhase::Up, 10.0, 10.0),
            size,
        );
        assert_eq!(
            state.taps, 0,
            "an Up after Cancel is a no-op (not captured)"
        );
    }

    // -- on_contact ------------------------------------------------------------

    #[derive(Default)]
    struct ContactState {
        log: Vec<(&'static str, PointerEvent)>,
        contacts: Vec<CanvasContact>,
    }

    /// Drive a pen `Down`, `Move`, `Up` through a root over a canvas with the
    /// chosen callbacks.
    fn pen_stroke(pointer: bool, contact: bool) -> ContactState {
        let mut logic = move |_: &mut ContactState| {
            let mut view = canvas::<ContactState, _>(|_scene, _size, _ctx| {});
            if pointer {
                view = view.on_pointer(|s: &mut ContactState, e| s.log.push(("pointer", e)));
            }
            if contact {
                view = view.on_contact(|s: &mut ContactState, c| {
                    s.log.push(("contact", c.event));
                    s.contacts.push(c);
                });
            }
            view
        };
        let mut root = frust_core::RenderRoot::new();
        let mut state = ContactState::default();
        root.rebuild(&mut logic, &mut state);
        root.layout(Size::new(100.0, 100.0));
        for (phase, pressure) in STROKE {
            root.event(
                &mut state,
                &InputEvent::PointerContactDetailed {
                    pointer_id: PointerId::touch(0),
                    event: stroke_event(phase),
                    details: pen(pressure),
                },
            );
        }
        state
    }

    const STROKE: [(PointerPhase, f32); 3] = [
        (PointerPhase::Down, 0.3),
        (PointerPhase::Move, 0.7),
        (PointerPhase::Up, 0.1),
    ];

    fn stroke_event(phase: PointerPhase) -> PointerEvent {
        PointerEvent {
            phase,
            position: Point::new(10.0, 10.0),
            button: PointerButton::Primary,
        }
    }

    fn pen(pressure: f32) -> PointerDetails {
        PointerDetails::new(frust_core::event::PointerTool::Pen)
            .with_pressure(pressure)
            .with_tilt(frust_core::event::PenTilt {
                tilt: 0.5,
                orientation: 1.0,
            })
    }

    #[test]
    fn on_contact_receives_each_phase_with_the_contacts_id_and_details() {
        let state = pen_stroke(false, true);
        let expected: Vec<CanvasContact> = STROKE
            .into_iter()
            .map(|(phase, pressure)| CanvasContact {
                event: stroke_event(phase),
                pointer_id: PointerId::touch(0),
                details: pen(pressure),
            })
            .collect();
        assert_eq!(state.contacts, expected);
    }

    #[test]
    fn with_both_callbacks_on_pointer_runs_first() {
        let state = pen_stroke(true, true);
        let expected: Vec<_> = STROKE
            .into_iter()
            .flat_map(|(phase, _)| {
                [
                    ("pointer", stroke_event(phase)),
                    ("contact", stroke_event(phase)),
                ]
            })
            .collect();
        assert_eq!(state.log, expected);
    }

    #[test]
    fn on_pointer_alone_receives_the_events() {
        let state = pen_stroke(true, false);
        let expected: Vec<_> = STROKE
            .into_iter()
            .map(|(phase, _)| ("pointer", stroke_event(phase)))
            .collect();
        assert_eq!(state.log, expected);
        assert!(state.contacts.is_empty());
    }

    // -- semantics -------------------------------------------------------------

    mod semantics {
        use super::*;
        use frust_core::RenderRoot;
        use frust_core::accesskit::{Action, ActionData, NodeId};

        #[derive(Default)]
        struct Knobs {
            /// How many knobs the builder declares; also the repaint key.
            count: usize,
            /// Every routed action, as `(index, numeric value)`.
            seen: Vec<(usize, Option<f64>)>,
        }

        /// A 30 px spacer canvas above a 100x80 canvas declaring
        /// `state.count` 20x20 knobs along its top edge, 30 px apart.
        fn knobs(state: &mut Knobs) -> crate::FlexView<Knobs> {
            let count = state.count;
            crate::column()
                .child(canvas(|_scene, _size, _ctx| {}).size(Size::new(100.0, 30.0)))
                .child(
                    canvas(|_scene, _size, _ctx| {})
                        .size(Size::new(100.0, 80.0))
                        .semantics(move |nodes, _size| {
                            for i in 0..count {
                                let x = 30.0 * i as f64;
                                nodes.node(Role::Slider, Rect::new(x, 0.0, x + 20.0, 20.0), |n| {
                                    n.set_label(format!("knob {i}"));
                                    n.add_action(Action::SetValue);
                                });
                            }
                        })
                        .on_semantics_action(|s: &mut Knobs, index, action| {
                            s.seen.push((index, action.numeric_value()));
                            true
                        })
                        .repaint_key(count),
                )
        }

        fn laid_out(state: &mut Knobs) -> RenderRoot<Knobs, crate::FlexView<Knobs>> {
            let mut root = RenderRoot::new();
            root.rebuild(&mut knobs, state);
            root.layout(Size::new(200.0, 200.0));
            root
        }

        fn sliders(update: &frust_core::SemanticsUpdate) -> Vec<(NodeId, AccessRect)> {
            update
                .nodes
                .iter()
                .filter(|(_, n)| n.role() == Role::Slider)
                .map(|(id, n)| (*id, n.bounds().expect("a declared node has bounds")))
                .collect()
        }

        fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> AccessRect {
            AccessRect { x0, y0, x1, y1 }
        }

        #[test]
        fn a_canvas_without_a_builder_publishes_nothing() {
            fn logic(_: &mut ()) -> CanvasView<()> {
                canvas(|_scene, _size, _ctx| {}).size(Size::new(50.0, 50.0))
            }
            let mut root: RenderRoot<(), CanvasView<()>> = RenderRoot::new();
            root.rebuild(&mut logic, &mut ());
            root.layout(Size::new(100.0, 100.0));
            let update = root.semantics();
            assert_eq!(update.nodes.len(), 1, "only the window node");
            assert_eq!(update.nodes[0].0, update.root);
        }

        #[test]
        fn declared_nodes_get_absolute_bounds_from_local_rects() {
            let mut state = Knobs {
                count: 4,
                ..Knobs::default()
            };
            let root = laid_out(&mut state);
            let found = sliders(&root.semantics());
            // Knob 3 (90..110) is clipped to the 100 px canvas width; the
            // canvas sits 30 px down, below the spacer.
            assert_eq!(
                found.iter().map(|(_, b)| *b).collect::<Vec<_>>(),
                vec![
                    rect(0.0, 30.0, 20.0, 50.0),
                    rect(30.0, 30.0, 50.0, 50.0),
                    rect(60.0, 30.0, 80.0, 50.0),
                    rect(90.0, 30.0, 100.0, 50.0),
                ]
            );
        }

        #[test]
        fn an_action_arrives_with_the_declared_index() {
            let mut state = Knobs {
                count: 3,
                ..Knobs::default()
            };
            let mut root = laid_out(&mut state);
            let found = sliders(&root.semantics());
            let outcome = root.perform_accessibility_action_with_data(
                &mut state,
                found[1].0,
                Action::SetValue,
                Some(ActionData::NumericValue(0.25)),
            );
            assert!(outcome.handled && outcome.needs_redraw);
            assert_eq!(state.seen, vec![(1, Some(0.25))]);

            // A slot past the declared nodes is ignored, never handed over.
            let mut w = build(&knobs_canvas());
            let routed = InputEvent::Semantics(SemanticsAction {
                target: found[0].0,
                action: Action::SetValue,
                data: None,
            });
            let mut other = Knobs::default();
            let state_any: &mut dyn Any = &mut other;
            let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(100.0, 80.0))
                .with_semantics_slot(0);
            assert_eq!(
                w.event(&mut ctx, &routed),
                EventResult::Ignored,
                "no semantics pass has published a node yet"
            );
            assert!(other.seen.is_empty());
        }

        #[derive(Default)]
        struct Buttons {
            clicks: Vec<usize>,
            taps: usize,
            answer: bool,
        }

        fn buttons(state: &mut Buttons) -> CanvasView<Buttons> {
            let _ = state;
            canvas(|_scene, _size, _ctx| {})
                .size(Size::new(100.0, 80.0))
                .semantics(|nodes, _size| {
                    for i in 0..2 {
                        let x = 30.0 * i as f64;
                        nodes.node(Role::Button, Rect::new(x, 0.0, x + 20.0, 20.0), |n| {
                            n.set_label(format!("button {i}"));
                            n.add_action(Action::Click);
                        });
                    }
                })
                .on_semantics_action(|s: &mut Buttons, index, action| {
                    if action.action == Action::Click {
                        s.clicks.push(index);
                        s.answer
                    } else {
                        false
                    }
                })
                .on_tap(|s: &mut Buttons| s.taps += 1)
        }

        fn click_second_button(state: &mut Buttons) {
            let mut root: RenderRoot<Buttons, CanvasView<Buttons>> = RenderRoot::new();
            root.rebuild(&mut buttons, state);
            root.layout(Size::new(200.0, 200.0));
            let update = root.semantics();
            let found: Vec<NodeId> = update
                .nodes
                .iter()
                .filter(|(_, n)| n.role() == Role::Button)
                .map(|(id, _)| *id)
                .collect();
            assert_eq!(found.len(), 2);
            root.perform_accessibility_action_with_data(state, found[1], Action::Click, None);
        }

        #[test]
        fn a_click_on_a_canvas_node_reaches_the_action_callback_with_its_index() {
            let mut state = Buttons {
                answer: true,
                ..Buttons::default()
            };
            click_second_button(&mut state);
            assert_eq!(state.clicks, vec![1]);
            assert_eq!(state.taps, 0, "an answered Click synthesizes no tap");
        }

        #[test]
        fn a_declined_click_falls_back_to_the_tap() {
            let mut state = Buttons::default();
            click_second_button(&mut state);
            assert_eq!(
                state.clicks,
                vec![1],
                "the callback is offered the Click first"
            );
            assert_eq!(state.taps, 1, "a declined Click taps once");
        }

        #[test]
        fn a_skipped_rect_keeps_its_declaration_index() {
            fn logic(_: &mut Knobs) -> CanvasView<Knobs> {
                canvas(|_scene, _size, _ctx| {})
                    .size(Size::new(100.0, 50.0))
                    .semantics(|nodes, _size| {
                        for (label, rect) in [
                            ("A", Rect::new(0.0, 0.0, 20.0, 20.0)),
                            ("B", Rect::new(30.0, 0.0, 30.0, 20.0)),
                            ("C", Rect::new(60.0, 0.0, 80.0, 20.0)),
                        ] {
                            nodes.node(Role::Slider, rect, |n| {
                                n.set_label(label);
                                n.add_action(Action::SetValue);
                            });
                        }
                    })
                    .on_semantics_action(|s: &mut Knobs, index, action| {
                        s.seen.push((index, action.numeric_value()));
                        true
                    })
            }
            let mut state = Knobs::default();
            let mut root: RenderRoot<Knobs, CanvasView<Knobs>> = RenderRoot::new();
            root.rebuild(&mut logic, &mut state);
            root.layout(Size::new(200.0, 200.0));
            let update = root.semantics();
            let labels: Vec<_> = update
                .nodes
                .iter()
                .filter(|(_, n)| n.role() == Role::Slider)
                .map(|(id, n)| (*id, n.label().map(str::to_owned)))
                .collect();
            assert_eq!(labels.len(), 2, "the degenerate B publishes nothing");
            let (c, _) = labels
                .iter()
                .find(|(_, label)| label.as_deref() == Some("C"))
                .expect("C is published");
            let outcome = root.perform_accessibility_action_with_data(
                &mut state,
                *c,
                Action::SetValue,
                Some(ActionData::NumericValue(0.5)),
            );
            assert!(outcome.handled);
            assert_eq!(state.seen, vec![(2, Some(0.5))], "C is declaration 2");
        }

        /// A bare canvas with a callback, for the pod-less dispatch above.
        fn knobs_canvas() -> CanvasView<Knobs> {
            canvas(|_scene, _size, _ctx| {})
                .semantics(|nodes, size| {
                    nodes.node(
                        Role::Slider,
                        Rect::from_origin_size(Point::ZERO, size),
                        |_| {},
                    );
                })
                .on_semantics_action(|s: &mut Knobs, index, _| {
                    s.seen.push((index, None));
                    true
                })
        }

        #[test]
        fn a_changed_repaint_key_republishes_the_nodes() {
            let mut state = Knobs {
                count: 1,
                ..Knobs::default()
            };
            let mut root = laid_out(&mut state);
            let seen = root.semantics_generation();
            assert_eq!(sliders(&root.semantics()).len(), 1);

            root.rebuild(&mut knobs, &mut state);
            assert!(
                root.semantics_if_changed(seen).is_none(),
                "an unchanged key keeps the published tree"
            );

            state.count = 2;
            root.rebuild(&mut knobs, &mut state);
            root.layout(Size::new(200.0, 200.0));
            let update = root
                .semantics_if_changed(seen)
                .expect("a changed key republishes the tree");
            assert_eq!(sliders(&update).len(), 2);
        }

        #[test]
        fn a_degenerate_rect_is_skipped() {
            let returned = Rc::new(RefCell::new(Vec::new()));
            let returned_cb = returned.clone();
            let mut logic = move |_: &mut ()| {
                let returned = returned_cb.clone();
                canvas(|_scene, _size, _ctx| {})
                    .size(Size::new(50.0, 50.0))
                    .semantics(move |nodes, size| {
                        let mut out = returned.borrow_mut();
                        out.clear();
                        let mut push = |r: Rect| out.push(nodes.node(Role::Button, r, |_| {}));
                        push(Rect::new(5.0, 5.0, 5.0, 15.0));
                        push(Rect::new(f64::NAN, 0.0, 10.0, 10.0));
                        push(Rect::new(0.0, 0.0, f64::INFINITY, 10.0));
                        push(Rect::new(60.0, 0.0, 70.0, 10.0));
                        push(Rect::new(0.0, 0.0, size.width, size.height));
                    })
            };
            let mut root: RenderRoot<(), CanvasView<()>> = RenderRoot::new();
            root.rebuild(&mut logic, &mut ());
            root.layout(Size::new(100.0, 100.0));
            let update = root.semantics();
            assert_eq!(
                *returned.borrow(),
                vec![0, 1, 2, 3, 4],
                "empty, non-finite and out-of-canvas rects still take their index"
            );
            let buttons: Vec<_> = update
                .nodes
                .iter()
                .filter(|(_, n)| n.role() == Role::Button)
                .collect();
            assert_eq!(buttons.len(), 1);
            assert_eq!(buttons[0].1.bounds(), Some(rect(0.0, 0.0, 50.0, 50.0)));
        }
    }
}
