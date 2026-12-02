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
//! press, and on the first frame after the transition ends it does both.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, Curve, DiscardScene, EventCtx, EventResult, FrameTime,
    InputEvent, LayoutCtx, PaintCtx, PaintScene, PointerButton, PointerEvent, PointerPhase,
    RenderRoot, View, Widget,
};
use frust_widgets::{
    NavigatorController, NavigatorView, OverlayAlign, OverlayPlacement, OverlaySide,
    PageTransition, PushOptions, Timing, TransitionSpec, indexed_stack, navigator, overlay_host,
    overlay_portal, row,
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
/// captures the pointer on `Down` and counts a tap at the `Up` that follows.
struct Probe {
    counts: Shared,
    fixed: Option<Size>,
    tap: bool,
}

struct ProbeWidget {
    counts: Shared,
    fixed: Option<Size>,
    tap: bool,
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
}

fn fill(counts: &Shared) -> Probe {
    Probe {
        counts: Rc::clone(counts),
        fixed: None,
        tap: false,
    }
}

/// A page whose content is a window-filling probe with a float anchored to it.
/// The float is a small probe of its own.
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
    overlay_portal(Probe { tap, ..fill(page) })
        .overlay(Some(Probe {
            counts: Rc::clone(pod),
            fixed: Some(Size::new(80.0, 30.0)),
            tap,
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
    /// Push a transparent window-filling route that counts what reaches it.
    fn push_transparent_probe(&mut self) {
        let top = Rc::clone(&self.top);
        self.controller.push_transparent(move || fill(&top));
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
