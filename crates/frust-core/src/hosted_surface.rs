//! Hosted surfaces: a subtree that lives in this render root but paints on a surface a shell
//! places itself (a native sheet), never on the main surface.
//!
//! [`HostedSurface`] wraps the subtree. The main tree builds, lays out, focuses and publishes it
//! to semantics like any child; only its paint target and its coordinate origin differ.
//!
//! * **Paint.** The marker never paints into the scene it is handed. Each paint it publishes one
//!   [`HostedSurfaceFrame`] (`RenderRoot::hosted_surface_frames`), from the first frame it exists
//!   to the last. The frame's `scene` holds the subtree's commands with its top-left at the
//!   origin, and is `Some` only while the surface is ready (below): until then the subtree paints
//!   nowhere, never onto the main surface.
//! * **Size and readiness.** A shell reports both per id through
//!   `RenderRoot::report_hosted_surface(id, size, ready)`. The subtree is laid out tight to the
//!   reported size, and is drawable once a layout ran at that size while the last report said
//!   `ready`; a later report without a size or with `ready: false` withdraws it at once, and the
//!   record drops its scene in that call.
//! * **Input.** A shell delivers the surface's input as [`HostedSurfaceId::event`], an overlay
//!   event quoting the id's key with positions in surface-local space. The marker forwards only
//!   that, broadcasts, and focus-routed events down a live focus link. Pointer, scroll and scale
//!   input needs a drawable surface. A plain positional event is window space and never
//!   forwarded. A capture inside stays inside and always ends; a hosted `Up` frees none outside.
//! * **Focus.** The root has one focus session; a field inside the subtree holds it like any
//!   other. [`HostedSurfaceFrame::holds_focus`] tells a shell that the session lives in this
//!   subtree, so it can route the platform text input to the surface's own view.
//! * **Semantics.** See [`hosted_surface_nodes`]. Not in v1: overlays registered inside the
//!   subtree are dropped and its platform views and input shields are not published; its IME
//!   caret and selection-toolbar anchor are surface-local.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

use accesskit::{NodeId, Role};
use frust_scene::{Scene, SceneBuilder};
use kurbo::{Point, Size};

use crate::event::{
    EventCtx, EventResult, InputEvent, OverlayEvent, OverlayEventKind, PointerButton, PointerEvent,
    PointerPhase, ScaleEvent,
};
use crate::layout::BoxConstraints;
use crate::overlay::{NestedOverlayPaint, OverlayKey, OverlayPaintPass};
use crate::semantics::{SemanticsCtx, SemanticsUpdate};
use crate::widget::{ChildPod, LayoutCtx, PaintCtx, PaintScene, Widget};

/// The `author_id` prefix tagging a hosted subtree's semantics container.
const AUTHOR_PREFIX: &str = "frust.hosted-surface:";

/// A hosted subtree's identity. Drawn from the [`OverlayKey`] counter, so it never equals an
/// overlay owner's key, and its input travels as that key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HostedSurfaceId(OverlayKey);

impl HostedSurfaceId {
    /// Allocate an id unique on this thread. Call once when the owner is built.
    ///
    /// A report lives on the marker, not the id: a marker replacing another under this id has a
    /// new [`HostedSurfaceFrame::marker_instance`], so the shell re-sends the id's command (no
    /// size, not drawable) and the host, which must report again on that, is always asked.
    pub fn next() -> Self {
        HostedSurfaceId(OverlayKey::next())
    }

    /// The key [`HostedSurfaceId::event`] quotes.
    pub fn overlay_key(self) -> OverlayKey {
        self.0
    }

    /// The raw integer, for map keys and wire formats.
    pub fn value(self) -> u64 {
        self.0.value()
    }

    /// The `accesskit` author id the subtree's semantics container carries.
    pub fn author_id(self) -> String {
        format!("{AUTHOR_PREFIX}{}", self.value())
    }

    /// Wrap the surface's input, positions in surface-local logical px, for `RenderRoot::event`.
    pub fn event(self, kind: OverlayEventKind) -> InputEvent {
        InputEvent::Overlay(OverlayEvent { key: self.0, kind })
    }
}

/// What the shell last reported for one id, shared by the marker and its published frames.
#[derive(Debug, Default)]
struct HostReport {
    size: Cell<Option<Size>>,
    ready: Cell<bool>,
    /// Bumped by every report that changes the size or the readiness.
    generation: Cell<u64>,
    /// The focus epoch the hosted pod's focus link was stamped with when the marker last
    /// forwarded an event into it or painted, `None` while it held no link. Not a report: the
    /// marker writes it and [`HostedSurfaceFrame::holds_focus`] reads it.
    focus_link: Cell<Option<u64>>,
}

/// One hosted subtree's record from one paint, in paint order beside the platform-view frames.
#[derive(Clone, Debug)]
pub struct HostedSurfaceFrame {
    /// The marker's id.
    pub id: HostedSurfaceId,
    /// The size the subtree was laid out to: the last reported size a layout has run at.
    pub size: Option<Size>,
    /// The subtree's commands, origin at its top-left; `None` while it is not drawable.
    pub scene: Option<Scene>,
    report: Weak<HostReport>,
    marker: u64,
}

/// The next marker instance number (process-wide, never reused).
static NEXT_MARKER: AtomicU64 = AtomicU64::new(1);

impl HostedSurfaceFrame {
    /// The publishing marker's instance number: a rebuild replacing the marker under the same
    /// id changes it, and a shell sends that as fresh state (`ViewCommand::HostedSurface`).
    pub fn marker_instance(&self) -> u64 {
        self.marker
    }

    /// Whether this frame carries commands for the shell to draw.
    pub fn is_drawable(&self) -> bool {
        self.scene.is_some()
    }

    /// Whether the render root's focus session is inside this subtree: the hosted pod's focus
    /// link names `focus_epoch`, the root's live session (`RenderRoot::focus_epoch`). Read live
    /// through the marker, not frozen at paint: the marker records the link after every event it
    /// forwards and at every paint, so a field the subtree focused in the dispatch that just ran
    /// already reads `true`, and a session that ended or moved out of the subtree reads `false`
    /// (the root's epoch moved past the link). `false` once the marker is gone.
    ///
    /// A shell routes the platform text input by it: while the focused field is inside, the
    /// surface's own view is the editor. With hosted surfaces nested, the inner one comes first
    /// in paint order and holds the session too.
    pub fn holds_focus(&self, focus_epoch: u64) -> bool {
        self.report
            .upgrade()
            .and_then(|report| report.focus_link.get())
            == Some(focus_epoch)
    }

    /// Store a report on the marker behind this frame (a non-finite or negative size reads as
    /// none). `None` once the marker is gone, else whether the size and readiness changed.
    /// Any change also drops `scene`, so the record reads not drawable until the next paint.
    pub(crate) fn apply_report(&mut self, size: Option<Size>, ready: bool) -> Option<(bool, bool)> {
        let report = self.report.upgrade()?;
        let size = size.filter(|s| s.is_finite() && s.width >= 0.0 && s.height >= 0.0);
        let size_changed = report.size.replace(size) != size;
        let ready_changed = report.ready.replace(ready) != ready;
        if size_changed || ready_changed {
            self.scene = None;
            report
                .generation
                .set(report.generation.get().wrapping_add(1));
        }
        Some((size_changed, ready_changed))
    }
}

/// The marker: wraps the hosted subtree (see the module docs), takes no space in its parent.
///
/// **Gesture end.** A pointer capture the subtree takes always ends. One gesture is tracked,
/// from the forwarded event that left the hosted pod captured (a `Down`, a `Move` that claims,
/// a scroll or scale event) to its `Up` or `Cancel`, under the report generation in force when
/// that capture appeared; a second contact is not tracked separately. A report that changes the
/// size or the readiness under it interrupts it: its `Up` or `Cancel` is still forwarded while
/// not drawable, and any other positional event first sends the subtree one synthesized `Cancel`
/// at the last position, then follows the usual rules (a new `Down` stays refused until the
/// surface is drawable again). A shell need not send an end for a gesture such a report
/// interrupted; it must still deliver `Cancel` for a gesture it abandons without one.
pub struct HostedSurface {
    id: HostedSurfaceId,
    child: ChildPod,
    report: Rc<HostReport>,
    marker: u64,
    /// The size the last layout laid the child out to.
    laid_out: Option<Size>,
    /// Present exactly while the hosted pod holds a capture: the report generation in force when
    /// the capture appeared, and the gesture's last position as a pointer event.
    gesture: Option<(u64, PointerEvent)>,
}

impl HostedSurface {
    /// Host `child` as the surface `id`; nothing is drawable until the shell reports.
    pub fn new(id: HostedSurfaceId, child: Box<dyn Widget>) -> Self {
        Self {
            id,
            child: ChildPod::new(child),
            report: Rc::new(HostReport::default()),
            marker: NEXT_MARKER.fetch_add(1, Ordering::Relaxed),
            laid_out: None,
            gesture: None,
        }
    }

    /// The id this marker hosts under.
    pub fn id(&self) -> HostedSurfaceId {
        self.id
    }

    /// The hosted pod.
    pub fn child(&self) -> &ChildPod {
        &self.child
    }

    /// The hosted pod, for a rebuild; it always sits at the origin.
    pub fn child_mut(&mut self) -> &mut ChildPod {
        &mut self.child
    }

    /// Whether the last layout ran at the reported size and the report says ready.
    pub fn is_drawable(&self) -> bool {
        self.report.ready.get()
            && self.laid_out.is_some()
            && self.laid_out == self.report.size.get()
    }

    /// Paint the subtree into a private scene, folding its requests into `ctx`.
    fn paint_hosted(&mut self, ctx: &mut PaintCtx) -> Scene {
        let mut scene = Scene::new();
        let mut hosted = ctx.hosted_child(self.child.size());
        {
            // A registration inside would be painted by the root on the main surface: dropped.
            let _nested = NestedOverlayPaint::enter();
            let _overlays = OverlayPaintPass::enter();
            self.child
                .paint_child(&mut hosted, &mut SceneBuilder::new(&mut scene));
        }
        ctx.absorb_hosted(hosted);
        scene
    }

    /// Record where the hosted pod's focus link stands, for [`HostedSurfaceFrame::holds_focus`]:
    /// the epoch its link was stamped with (the live session's or the dispatch's candidate, which
    /// the root commits when the claim is honoured), or none.
    fn note_focus_link(&self) {
        let link = self.child.is_focused().then(|| self.child.focus_epoch());
        self.report.focus_link.set(link);
    }

    /// Whether a report changed the size or readiness since the gesture in flight began.
    fn gesture_interrupted(&self) -> bool {
        self.gesture
            .is_some_and(|(generation, _)| generation != self.report.generation.get())
    }

    /// Keep the record in step with `local`, just forwarded: a pod left active keeps one (a fresh
    /// capture or a `Down` restarts it at the current generation); an inactive pod drops it.
    fn track_gesture(&mut self, local: &InputEvent, was_active: bool) {
        if !self.child.is_active() {
            self.gesture = None;
            return;
        }
        let mut last = self.gesture.map_or(
            PointerEvent {
                phase: PointerPhase::Move,
                position: Point::ZERO,
                button: PointerButton::Primary,
            },
            |(_, last)| last,
        );
        match local {
            InputEvent::Pointer(pointer) => last = *pointer,
            InputEvent::Scroll { position, .. } => last.position = *position,
            InputEvent::Scale(scale) => last.position = scale.focal,
            _ => {}
        }
        let down = matches!(local, InputEvent::Pointer(p) if p.phase == PointerPhase::Down);
        let generation = match self.gesture {
            Some((generation, _)) if was_active && !down => generation,
            _ => self.report.generation.get(),
        };
        self.gesture = Some((generation, last));
    }

    /// End the in-flight gesture with a `Cancel` the subtree sees once.
    fn cancel_gesture(&mut self, ctx: &mut EventCtx) {
        let Some((_, last)) = self.gesture.take() else {
            return;
        };
        if self.child.is_active() {
            let cancel = PointerEvent {
                phase: PointerPhase::Cancel,
                ..last
            };
            self.forward(ctx, &InputEvent::Pointer(cancel));
        }
    }

    /// Route one event (see the module docs' *Input*).
    fn route(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Overlay(overlay) if overlay.key == self.id.0 => {
                let Some(local) = localize(&overlay.kind) else {
                    return EventResult::Ignored;
                };
                // Positions are in the size the child last laid out at: stale unless drawable.
                let positional = matches!(
                    local,
                    InputEvent::Pointer(_) | InputEvent::Scroll { .. } | InputEvent::Scale(_)
                );
                let ends_gesture = matches!(
                    &local,
                    InputEvent::Pointer(p) if matches!(p.phase, PointerPhase::Up | PointerPhase::Cancel)
                );
                let interrupted = self.gesture_interrupted();
                if interrupted && positional && !ends_gesture {
                    self.cancel_gesture(ctx);
                }
                // An interrupted gesture's own end goes through even while not drawable.
                if positional && !self.is_drawable() && !(interrupted && ends_gesture) {
                    return EventResult::Ignored;
                }
                let result = self.forward(ctx, &local);
                if matches!(local, InputEvent::Key(_)) && result == EventResult::Handled {
                    ctx.consume_overlay_key();
                }
                result
            }
            InputEvent::Overlay(_) => EventResult::Ignored,
            _ if event.is_broadcast() => {
                self.forward(ctx, event);
                EventResult::Ignored
            }
            _ if event.is_focus_routed() && self.child.holds_live_focus() => {
                self.forward(ctx, event)
            }
            _ => EventResult::Ignored,
        }
    }

    /// Dispatch `local` into the hosted pod, bubbling everything but the pointer capture, which
    /// the gesture record tracks instead whatever the event (synthesized ones included).
    fn forward(&mut self, ctx: &mut EventCtx, local: &InputEvent) -> EventResult {
        let was_active = self.child.is_active();
        let has_focus = ctx.has_focus();
        let (result, mut fold, layout) = {
            let mut inner = ctx.child_ctx(Point::ZERO, self.child.size(), has_focus, false, false);
            let result = self.child.event_child(&mut inner, local);
            let layout = (inner.needs_layout(), inner.is_layout_path_dirty());
            (result, inner.fold(), layout)
        };
        fold.captured = false;
        fold.contacts_requested = false;
        fold.capture_released = false;
        fold.hover_claimed = false;
        ctx.absorb_layout(layout.0, layout.1);
        ctx.absorb_child(fold);
        if let InputEvent::Pointer(pointer) = local
            && matches!(pointer.phase, PointerPhase::Up | PointerPhase::Cancel)
        {
            self.child.set_active(false);
        }
        self.track_gesture(local, was_active);
        result
    }
}

/// An overlay payload addressed to a hosted subtree, as the plain event it delivers there.
fn localize(kind: &OverlayEventKind) -> Option<InputEvent> {
    Some(match kind {
        OverlayEventKind::Pointer(pointer) => InputEvent::Pointer(*pointer),
        OverlayEventKind::Scroll { position, delta } => InputEvent::Scroll {
            position: *position,
            delta: *delta,
        },
        OverlayEventKind::Scale {
            focal,
            phase,
            scale_delta,
            velocity,
            rotation_delta,
        } => InputEvent::Scale(ScaleEvent {
            phase: *phase,
            scale_delta: *scale_delta,
            focal: *focal,
            velocity: *velocity,
            rotation_delta: *rotation_delta,
        }),
        OverlayEventKind::Shortcut(id) => InputEvent::Shortcut(*id),
        OverlayEventKind::ShortcutReleased(id) => InputEvent::ShortcutReleased(*id),
        OverlayEventKind::Key(key) => InputEvent::Key(key.clone()),
        OverlayEventKind::Semantics(action) => InputEvent::Semantics(action.clone()),
        OverlayEventKind::OutsideDown => return None,
    })
}

impl Widget for HostedSurface {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.laid_out = self.report.size.get();
        if let Some(size) = self.laid_out {
            self.child.layout_child(ctx, &BoxConstraints::tight(size));
            self.child.set_origin(Point::ZERO);
        }
        bc.constrain(Size::ZERO)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        self.note_focus_link();
        let scene = self.is_drawable().then(|| self.paint_hosted(ctx));
        ctx.publish_hosted_surface(HostedSurfaceFrame {
            id: self.id,
            size: self.laid_out,
            scene,
            report: Rc::downgrade(&self.report),
            marker: self.marker,
        });
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        self.child.retire_stale_focus_link();
        let result = self.route(ctx, event);
        self.note_focus_link();
        result
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if !self.is_drawable() {
            return;
        }
        let size = self.child.size();
        let tag = self.id.author_id();
        // Published like a float, so a covered page's `floats_only` walk keeps it whole.
        ctx.publish_float(|ctx| {
            ctx.without_tap_fallback(|ctx| {
                ctx.push_container(
                    Role::GenericContainer,
                    |node| {
                        node.set_author_id(tag);
                        node.set_bounds(accesskit::Rect::new(0.0, 0.0, size.width, size.height));
                    },
                    |ctx| self.child.semantics_child_at(ctx, Point::ZERO),
                );
            });
        });
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(&self.child);
    }

    fn visit_focus_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        if self.is_drawable() {
            visitor(&self.child);
        }
    }
}

/// The nodes of `id`'s subtree in `update`, its tagged container first, then pre-order: what a
/// shell serves from the surface's own accessibility host. The container carries
/// [`HostedSurfaceId::author_id`] and every bound is surface-local; none of them takes a
/// synthesized tap. Empty while the subtree is not drawable.
pub fn hosted_surface_nodes(update: &SemanticsUpdate, id: HostedSurfaceId) -> Vec<NodeId> {
    let tag = id.author_id();
    let Some((root, _)) = update
        .nodes
        .iter()
        .find(|(_, node)| node.author_id() == Some(tag.as_str()))
    else {
        return Vec::new();
    };
    let by_id: HashMap<NodeId, &accesskit::Node> =
        update.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let mut nodes = Vec::new();
    let mut stack = vec![*root];
    while let Some(next) = stack.pop() {
        nodes.push(next);
        if let Some(node) = by_id.get(&next) {
            stack.extend(node.children().iter().rev().copied());
        }
    }
    nodes
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use frust_scene::Command;
    use kurbo::{Affine, Rect};
    use peniko::{Brush, Color};

    use super::*;
    use crate::anim::FrameTime;
    use crate::app::RenderRoot;
    use crate::event::{PointerButton, PointerEvent};
    use crate::insets::WindowInsets;
    use crate::overlay::OverlayPod;
    use crate::overlay::{OutsideTap, OverlayBand, OverlayEntry, OverlayInput, OverlayKeys};
    use crate::view::{BuildCtx, ChangeFlags, View};

    const HOSTED: Color = Color::from_rgb8(1, 2, 3);
    const MAIN: Color = Color::from_rgb8(4, 5, 6);
    const POPUP: Color = Color::from_rgb8(7, 8, 9);
    const WINDOW: Size = Size::new(400.0, 300.0);
    const MARKER_AT: Point = Point::new(50.0, 60.0);
    const SURFACE: Size = Size::new(120.0, 80.0);

    type Log = Rc<RefCell<Vec<(PointerPhase, Point)>>>;

    /// A leaf filling its box with `0`.
    struct Fill(Color);

    impl Widget for Fill {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
            scene.fill_rect(ctx.origin(), ctx.size(), self.0);
        }
    }

    /// The hosted subtree: fills its box, logs pointer input, publishes one button and tries to
    /// float a popup.
    struct Body {
        log: Log,
        laid_out: Rc<Cell<Size>>,
        popup: OverlayPod,
    }

    impl Widget for Body {
        fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            let popup = BoxConstraints::tight(Size::new(20.0, 20.0));
            self.popup.borrow_mut().layout_child(ctx, &popup);
            self.laid_out.set(bc.max());
            bc.max()
        }
        fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
            scene.fill_rect(ctx.origin(), ctx.size(), HOSTED);
            ctx.register_overlay(OverlayEntry {
                key: OverlayKey::next(),
                band: OverlayBand::Floating,
                input: OverlayInput::Interactive,
                outside_tap: OutsideTap::Ignore,
                keys: OverlayKeys::Pass,
                window_rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                pod: Rc::clone(&self.popup),
                insets: WindowInsets::default(),
            });
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            let InputEvent::Pointer(pointer) = event else {
                return EventResult::Ignored;
            };
            self.log
                .borrow_mut()
                .push((pointer.phase, pointer.position));
            if pointer.phase == PointerPhase::Down {
                ctx.capture_pointer();
            }
            EventResult::Handled
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            ctx.push_node(Role::Button, |node| node.set_label("hosted"));
        }
    }

    /// A leaf logging pointer input into its own log; a `Down` captures, and opts into the
    /// gesture's other contacts when `contacts` is set. With `late` set it arms on `Down` and
    /// claims on a `Move` or a scroll instead, the way an edge pan does.
    struct Pad {
        log: Log,
        contacts: bool,
        late: bool,
    }

    impl Widget for Pad {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            let pointer = match event {
                InputEvent::Pointer(pointer) => pointer,
                InputEvent::Scroll { .. } if self.late => {
                    ctx.capture_pointer();
                    return EventResult::Handled;
                }
                _ => return EventResult::Ignored,
            };
            self.log
                .borrow_mut()
                .push((pointer.phase, pointer.position));
            let claims = if self.late {
                PointerPhase::Move
            } else {
                PointerPhase::Down
            };
            if pointer.phase == claims {
                ctx.capture_pointer();
                if self.contacts {
                    ctx.capture_contacts();
                }
            }
            EventResult::Handled
        }
    }

    /// A container of two side-by-side pads that routes to its active child, and with
    /// `takeover` set takes a held gesture over on its next `Move`.
    struct Pair {
        pads: [ChildPod; 2],
        width: f64,
        takeover: bool,
    }

    impl Widget for Pair {
        fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            let size = bc.max();
            self.width = size.width;
            let half = BoxConstraints::tight(Size::new(size.width / 2.0, size.height));
            for (index, pad) in self.pads.iter_mut().enumerate() {
                pad.layout_child(ctx, &half);
                pad.set_origin(Point::new(size.width / 2.0 * index as f64, 0.0));
            }
            size
        }
        fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
            for pad in &mut self.pads {
                pad.paint_child(ctx, scene);
            }
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            let (position, phase) = match event {
                InputEvent::Pointer(pointer) => (pointer.position, Some(pointer.phase)),
                InputEvent::Scroll { position, .. } => (*position, None),
                _ => return EventResult::Ignored,
            };
            let index = match self.pads.iter().position(ChildPod::is_active) {
                Some(active) => active,
                None => usize::from(position.x >= self.width / 2.0),
            };
            if self.takeover && phase == Some(PointerPhase::Move) {
                ctx.release_captured_child(&mut self.pads[index]);
                return EventResult::Handled;
            }
            let result = self.pads[index].event_child(ctx, event);
            if matches!(phase, Some(PointerPhase::Up | PointerPhase::Cancel)) {
                self.pads[index].set_active(false);
            }
            result
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Shape {
        /// One leaf.
        Single,
        /// Two pads under a container.
        Pair { takeover: bool, contacts: bool },
        /// Two pads that claim on a `Move` or a scroll, never on a `Down`.
        LatePair,
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Mount {
        Absent,
        Main,
        Floated,
    }

    #[derive(Clone)]
    struct Fixture {
        id: HostedSurfaceId,
        mount: Mount,
        log: Log,
        laid_out: Rc<Cell<Size>>,
        popup: OverlayPod,
        /// When set, the root itself takes window pointer input, capturing a `Down`.
        main_log: Option<Log>,
        /// Whether the root's own capture opts into the gesture's other contacts.
        main_contacts: bool,
        shape: Shape,
        /// The second pad's log under [`Shape::Pair`]; `log` is the first's.
        right_log: Log,
    }

    /// The root: paints a main-tree rect, then holds the marker at [`MARKER_AT`] or floats it,
    /// forwarding every event to it so only the marker's own rule keeps window input out.
    struct Root {
        marker: Option<ChildPod>,
        floated: Option<OverlayPod>,
        key: OverlayKey,
        main_log: Option<Log>,
        /// A main-tree pad that captures with the contact opt-in, below the root.
        main_pad: Option<ChildPod>,
    }

    impl Root {
        fn mount(&mut self, fixture: &Fixture) {
            let marker = || {
                let body: Box<dyn Widget> = match fixture.shape {
                    Shape::Single => Box::new(Body {
                        log: Rc::clone(&fixture.log),
                        laid_out: Rc::clone(&fixture.laid_out),
                        popup: Rc::clone(&fixture.popup),
                    }),
                    Shape::Pair { .. } | Shape::LatePair => {
                        let (takeover, contacts, late) = match fixture.shape {
                            Shape::Pair { takeover, contacts } => (takeover, contacts, false),
                            _ => (false, false, true),
                        };
                        let pad = |log: &Log| {
                            ChildPod::new(Box::new(Pad {
                                log: Rc::clone(log),
                                contacts,
                                late,
                            }))
                        };
                        Box::new(Pair {
                            pads: [pad(&fixture.log), pad(&fixture.right_log)],
                            width: 0.0,
                            takeover,
                        })
                    }
                };
                ChildPod::new(Box::new(HostedSurface::new(fixture.id, body)))
            };
            self.main_log = fixture.main_log.clone();
            self.main_pad = fixture.main_contacts.then(|| {
                ChildPod::new(Box::new(Pad {
                    log: Log::default(),
                    contacts: true,
                    late: false,
                }))
            });
            self.marker = (fixture.mount == Mount::Main).then(marker);
            self.floated =
                (fixture.mount == Mount::Floated).then(|| Rc::new(RefCell::new(marker())));
        }
    }

    impl Widget for Root {
        fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            if let Some(pad) = &mut self.main_pad {
                pad.layout_child(ctx, &bc.loosen());
            }
            if let Some(marker) = &mut self.marker {
                marker.layout_child(ctx, &bc.loosen());
                marker.set_origin(MARKER_AT);
            }
            if let Some(pod) = &self.floated {
                pod.borrow_mut().layout_child(ctx, &bc.loosen());
            }
            bc.max()
        }
        fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
            scene.fill_rect(ctx.origin(), Size::new(10.0, 10.0), MAIN);
            if let Some(marker) = &mut self.marker {
                marker.paint_child(ctx, scene);
            }
            if let Some(pod) = &self.floated {
                ctx.register_overlay(OverlayEntry {
                    key: self.key,
                    band: OverlayBand::Floating,
                    input: OverlayInput::Interactive,
                    outside_tap: OutsideTap::Ignore,
                    keys: OverlayKeys::Pass,
                    window_rect: Rect::from_origin_size(MARKER_AT, SURFACE),
                    pod: Rc::clone(pod),
                    insets: WindowInsets::default(),
                });
            }
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            if let (Some(pad), InputEvent::Pointer(_)) = (&mut self.main_pad, event) {
                return pad.event_child(ctx, event);
            }
            if let (Some(log), InputEvent::Pointer(pointer)) = (&self.main_log, event) {
                log.borrow_mut().push((pointer.phase, pointer.position));
                if pointer.phase == PointerPhase::Down {
                    ctx.capture_pointer();
                }
                return EventResult::Handled;
            }
            let mut result = EventResult::Ignored;
            if let Some(marker) = &mut self.marker {
                result = marker.event_child(ctx, event);
            }
            if let Some(pod) = &self.floated {
                pod.borrow_mut().event_child(ctx, event);
            }
            result
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            if let Some(marker) = &self.marker {
                marker.semantics_child(ctx);
            }
        }
    }

    impl View<()> for Fixture {
        type Element = Root;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> Root {
            let mut root = Root {
                marker: None,
                floated: None,
                key: OverlayKey::next(),
                main_log: None,
                main_pad: None,
            };
            root.mount(self);
            root
        }
        fn rebuild(&self, prev: &Self, root: &mut Root, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
            if prev.mount == self.mount && prev.shape == self.shape {
                return ChangeFlags::NONE;
            }
            root.mount(self);
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
    }

    struct Harness {
        root: RenderRoot<(), Fixture>,
        fixture: Fixture,
    }

    impl Harness {
        fn new(mount: Mount) -> Self {
            Self::with_main_log(mount, None)
        }

        fn with_main_log(mount: Mount, main_log: Option<Log>) -> Self {
            Self::configured(mount, main_log, false, Shape::Single)
        }

        fn configured(
            mount: Mount,
            main_log: Option<Log>,
            main_contacts: bool,
            shape: Shape,
        ) -> Self {
            let fixture = Fixture {
                id: HostedSurfaceId::next(),
                mount,
                log: Log::default(),
                laid_out: Rc::new(Cell::new(Size::ZERO)),
                popup: Rc::new(RefCell::new(ChildPod::new(Box::new(Fill(POPUP))))),
                main_log,
                main_contacts,
                shape,
                right_log: Log::default(),
            };
            let mut harness = Self {
                root: RenderRoot::new(),
                fixture,
            };
            harness.rebuild();
            harness
        }

        fn id(&self) -> HostedSurfaceId {
            self.fixture.id
        }

        fn rebuild(&mut self) {
            let view = self.fixture.clone();
            self.root.rebuild(&mut |_: &mut ()| view.clone(), &mut ());
        }

        /// Lay out and paint one frame, returning the main surface's scene.
        fn frame(&mut self) -> Scene {
            self.root.layout(WINDOW);
            let mut scene = Scene::new();
            self.root
                .paint(&mut SceneBuilder::new(&mut scene), FrameTime::ZERO);
            scene
        }

        fn report(&mut self, size: Option<Size>, ready: bool) {
            assert!(self.root.report_hosted_surface(self.id(), size, ready));
        }

        fn record(&self) -> HostedSurfaceFrame {
            let frames = self.root.hosted_surface_frames();
            assert_eq!(frames.len(), 1, "one marker, one record per paint");
            assert_eq!(frames[0].id, self.id());
            frames[0].clone()
        }
    }

    fn hosted_rects(scene: &Scene) -> Vec<(Rect, Affine)> {
        rects_of(scene, HOSTED)
    }

    fn rects_of(scene: &Scene, color: Color) -> Vec<(Rect, Affine)> {
        scene
            .commands()
            .iter()
            .filter_map(|command| match command {
                Command::FillRect {
                    rect,
                    brush,
                    transform,
                } if *brush == Brush::Solid(color) => Some((*rect, *transform)),
                _ => None,
            })
            .collect()
    }

    fn down(x: f64, y: f64) -> PointerEvent {
        PointerEvent {
            phase: PointerPhase::Down,
            position: Point::new(x, y),
            button: PointerButton::Primary,
        }
    }

    #[test]
    fn a_ready_subtree_paints_only_into_its_record_at_a_local_origin() {
        let mut h = Harness::new(Mount::Main);
        h.frame();
        h.report(Some(SURFACE), true);
        let main = h.frame();

        assert!(hosted_rects(&main).is_empty(), "never on the main surface");
        assert_eq!(main.commands().len(), 1, "the main tree's own rect stays");
        let record = h.record();
        assert_eq!(record.size, Some(SURFACE));
        let scene = record.scene.expect("ready and laid out: drawable");
        assert_eq!(
            hosted_rects(&scene),
            vec![(
                Rect::from_origin_size(Point::ZERO, SURFACE),
                Affine::IDENTITY
            )],
            "the subtree's top-left is the record's origin, not the marker's window position"
        );
    }

    #[test]
    fn without_a_ready_report_the_subtree_paints_nowhere_from_mount_to_unmount() {
        let mut h = Harness::new(Mount::Main);
        let main = h.frame();
        assert!(hosted_rects(&main).is_empty(), "mount");
        let record = h.record();
        assert!(
            record.size.is_none() && record.scene.is_none(),
            "{record:?}"
        );

        h.report(Some(SURFACE), false);
        let main = h.frame();
        assert!(
            hosted_rects(&main).is_empty(),
            "sized, waiting for the surface"
        );
        assert_eq!(h.record().size, Some(SURFACE));
        assert!(!h.record().is_drawable());
        assert_eq!(
            h.fixture.laid_out.get(),
            SURFACE,
            "laid out ahead of readiness"
        );

        h.report(Some(SURFACE), true);
        h.frame();
        assert!(h.record().is_drawable());
        h.report(Some(SURFACE), false);
        let main = h.frame();
        assert!(hosted_rects(&main).is_empty(), "withdrawn");
        assert!(!h.record().is_drawable());
        h.report(None, true);
        let main = h.frame();
        assert!(hosted_rects(&main).is_empty(), "ready with no size");
        assert!(!h.record().is_drawable());

        h.report(Some(SURFACE), true);
        h.frame();
        h.fixture.mount = Mount::Absent;
        h.rebuild();
        let main = h.frame();
        assert!(hosted_rects(&main).is_empty(), "unmount");
        assert!(h.root.hosted_surface_frames().is_empty());
        assert!(
            !h.root.report_hosted_surface(h.id(), Some(SURFACE), true),
            "a report for a gone marker reaches nothing"
        );
    }

    #[test]
    fn a_size_report_relays_the_subtree_out_on_the_next_frame() {
        let mut h = Harness::new(Mount::Main);
        h.frame();
        h.report(Some(SURFACE), true);
        h.frame();
        assert_eq!(h.fixture.laid_out.get(), SURFACE);

        let grown = Size::new(200.0, 150.0);
        h.root.take_change_flags();
        h.report(Some(grown), true);
        assert!(
            h.root.has_pending_change_flags(),
            "the report asks for a frame"
        );
        h.frame();
        assert_eq!(h.fixture.laid_out.get(), grown);
        let record = h.record();
        assert_eq!(record.size, Some(grown));
        assert_eq!(
            hosted_rects(record.scene.as_ref().unwrap()),
            vec![(Rect::from_origin_size(Point::ZERO, grown), Affine::IDENTITY)]
        );
    }

    #[test]
    fn local_input_reaches_the_subtree_and_window_input_never_does() {
        let mut h = Harness::new(Mount::Main);
        h.frame();
        h.report(Some(SURFACE), true);
        h.frame();

        let local = h.id().event(OverlayEventKind::Pointer(down(5.0, 5.0)));
        assert!(h.root.event(&mut (), &local).handled);
        assert_eq!(
            h.fixture.log.borrow().as_slice(),
            &[(PointerPhase::Down, Point::new(5.0, 5.0))]
        );
        let up = PointerEvent {
            phase: PointerPhase::Up,
            ..down(5.0, 5.0)
        };
        h.root
            .event(&mut (), &h.id().event(OverlayEventKind::Pointer(up)));
        h.fixture.log.borrow_mut().clear();

        // The very numbers of the local event, as a window event: never forwarded.
        let window = InputEvent::Pointer(down(5.0, 5.0));
        assert!(!h.root.event(&mut (), &window).handled);
        assert!(h.fixture.log.borrow().is_empty());
        let foreign = InputEvent::Overlay(OverlayEvent {
            key: OverlayKey::next(),
            kind: OverlayEventKind::Pointer(down(5.0, 5.0)),
        });
        h.root.event(&mut (), &foreign);
        assert!(
            h.fixture.log.borrow().is_empty(),
            "window and foreign input stay out"
        );
    }

    #[test]
    fn a_window_move_never_rides_a_hosted_capture() {
        let mut h = Harness::new(Mount::Main);
        h.frame();
        h.report(Some(SURFACE), true);
        h.frame();
        h.root.event(
            &mut (),
            &h.id().event(OverlayEventKind::Pointer(down(5.0, 5.0))),
        );
        h.fixture.log.borrow_mut().clear();
        // The body captured its Down; a window Move must not ride that capture into it.
        let moved = PointerEvent {
            phase: PointerPhase::Move,
            ..down(55.0, 65.0)
        };
        h.root.event(&mut (), &InputEvent::Pointer(moved));
        assert!(h.fixture.log.borrow().is_empty());
    }

    #[test]
    fn the_subtree_publishes_under_its_tag_with_local_bounds_only_while_drawable() {
        let mut h = Harness::new(Mount::Main);
        h.frame();
        assert!(hosted_surface_nodes(&h.root.semantics(), h.id()).is_empty());

        let generation = h.root.semantics_generation();
        h.report(Some(SURFACE), true);
        assert_ne!(h.root.semantics_generation(), generation);
        h.frame();
        let update = h.root.semantics();
        let nodes = hosted_surface_nodes(&update, h.id());
        assert_eq!(nodes.len(), 2, "the tagged container and the body's button");
        let node = |id: NodeId| &update.nodes.iter().find(|(n, _)| *n == id).unwrap().1;
        let local = Some(accesskit::Rect::new(
            0.0,
            0.0,
            SURFACE.width,
            SURFACE.height,
        ));
        let container = node(nodes[0]);
        assert_eq!(container.author_id(), Some(h.id().author_id().as_str()));
        assert_eq!(container.bounds(), local);
        let button = node(nodes[1]);
        assert_eq!(button.role(), Role::Button);
        assert_eq!(
            button.bounds(),
            local,
            "surface-local, not at the marker's window origin"
        );
    }

    #[test]
    fn the_record_is_read_from_the_root_for_a_marker_inside_a_floated_pod() {
        let mut h = Harness::new(Mount::Floated);
        h.frame();
        assert!(!h.record().is_drawable());
        h.report(Some(SURFACE), true);
        let main = h.frame();
        assert!(hosted_rects(&main).is_empty());
        let scene = h.record().scene.expect("drawable inside a floated pod too");
        assert_eq!(hosted_rects(&scene).len(), 1);
    }

    #[test]
    fn an_overlay_registered_inside_the_subtree_is_dropped() {
        for mount in [Mount::Main, Mount::Floated] {
            let mut h = Harness::new(mount);
            h.frame();
            h.report(Some(SURFACE), true);
            let main = h.frame();
            assert!(
                rects_of(&main, POPUP).is_empty(),
                "never on the main surface"
            );
            let scene = h.record().scene.unwrap();
            assert!(rects_of(&scene, POPUP).is_empty());
            assert!(!h.fixture.popup.borrow().is_floated());
        }
    }

    fn hosted_up(h: &Harness, x: f64, y: f64) -> InputEvent {
        let up = PointerEvent {
            phase: PointerPhase::Up,
            ..down(x, y)
        };
        h.id().event(OverlayEventKind::Pointer(up))
    }

    #[test]
    fn a_report_withdraws_the_stored_record_before_the_next_paint() {
        let mut h = Harness::new(Mount::Main);
        h.frame();
        h.report(Some(SURFACE), true);
        h.frame();
        assert!(h.record().is_drawable());

        h.report(Some(SURFACE), false);
        assert!(!h.record().is_drawable(), "readiness withdrawn");
        h.report(Some(SURFACE), true);
        h.frame();
        assert!(h.record().is_drawable());

        h.report(Some(Size::new(200.0, 150.0)), true);
        let record = h.record();
        assert!(!record.is_drawable(), "size changed: nothing to draw yet");
        assert!(record.scene.is_none());
        h.frame();
        assert!(h.record().is_drawable(), "the next paint restores it");
    }

    #[test]
    fn a_hosted_up_never_releases_a_capture_the_main_tree_holds() {
        let mut h = Harness::with_main_log(Mount::Main, Some(Log::default()));
        h.frame();
        h.report(Some(SURFACE), true);
        h.frame();
        let main_log = h.fixture.main_log.clone().unwrap();

        h.root
            .event(&mut (), &InputEvent::Pointer(down(300.0, 200.0)));
        assert!(h.root.is_pointer_captured(), "the main tree captured");

        let local = h.id().event(OverlayEventKind::Pointer(down(5.0, 5.0)));
        h.root.event(&mut (), &local);
        h.root.event(&mut (), &hosted_up(&h, 5.0, 5.0));
        assert!(h.root.is_pointer_captured(), "a hosted Up leaves it held");

        let up = PointerEvent {
            phase: PointerPhase::Up,
            ..down(300.0, 200.0)
        };
        h.root.event(&mut (), &InputEvent::Pointer(up));
        assert_eq!(
            main_log.borrow().last().map(|(phase, _)| *phase),
            Some(PointerPhase::Up),
            "the main tree still got its Up"
        );
        assert!(!h.root.is_pointer_captured());
    }

    #[test]
    fn pointer_scroll_and_scale_input_waits_for_a_drawable_surface() {
        let mut h = Harness::new(Mount::Main);
        h.frame();
        h.report(Some(SURFACE), false);
        h.frame();
        let pointer = h.id().event(OverlayEventKind::Pointer(down(5.0, 5.0)));
        assert!(!h.root.event(&mut (), &pointer).handled);
        assert!(h.fixture.log.borrow().is_empty(), "sized but not ready");

        h.report(Some(SURFACE), true);
        h.frame();
        assert!(h.root.event(&mut (), &pointer).handled);
        h.root.event(&mut (), &hosted_up(&h, 5.0, 5.0));
        h.fixture.log.borrow_mut().clear();

        // Withdrawn between a report and the next paint: the stale layout takes no input.
        h.report(Some(SURFACE), false);
        assert!(!h.root.event(&mut (), &pointer).handled);
        h.report(Some(SURFACE), true);
        h.frame();
        h.report(Some(Size::new(200.0, 150.0)), true);
        assert!(!h.root.event(&mut (), &pointer).handled, "stale size");
        assert!(h.fixture.log.borrow().is_empty());
    }

    #[test]
    fn an_overlay_registered_inside_the_subtree_is_absent_from_the_main_overlay_hits() {
        for mount in [Mount::Main, Mount::Floated] {
            let mut h = Harness::new(mount);
            h.frame();
            h.report(Some(SURFACE), true);
            h.frame();
            let popup_rect = Rect::new(0.0, 0.0, 20.0, 20.0);
            let hits = h.root.overlay_hits_for_test();
            assert!(hits.iter().all(|hit| hit.window_rect != popup_rect));
            assert_eq!(hits.len(), usize::from(mount == Mount::Floated));
        }
    }

    #[test]
    fn a_report_for_an_unpainted_id_reaches_nothing() {
        let mut h = Harness::new(Mount::Absent);
        h.frame();
        assert!(h.root.hosted_surface_frames().is_empty());
        assert!(!h.root.report_hosted_surface(h.id(), Some(SURFACE), true));
    }

    fn phases(log: &Log) -> Vec<PointerPhase> {
        log.borrow().iter().map(|(phase, _)| *phase).collect()
    }

    fn pair() -> Shape {
        Shape::Pair {
            takeover: false,
            contacts: false,
        }
    }

    /// A pair harness with a gesture captured by the left pad, then the surface resized.
    fn resized_mid_gesture() -> Harness {
        let mut h = Harness::configured(Mount::Main, None, false, pair());
        h.frame();
        h.report(Some(SURFACE), true);
        h.frame();
        let down = h.id().event(OverlayEventKind::Pointer(down(10.0, 10.0)));
        assert!(h.root.event(&mut (), &down).handled);
        h.report(Some(Size::new(200.0, 150.0)), true);
        h
    }

    #[test]
    fn a_gesture_ended_by_an_up_during_a_resize_frees_the_container() {
        let mut h = resized_mid_gesture();
        h.root.event(&mut (), &hosted_up(&h, 10.0, 10.0));
        h.frame();
        let again = h.id().event(OverlayEventKind::Pointer(down(150.0, 10.0)));
        assert!(h.root.event(&mut (), &again).handled);

        assert_eq!(
            phases(&h.fixture.log),
            [PointerPhase::Down, PointerPhase::Up],
            "the old captor saw its end once and nothing after"
        );
        assert_eq!(phases(&h.fixture.right_log), [PointerPhase::Down]);
    }

    #[test]
    fn a_gesture_with_no_up_after_a_resize_is_cancelled_once_before_the_next_down() {
        let mut h = resized_mid_gesture();
        h.frame();
        let again = h.id().event(OverlayEventKind::Pointer(down(150.0, 10.0)));
        assert!(h.root.event(&mut (), &again).handled);
        h.root.event(&mut (), &hosted_up(&h, 150.0, 10.0));

        assert_eq!(
            phases(&h.fixture.log),
            [PointerPhase::Down, PointerPhase::Cancel],
            "cancelled exactly once, never handed the new Down"
        );
        assert_eq!(
            phases(&h.fixture.right_log),
            [PointerPhase::Down, PointerPhase::Up]
        );
    }

    #[test]
    fn a_down_while_not_drawable_is_refused_but_still_ends_the_old_gesture() {
        let mut h = resized_mid_gesture();
        let again = h.id().event(OverlayEventKind::Pointer(down(150.0, 10.0)));
        assert!(!h.root.event(&mut (), &again).handled, "no frame ran yet");
        assert!(h.fixture.right_log.borrow().is_empty());
        assert_eq!(
            phases(&h.fixture.log),
            [PointerPhase::Down, PointerPhase::Cancel]
        );
        h.root.event(&mut (), &hosted_up(&h, 10.0, 10.0));
        assert_eq!(h.fixture.log.borrow().len(), 2, "no second end");
    }

    #[test]
    fn a_readiness_withdrawal_ends_a_gesture_the_same_way() {
        let mut h = Harness::configured(Mount::Main, None, false, pair());
        h.frame();
        h.report(Some(SURFACE), true);
        h.frame();
        let first = h.id().event(OverlayEventKind::Pointer(down(10.0, 10.0)));
        h.root.event(&mut (), &first);
        h.report(Some(SURFACE), false);
        h.report(Some(SURFACE), true);
        h.frame();
        let again = h.id().event(OverlayEventKind::Pointer(down(100.0, 10.0)));
        h.root.event(&mut (), &again);
        assert_eq!(
            phases(&h.fixture.log),
            [PointerPhase::Down, PointerPhase::Cancel]
        );
        assert_eq!(phases(&h.fixture.right_log), [PointerPhase::Down]);
    }

    #[test]
    fn a_gesture_untouched_by_reports_keeps_flowing() {
        let mut h = Harness::configured(Mount::Main, None, false, pair());
        h.frame();
        h.report(Some(SURFACE), true);
        h.frame();
        let first = h.id().event(OverlayEventKind::Pointer(down(10.0, 10.0)));
        h.root.event(&mut (), &first);
        h.report(Some(SURFACE), true);
        let moved = PointerEvent {
            phase: PointerPhase::Move,
            ..down(100.0, 10.0)
        };
        h.root
            .event(&mut (), &h.id().event(OverlayEventKind::Pointer(moved)));
        h.root.event(&mut (), &hosted_up(&h, 100.0, 10.0));
        assert_eq!(
            phases(&h.fixture.log),
            [PointerPhase::Down, PointerPhase::Move, PointerPhase::Up]
        );
    }

    #[test]
    fn a_hosted_takeover_leaves_the_main_trees_contact_opt_in_alone() {
        let shape = Shape::Pair {
            takeover: true,
            contacts: true,
        };
        let mut h = Harness::configured(Mount::Main, Some(Log::default()), true, shape);
        h.frame();
        h.report(Some(SURFACE), true);
        h.frame();
        h.root
            .event(&mut (), &InputEvent::Pointer(down(300.0, 200.0)));
        assert!(h.root.is_pointer_captured());
        assert!(h.root.capture_contacts_for_test(), "the main tree opted in");

        let local = h.id().event(OverlayEventKind::Pointer(down(10.0, 10.0)));
        h.root.event(&mut (), &local);
        let moved = PointerEvent {
            phase: PointerPhase::Move,
            ..down(10.0, 12.0)
        };
        h.root
            .event(&mut (), &h.id().event(OverlayEventKind::Pointer(moved)));
        assert!(
            h.root.capture_contacts_for_test(),
            "a container inside the subtree took a child over"
        );
        assert!(h.root.is_pointer_captured());
    }

    #[test]
    fn a_late_up_after_the_marker_unmounted_frees_no_main_capture() {
        let mut h = Harness::with_main_log(Mount::Main, Some(Log::default()));
        h.frame();
        h.report(Some(SURFACE), true);
        h.frame();
        h.root
            .event(&mut (), &InputEvent::Pointer(down(300.0, 200.0)));
        assert!(h.root.is_pointer_captured());
        let local = h.id().event(OverlayEventKind::Pointer(down(5.0, 5.0)));
        h.root.event(&mut (), &local);

        h.fixture.mount = Mount::Absent;
        h.rebuild();
        h.frame();
        assert!(h.root.hosted_surface_frames().is_empty());
        h.root.event(&mut (), &hosted_up(&h, 5.0, 5.0));
        assert!(h.root.is_pointer_captured(), "the late Up freed nothing");
    }

    fn hosted(h: &Harness, phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        let pointer = PointerEvent {
            phase,
            ..down(x, y)
        };
        h.id().event(OverlayEventKind::Pointer(pointer))
    }

    /// A drawable late-claiming pair whose left pad was pressed, then claimed by a `Move`.
    fn claimed_on_a_move() -> Harness {
        let mut h = Harness::configured(Mount::Main, None, false, Shape::LatePair);
        h.frame();
        h.report(Some(SURFACE), true);
        h.frame();
        let press = hosted(&h, PointerPhase::Down, 10.0, 10.0);
        assert!(h.root.event(&mut (), &press).handled);
        let claim = hosted(&h, PointerPhase::Move, 12.0, 10.0);
        h.root.event(&mut (), &claim);
        h
    }

    #[test]
    fn a_capture_taken_on_a_move_still_gets_its_up_during_a_resize() {
        let mut h = claimed_on_a_move();
        h.report(Some(Size::new(200.0, 150.0)), true);
        h.root.event(&mut (), &hosted_up(&h, 12.0, 10.0));
        h.frame();
        let again = hosted(&h, PointerPhase::Down, 150.0, 10.0);
        assert!(h.root.event(&mut (), &again).handled);

        assert_eq!(
            phases(&h.fixture.log),
            [PointerPhase::Down, PointerPhase::Move, PointerPhase::Up],
            "the captor saw its own end while not drawable"
        );
        assert_eq!(
            phases(&h.fixture.right_log),
            [PointerPhase::Down],
            "the container is free"
        );
    }

    #[test]
    fn a_capture_taken_on_a_move_is_cancelled_once_before_the_next_down() {
        let mut h = claimed_on_a_move();
        h.report(Some(SURFACE), false);
        h.report(Some(SURFACE), true);
        h.frame();
        let again = hosted(&h, PointerPhase::Down, 100.0, 10.0);
        assert!(h.root.event(&mut (), &again).handled);
        h.root.event(&mut (), &hosted_up(&h, 100.0, 10.0));

        assert_eq!(
            *h.fixture.log.borrow(),
            [
                (PointerPhase::Down, Point::new(10.0, 10.0)),
                (PointerPhase::Move, Point::new(12.0, 10.0)),
                (PointerPhase::Cancel, Point::new(12.0, 10.0)),
            ],
            "cancelled exactly once at the last position, never handed the new Down"
        );
        assert_eq!(
            phases(&h.fixture.right_log),
            [PointerPhase::Down, PointerPhase::Up]
        );
    }

    #[test]
    fn a_capture_taken_on_a_move_flows_untouched_without_a_report() {
        let mut h = claimed_on_a_move();
        let moved = hosted(&h, PointerPhase::Move, 100.0, 10.0);
        h.root.event(&mut (), &moved);
        h.root.event(&mut (), &hosted_up(&h, 100.0, 10.0));
        let again = hosted(&h, PointerPhase::Down, 100.0, 10.0);
        assert!(h.root.event(&mut (), &again).handled);

        assert_eq!(
            phases(&h.fixture.log),
            [
                PointerPhase::Down,
                PointerPhase::Move,
                PointerPhase::Move,
                PointerPhase::Up
            ],
            "the captor keeps its gesture across the container"
        );
        assert_eq!(phases(&h.fixture.right_log), [PointerPhase::Down]);
    }

    #[test]
    fn a_capture_taken_on_a_scroll_is_cancelled_once_after_a_resize() {
        let mut h = Harness::configured(Mount::Main, None, false, Shape::LatePair);
        h.frame();
        h.report(Some(SURFACE), true);
        h.frame();
        let scroll = h.id().event(OverlayEventKind::Scroll {
            position: Point::new(10.0, 10.0),
            delta: crate::event::ScrollDelta::Pixels(0.0, 4.0),
        });
        h.root.event(&mut (), &scroll);
        h.report(Some(Size::new(200.0, 150.0)), true);
        h.frame();
        let again = hosted(&h, PointerPhase::Down, 150.0, 10.0);
        assert!(h.root.event(&mut (), &again).handled);

        assert_eq!(
            *h.fixture.log.borrow(),
            [(PointerPhase::Cancel, Point::new(10.0, 10.0))],
            "the scroll's captor is cancelled at the scroll's position"
        );
        assert_eq!(phases(&h.fixture.right_log), [PointerPhase::Down]);
    }

    /// Which surface holds the root's single focus session, read right after each dispatch.
    mod focus {
        use super::*;
        use crate::event::ImeState;

        const FIELD: Size = Size::new(100.0, 30.0);

        /// A field stand-in: takes focus on a `Down` and publishes an active IME surface.
        struct Field;

        impl Widget for Field {
            fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
                bc.constrain(FIELD)
            }
            fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
            fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
                match event {
                    InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                        ctx.request_focus();
                        ctx.publish_ime_state(ImeState {
                            active: true,
                            ..ImeState::default()
                        });
                        EventResult::Handled
                    }
                    _ => EventResult::Ignored,
                }
            }
        }

        /// A main-tree field at the origin and a hosted field under the marker.
        struct Page {
            field: ChildPod,
            marker: ChildPod,
        }

        impl Widget for Page {
            fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
                self.field.layout_child(ctx, &bc.loosen());
                self.field.set_origin(Point::ZERO);
                self.marker.layout_child(ctx, &bc.loosen());
                self.marker.set_origin(MARKER_AT);
                bc.max()
            }
            fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
                self.field.paint_child(ctx, scene);
                self.marker.paint_child(ctx, scene);
            }
            fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
                if let InputEvent::Pointer(p) = event {
                    let on_field = p.position.x < FIELD.width && p.position.y < FIELD.height;
                    return if on_field {
                        self.field.event_child(ctx, event)
                    } else {
                        EventResult::Ignored
                    };
                }
                if event.is_focus_routed() && self.field.holds_live_focus() {
                    return self.field.event_child(ctx, event);
                }
                self.marker.event_child(ctx, event)
            }
        }

        #[derive(Clone)]
        struct App(HostedSurfaceId);

        impl View<()> for App {
            type Element = Page;
            fn build(&self, _ctx: &mut BuildCtx<'_>) -> Page {
                Page {
                    field: ChildPod::new(Box::new(Field)),
                    marker: ChildPod::new(Box::new(HostedSurface::new(self.0, Box::new(Field)))),
                }
            }
            fn rebuild(&self, _: &Self, _: &mut Page, _: &mut BuildCtx<'_>) -> ChangeFlags {
                ChangeFlags::NONE
            }
        }

        struct Fixture {
            root: RenderRoot<(), App>,
            id: HostedSurfaceId,
        }

        impl Fixture {
            /// Mounted, reported and painted: the hosted field is drawable.
            fn new() -> Self {
                let id = HostedSurfaceId::next();
                let mut fixture = Self {
                    root: RenderRoot::new(),
                    id,
                };
                fixture.root.rebuild(&mut |_: &mut ()| App(id), &mut ());
                fixture.frame();
                assert!(fixture.root.report_hosted_surface(id, Some(SURFACE), true));
                fixture.frame();
                fixture
            }

            fn frame(&mut self) {
                self.root.layout(WINDOW);
                let mut scene = Scene::new();
                self.root
                    .paint(&mut SceneBuilder::new(&mut scene), FrameTime::ZERO);
            }

            fn tap(&mut self, event: impl Fn(PointerPhase) -> InputEvent) {
                self.root.event(&mut (), &event(PointerPhase::Down));
                self.root.event(&mut (), &event(PointerPhase::Up));
            }

            fn tap_hosted(&mut self) {
                let id = self.id;
                self.tap(|phase| {
                    id.event(OverlayEventKind::Pointer(PointerEvent {
                        phase,
                        ..down(10.0, 10.0)
                    }))
                });
            }

            fn tap_main(&mut self, x: f64, y: f64) {
                self.tap(|phase| {
                    InputEvent::Pointer(PointerEvent {
                        phase,
                        ..down(x, y)
                    })
                });
            }

            /// Whether the last paint's record says the session is in the subtree.
            fn hosted_holds_focus(&self) -> bool {
                let frames = self.root.hosted_surface_frames();
                assert_eq!(frames.len(), 1);
                frames[0].holds_focus(self.root.focus_epoch())
            }

            fn ime_active(&self) -> bool {
                self.root.ime_state().is_some_and(|ime| ime.active)
            }
        }

        #[test]
        fn a_field_focused_inside_reads_as_held_before_the_next_paint() {
            let mut f = Fixture::new();
            assert!(!f.hosted_holds_focus(), "nothing is focused yet");
            f.tap_hosted();
            assert!(f.ime_active());
            assert!(
                f.hosted_holds_focus(),
                "the record answers from the marker, live, before any paint"
            );
            f.frame();
            assert!(f.hosted_holds_focus(), "and still after a paint");
        }

        #[test]
        fn focus_moving_to_the_main_surface_or_ending_releases_the_subtree() {
            let mut f = Fixture::new();
            f.tap_hosted();
            f.frame();
            f.tap_main(10.0, 10.0);
            assert!(f.ime_active());
            assert!(
                !f.hosted_holds_focus(),
                "a main-surface field took the session"
            );
            f.frame();
            assert!(!f.hosted_holds_focus());

            f.tap_hosted();
            assert!(f.hosted_holds_focus(), "and back inside");
            f.tap_main(300.0, 250.0);
            assert!(!f.ime_active(), "a tap on nothing ends the session");
            assert!(
                !f.hosted_holds_focus(),
                "an ended session is held by no surface"
            );
        }

        #[test]
        fn a_record_whose_marker_is_gone_holds_nothing() {
            let mut f = Fixture::new();
            f.tap_hosted();
            let record = f.root.hosted_surface_frames()[0].clone();
            let epoch = f.root.focus_epoch();
            assert!(record.holds_focus(epoch));
            drop(f);
            assert!(!record.holds_focus(epoch));
        }
    }
}
