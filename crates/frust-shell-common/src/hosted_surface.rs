//! Hosted surfaces, shell side: presenting a `frust_core::hosted_surface` subtree on a surface
//! the shell places itself (a native sheet), by the record's id, at its size, origin zero.
//! Nothing here reads `FRUST_OVERLAYS`. Spoke doc: `docs/shells/native-view-hosting.md`.
//!
//! 1. **Commands.** After each painted frame, `PlatformViewState::ingest_hosted_surfaces` diffs
//!    the records into the backlog shells already poll (`ViewCommand::HostedSurface`, sent on a
//!    change, and `ViewCommand::DisposeHostedSurface`).
//! 2. **Handshake.** For a new id the host places its surface and reports its logical size and
//!    readiness: [`report_hosted_surface`] on the render root's thread, [`HostedSurfaceReports`]
//!    from any other. Any change withdraws the scene until the next paint; a size change relays
//!    out the whole tree. A report lives on the marker, so a host must report again whenever a
//!    known id's command returns to `size: None` and not drawable. A rebuild that replaces the
//!    marker and keeps the id always produces that command (the record's marker instance
//!    changed), even when the last command for the id already read so; nothing reported to the
//!    old marker carries over.
//! 3. **Draw.** [`hosted_draws`] copies a frame's scenes for the render thread, where
//!    [`assemble_hosted_draws`] pairs them with the live surfaces, each drawn by
//!    `frust_render::overlay::OverlaySurface::record_scene` at the device pixel ratio.
//! 4. **Input and accessibility.** [`hosted_pointer_event`] and [`hosted_scroll_event`] take
//!    surface-local positions, untranslated; [`hosted_nodes`] feeds the surface's own host and
//!    [`hosted_subtree_nodes`] is what a main adapter leaves out. [`split_hosted_semantics`]
//!    cuts one tree into both, keeping node ids, so every host routes actions alike.
//! 5. **Text input.** The render root has one focus session. [`focused_hosted_surface`] names
//!    the surface whose subtree holds it, so the shell makes that surface's own view the
//!    platform editor (it sits in another window, which holds the platform's input focus); with
//!    none, the main surface's view stays the editor. The IME state itself is the root's, as for
//!    any field, with its caret in the surface's local space.
//!
//! **Never on the main surface.** A record without a scene (before a report, not ready,
//! resizing) and an id with no live surface draw nothing anywhere; only ordinary overlays fall
//! back to the main surface ([`crate::overlay::assemble_overlay_cuts`]).

use std::collections::{BTreeMap, HashMap, HashSet};

use frust_core::accesskit::{self, NodeId};
use frust_core::event::{
    InputEvent, OverlayEventKind, PointerButton, PointerEvent, PointerPhase, ScrollDelta,
};
use frust_core::hosted_surface::{HostedSurfaceFrame, HostedSurfaceId, hosted_surface_nodes};
use frust_core::view::View;
use frust_core::{RenderRoot, SemanticsUpdate};
use frust_scene::Scene;
use kurbo::{Point, Size};

use crate::app_tree::AppTree;
use crate::overlay::OverlayTable;

/// The `author_id` prefix of a hosted subtree's container: what a main adapter filters on.
pub const HOSTED_AUTHOR_ID_PREFIX: &str = "frust.hosted-surface:";

/// The hosted surfaces' own [`OverlayTable`] by surface id (overlay ids are another counter).
/// **Lifecycle:** a surface is dropped when its record is disposed (`withdraw`) and rebuilt at the
/// next create, never kept across presentations. Each owns what an overlay surface owns: one
/// swapchain and one `OverlayRenderer` (engine, shader-quad pass, timestamps), no more.
pub type HostedSurfaceTable<L, S> = OverlayTable<L, S>;

/// What a shell reads and reports per paint: the render root, behind whatever owns it.
pub trait HostedSurfaceHost {
    /// The records of the last paint (`RenderRoot::hosted_surface_frames`).
    fn hosted_surface_frames(&self) -> &[HostedSurfaceFrame];

    /// `RenderRoot::report_hosted_surface`: `false` without a live record for `id`.
    fn report_hosted_surface(
        &mut self,
        id: HostedSurfaceId,
        size: Option<Size>,
        ready: bool,
    ) -> bool;
}

impl<State: 'static, V: View<State>> HostedSurfaceHost for RenderRoot<State, V> {
    fn hosted_surface_frames(&self) -> &[HostedSurfaceFrame] {
        RenderRoot::hosted_surface_frames(self)
    }

    fn report_hosted_surface(
        &mut self,
        id: HostedSurfaceId,
        size: Option<Size>,
        ready: bool,
    ) -> bool {
        RenderRoot::report_hosted_surface(self, id, size, ready)
    }
}

/// A shell holds its tree as `Box<dyn AppTree>`: the helpers below work on it directly.
impl HostedSurfaceHost for dyn AppTree {
    fn hosted_surface_frames(&self) -> &[HostedSurfaceFrame] {
        AppTree::hosted_surface_frames(self)
    }

    fn report_hosted_surface(
        &mut self,
        id: HostedSurfaceId,
        size: Option<Size>,
        ready: bool,
    ) -> bool {
        AppTree::report_hosted_surface(self, id, size, ready)
    }
}

/// The id of the live record numbered `surface_id` (`HostedSurfaceId::value`).
pub fn hosted_surface_id(
    frames: &[HostedSurfaceFrame],
    surface_id: u64,
) -> Option<HostedSurfaceId> {
    frames
        .iter()
        .map(|frame| frame.id)
        .find(|id| id.value() == surface_id)
}

/// The surface whose subtree holds the render root's focus session, read live after a
/// dispatch: `focus_epoch` is the root's (`AppTree::focus_epoch`). `None` while the session is on
/// the main surface or there is none. With hosted surfaces nested, the innermost holder comes
/// first in paint order and is the one returned.
pub fn focused_hosted_surface(
    frames: &[HostedSurfaceFrame],
    focus_epoch: u64,
) -> Option<HostedSurfaceId> {
    frames
        .iter()
        .find(|frame| frame.holds_focus(focus_epoch))
        .map(|frame| frame.id)
}

/// The handshake, on the render root's thread: surface `surface_id`'s logical size and whether
/// it is live and ready, straight to the core setter; `false` without a live record for it.
///
/// **Gestures.** Hosted pointer input is ignored while not drawable, a new `Down` included. A
/// report that changes the size or the readiness (a sheet resizing under a finger, a surface
/// lost) interrupts the gesture in flight, and core ends it itself: the gesture's own `Up` or
/// `Cancel` is still delivered afterwards, and without one the subtree gets a single `Cancel` at
/// the next hosted positional event. A shell therefore need not deliver a `Cancel` before such a
/// report, nor an end for a gesture such a report interrupted (it may still send one). A shell
/// must still deliver `Cancel` for a gesture it abandons without such a report.
///
/// **Ordering.** This is for the render root's own thread and applies at once. A thread that
/// does not own the root parks its reports in [`HostedSurfaceReports`] instead. A caller that
/// uses both for one id must not let a parked report outlive a newer direct one: call
/// [`HostedSurfaceReports::report_now`] (which drops the parked entry), or `forward` first.
pub fn report_hosted_surface<H: HostedSurfaceHost + ?Sized>(
    host: &mut H,
    surface_id: u64,
    size: Option<Size>,
    ready: bool,
) -> bool {
    match hosted_surface_id(host.hosted_surface_frames(), surface_id) {
        Some(id) => host.report_hosted_surface(id, size, ready),
        None => false,
    }
}

/// Reports parked by a thread that does not own the render root (a platform callback), latest
/// per id wins, for the owning thread to [`forward`](Self::forward) ahead of its next frame —
/// the way the overlay table hands layers across. Plain data: wrap it in the shell's own lock.
///
/// **Ordering rule.** The parked path is the only cross-thread path. On the owning thread, a
/// newer direct report goes through [`report_now`](Self::report_now), which discards an older
/// parked one for the same id, so a later `forward` can never reapply stale data.
#[derive(Debug, Default)]
pub struct HostedSurfaceReports {
    latest: BTreeMap<u64, (Option<Size>, bool)>,
}

impl HostedSurfaceReports {
    /// No report parked (`const`, for a process-global).
    pub const fn new() -> Self {
        Self {
            latest: BTreeMap::new(),
        }
    }

    /// Park a report for `surface_id`, replacing any earlier one not yet forwarded.
    pub fn record(&mut self, surface_id: u64, size: Option<Size>, ready: bool) {
        self.latest.insert(surface_id, (size, ready));
    }

    /// A report from the owning thread, applied at once ([`report_hosted_surface`]) and
    /// superseding any parked report for `surface_id`, which is dropped unapplied.
    pub fn report_now<H: HostedSurfaceHost + ?Sized>(
        &mut self,
        host: &mut H,
        surface_id: u64,
        size: Option<Size>,
        ready: bool,
    ) -> bool {
        self.latest.remove(&surface_id);
        report_hosted_surface(host, surface_id, size, ready)
    }

    /// Hand every parked report to `host` ([`report_hosted_surface`]) and forget them all; how
    /// many reached a live record (one for a gone record is dropped).
    pub fn forward<H: HostedSurfaceHost + ?Sized>(&mut self, host: &mut H) -> usize {
        std::mem::take(&mut self.latest)
            .into_iter()
            .filter(|&(surface_id, (size, ready))| {
                report_hosted_surface(host, surface_id, size, ready)
            })
            .count()
    }

    /// Whether no report is parked.
    pub fn is_empty(&self) -> bool {
        self.latest.is_empty()
    }
}

/// One frame's drawable hosted scene, carried to the render thread beside the main scene.
#[derive(Clone, Debug)]
pub struct HostedDraw {
    /// The surface it draws on (`HostedSurfaceId::value`).
    pub surface_id: u64,
    /// The size the subtree was laid out to, logical px.
    pub size: Size,
    /// The subtree's commands, its top-left at the origin.
    pub scene: Scene,
}

/// The UI-thread half: one [`HostedDraw`] per record that carries a scene, in paint order. A
/// record without one yields none, so it is drawn nowhere.
pub fn hosted_draws(frames: &[HostedSurfaceFrame]) -> Vec<HostedDraw> {
    frames
        .iter()
        .filter_map(|frame| {
            let scene = frame.scene.as_ref()?;
            Some(HostedDraw {
                surface_id: frame.id.value(),
                size: frame.size.unwrap_or_default(),
                scene: scene.clone(),
            })
        })
        .collect()
}

/// The render-thread half: the draws whose surface is live this frame (`live_ids`, the hosted
/// table's taken surfaces), ascending id. A draw with no live surface is dropped, never handed
/// to the main surface; a live surface with no draw records nothing and keeps its last frame.
pub fn assemble_hosted_draws(
    draws: &[HostedDraw],
    live_ids: impl IntoIterator<Item = u64>,
) -> Vec<&HostedDraw> {
    let mut live: Vec<u64> = live_ids.into_iter().collect();
    live.sort_unstable();
    live.dedup();
    live.into_iter()
        .filter_map(|id| draws.iter().find(|draw| draw.surface_id == id))
        .collect()
}

/// A pointer event at `position`, surface-local logical px, for `RenderRoot::event`.
pub fn hosted_pointer_event(
    id: HostedSurfaceId,
    phase: PointerPhase,
    position: Point,
) -> InputEvent {
    id.event(OverlayEventKind::Pointer(PointerEvent {
        phase,
        position,
        button: PointerButton::Primary,
    }))
}

/// A scroll at `position`, surface-local logical px, for `RenderRoot::event`.
pub fn hosted_scroll_event(id: HostedSurfaceId, position: Point, delta: ScrollDelta) -> InputEvent {
    id.event(OverlayEventKind::Scroll { position, delta })
}

/// The nodes the surface's own accessibility host serves: the tagged container first, then its
/// subtree, bounds surface-local (`frust_core::hosted_surface_nodes`). Empty while not drawable.
pub fn hosted_nodes(update: &SemanticsUpdate, id: HostedSurfaceId) -> Vec<NodeId> {
    hosted_surface_nodes(update, id)
}

/// Whether `node` is a hosted subtree's container ([`HOSTED_AUTHOR_ID_PREFIX`]).
pub fn is_hosted_container(node: &accesskit::Node) -> bool {
    node.author_id()
        .is_some_and(|tag| tag.starts_with(HOSTED_AUTHOR_ID_PREFIX))
}

/// Every node of every hosted subtree in `update`, containers included: what a main adapter
/// leaves out (and unlinks from its parent), since the surface's own host serves them.
pub fn hosted_subtree_nodes(update: &SemanticsUpdate) -> HashSet<NodeId> {
    let by_id: HashMap<NodeId, &accesskit::Node> =
        update.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let mut stack: Vec<NodeId> = update
        .nodes
        .iter()
        .filter(|(_, node)| is_hosted_container(node))
        .map(|(id, _)| *id)
        .collect();
    let mut hosted = HashSet::new();
    while let Some(next) = stack.pop() {
        if hosted.insert(next)
            && let Some(node) = by_id.get(&next)
        {
            stack.extend(node.children().iter().copied());
        }
    }
    hosted
}

/// One semantics tree per accessibility host, split by [`split_hosted_semantics`].
#[derive(Clone, Debug, PartialEq)]
pub struct HostedSemantics {
    /// The main surface's tree: every hosted subtree left out and unlinked from its parent, the
    /// focus kept only when it is outside them.
    pub main: SemanticsUpdate,
    /// Each hosted surface's tree by `HostedSurfaceId::value`, ascending: its tagged container
    /// as the root, then its subtree in pre-order, bounds surface-local. A hosted subtree nested
    /// inside it is its own entry, unlinked here; the focus is kept only when it is inside.
    pub hosted: Vec<(u64, SemanticsUpdate)>,
}

/// The surface number a hosted container's tag names (`HostedSurfaceId::value`).
fn hosted_container_surface(node: &accesskit::Node) -> Option<u64> {
    node.author_id()?
        .strip_prefix(HOSTED_AUTHOR_ID_PREFIX)?
        .parse()
        .ok()
}

/// Split `update` into the main surface's tree and one tree per hosted surface, so each node is
/// served by exactly one host: the node sets are disjoint and their union is `update`'s, but
/// for a container whose tag names no surface number, which with its subtree is left out. Node
/// ids are unchanged, so an action on any of them goes to the render root as on the main tree.
pub fn split_hosted_semantics(update: SemanticsUpdate) -> HostedSemantics {
    let hosted_ids = hosted_subtree_nodes(&update);
    let SemanticsUpdate { nodes, root, focus } = update;
    if hosted_ids.contains(&root) {
        // A tagged root has no main tree to leave: serve the whole tree there.
        let main = SemanticsUpdate { nodes, root, focus };
        return HostedSemantics {
            main,
            hosted: Vec::new(),
        };
    }
    let mut main_nodes = Vec::with_capacity(nodes.len() - hosted_ids.len());
    let mut pool: HashMap<NodeId, accesskit::Node> = HashMap::with_capacity(hosted_ids.len());
    let mut containers: Vec<(u64, NodeId)> = Vec::new();
    for (id, mut node) in nodes {
        if hosted_ids.contains(&id) {
            if let Some(surface) = hosted_container_surface(&node) {
                containers.push((surface, id));
            }
            pool.insert(id, node);
            continue;
        }
        if node
            .children()
            .iter()
            .any(|child| hosted_ids.contains(child))
        {
            let kept: Vec<NodeId> = node
                .children()
                .iter()
                .copied()
                .filter(|child| !hosted_ids.contains(child))
                .collect();
            node.set_children(kept);
        }
        main_nodes.push((id, node));
    }
    containers.sort_unstable();
    let hosted = containers
        .into_iter()
        .map(|(surface, container)| {
            let tree = take_hosted_tree(&mut pool, container);
            let focus = focus.filter(|id| tree.iter().any(|(node, _)| node == id));
            let update = SemanticsUpdate {
                nodes: tree,
                root: container,
                focus,
            };
            (surface, update)
        })
        .collect();
    let main = SemanticsUpdate {
        nodes: main_nodes,
        root,
        focus: focus.filter(|id| !hosted_ids.contains(id)),
    };
    HostedSemantics { main, hosted }
}

/// Move `container`'s subtree out of `pool` in pre-order, unlinking any child that is another
/// hosted container or is no longer in the pool.
fn take_hosted_tree(
    pool: &mut HashMap<NodeId, accesskit::Node>,
    container: NodeId,
) -> Vec<(NodeId, accesskit::Node)> {
    let mut tree = Vec::new();
    let mut stack = vec![container];
    while let Some(id) = stack.pop() {
        let Some(mut node) = pool.remove(&id) else {
            continue;
        };
        let kept: Vec<NodeId> = node
            .children()
            .iter()
            .copied()
            .filter(|child| pool.get(child).is_some_and(|n| !is_hosted_container(n)))
            .collect();
        if kept.len() != node.children().len() {
            node.set_children(kept.clone());
        }
        stack.extend(kept.iter().rev());
        tree.push((id, node));
    }
    tree
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use frust_core::accesskit::Role;
    use frust_core::anim::FrameTime;
    use frust_core::event::{EventCtx, EventResult};
    use frust_core::hosted_surface::HostedSurface;
    use frust_core::layout::BoxConstraints;
    use frust_core::semantics::SemanticsCtx;
    use frust_core::view::{BuildCtx, ChangeFlags};
    use frust_core::widget::{ChildPod, LayoutCtx, PaintCtx, PaintScene, Widget};
    use frust_scene::{Command, SceneBuilder};
    use kurbo::Rect;

    use super::*;
    use crate::overlay::{OverlaySwitch, Withdraw, assemble_overlay_cuts};
    use crate::platform_view::{PlatformViewState, ViewCommand};

    const WINDOW: Size = Size::new(400.0, 300.0);
    const MAIN: Size = Size::new(10.0, 10.0);
    const SURFACE: Size = Size::new(120.0, 80.0);

    type Log = Rc<RefCell<Vec<(PointerPhase, Point)>>>;
    type Actions = Rc<RefCell<Vec<accesskit::Action>>>;

    /// The hosted subtree: fills its box, logs pointer input and routed actions, publishes one
    /// clickable button, and takes the focus session (an active IME surface) on a `Down`, as a
    /// field does.
    struct Body(Log, Actions);

    impl Widget for Body {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
            let color = frust_theme::Theme::neutral().light.primary;
            scene.fill_rect(ctx.origin(), ctx.size(), color);
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            if let InputEvent::Semantics(routed) = event {
                if ctx.semantics_slot() != Some(0) {
                    return EventResult::Ignored;
                }
                self.1.borrow_mut().push(routed.action);
                return EventResult::Handled;
            }
            let InputEvent::Pointer(pointer) = event else {
                return EventResult::Ignored;
            };
            self.0.borrow_mut().push((pointer.phase, pointer.position));
            if pointer.phase == PointerPhase::Down {
                ctx.request_focus();
                ctx.publish_ime_state(frust_core::event::ImeState {
                    active: true,
                    ..Default::default()
                });
            }
            EventResult::Handled
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            ctx.push_node(Role::Button, |node| {
                node.set_label("hosted");
                node.add_action(accesskit::Action::Click);
            });
        }
    }

    /// The app root: a main-tree fill, plus the marker while `id` is set.
    struct Root {
        marker: Option<ChildPod>,
    }

    impl Widget for Root {
        fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            if let Some(marker) = &mut self.marker {
                marker.layout_child(ctx, &bc.loosen());
                marker.set_origin(Point::new(50.0, 60.0));
            }
            bc.max()
        }
        fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
            let color = frust_theme::Theme::neutral().light.surface;
            scene.fill_rect(ctx.origin(), MAIN, color);
            if let Some(marker) = &mut self.marker {
                marker.paint_child(ctx, scene);
            }
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            match &mut self.marker {
                Some(marker) => marker.event_child(ctx, event),
                None => EventResult::Ignored,
            }
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            if let Some(marker) = &self.marker {
                marker.semantics_child(ctx);
            }
        }
    }

    #[derive(Clone)]
    struct App {
        id: Option<HostedSurfaceId>,
        log: Log,
        actions: Actions,
        /// Bumped to replace the marker while keeping its id.
        epoch: u32,
    }

    impl App {
        fn marker(&self) -> Option<ChildPod> {
            let body = Body(Rc::clone(&self.log), Rc::clone(&self.actions));
            self.id
                .map(|id| ChildPod::new(Box::new(HostedSurface::new(id, Box::new(body)))))
        }
    }

    impl View<()> for App {
        type Element = Root;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> Root {
            Root {
                marker: self.marker(),
            }
        }
        fn rebuild(&self, prev: &Self, root: &mut Root, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
            if prev.id == self.id && prev.epoch == self.epoch {
                return ChangeFlags::NONE;
            }
            root.marker = self.marker();
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
    }

    struct Harness {
        root: RenderRoot<(), App>,
        app: App,
    }

    impl Harness {
        fn new() -> Self {
            let mut harness = Self {
                root: RenderRoot::new(),
                app: App {
                    id: Some(HostedSurfaceId::next()),
                    log: Log::default(),
                    actions: Actions::default(),
                    epoch: 0,
                },
            };
            harness.rebuild();
            harness
        }

        fn id(&self) -> HostedSurfaceId {
            self.app.id.expect("mounted")
        }

        fn value(&self) -> u64 {
            self.id().value()
        }

        fn mount(&mut self, id: Option<HostedSurfaceId>) {
            self.app.id = id;
            self.rebuild();
        }

        fn rebuild(&mut self) {
            let app = self.app.clone();
            self.root.rebuild(&mut |_: &mut ()| app.clone(), &mut ());
        }

        /// Lay out and paint one frame; the main surface's scene.
        fn frame(&mut self) -> Scene {
            self.root.layout(WINDOW);
            let mut scene = Scene::new();
            self.root
                .paint(&mut SceneBuilder::new(&mut scene), FrameTime::ZERO);
            scene
        }

        /// Report through the shell-side handshake, by the number the commands carry.
        fn report(&mut self, size: Option<Size>, ready: bool) -> bool {
            let value = self.value();
            report_hosted_surface(&mut self.root, value, size, ready)
        }
    }

    fn fill_rects(scene: &Scene) -> Vec<Rect> {
        scene
            .commands()
            .iter()
            .filter_map(|command| match command {
                Command::FillRect { rect, .. } => Some(*rect),
                _ => None,
            })
            .collect()
    }

    fn hosted(surface_id: u64, size: Option<Size>, drawable: bool) -> ViewCommand {
        ViewCommand::HostedSurface {
            surface_id,
            size,
            drawable,
        }
    }

    /// Ingest the last paint's records; the batch that produced, acknowledged.
    fn ingest(state: &mut PlatformViewState, harness: &Harness) -> Vec<ViewCommand> {
        state.ingest_hosted_surfaces(harness.root.hosted_surface_frames());
        let (generation, batch) = state.commands();
        let batch = batch.to_vec();
        state.acknowledge(generation);
        batch
    }

    #[test]
    fn a_record_is_created_updated_on_change_only_and_disposed_on_removal() {
        let mut harness = Harness::new();
        let mut state = PlatformViewState::new();
        let id = harness.value();

        harness.frame();
        assert_eq!(ingest(&mut state, &harness), [hosted(id, None, false)]);
        harness.frame();
        assert!(!state.ingest_hosted_surfaces(harness.root.hosted_surface_frames()));

        assert!(harness.report(Some(SURFACE), true));
        harness.frame();
        assert_eq!(
            ingest(&mut state, &harness),
            [hosted(id, Some(SURFACE), true)]
        );
        harness.frame();
        assert!(ingest(&mut state, &harness).is_empty(), "unchanged");

        let wider = Size::new(200.0, 80.0);
        assert!(harness.report(Some(wider), true));
        harness.frame();
        assert_eq!(
            ingest(&mut state, &harness),
            [hosted(id, Some(wider), true)]
        );
        assert!(harness.report(Some(wider), false));
        harness.frame();
        assert_eq!(
            ingest(&mut state, &harness),
            [hosted(id, Some(wider), false)]
        );

        // A surface recreate replays the live record.
        assert!(state.reset_for_surface_recreate());
        assert_eq!(state.commands().1, [hosted(id, Some(wider), false)]);
        state.acknowledge(state.commands().0);

        harness.mount(None);
        harness.frame();
        assert_eq!(
            ingest(&mut state, &harness),
            [ViewCommand::DisposeHostedSurface { surface_id: id }]
        );
        harness.frame();
        assert!(ingest(&mut state, &harness).is_empty());
        assert!(
            !state.reset_for_surface_recreate(),
            "nothing left to replay"
        );
    }

    #[test]
    fn a_replaced_marker_with_the_same_id_asks_the_host_to_report_again() {
        let mut harness = Harness::new();
        let mut state = PlatformViewState::new();
        let id = harness.value();
        harness.frame();
        assert!(harness.report(Some(SURFACE), true));
        harness.frame();
        assert_eq!(
            ingest(&mut state, &harness),
            [hosted(id, Some(SURFACE), true)]
        );

        harness.app.epoch += 1;
        harness.rebuild();
        harness.frame();
        assert_eq!(
            ingest(&mut state, &harness),
            [hosted(id, None, false)],
            "the new marker holds no report: the host must be told, and report again"
        );
        assert!(harness.report(Some(SURFACE), true));
        harness.frame();
        assert_eq!(
            ingest(&mut state, &harness),
            [hosted(id, Some(SURFACE), true)]
        );
    }

    #[test]
    fn a_marker_replaced_before_the_first_report_painted_is_asked_again() {
        let mut harness = Harness::new();
        let mut state = PlatformViewState::new();
        let id = harness.value();
        harness.frame();
        assert_eq!(ingest(&mut state, &harness), [hosted(id, None, false)]);
        assert!(
            harness.report(Some(SURFACE), true),
            "lands on the first marker"
        );

        // Replaced before the next paint: the new marker publishes what the host was last sent.
        harness.app.epoch += 1;
        harness.rebuild();
        harness.frame();
        assert_eq!(
            ingest(&mut state, &harness),
            [hosted(id, None, false)],
            "a new marker under a held id is always sent, so the host reports again"
        );
        assert!(harness.report(Some(SURFACE), true));
        harness.frame();
        assert_eq!(
            ingest(&mut state, &harness),
            [hosted(id, Some(SURFACE), true)]
        );
        assert!(harness.root.hosted_surface_frames()[0].is_drawable());
        harness.frame();
        assert!(
            ingest(&mut state, &harness).is_empty(),
            "same marker: quiet"
        );
    }

    #[test]
    fn hosted_commands_and_draws_need_no_overlay_switch() {
        let switch = OverlaySwitch::resolve([Some("0"), Some("1")]);
        assert!(!switch.is_on(), "the overlay switch reads off");
        let mut harness = Harness::new();
        let mut state = PlatformViewState::new();
        harness.frame();
        assert!(harness.report(Some(SURFACE), true));
        let main = harness.frame();

        // The plain ingest an overlay-off shell runs, then the hosted one.
        state.ingest(harness.root.platform_view_frames(), &[]);
        let batch = ingest(&mut state, &harness);
        assert_eq!(batch, [hosted(harness.value(), Some(SURFACE), true)]);
        let draws = hosted_draws(harness.root.hosted_surface_frames());
        assert_eq!(draws.len(), 1);
        assert_eq!(
            assemble_hosted_draws(&draws, [harness.value()]).len(),
            1,
            "the draw unit"
        );
        assert_eq!(
            fill_rects(&main),
            [Rect::from_origin_size(Point::ZERO, MAIN)]
        );
    }

    #[test]
    fn a_hosted_subtree_is_drawn_on_its_live_surface_and_nowhere_else() {
        let mut harness = Harness::new();
        let id = harness.value();

        // No scene before the first report: nothing to draw anywhere.
        let main = harness.frame();
        assert!(hosted_draws(harness.root.hosted_surface_frames()).is_empty());
        assert_eq!(
            fill_rects(&main),
            [Rect::from_origin_size(Point::ZERO, MAIN)]
        );

        assert!(harness.report(Some(SURFACE), true));
        let main = harness.frame();
        assert_eq!(
            fill_rects(&main),
            [Rect::from_origin_size(Point::ZERO, MAIN)],
            "the subtree is never in the main scene"
        );
        let draws = hosted_draws(harness.root.hosted_surface_frames());
        assert_eq!(draws.len(), 1);
        assert_eq!((draws[0].surface_id, draws[0].size), (id, SURFACE));
        assert_eq!(
            fill_rects(&draws[0].scene),
            [Rect::from_origin_size(Point::ZERO, SURFACE)],
            "the subtree's own scene, its top-left at the origin"
        );

        // No live surface (not attached yet, or detached): drawn nowhere.
        assert!(assemble_hosted_draws(&draws, []).is_empty());
        assert!(assemble_hosted_draws(&draws, [id + 1]).is_empty());
        let paired = assemble_hosted_draws(&draws, [id + 1, id, id]);
        assert_eq!(paired.len(), 1);
        assert_eq!(paired[0].surface_id, id);

        // A resize withdraws the scene at once, before the next paint.
        assert!(harness.report(Some(Size::new(90.0, 80.0)), true));
        assert!(hosted_draws(harness.root.hosted_surface_frames()).is_empty());
        // So does withdrawn readiness, which stays withdrawn across paints.
        harness.frame();
        assert!(harness.report(Some(Size::new(90.0, 80.0)), false));
        harness.frame();
        assert!(hosted_draws(harness.root.hosted_surface_frames()).is_empty());

        // An ordinary overlay with no live surface still falls back to the main list.
        let spans = [(7, 2..5)];
        let scene_len = 9;
        let cuts = assemble_overlay_cuts(&spans, [], scene_len);
        let on_main = |cuts: &[(u64, std::ops::Range<usize>)]| {
            (0..scene_len)
                .filter(|index| cuts.iter().all(|(_, range)| !range.contains(index)))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            on_main(&cuts),
            (0..scene_len).collect::<Vec<_>>(),
            "the overlay's commands 2..5 stay in the main range"
        );
        assert_eq!(
            on_main(&assemble_overlay_cuts(&spans, [7], scene_len)),
            [0, 1, 5, 6, 7, 8]
        );
        assert_eq!(assemble_overlay_cuts(&spans, [7], 9), [(7, 2..5)]);
    }

    /// A layer or surface stand-in that logs its own drop.
    #[derive(Debug)]
    struct Rec {
        name: String,
        log: Rc<RefCell<Vec<String>>>,
    }

    impl PartialEq for Rec {
        fn eq(&self, other: &Self) -> bool {
            self.name == other.name
        }
    }

    impl Drop for Rec {
        fn drop(&mut self) {
            self.log.borrow_mut().push(format!("drop {}", self.name));
        }
    }

    #[test]
    fn a_dispose_drops_the_surface_and_a_later_create_builds_a_new_one() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let rec = |name: &str| Rec {
            name: name.to_string(),
            log: Rc::clone(&log),
        };
        let mut table: HostedSurfaceTable<Rec, Rec> = HostedSurfaceTable::new();
        let mut harness = Harness::new();
        let mut state = PlatformViewState::new();
        let mut builds = 0;

        // The host applies the backlog: a create attaches a layer, a dispose withdraws it.
        let mut frame = |harness: &mut Harness, table: &mut HostedSurfaceTable<Rec, Rec>| {
            harness.frame();
            for command in ingest(&mut state, harness) {
                match command {
                    ViewCommand::HostedSurface { surface_id, .. } => {
                        table.publish(surface_id, rec(&format!("layer{surface_id}")), (240, 160));
                    }
                    ViewCommand::DisposeHostedSurface { surface_id } => {
                        let Withdraw::Released(layer) = table.withdraw(surface_id) else {
                            panic!("an idle hosted surface releases at once");
                        };
                        drop(layer);
                    }
                    other => panic!("unexpected {other:?}"),
                }
            }
            let (flying, refusals) = table.take_for_frame(
                |layer: &Rec, _| -> Result<Rec, ()> {
                    builds += 1;
                    Ok(rec(&format!("surface{builds}@{}", layer.name)))
                },
                |_, _| {},
            );
            assert!(refusals.is_empty());
            let live: Vec<u64> = flying.iter().map(|(id, _)| *id).collect();
            assert!(table.land(flying).released_layers.is_empty());
            live
        };

        let first = harness.value();
        assert_eq!(frame(&mut harness, &mut table), [first]);
        assert_eq!(frame(&mut harness, &mut table), [first], "kept while live");
        assert!(log.borrow().is_empty());

        harness.mount(None);
        assert!(frame(&mut harness, &mut table).is_empty());
        assert_eq!(
            std::mem::take(&mut *log.borrow_mut()),
            [
                format!("drop surface1@layer{first}"),
                format!("drop layer{first}")
            ],
            "the surface drops with its record, before its layer"
        );
        assert!(table.is_empty(), "nothing kept for reuse");

        harness.mount(Some(HostedSurfaceId::next()));
        let second = harness.value();
        assert_eq!(frame(&mut harness, &mut table), [second]);
        drop(table);
        assert_eq!(
            std::mem::take(&mut *log.borrow_mut()),
            [
                format!("drop surface2@layer{second}"),
                format!("drop layer{second}")
            ],
            "a new surface was built for the new record"
        );
    }

    #[test]
    fn the_handshake_reaches_the_core_setter() {
        let mut harness = Harness::new();
        harness.frame();
        let id = harness.value();
        assert!(!report_hosted_surface(
            &mut harness.root,
            id + 1,
            Some(SURFACE),
            true
        ));
        assert_eq!(
            hosted_surface_id(harness.root.hosted_surface_frames(), id),
            Some(harness.id())
        );

        // Parked on another thread's behalf, latest wins, forwarded by the root's thread.
        let mut reports = HostedSurfaceReports::new();
        reports.record(id, Some(Size::new(1.0, 1.0)), false);
        reports.record(id, Some(SURFACE), true);
        reports.record(id + 1, Some(SURFACE), true);
        assert_eq!(
            reports.forward(&mut harness.root),
            1,
            "the unknown id is dropped"
        );
        assert!(reports.is_empty());
        harness.frame();
        let frame = &harness.root.hosted_surface_frames()[0];
        assert_eq!((frame.size, frame.is_drawable()), (Some(SURFACE), true));

        // Straight from the root's own thread; an unchanged report changes nothing.
        assert!(harness.report(Some(SURFACE), true));
        assert!(harness.root.hosted_surface_frames()[0].is_drawable());
        assert!(harness.report(None, false));
        assert!(!harness.root.hosted_surface_frames()[0].is_drawable());
        harness.frame();
        assert_eq!(harness.root.hosted_surface_frames()[0].size, None);
    }

    #[test]
    fn input_and_semantics_helpers_address_the_surface() {
        let mut harness = Harness::new();
        harness.frame();
        let id = harness.id();
        assert!(id.author_id().starts_with(HOSTED_AUTHOR_ID_PREFIX));

        // Not drawable: hosted pointer input is ignored.
        let at = Point::new(5.0, 6.0);
        harness
            .root
            .event(&mut (), &hosted_pointer_event(id, PointerPhase::Down, at));
        assert!(harness.app.log.borrow().is_empty());

        assert!(harness.report(Some(SURFACE), true));
        harness.frame();
        let down = hosted_pointer_event(id, PointerPhase::Down, at);
        let InputEvent::Overlay(overlay) = &down else {
            panic!("a hosted event is an overlay event");
        };
        assert_eq!(overlay.key, id.overlay_key());
        harness.root.event(&mut (), &down);
        let cancel = hosted_pointer_event(id, PointerPhase::Cancel, at);
        harness.root.event(&mut (), &cancel);
        assert_eq!(
            *harness.app.log.borrow(),
            [(PointerPhase::Down, at), (PointerPhase::Cancel, at)],
            "surface-local, untranslated"
        );
        let scroll = hosted_scroll_event(id, at, ScrollDelta::Pixels(0.0, 4.0));
        let InputEvent::Overlay(scroll) = scroll else {
            panic!("a hosted scroll is an overlay event");
        };
        assert_eq!(scroll.key, id.overlay_key());
        assert!(matches!(scroll.kind, OverlayEventKind::Scroll { position, .. } if position == at));

        let update = harness.root.semantics();
        let nodes = hosted_nodes(&update, id);
        assert_eq!(nodes.len(), 2, "the container, then the button");
        let by_id: HashMap<NodeId, &accesskit::Node> =
            update.nodes.iter().map(|(id, node)| (*id, node)).collect();
        assert!(is_hosted_container(by_id[&nodes[0]]));
        assert!(!is_hosted_container(by_id[&nodes[1]]));
        let excluded = hosted_subtree_nodes(&update);
        assert_eq!(excluded, nodes.iter().copied().collect::<HashSet<_>>());
        assert!(
            update.nodes.iter().any(|(id, _)| !excluded.contains(id)),
            "the main tree keeps its own nodes"
        );
    }

    #[test]
    fn a_backlog_compaction_keeps_hosted_disposes_and_replays_live_surfaces() {
        let mut harness = Harness::new();
        let mut state = PlatformViewState::new();
        let first = harness.value();
        harness.frame();
        state.ingest_hosted_surfaces(harness.root.hosted_surface_frames());
        harness.mount(None);
        harness.frame();
        state.ingest_hosted_surfaces(harness.root.hosted_surface_frames());
        harness.mount(Some(HostedSurfaceId::next()));
        let second = harness.value();
        // Never acknowledged: churn the second record until the backlog cap compacts away the
        // first record's create.
        let created = hosted(first, None, false);
        let mut ready = false;
        for _ in 0..=crate::platform_view::MAX_PENDING_COMMANDS {
            if !state.commands().1.contains(&created) {
                break;
            }
            harness.frame();
            state.ingest_hosted_surfaces(harness.root.hosted_surface_frames());
            ready = !ready;
            assert!(harness.report(Some(SURFACE), ready));
        }
        let (_, backlog) = state.commands();
        assert_eq!(
            backlog.first(),
            Some(&ViewCommand::DisposeHostedSurface { surface_id: first }),
            "the compacted batch opens with the dispose"
        );
        assert!(
            backlog.iter().all(|command| match command {
                ViewCommand::HostedSurface { surface_id, .. } => *surface_id == second,
                ViewCommand::DisposeHostedSurface { surface_id } => *surface_id == first,
                _ => false,
            }),
            "{backlog:?}"
        );
        assert_eq!(backlog.len(), 2, "one dispose, one replay");
    }

    #[test]
    fn a_newer_direct_report_beats_an_older_parked_one() {
        let mut harness = Harness::new();
        harness.frame();
        let id = harness.value();
        let mut reports = HostedSurfaceReports::new();
        reports.record(id, Some(Size::new(1.0, 1.0)), false);
        assert!(reports.report_now(&mut harness.root, id, Some(SURFACE), true));
        assert!(reports.is_empty(), "the parked report is superseded");
        assert_eq!(reports.forward(&mut harness.root), 0);
        harness.frame();
        let frame = &harness.root.hosted_surface_frames()[0];
        assert_eq!((frame.size, frame.is_drawable()), (Some(SURFACE), true));
    }

    #[test]
    fn the_handshake_and_frames_work_through_a_boxed_app_tree() {
        let mut harness = Harness::new();
        harness.frame();
        let id = harness.value();
        let app = harness.app.clone();
        let mut tree: Box<dyn AppTree> =
            crate::app_tree::new_boxed_app((), move |_: &mut ()| app.clone());
        tree.rebuild();
        tree.layout(WINDOW, &mut ());
        let mut scene = Scene::new();
        tree.paint(&mut SceneBuilder::new(&mut scene), FrameTime::ZERO);
        assert_eq!(tree.hosted_surface_frames().len(), 1);
        assert!(!report_hosted_surface(
            &mut *tree,
            id + 1,
            Some(SURFACE),
            true
        ));
        assert!(report_hosted_surface(&mut *tree, id, Some(SURFACE), true));
        let mut reports = HostedSurfaceReports::new();
        reports.record(id, Some(SURFACE), false);
        assert_eq!(reports.forward(&mut *tree), 1);
        tree.layout(WINDOW, &mut ());
        tree.paint(&mut SceneBuilder::new(&mut scene), FrameTime::ZERO);
        let frame = &tree.hosted_surface_frames()[0];
        assert_eq!((frame.size, frame.is_drawable()), (Some(SURFACE), false));
    }

    #[test]
    fn the_surface_holding_the_focus_session_is_named_live_through_a_boxed_app_tree() {
        let harness = Harness::new();
        let id = harness.value();
        let app = harness.app.clone();
        let mut tree: Box<dyn AppTree> =
            crate::app_tree::new_boxed_app((), move |_: &mut ()| app.clone());
        tree.rebuild();
        let mut scene = Scene::new();
        let mut frame = |tree: &mut Box<dyn AppTree>| {
            tree.layout(WINDOW, &mut ());
            tree.paint(&mut SceneBuilder::new(&mut scene), FrameTime::ZERO);
        };
        frame(&mut tree);
        assert!(report_hosted_surface(&mut *tree, id, Some(SURFACE), true));
        frame(&mut tree);
        let focused = |tree: &dyn AppTree| {
            focused_hosted_surface(tree.hosted_surface_frames(), tree.focus_epoch())
        };
        assert_eq!(focused(&*tree), None, "no session yet");

        let hosted_id = hosted_surface_id(tree.hosted_surface_frames(), id).expect("live");
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            tree.event(&hosted_pointer_event(
                hosted_id,
                phase,
                Point::new(5.0, 5.0),
            ));
        }
        assert_eq!(
            focused(&*tree),
            Some(hosted_id),
            "named right after the dispatch, before a paint"
        );
        frame(&mut tree);
        assert_eq!(focused(&*tree), Some(hosted_id));

        // A tap on the main surface's empty area ends the session.
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            tree.event(&InputEvent::Pointer(PointerEvent {
                phase,
                position: Point::new(390.0, 290.0),
                button: PointerButton::Primary,
            }));
        }
        assert!(tree.ime_state().is_none_or(|ime| !ime.active));
        assert_eq!(
            focused(&*tree),
            None,
            "an ended session is held by no surface"
        );
    }

    /// A drawable harness and its semantics, laid out and painted.
    fn drawable_semantics() -> (Harness, SemanticsUpdate) {
        let mut harness = Harness::new();
        harness.frame();
        assert!(harness.report(Some(SURFACE), true));
        harness.frame();
        let update = harness.root.semantics();
        (harness, update)
    }

    fn ids(update: &SemanticsUpdate) -> HashSet<NodeId> {
        update.nodes.iter().map(|(id, _)| *id).collect()
    }

    #[test]
    fn the_split_serves_every_node_from_exactly_one_host() {
        let (harness, update) = drawable_semantics();
        let split = split_hosted_semantics(update.clone());
        assert_eq!(split.hosted.len(), 1);
        let (surface, hosted) = &split.hosted[0];
        assert_eq!(*surface, harness.value());
        assert_eq!(hosted.root, hosted_nodes(&update, harness.id())[0]);
        let in_order: Vec<NodeId> = hosted.nodes.iter().map(|(id, _)| *id).collect();
        assert_eq!(
            in_order,
            hosted_nodes(&update, harness.id()),
            "container first"
        );

        let (main, served) = (ids(&split.main), ids(hosted));
        assert!(main.is_disjoint(&served));
        assert_eq!(&main | &served, ids(&update), "nothing lost, nothing added");
        assert_eq!(served, hosted_subtree_nodes(&update));
        assert_eq!(split.main.root, update.root);
        assert!(
            split
                .main
                .nodes
                .iter()
                .all(|(_, node)| node.children().iter().all(|child| main.contains(child))),
            "the main tree is unlinked from the hosted subtree"
        );
        // Without a drawable surface there is nothing to split off.
        let mut gone = Harness::new();
        gone.frame();
        let whole = gone.root.semantics();
        let split = split_hosted_semantics(whole.clone());
        assert!(split.hosted.is_empty());
        assert_eq!(split.main, whole);
    }

    /// A node of `role` with `children`, tagged as hosted surface `surface` when given.
    fn node(role: Role, surface: Option<u64>, children: &[u64]) -> accesskit::Node {
        let mut node = accesskit::Node::new(role);
        if let Some(surface) = surface {
            node.set_author_id(format!("{HOSTED_AUTHOR_ID_PREFIX}{surface}"));
        }
        node.set_children(children.iter().copied().map(NodeId).collect::<Vec<_>>());
        node
    }

    #[test]
    fn a_nested_surface_and_the_focus_go_to_the_host_that_holds_them() {
        // 1 window > 2 button, 3 surface 7 > (4 field, 5 surface 9 > 6 button).
        let update = SemanticsUpdate {
            nodes: vec![
                (NodeId(2), node(Role::Button, None, &[])),
                (NodeId(4), node(Role::TextInput, None, &[])),
                (NodeId(6), node(Role::Button, None, &[])),
                (NodeId(5), node(Role::GenericContainer, Some(9), &[6])),
                (NodeId(3), node(Role::GenericContainer, Some(7), &[4, 5])),
                (NodeId(1), node(Role::Window, None, &[2, 3])),
            ],
            root: NodeId(1),
            focus: Some(NodeId(4)),
        };
        let split = split_hosted_semantics(update.clone());
        assert_eq!(ids(&split.main), HashSet::from([NodeId(1), NodeId(2)]));
        assert_eq!(split.main.focus, None, "the field is served by its surface");
        let surfaces: Vec<u64> = split.hosted.iter().map(|(surface, _)| *surface).collect();
        assert_eq!(surfaces, [7, 9]);
        let (outer, inner) = (&split.hosted[0].1, &split.hosted[1].1);
        assert_eq!(outer.root, NodeId(3));
        assert_eq!(ids(outer), HashSet::from([NodeId(3), NodeId(4)]));
        assert_eq!(
            outer.nodes[0].1.children(),
            [NodeId(4)],
            "the nested one unlinked"
        );
        assert_eq!(outer.focus, Some(NodeId(4)));
        assert_eq!(inner.root, NodeId(5));
        assert_eq!(ids(inner), HashSet::from([NodeId(5), NodeId(6)]));
        assert_eq!(inner.focus, None);
        let all = &(&ids(&split.main) | &ids(outer)) | &ids(inner);
        assert_eq!(all, ids(&update));
    }

    #[test]
    fn an_action_on_a_hosted_node_reaches_its_handler() {
        let (mut harness, update) = drawable_semantics();
        let split = split_hosted_semantics(update);
        let (_, hosted) = &split.hosted[0];
        let (button, _) = hosted
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::Button)
            .expect("the body's button is served by the surface");
        let outcome =
            harness
                .root
                .perform_accessibility_action(&mut (), *button, accesskit::Action::Click);
        assert!(outcome.handled);
        assert_eq!(*harness.app.actions.borrow(), [accesskit::Action::Click]);
        assert!(
            harness.app.log.borrow().is_empty(),
            "answered as a routed action, no tap synthesized"
        );
    }

    /// Where an adapter puts `id` on screen: its bounds through the root's transform, offset by
    /// the position of the view serving the tree (accesskit_android adds the host view's
    /// `getLocationOnScreen`).
    fn on_screen(update: &accesskit::TreeUpdate, id: NodeId, view_at: Point) -> Rect {
        let root = update.tree.as_ref().expect("a full tree").root;
        let node_of = |id| &update.nodes.iter().find(|(n, _)| *n == id).unwrap().1;
        let transform = node_of(root).transform().copied().unwrap_or_default();
        let rect = transform.transform_rect_bbox(node_of(id).bounds().expect("bounds"));
        Rect::new(rect.x0, rect.y0, rect.x1, rect.y1) + view_at.to_vec2()
    }

    #[test]
    fn hosted_bounds_are_offset_by_the_hosted_view_not_the_main_view() {
        const DENSITY: f64 = 2.75;
        let (_, update) = drawable_semantics();
        let split = split_hosted_semantics(update);
        let (_, hosted) = split.hosted.into_iter().next().expect("one surface");
        let button = hosted.nodes[1].0;
        let tree = crate::tree_update_from_parts(hosted.nodes, hosted.root, hosted.root, DENSITY);
        // The sheet's view sits low on screen; the main view at the top-left.
        let (sheet_view, main_view) = (Point::new(0.0, 1400.0), Point::ZERO);
        let local = Rect::from_origin_size(Point::ZERO, SURFACE);
        let expected = Rect::new(
            local.x0 * DENSITY,
            local.y0 * DENSITY,
            local.x1 * DENSITY,
            local.y1 * DENSITY,
        ) + sheet_view.to_vec2();
        assert_eq!(on_screen(&tree, button, sheet_view), expected);
        // Not where the marker sits in the main window (50, 60), nor at the main view.
        assert_ne!(on_screen(&tree, button, main_view), expected);
        assert_eq!(on_screen(&tree, button, main_view).origin(), Point::ZERO);
    }
}
