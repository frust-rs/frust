//! A floated `overlay_portal` surface follows the reach of the page that owns
//! it. Pushing a route on the navigator above that page covers it, so the
//! float stops painting and stops taking taps; popping brings it back. Each
//! case asserts both halves: the surface's paint registration (a paint counter
//! in the floated pod, which only runs while the root holds an entry for it)
//! and input (which probe a tap at the float's rect reaches).
//!
//! A float kept above a covering route (`keep_when_covered`) also completes
//! its gestures there: the release of a press it took reaches it, exactly
//! once, and nothing on the covered page's main tree or the pushed page sees
//! the gesture.
//!
//! A gated float returns only once the covering route's exit transition has
//! finished: on every frame of an animated pop it neither paints nor takes a
//! press, and on the first frame after the transition ends it does both. Its
//! accessibility node is republished within one frame of that paint.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use frust_core::accesskit::{Action, Node, NodeId, Role};
use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, Curve, DiscardScene, EventCtx, EventResult, FrameTime,
    InputEvent, LayoutCtx, OverlayInput, PaintCtx, PaintScene, PointerButton, PointerEvent,
    PointerPhase, RenderRoot, RetainedLedger, SemanticsCtx, SemanticsUpdate, View, Widget,
};
use frust_widgets::{
    NavigatorController, NavigatorView, OverlayAlign, OverlayPlacement, OverlaySide,
    PageTransition, PushOptions, Timing, TransitionSpec, indexed_stack, navigator, overlay_host,
    overlay_portal, repaint_boundary, row,
};
use kurbo::{Point, Size};

const WINDOW: Size = Size::new(400.0, 600.0);
/// Inside the float's rect (it sits at the padded top-left of its anchor).
const TAP: Point = Point::new(40.0, 20.0);

/// Counts what a probe saw: presses that reached it, and paints.
#[derive(Default)]
struct Counts {
    downs: Cell<u32>,
    paints: Cell<u32>,
    /// Every pointer event that reached the probe, in its own local space.
    pointer: RefCell<Vec<(PointerPhase, Point)>>,
    /// Completed taps: a `Down` the probe captured, then an `Up`.
    taps: Cell<u32>,
}

impl Counts {
    /// The phases of every pointer event the probe saw, in order.
    fn phases(&self) -> Vec<PointerPhase> {
        self.pointer
            .borrow()
            .iter()
            .map(|(phase, _)| *phase)
            .collect()
    }

    /// The local position of each event the probe saw in `phase`.
    fn positions(&self, phase: PointerPhase) -> Vec<Point> {
        let log = self.pointer.borrow();
        log.iter()
            .filter(|(seen, _)| *seen == phase)
            .map(|(_, at)| *at)
            .collect()
    }

    /// Forget every pointer event, press and tap seen so far.
    fn clear_pointer(&self) {
        self.pointer.borrow_mut().clear();
        self.taps.set(0);
        self.downs.set(0);
    }
}

type Shared = Rc<Counts>;

fn counts() -> Shared {
    Rc::new(Counts::default())
}

/// A widget that swallows a press and counts it. `fixed` is its size, or it
/// fills what it is offered. A `tap` probe is a press-and-release target: it
/// captures the pointer on `Down` and counts a tap at the `Up` that follows. A
/// `label`led probe publishes one button node with that label.
struct Probe {
    counts: Shared,
    fixed: Option<Size>,
    tap: bool,
    label: Option<&'static str>,
}

struct ProbeWidget {
    counts: Shared,
    fixed: Option<Size>,
    tap: bool,
    label: Option<&'static str>,
    /// A `tap` probe between its captured `Down` and the `Up`/`Cancel`.
    armed: bool,
}

impl View<()> for Probe {
    type Element = ProbeWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> ProbeWidget {
        ProbeWidget {
            counts: Rc::clone(&self.counts),
            fixed: self.fixed,
            tap: self.tap,
            label: self.label,
            armed: false,
        }
    }
    fn rebuild(
        &self,
        _prev: &Self,
        element: &mut ProbeWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.counts = Rc::clone(&self.counts);
        element.fixed = self.fixed;
        element.tap = self.tap;
        element.label = self.label;
        ChangeFlags::NONE
    }
}

impl Widget for ProbeWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        match self.fixed {
            Some(size) => bc.constrain(size),
            None => bc.max(),
        }
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.counts.paints.set(self.counts.paints.get() + 1);
        scene.fill_rect(ctx.origin(), ctx.size(), peniko::Color::BLACK);
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        self.counts.pointer.borrow_mut().push((p.phase, p.position));
        match p.phase {
            PointerPhase::Down => {
                self.counts.downs.set(self.counts.downs.get() + 1);
                if self.tap {
                    ctx.capture_pointer();
                    self.armed = true;
                }
                EventResult::Handled
            }
            PointerPhase::Move if self.armed => EventResult::Handled,
            PointerPhase::Up if self.armed => {
                self.armed = false;
                self.counts.taps.set(self.counts.taps.get() + 1);
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                self.armed = false;
                EventResult::Ignored
            }
            _ => EventResult::Ignored,
        }
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if let Some(label) = self.label {
            ctx.push_node(Role::Button, |node| node.set_label(label));
        }
    }
}

fn fill(counts: &Shared) -> Probe {
    Probe {
        counts: Rc::clone(counts),
        fixed: None,
        tap: false,
        label: None,
    }
}

/// The label of the floated probe of [`floated_page`].
const FLOAT: &str = "float";
/// The label of [`floated_page`]'s own content, on its page's main tree.
const PAGE: &str = "page";
/// The label of the page [`Rig::push_transparent_probe`] pushes.
const TOP: &str = "top";

/// Whether `update` carries the floated probe's node.
fn float_node(update: &SemanticsUpdate) -> bool {
    update
        .nodes
        .iter()
        .any(|(_, node)| node.role() == Role::Button && node.label() == Some(FLOAT))
}

/// Whether a fresh walk of `root` publishes the floated probe's node.
fn float_published<V: View<()>>(root: &RenderRoot<(), V>) -> bool {
    float_node(&root.semantics())
}

/// A page whose content is a window-filling probe labelled [`PAGE`] with a float
/// anchored to it. The float is a small probe of its own, labelled [`FLOAT`].
fn floated_page(page: &Shared, pod: &Shared, keep: bool) -> frust_widgets::OverlayPortalView<()> {
    floated_page_with(page, pod, keep, false)
}

/// [`floated_page`], with both probes press-and-release targets when `tap`.
fn floated_page_with(
    page: &Shared,
    pod: &Shared,
    keep: bool,
    tap: bool,
) -> frust_widgets::OverlayPortalView<()> {
    let content = Probe {
        tap,
        label: Some(PAGE),
        ..fill(page)
    };
    overlay_portal(content)
        .overlay(Some(Probe {
            counts: Rc::clone(pod),
            fixed: Some(Size::new(80.0, 30.0)),
            tap,
            label: Some(FLOAT),
        }))
        .placement(
            OverlayPlacement::on(OverlaySide::Top)
                .offset(0.0)
                .align(OverlayAlign::Start),
        )
        .keep_when_covered(keep)
}

fn press<V: View<()>>(root: &mut RenderRoot<(), V>, at: Point) {
    pointer(root, PointerPhase::Down, at);
}

/// One primary pointer event of `phase` at `at`, in window space.
fn pointer<V: View<()>>(root: &mut RenderRoot<(), V>, phase: PointerPhase, at: Point) {
    root.event(
        &mut (),
        &InputEvent::Pointer(PointerEvent {
            phase,
            position: at,
            button: PointerButton::Primary,
        }),
    );
}

/// One frame: rebuild with `app`, lay out, paint.
fn frame<V: View<()>>(root: &mut RenderRoot<(), V>, app: &mut impl FnMut(&mut ()) -> V) {
    root.rebuild(app, &mut ());
    root.layout(WINDOW);
    root.paint(&mut DiscardScene, FrameTime::ZERO);
}

/// Paint with no rebuild and report whether `pod` painted this frame.
fn pod_paints<V: View<()>>(root: &mut RenderRoot<(), V>, pod: &Shared) -> bool {
    pod.paints.set(0);
    root.layout(WINDOW);
    root.paint(&mut DiscardScene, FrameTime::ZERO);
    pod.paints.get() > 0
}

/// Press at the float's rect and return who took it as `(pod, page)` presses.
fn tap_float<V: View<()>>(root: &mut RenderRoot<(), V>, pod: &Shared, page: &Shared) -> (u32, u32) {
    pod.downs.set(0);
    page.downs.set(0);
    press(root, TAP);
    (pod.downs.get(), page.downs.get())
}

type AppLogic = Box<dyn FnMut(&mut ()) -> NavigatorView<()>>;

/// A root navigator (an overlay host) whose root page is the floated page.
struct Rig {
    controller: NavigatorController<()>,
    root: RenderRoot<(), NavigatorView<()>>,
    app: AppLogic,
    pod: Shared,
    root_page: Shared,
    top: Shared,
}

fn rig(keep: bool) -> Rig {
    rig_with(keep, false)
}

/// [`rig`], with the floated page's probes press-and-release targets when `tap`.
fn rig_with(keep: bool, tap: bool) -> Rig {
    let controller: NavigatorController<()> = NavigatorController::new();
    let pod = counts();
    let root_page = counts();
    let top = counts();
    let app = {
        let controller = controller.clone();
        let pod = Rc::clone(&pod);
        let root_page = Rc::clone(&root_page);
        move |_: &mut ()| {
            let pod = Rc::clone(&pod);
            let root_page = Rc::clone(&root_page);
            overlay_host(&controller, move || {
                floated_page_with(&root_page, &pod, keep, tap)
            })
        }
    };
    let mut rig = Rig {
        controller,
        root: RenderRoot::new(),
        app: Box::new(app),
        pod,
        root_page,
        top,
    };
    frame(&mut rig.root, &mut rig.app);
    rig
}

impl Rig {
    fn frame(&mut self) {
        frame(&mut self.root, &mut self.app);
    }
    fn float_painted(&mut self) -> bool {
        pod_paints(&mut self.root, &self.pod)
    }
    fn tap(&mut self) -> (u32, u32) {
        tap_float(&mut self.root, &self.pod, &self.root_page)
    }
    fn pointer(&mut self, phase: PointerPhase, at: Point) {
        pointer(&mut self.root, phase, at);
    }
    /// Push a transparent window-filling route labelled [`TOP`] that counts
    /// what reaches it.
    fn push_transparent_probe(&mut self) {
        let top = Rc::clone(&self.top);
        self.controller.push_transparent(move || Probe {
            label: Some(TOP),
            ..fill(&top)
        });
        self.frame();
    }
    /// Forget what every probe saw so far.
    fn clear(&self) {
        self.pod.clear_pointer();
        self.root_page.clear_pointer();
        self.top.clear_pointer();
    }
}

fn assert_float_shows(rig: &mut Rig) {
    assert!(rig.float_painted(), "the float registers and paints");
    assert_eq!(rig.tap(), (1, 0), "a tap at its rect reaches the float");
}

fn assert_float_hidden(rig: &mut Rig) {
    assert!(!rig.float_painted(), "the float registers nothing");
    rig.top.downs.set(0);
    assert_eq!(rig.tap(), (0, 0), "the covered page gets nothing");
    assert_eq!(rig.top.downs.get(), 1, "the tap lands on the pushed page");
}

#[test]
fn a_float_hides_under_a_transparent_push_and_returns_on_pop() {
    let mut rig = rig(false);
    assert_float_shows(&mut rig);

    let top = Rc::clone(&rig.top);
    rig.controller.push_transparent(move || fill(&top));
    rig.frame();
    assert_float_hidden(&mut rig);

    rig.controller.pop();
    rig.frame();
    assert_float_shows(&mut rig);
}

#[test]
fn a_float_hides_under_an_opaque_push_and_returns_on_pop() {
    let mut rig = rig(false);
    assert_float_shows(&mut rig);

    let top = Rc::clone(&rig.top);
    rig.controller.push(move || fill(&top));
    rig.frame();
    assert_float_hidden(&mut rig);

    rig.controller.pop();
    rig.frame();
    assert_float_shows(&mut rig);
}

#[test]
fn a_float_in_a_nested_navigator_hides_when_the_root_navigator_pushes() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let inner: NavigatorController<()> = NavigatorController::new();
    let pod = counts();
    let page = counts();
    let top = counts();
    let nested_builds = Rc::new(Cell::new(0u32));
    let root_builds = Rc::new(Cell::new(0u32));
    let mut app = {
        let controller = controller.clone();
        let inner = inner.clone();
        let pod = Rc::clone(&pod);
        let page = Rc::clone(&page);
        let nested_builds = Rc::clone(&nested_builds);
        let root_builds = Rc::clone(&root_builds);
        move |_: &mut ()| {
            let inner = inner.clone();
            let pod = Rc::clone(&pod);
            let page = Rc::clone(&page);
            let nested_builds = Rc::clone(&nested_builds);
            let root_builds = Rc::clone(&root_builds);
            overlay_host(&controller, move || {
                root_builds.set(root_builds.get() + 1);
                let pod = Rc::clone(&pod);
                let page = Rc::clone(&page);
                let nested_builds = Rc::clone(&nested_builds);
                navigator(&inner, move || {
                    nested_builds.set(nested_builds.get() + 1);
                    floated_page(&page, &pod, false)
                })
            })
        }
    };
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    frame(&mut root, &mut app);
    assert!(pod_paints(&mut root, &pod));
    assert_eq!(tap_float(&mut root, &pod, &page), (1, 0));
    // The nested navigator re-runs its page builder only as part of the root
    // page's own rebuild; the push adds none of its own, and hiding the float
    // needs none.
    let nested_before = nested_builds.get();
    let root_before = root_builds.get();
    let pushed = Rc::clone(&top);
    controller.push_transparent(move || fill(&pushed));
    root.rebuild(&mut app, &mut ());
    root.layout(WINDOW);
    assert!(
        root_builds.get() > root_before,
        "the root page was reconciled"
    );
    assert_eq!(
        nested_builds.get() - nested_before,
        root_builds.get() - root_before,
        "the nested navigator rebuilt only along with its host page"
    );
    root.paint(&mut DiscardScene, FrameTime::ZERO);
    assert!(!pod_paints(&mut root, &pod), "the float registers nothing");
    assert_eq!(tap_float(&mut root, &pod, &page), (0, 0));
    assert_eq!(top.downs.get(), 1, "the tap lands on the pushed page");

    controller.pop();
    frame(&mut root, &mut app);
    assert!(pod_paints(&mut root, &pod));
    assert_eq!(tap_float(&mut root, &pod, &page), (1, 0));
}

#[test]
fn a_float_on_an_unselected_indexed_stack_tab_is_gone() {
    let selected = Rc::new(Cell::new(Some(0usize)));
    let pod = counts();
    let tab0 = counts();
    let tab1 = counts();
    let mut app = {
        let selected = Rc::clone(&selected);
        let pod = Rc::clone(&pod);
        let tab0 = Rc::clone(&tab0);
        let tab1 = Rc::clone(&tab1);
        move |_: &mut ()| {
            indexed_stack(selected.get())
                .child(floated_page(&tab0, &pod, false))
                .child(fill(&tab1))
        }
    };
    let mut root: RenderRoot<(), _> = RenderRoot::new();
    frame(&mut root, &mut app);
    assert!(pod_paints(&mut root, &pod));
    assert_eq!(tap_float(&mut root, &pod, &tab0), (1, 0));

    selected.set(Some(1));
    frame(&mut root, &mut app);
    assert!(!pod_paints(&mut root, &pod), "the float registers nothing");
    tab1.downs.set(0);
    assert_eq!(tap_float(&mut root, &pod, &tab0), (0, 0));
    assert_eq!(tab1.downs.get(), 1, "the tap lands on the selected tab");

    selected.set(Some(0));
    frame(&mut root, &mut app);
    assert!(pod_paints(&mut root, &pod));
    assert_eq!(tap_float(&mut root, &pod, &tab0), (1, 0));
}

#[test]
fn keep_when_covered_keeps_the_float_above_a_transparent_push() {
    let mut rig = rig(true);
    assert_float_shows(&mut rig);

    let top = Rc::clone(&rig.top);
    rig.controller.push_transparent(move || fill(&top));
    rig.frame();
    assert!(rig.float_painted(), "the float stays registered");
    assert_eq!(rig.tap(), (1, 0), "a tap at its rect still reaches it");
    assert_eq!(rig.top.downs.get(), 0, "the pushed page is under the float");
    assert!(
        rig.top.phases().is_empty(),
        "no pointer event reaches the pushed page"
    );
}

/// The node labelled `label` in `update`, with its index in the node list.
fn labelled<'a>(update: &'a SemanticsUpdate, label: &str) -> Option<(usize, NodeId, &'a Node)> {
    let mut hits = update
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, (_, node))| node.label() == Some(label));
    let hit = hits.next().map(|(at, (id, node))| (at, *id, node));
    assert!(hits.next().is_none(), "{label} is published at most once");
    hit
}

/// A float kept above a transparent route is drawn, takes a press and is read
/// there, at its painted rect, before the pushed page and with nothing else of
/// its covered page; a Click on its node reaches it and not the pushed page.
#[test]
fn a_kept_float_under_a_transparent_push_is_published() {
    let mut rig = rig_with(true, true);
    let at_rest = rig.root.semantics();
    let (_, _, float) = labelled(&at_rest, FLOAT).expect("on the top page the float is read");
    let rect = float.bounds();

    rig.push_transparent_probe();
    assert!(rig.float_painted(), "the kept float is still drawn");
    let covered = rig.root.semantics();
    let (float_at, float_id, float) = labelled(&covered, FLOAT).expect("the float is read");
    assert_eq!(float.bounds(), rect, "at the rect it is painted at");
    assert!(
        labelled(&covered, PAGE).is_none(),
        "nothing of the covered page's main tree is read"
    );
    let (top_at, top_id, _) = labelled(&covered, TOP).expect("the pushed page is read");
    assert!(float_at < top_at, "the float comes before the pushed page");
    let window = covered.nodes.last().map(|(_, node)| node).expect("window");
    assert_eq!(window.children(), [float_id, top_id]);

    rig.clear();
    rig.root
        .perform_accessibility_action(&mut (), float_id, Action::Click);
    assert_eq!(rig.pod.taps.get(), 1, "a Click on the float's node taps it");
    assert!(rig.top.phases().is_empty(), "the pushed page sees nothing");
    assert!(rig.root_page.phases().is_empty());

    rig.controller.pop();
    rig.frame();
    assert_eq!(
        rig.root.semantics(),
        at_rest,
        "popped, the tree is the old one"
    );
}

#[test]
fn a_gated_float_under_a_transparent_push_publishes_nothing() {
    let mut rig = rig(false);
    rig.push_transparent_probe();
    let covered = rig.root.semantics();
    assert!(!float_node(&covered), "the gated float is withheld");
    assert!(labelled(&covered, PAGE).is_none());
    assert!(labelled(&covered, TOP).is_some());
}

/// Under an opaque route the kept float is drawn, and read, only while the
/// push runs, when its page is still painted; at rest its page is not painted.
#[test]
fn a_kept_float_under_an_opaque_push_is_read_only_while_its_page_paints() {
    let mut rig = rig(true);
    let top = Rc::clone(&rig.top);
    rig.controller.push_with(move || fill(&top), sliding());
    let mut at = 0;
    let mut frames = 0;
    while rig.frame_at(at) && rig.in_transition() {
        assert!(float_published(&rig.root), "frame {frames} of the push");
        frames += 1;
        at += 16;
    }
    assert!(frames >= 3, "the push ran over several frames ({frames})");
    rig.settle(at);
    assert!(
        !rig.float_painted(),
        "at rest the covered page is not painted"
    );
    assert!(!float_published(&rig.root), "nor is its float read");
}

#[test]
fn a_kept_float_in_a_nested_navigator_on_a_covered_page_is_published() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let inner: NavigatorController<()> = NavigatorController::new();
    let (pod, page, top) = (counts(), counts(), counts());
    let mut app = {
        let controller = controller.clone();
        let (pod, page) = (Rc::clone(&pod), Rc::clone(&page));
        move |_: &mut ()| {
            let inner = inner.clone();
            let (pod, page) = (Rc::clone(&pod), Rc::clone(&page));
            overlay_host(&controller, move || {
                let (pod, page) = (Rc::clone(&pod), Rc::clone(&page));
                navigator(&inner, move || floated_page(&page, &pod, true))
            })
        }
    };
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    frame(&mut root, &mut app);
    controller.push_transparent(move || Probe {
        label: Some(TOP),
        ..fill(&top)
    });
    frame(&mut root, &mut app);
    assert!(pod_paints(&mut root, &pod), "the kept float is drawn");
    let covered = root.semantics();
    assert!(float_node(&covered), "and read");
    assert!(labelled(&covered, PAGE).is_none());
    assert!(labelled(&covered, TOP).is_some());
}

/// A point on the pushed page, away from the float.
const BESIDE: Point = Point::new(300.0, 300.0);

#[test]
fn a_kept_float_under_a_transparent_push_completes_a_tap() {
    let mut rig = rig_with(true, true);
    rig.push_transparent_probe();
    rig.clear();

    rig.pointer(PointerPhase::Down, TAP);
    rig.pointer(PointerPhase::Up, TAP);

    assert_eq!(rig.pod.taps.get(), 1, "the tap completes exactly once");
    assert_eq!(
        rig.pod.phases(),
        [PointerPhase::Down, PointerPhase::Up],
        "the float sees the press and its release, once each"
    );
    assert_eq!(
        rig.pod.positions(PointerPhase::Up),
        rig.pod.positions(PointerPhase::Down),
        "the release arrives in the float's own coordinates"
    );
    assert!(rig.top.phases().is_empty(), "the pushed page sees nothing");
    assert!(
        rig.root_page.phases().is_empty(),
        "the covered page's main tree sees nothing"
    );
    assert!(
        !rig.root.is_pointer_captured(),
        "the release ends the capture"
    );

    // A second tap completes the same way: nothing stayed captured or armed.
    rig.clear();
    rig.pointer(PointerPhase::Down, TAP);
    rig.pointer(PointerPhase::Up, TAP);
    assert_eq!(rig.pod.taps.get(), 1, "the next tap completes too");
    assert!(rig.top.phases().is_empty(), "the pushed page sees nothing");
}

#[test]
fn a_kept_float_under_a_transparent_push_completes_a_tap_with_a_move() {
    let mut rig = rig_with(true, true);
    rig.push_transparent_probe();
    rig.clear();

    let moved = TAP + kurbo::Vec2::new(3.0, 2.0);
    rig.pointer(PointerPhase::Down, TAP);
    rig.pointer(PointerPhase::Move, moved);
    rig.pointer(PointerPhase::Up, moved);

    assert_eq!(rig.pod.taps.get(), 1, "still one tap");
    assert_eq!(
        rig.pod.phases(),
        [PointerPhase::Down, PointerPhase::Move, PointerPhase::Up],
        "each event reaches the float once"
    );
    let down = rig.pod.positions(PointerPhase::Down)[0];
    assert_eq!(
        rig.pod.positions(PointerPhase::Move),
        [down + kurbo::Vec2::new(3.0, 2.0)],
        "the move arrives in the float's own coordinates"
    );
    assert!(rig.top.phases().is_empty(), "the pushed page sees nothing");
    assert!(rig.root_page.phases().is_empty());
    assert!(!rig.root.is_pointer_captured());
}

#[test]
fn a_kept_float_tap_does_not_reach_the_covered_pages_main_tree() {
    // The covered page's own content is a press-and-release target under the
    // float's rect and beside it.
    let mut rig = rig_with(true, true);
    rig.push_transparent_probe();
    rig.clear();

    rig.pointer(PointerPhase::Down, TAP);
    rig.pointer(PointerPhase::Move, TAP + kurbo::Vec2::new(1.0, 0.0));
    rig.pointer(PointerPhase::Up, TAP);
    assert_eq!(rig.pod.taps.get(), 1);

    rig.pointer(PointerPhase::Down, BESIDE);
    rig.pointer(PointerPhase::Move, BESIDE + kurbo::Vec2::new(1.0, 0.0));
    rig.pointer(PointerPhase::Up, BESIDE);
    assert_eq!(
        rig.top.phases(),
        [PointerPhase::Down, PointerPhase::Move, PointerPhase::Up],
        "a tap beside the float lands on the pushed page"
    );

    assert!(
        rig.root_page.phases().is_empty(),
        "the covered page's main tree sees neither tap"
    );
    assert_eq!(rig.root_page.taps.get(), 0);
    assert_eq!(rig.pod.taps.get(), 1, "the float saw only its own tap");
    assert!(!rig.root.is_pointer_captured());
}

#[test]
fn a_float_on_the_top_page_sees_each_event_of_a_tap_once() {
    let mut rig = rig_with(true, true);
    rig.clear();

    let moved = TAP + kurbo::Vec2::new(2.0, 1.0);
    rig.pointer(PointerPhase::Down, TAP);
    rig.pointer(PointerPhase::Move, moved);
    rig.pointer(PointerPhase::Up, moved);

    assert_eq!(
        rig.pod.phases(),
        [PointerPhase::Down, PointerPhase::Move, PointerPhase::Up],
        "Down, Move and Up each reach the float exactly once"
    );
    let down = rig.pod.positions(PointerPhase::Down)[0];
    assert_eq!(
        rig.pod.positions(PointerPhase::Up),
        [down + kurbo::Vec2::new(2.0, 1.0)]
    );
    assert_eq!(rig.pod.taps.get(), 1);
    assert!(
        rig.root_page.phases().is_empty(),
        "the page under it sees nothing"
    );
    assert!(!rig.root.is_pointer_captured());
}

#[test]
fn a_cancel_ends_a_kept_floats_gesture_under_a_transparent_push() {
    let mut rig = rig_with(true, true);
    rig.push_transparent_probe();
    rig.clear();

    rig.pointer(PointerPhase::Down, TAP);
    rig.pointer(PointerPhase::Cancel, TAP);
    assert_eq!(rig.pod.phases(), [PointerPhase::Down, PointerPhase::Cancel]);
    assert_eq!(rig.pod.taps.get(), 0, "a cancelled press is no tap");
    assert!(
        !rig.root.is_pointer_captured(),
        "the cancel ends the capture"
    );
    assert!(rig.top.phases().is_empty());
    assert!(rig.root_page.phases().is_empty());

    // Nothing stayed armed: an `Up` with no press before it is no tap, and a
    // fresh press completes.
    rig.pointer(PointerPhase::Up, TAP);
    assert_eq!(rig.pod.taps.get(), 0);
    rig.clear();
    rig.pointer(PointerPhase::Down, TAP);
    rig.pointer(PointerPhase::Up, TAP);
    assert_eq!(rig.pod.taps.get(), 1);
}

#[test]
fn a_route_pushed_mid_gesture_cancels_a_kept_floats_press() {
    let mut rig = rig_with(true, true);
    rig.push_transparent_probe();
    rig.clear();

    rig.pointer(PointerPhase::Down, TAP);
    // A second route covers both pages while the float's press is held.
    rig.push_transparent_probe();
    assert_eq!(
        rig.pod.phases(),
        [PointerPhase::Down, PointerPhase::Cancel],
        "the stack mutation unwinds the float's press"
    );
    rig.pointer(PointerPhase::Up, TAP);
    assert_eq!(rig.pod.taps.get(), 0, "the unwound press does not fire");
    assert!(
        !rig.root.is_pointer_captured(),
        "the release ends the capture"
    );
    assert!(rig.root_page.phases().is_empty());

    rig.clear();
    rig.pointer(PointerPhase::Down, TAP);
    rig.pointer(PointerPhase::Up, TAP);
    assert_eq!(rig.pod.taps.get(), 1, "the float still takes taps");
}

#[test]
fn a_route_popped_mid_gesture_cancels_a_kept_floats_press() {
    let mut rig = rig_with(true, true);
    rig.push_transparent_probe();
    rig.clear();

    rig.pointer(PointerPhase::Down, TAP);
    rig.controller.pop();
    rig.frame();
    assert_eq!(
        rig.pod.phases(),
        [PointerPhase::Down, PointerPhase::Cancel],
        "the stack mutation unwinds the float's press"
    );
    rig.pointer(PointerPhase::Up, TAP);
    assert_eq!(rig.pod.taps.get(), 0, "the unwound press does not fire");
    assert!(
        !rig.root.is_pointer_captured(),
        "the release ends the capture"
    );

    // The owner's page is the top again: the float takes taps there.
    rig.clear();
    rig.pointer(PointerPhase::Down, TAP);
    rig.pointer(PointerPhase::Up, TAP);
    assert_eq!(rig.pod.taps.get(), 1);
    assert!(rig.root_page.phases().is_empty());
}

#[test]
fn a_kept_float_torn_down_mid_gesture_leaves_nothing_captured() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let open = Rc::new(Cell::new(true));
    let pod = counts();
    let page = counts();
    let top = counts();
    let mut app = {
        let controller = controller.clone();
        let open = Rc::clone(&open);
        let pod = Rc::clone(&pod);
        let page = Rc::clone(&page);
        move |_: &mut ()| {
            let open = Rc::clone(&open);
            let pod = Rc::clone(&pod);
            let page = Rc::clone(&page);
            overlay_host(&controller, move || {
                overlay_portal(Probe {
                    tap: true,
                    ..fill(&page)
                })
                .overlay(open.get().then(|| Probe {
                    counts: Rc::clone(&pod),
                    fixed: Some(Size::new(80.0, 30.0)),
                    tap: true,
                    label: None,
                }))
                .placement(
                    OverlayPlacement::on(OverlaySide::Top)
                        .offset(0.0)
                        .align(OverlayAlign::Start),
                )
                .keep_when_covered(true)
            })
        }
    };
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    frame(&mut root, &mut app);
    let pushed = Rc::clone(&top);
    controller.push_transparent(move || fill(&pushed));
    frame(&mut root, &mut app);

    pointer(&mut root, PointerPhase::Down, TAP);
    assert_eq!(pod.phases(), [PointerPhase::Down]);
    // The owner drops its surface while the press is held.
    open.set(false);
    frame(&mut root, &mut app);
    pointer(&mut root, PointerPhase::Up, TAP);
    assert!(!root.is_pointer_captured(), "the release ends the capture");
    assert_eq!(pod.taps.get(), 0, "the torn-down surface fires nothing");
    // With the surface gone, the release ends the capture path at the owner,
    // which hands it to its child as it would on the top page; the child never
    // saw the press, so nothing there fires.
    assert_eq!(page.taps.get(), 0, "the covered page fires nothing");
    assert!(top.phases().is_empty(), "the pushed page sees nothing");

    // The next gesture lands where it would with no float.
    pointer(&mut root, PointerPhase::Down, TAP);
    pointer(&mut root, PointerPhase::Up, TAP);
    assert_eq!(
        top.downs.get(),
        1,
        "a press at the old rect reaches the pushed page"
    );
    assert_eq!(page.taps.get(), 0);
    assert!(!root.is_pointer_captured());
}

/// The known limit: reach follows the page chain, so a float whose owner is not
/// under the navigator that pushed is not covered by that push.
#[test]
fn a_float_beside_the_navigator_that_pushed_stays_known_limit() {
    let pushing: NavigatorController<()> = NavigatorController::new();
    let owning: NavigatorController<()> = NavigatorController::new();
    let pod = counts();
    let page = counts();
    let side = counts();
    let top = counts();
    let mut app = {
        let pushing = pushing.clone();
        let owning = owning.clone();
        let pod = Rc::clone(&pod);
        let page = Rc::clone(&page);
        let side = Rc::clone(&side);
        move |_: &mut ()| {
            let pod = Rc::clone(&pod);
            let page = Rc::clone(&page);
            let side = Rc::clone(&side);
            row()
                .flex(
                    1,
                    navigator(&owning, move || floated_page(&page, &pod, false)),
                )
                .flex(1, navigator(&pushing, move || fill(&side)))
        }
    };
    let mut root: RenderRoot<(), _> = RenderRoot::new();
    frame(&mut root, &mut app);
    assert!(pod_paints(&mut root, &pod));
    assert_eq!(tap_float(&mut root, &pod, &page), (1, 0));

    let pushed = Rc::clone(&top);
    pushing.push(move || fill(&pushed));
    frame(&mut root, &mut app);
    assert!(pod_paints(&mut root, &pod), "the float stays registered");
    assert_eq!(tap_float(&mut root, &pod, &page), (1, 0));
}

// --- A gated float waits for the pop transition to end -----------------------

/// A 100 ms linear slide: long enough to span several 16 ms frames.
fn sliding() -> TransitionSpec {
    TransitionSpec::new(
        PageTransition::IosPush,
        Timing::Duration(Duration::from_millis(100), Curve::Linear),
    )
}

fn ms(at: u64) -> FrameTime {
    FrameTime::from_nanos(at * 1_000_000)
}

impl Rig {
    /// One frame at `at` ms: rebuild, lay out, paint. Reports whether the
    /// float painted in this frame.
    fn frame_at(&mut self, at: u64) -> bool {
        self.root.rebuild(&mut self.app, &mut ());
        self.root.layout(WINDOW);
        self.pod.paints.set(0);
        self.root.paint(&mut DiscardScene, ms(at));
        self.pod.paints.get() > 0
    }

    /// Whether the navigator's transition is live.
    fn in_transition(&self) -> bool {
        self.controller.transition().active
    }

    /// Run frames from `at` until no transition is live, returning the time
    /// of the next frame.
    fn settle(&mut self, mut at: u64) -> u64 {
        for _ in 0..200 {
            self.frame_at(at);
            at += 16;
            if !self.in_transition() {
                return at;
            }
        }
        panic!("the transition never settled");
    }

    /// Pop at `at` and drive frames to the end of the transition, asserting
    /// on every frame while it is live that the float neither paints nor
    /// takes a press, and on the first frame after it that it does both.
    /// Returns how many frames the transition was live for.
    fn pop_and_watch_the_float(&mut self, mut at: u64) -> u32 {
        self.controller.pop();
        let mut live = 0;
        for _ in 0..200 {
            let painted = self.frame_at(at);
            at += 16;
            if !self.in_transition() {
                assert!(painted, "the float paints on the first frame after the pop");
                assert_eq!(self.tap(), (1, 0), "and a press at its rect reaches it");
                return live;
            }
            live += 1;
            assert!(
                !painted,
                "frame {live} of the pop: the float stays unpainted"
            );
            assert_eq!(
                self.tap(),
                (0, 0),
                "frame {live} of the pop: a press at the float's rect does not reach it"
            );
        }
        panic!("the pop never settled");
    }
}

#[test]
fn a_gated_float_stays_hidden_until_the_pop_transition_ends() {
    let mut rig = rig(false);
    assert_float_shows(&mut rig);

    let top = Rc::clone(&rig.top);
    rig.controller.push_with_options(
        move || fill(&top),
        PushOptions::transparent().transition(sliding()),
    );
    let at = rig.settle(0);
    assert_float_hidden(&mut rig);

    let live = rig.pop_and_watch_the_float(at);
    assert!(live >= 3, "the pop ran over several frames ({live})");
}

#[test]
fn a_gated_float_stays_hidden_until_the_pop_of_an_opaque_route_ends() {
    let mut rig = rig(false);
    assert_float_shows(&mut rig);

    let top = Rc::clone(&rig.top);
    rig.controller.push_with(move || fill(&top), sliding());
    let at = rig.settle(0);
    assert_float_hidden(&mut rig);

    let live = rig.pop_and_watch_the_float(at);
    assert!(live >= 3, "the pop ran over several frames ({live})");
}

/// The accessibility tree a shell last published, as far as the float goes.
#[derive(Default)]
struct Published {
    /// The semantics generation of the last publication.
    seen: u64,
    /// Whether the last publication carried the float's node.
    float: bool,
}

impl Published {
    /// Publish if the generation moved since the last publication.
    fn publish<V: View<()>>(&mut self, root: &RenderRoot<(), V>) {
        if let Some(update) = root.semantics_if_changed(self.seen) {
            self.seen = root.semantics_generation();
            self.float = float_node(&update);
        }
    }
}

impl Rig {
    /// [`frame_at`](Self::frame_at), publishing the way a shell does: after
    /// layout when the semantics generation moved, and again after the paint
    /// when the paint moved it.
    fn published_frame_at(&mut self, at: u64, published: &mut Published) -> bool {
        self.root.rebuild(&mut self.app, &mut ());
        self.root.layout(WINDOW);
        published.publish(&self.root);
        let before = self.root.semantics_generation();
        self.pod.paints.set(0);
        self.root.paint(&mut DiscardScene, ms(at));
        if self.root.semantics_generation() != before {
            published.publish(&self.root);
        }
        self.pod.paints.get() > 0
    }
}

/// The float returns on the first paint after the pop transition ends, with no
/// rebuild of its portal. That paint flips the slot to shown and requests a
/// repaint, and the frame after it publishes the float's node: the paint
/// honouring the request is what moves the semantics generation.
#[test]
fn a_gated_float_is_published_again_within_a_frame_of_returning() {
    let mut rig = rig(false);
    let mut published = Published::default();
    let mut at = 0;
    for _ in 0..2 {
        rig.published_frame_at(at, &mut published);
        at += 16;
    }
    assert!(published.float, "the float is published at rest");

    let top = Rc::clone(&rig.top);
    rig.controller.push_with_options(
        move || fill(&top),
        PushOptions::transparent().transition(sliding()),
    );
    for _ in 0..200 {
        rig.published_frame_at(at, &mut published);
        at += 16;
        if !rig.in_transition() {
            break;
        }
    }
    for _ in 0..2 {
        rig.published_frame_at(at, &mut published);
        at += 16;
    }
    assert!(!published.float, "covered, the float's node is withdrawn");

    rig.controller.pop();
    let mut live = 0;
    for _ in 0..200 {
        let painted = rig.published_frame_at(at, &mut published);
        at += 16;
        if painted {
            assert!(!rig.in_transition(), "the float waits for the pop to end");
            rig.published_frame_at(at, &mut published);
            assert!(
                published.float,
                "the frame after the float paints again publishes its node"
            );
            assert!(live >= 3, "the pop ran over several frames ({live})");
            return;
        }
        live += 1;
        assert!(
            !published.float,
            "frame {live} of the pop: the unpainted float is not published"
        );
    }
    panic!("the float never painted again");
}

#[test]
fn a_kept_float_paints_on_every_frame_of_an_animated_push_and_pop() {
    let mut rig = rig(true);
    assert_float_shows(&mut rig);

    let top = Rc::clone(&rig.top);
    rig.controller.push_with_options(
        move || fill(&top),
        PushOptions::transparent().transition(sliding()),
    );
    let mut at = 0;
    let mut frames = 0;
    loop {
        assert!(rig.frame_at(at), "the kept float paints through the push");
        frames += 1;
        at += 16;
        if !rig.in_transition() {
            break;
        }
        assert!(frames < 200, "the push never settled");
    }

    rig.controller.pop();
    frames = 0;
    loop {
        assert!(rig.frame_at(at), "the kept float paints through the pop");
        frames += 1;
        at += 16;
        if !rig.in_transition() {
            break;
        }
        assert!(frames < 200, "the pop never settled");
    }
    assert!(frames > 3, "the pop ran over several frames ({frames})");
    assert_eq!(rig.tap(), (1, 0), "and takes a press at rest");
}

// --- A gated float inside a retained boundary --------------------------------
//
// The rigs above paint with no resident pages, so a boundary records its body
// on every paint and never composites a page. These rigs stand in for the
// renderer: after every paint they report each page the scene recorded as
// resident, so a boundary whose body is clean and published nothing on its
// last paint composites the page on the next one instead of painting it.

/// What one paint put in the scene: the retained pages it bracketed (recorded)
/// and the ones it composited (replayed), by key.
#[derive(Default)]
struct Pages {
    recorded: Vec<(u64, Size)>,
    replayed: Vec<u64>,
}

impl PaintScene for Pages {
    fn fill_rect(&mut self, _origin: Point, _size: Size, _color: peniko::Color) {}
    fn draw_text(&mut self, _origin: Point, _text: &str) {}
    fn push_retained(&mut self, key: u64, _origin: Point, size: Size, _alpha: f32, _scale: f64) {
        self.recorded.push((key, size));
    }
    fn pop_retained(&mut self) {}
    fn draw_retained(&mut self, key: u64, _origin: Point, _size: Size, _alpha: f32, _scale: f64) {
        self.replayed.push(key);
    }
}

/// The renderer's half: every page a scene recorded is resident from then on,
/// at its size and scale 1, and the ledger it publishes says the scene of the
/// last paint was committed.
#[derive(Default)]
struct Renderer {
    resident: Vec<(u64, (u32, u32))>,
    committed: u64,
}

impl Renderer {
    fn ledger(&self) -> RetainedLedger {
        RetainedLedger::from_entries(
            self.committed,
            self.resident
                .iter()
                .map(|&(key, extent)| (key, extent, 1.0)),
        )
    }

    /// Whether `key` is resident at `size`.
    fn holds(&self, key: u64, size: Size) -> bool {
        self.ledger().is_resident(
            frust_core::RetainedKey(key),
            (size.width as u32, size.height as u32),
            1.0,
        )
    }

    /// Paint one frame of `root` at `at` with the current ledger, then commit
    /// the scene.
    fn paint<V: View<()>>(&mut self, root: &mut RenderRoot<(), V>, at: FrameTime) -> Pages {
        root.set_retained_ledger(&self.ledger());
        let mut pages = Pages::default();
        self.committed = root.paint(&mut pages, at).paint_serial;
        for &(key, size) in &pages.recorded {
            let extent = (size.width.round() as u32, size.height.round() as u32);
            self.resident.retain(|&(held, _)| held != key);
            self.resident.push((key, extent));
        }
        pages
    }
}

/// One paint's observations.
struct Seen {
    pages: Pages,
    /// Whether the floated pod painted (the root holds an entry for it).
    float: bool,
    /// Whether the boundary's body painted (it was not replayed).
    body: bool,
}

impl Seen {
    fn recorded(&self, key: u64) -> bool {
        self.pages.recorded.iter().any(|&(k, _)| k == key)
    }
    fn replayed(&self, key: u64) -> bool {
        self.pages.replayed.contains(&key)
    }
}

/// A root whose painting goes through a [`Renderer`], with the probes of the
/// boundary's body and of its float.
struct Retained<V: View<()>> {
    root: RenderRoot<(), V>,
    app: Box<dyn FnMut(&mut ()) -> V>,
    renderer: Renderer,
    pod: Shared,
    page: Shared,
    top: Shared,
    at: u64,
}

impl<V: View<()>> Retained<V> {
    fn new(app: impl FnMut(&mut ()) -> V + 'static, pod: Shared, page: Shared) -> Self {
        Self {
            root: RenderRoot::new(),
            app: Box::new(app),
            renderer: Renderer::default(),
            pod,
            page,
            top: counts(),
            at: 0,
        }
    }

    /// One frame, 16 ms after the last: rebuild, lay out, paint.
    fn frame(&mut self) -> Seen {
        self.root.rebuild(&mut self.app, &mut ());
        self.root.layout(WINDOW);
        self.pod.paints.set(0);
        self.page.paints.set(0);
        let pages = self.renderer.paint(&mut self.root, ms(self.at));
        self.at += 16;
        Seen {
            pages,
            float: self.pod.paints.get() > 0,
            body: self.page.paints.get() > 0,
        }
    }

    /// The first frame: the boundary records its body, the one page it does.
    fn boundary_key(&mut self) -> u64 {
        let seen = self.frame();
        assert_eq!(
            seen.pages.recorded.len(),
            1,
            "the first frame records the boundary's page and nothing else"
        );
        let (key, size) = seen.pages.recorded[0];
        assert_eq!(size, WINDOW, "the boundary fills the window");
        key
    }

    fn tap(&mut self) -> (u32, u32) {
        tap_float(&mut self.root, &self.pod, &self.page)
    }
}

impl Retained<NavigatorView<()>> {
    /// Run frames until `controller` has no live transition.
    fn settle(&mut self, controller: &NavigatorController<()>) {
        for _ in 0..200 {
            self.frame();
            if !controller.transition().active {
                return;
            }
        }
        panic!("the transition never settled");
    }
}

/// A root navigator whose root page is `repaint_boundary(floated page)`, with
/// the float gated on the page (`keep_when_covered(false)`). `open` decides
/// whether the portal mounts its float at all.
fn retained_nav(open: bool) -> (NavigatorController<()>, Retained<NavigatorView<()>>) {
    let controller: NavigatorController<()> = NavigatorController::new();
    let pod = counts();
    let page = counts();
    let app = {
        let controller = controller.clone();
        let pod = Rc::clone(&pod);
        let page = Rc::clone(&page);
        move |_: &mut ()| {
            let pod = Rc::clone(&pod);
            let page = Rc::clone(&page);
            overlay_host(&controller, move || {
                let portal = floated_page(&page, &pod, false);
                repaint_boundary(if open {
                    portal
                } else {
                    portal.overlay(None::<Probe>)
                })
            })
        }
    };
    (controller, Retained::new(app, pod, page))
}

/// The rig itself replays: around a portal with no float mounted (a closed
/// slot publishes nothing), a clean boundary composites its resident page and
/// its body stops painting. This is what the gated-float tests below rely on
/// to know the boundary is on the retained path.
#[test]
fn a_retained_boundary_around_a_closed_portal_replays_its_page() {
    let (_controller, mut rig) = retained_nav(false);
    let key = rig.boundary_key();
    // A repaint request re-records every retained page, and it is
    // process-wide: a float another test shows on another thread asks for one.
    // So only a frame no request reached is judged.
    for _ in 0..50 {
        let generation = frust_core::repaint_generation();
        let quiet = !rig.root.repaint_pending();
        let seen = rig.frame();
        if quiet && frust_core::repaint_generation() == generation {
            assert!(
                seen.replayed(key) && !seen.body,
                "a clean, non-publishing body is replayed"
            );
            return;
        }
    }
    panic!("no frame ran without a repaint request");
}

/// Push `push` over the root page of a [`retained_nav`] whose float shows, sit
/// covered at rest for a few frames, pop, settle: the float shows again.
fn a_gated_float_returns_after_the_pop(push: impl FnOnce(&NavigatorController<()>, Shared)) {
    let (controller, mut rig) = retained_nav(true);
    let key = rig.boundary_key();
    for _ in 0..3 {
        let seen = rig.frame();
        assert!(seen.float, "the float shows at rest");
        assert!(
            seen.recorded(key) && seen.body,
            "a body registering a float is recorded, never replayed"
        );
    }
    assert_eq!(rig.tap(), (1, 0), "a tap at its rect reaches the float");

    push(&controller, Rc::clone(&rig.top));
    rig.settle(&controller);
    // Covered: the boundary's page is resident and its body clean, so only
    // the body's own paint-time publication keeps it from being replayed.
    let covered: Vec<Seen> = (0..4).map(|_| rig.frame()).collect();
    assert!(
        rig.renderer.holds(key, WINDOW),
        "the boundary's page is resident"
    );

    controller.pop();
    rig.settle(&controller);
    let mut shown = 0;
    for _ in 0..3 {
        shown += u32::from(rig.frame().float);
    }
    assert_eq!(shown, 3, "the float paints on every frame after the pop");
    assert_eq!(
        rig.tap(),
        (1, 0),
        "a tap at its rect reaches the float, with no other input first"
    );

    for (n, seen) in covered.iter().enumerate() {
        assert!(!seen.float, "covered frame {n}: the float is withheld");
        assert!(
            !seen.replayed(key),
            "covered frame {n}: a body whose open slot is withheld is never replayed"
        );
    }
}

#[test]
fn a_gated_float_inside_a_retained_boundary_returns_after_the_pop() {
    a_gated_float_returns_after_the_pop(|controller, top| {
        controller.push_transparent(move || fill(&top));
    });
}

#[test]
fn a_gated_float_inside_a_retained_boundary_returns_after_an_opaque_pop() {
    // Animated, so the covered page is painted (withheld) while the route
    // slides in, before the cull at rest takes it out of the paint.
    a_gated_float_returns_after_the_pop(|controller, top| {
        controller.push_with(move || fill(&top), sliding());
    });
}

#[test]
fn a_portal_hidden_by_visible_when_inside_a_retained_boundary_shows_after_a_rebuild() {
    let shown = Rc::new(Cell::new(false));
    let pod = counts();
    let page = counts();
    let app = {
        let shown = Rc::clone(&shown);
        let pod = Rc::clone(&pod);
        let page = Rc::clone(&page);
        move |_: &mut ()| {
            let shown = Rc::clone(&shown);
            repaint_boundary(floated_page(&page, &pod, false).visible_when(move || shown.get()))
        }
    };
    let mut rig = Retained::new(app, pod, page);
    let key = rig.boundary_key();
    let hidden: Vec<Seen> = (0..4).map(|_| rig.frame()).collect();
    assert!(
        rig.renderer.holds(key, WINDOW),
        "the boundary's page is resident"
    );

    // The value flips and the owner is rebuilt; nothing requests a repaint.
    shown.set(true);
    let mut painted = 0;
    for _ in 0..3 {
        painted += u32::from(rig.frame().float);
    }
    assert_eq!(painted, 3, "the float paints on every frame after the flip");
    assert_eq!(rig.tap(), (1, 0), "a tap at its rect reaches the float");

    for (n, seen) in hidden.iter().enumerate() {
        assert!(!seen.float, "hidden frame {n}: the float is withheld");
        assert!(
            seen.recorded(key) && seen.body,
            "hidden frame {n}: the body is recorded, never replayed"
        );
    }
}

/// A float of `input` over its page's main-tree button probe: both probes are
/// press-and-release targets publishing a button node, and the float lies
/// wholly over the page's button.
fn float_over_a_button(
    input: OverlayInput,
) -> (
    RenderRoot<(), frust_widgets::OverlayPortalView<()>>,
    Shared,
    Shared,
) {
    let (pod, page) = (counts(), counts());
    let mut app = {
        let (pod, page) = (Rc::clone(&pod), Rc::clone(&page));
        move |_: &mut ()| floated_page_with(&page, &pod, false, true).input(input)
    };
    let mut root = RenderRoot::new();
    frame(&mut root, &mut app);
    (root, pod, page)
}

/// A float the pointer passes through offers its node to a screen reader to
/// read, never to press: a `Click` or `Focus` aimed at it reaches neither the
/// float nor the main-tree button under it.
#[test]
fn an_action_on_a_transparent_float_presses_nothing_beneath_it() {
    for action in [Action::Click, Action::Focus] {
        let (mut root, pod, page) = float_over_a_button(OverlayInput::Transparent);
        let update = root.semantics();
        let (_, float_id, float) = labelled(&update, FLOAT).expect("the transparent float is read");
        let (_, _, button) = labelled(&update, PAGE).expect("the page's button is read");
        let float_rect = float.bounds().expect("the float has bounds");
        let button_rect = button.bounds().expect("the button has bounds");
        assert!(
            button_rect.x0 <= float_rect.x0
                && button_rect.y0 <= float_rect.y0
                && float_rect.x1 <= button_rect.x1
                && float_rect.y1 <= button_rect.y1,
            "the float lies over the button"
        );

        let outcome = root.perform_accessibility_action(&mut (), float_id, action);
        assert!(!outcome.handled, "{action:?}: nothing took it");
        assert!(
            page.phases().is_empty(),
            "{action:?}: the button beneath was not pressed: {:?}",
            page.phases()
        );
        assert_eq!(page.taps.get(), 0);
        assert!(pod.phases().is_empty(), "{action:?}: nor was the float");
        assert!(!root.is_pointer_captured());
    }
}

/// An interactive float's own control still takes an accessibility `Click`
/// through the tap at its centre, and the button beneath sees nothing.
#[test]
fn a_click_on_an_interactive_float_still_taps_it() {
    let (mut root, pod, page) = float_over_a_button(OverlayInput::Interactive);
    let (_, float_id, _) = labelled(&root.semantics(), FLOAT).expect("the float is read");
    let outcome = root.perform_accessibility_action(&mut (), float_id, Action::Click);
    assert!(outcome.handled, "{outcome:?}");
    assert_eq!(pod.taps.get(), 1, "the float's own control was tapped");
    assert!(page.phases().is_empty(), "the button beneath saw nothing");
}
