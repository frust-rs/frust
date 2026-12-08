//! `edge_pan`: recognition from its zone, pass-through of everything it does
//! not claim, and arbitration with the navigator's pop swipe and with other
//! edge pans, in both nestings.
//!
//! Every frame is a full rebuild → layout → paint on a `RenderRoot`, so the
//! pan's velocity samples are stamped by a real input clock. Every view is
//! built through the public `frust_widgets` API.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, FrameTime, InputEvent,
    LayoutCtx, PaintCtx, PaintScene, PointerButton, PointerEvent, PointerPhase, RenderRoot, View,
    Widget, any,
};
use frust_widgets::{
    Clamping, EdgePanEdge, EdgePanEnd, EdgePanUpdate, EdgePanView, GestureDetector,
    NavigatorController, ScrollController, edge_pan, navigator, scroll_view,
};
use kurbo::{Point, Size};

const WINDOW: Size = Size::new(300.0, 400.0);
/// The row every horizontal drag runs along.
const MID_Y: f64 = 200.0;

/// What the app saw, each entry tagged with the pan that reported it.
#[derive(Default)]
struct Log {
    starts: Vec<&'static str>,
    updates: Vec<(&'static str, EdgePanUpdate)>,
    ends: Vec<(&'static str, EdgePanEnd)>,
    cancels: Vec<&'static str>,
    taps: u32,
}

impl Log {
    fn progress(&self) -> Vec<f32> {
        self.updates.iter().map(|(_, u)| u.progress).collect()
    }

    fn is_silent(&self) -> bool {
        self.starts.is_empty()
            && self.updates.is_empty()
            && self.ends.is_empty()
            && self.cancels.is_empty()
    }
}

/// A leaf that fills its constraints and ignores every event.
struct Fill;

struct FillWidget;

impl<S: 'static> View<S> for Fill {
    type Element = FillWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> FillWidget {
        FillWidget
    }

    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut FillWidget,
        _: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl Widget for FillWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.max()
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
}

/// A block of fixed height, for scroll content.
struct Block(f64);

struct BlockWidget(f64);

impl<S: 'static> View<S> for Block {
    type Element = BlockWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> BlockWidget {
        BlockWidget(self.0)
    }

    fn rebuild(
        &self,
        _prev: &Self,
        element: &mut BlockWidget,
        _: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.0 = self.0;
        ChangeFlags::NONE
    }
}

impl Widget for BlockWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(bc.max().width, self.0))
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
}

/// A leaf that captures the pointer on `Down` and records every pointer phase
/// it hears. Its `Cancel` arm touches no application state.
struct Grab(Rc<RefCell<Vec<PointerPhase>>>);

struct GrabWidget(Rc<RefCell<Vec<PointerPhase>>>);

impl<S: 'static> View<S> for Grab {
    type Element = GrabWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> GrabWidget {
        GrabWidget(self.0.clone())
    }

    fn rebuild(&self, _prev: &Self, element: &mut GrabWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
        element.0 = self.0.clone();
        ChangeFlags::NONE
    }
}

impl Widget for GrabWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.max()
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        self.0.borrow_mut().push(p.phase);
        if p.phase == PointerPhase::Down {
            ctx.capture_pointer();
        }
        EventResult::Handled
    }
}

struct NullScene;

impl PaintScene for NullScene {
    fn fill_rect(&mut self, _origin: Point, _size: Size, _color: peniko::Color) {}
    fn draw_text(&mut self, _origin: Point, _text: &str) {}
}

/// An edge pan with every callback wired, each entry tagged `tag`.
fn pan<V: View<Log>>(tag: &'static str, child: V) -> EdgePanView<Log, V> {
    edge_pan(child)
        .on_start(move |log: &mut Log| log.starts.push(tag))
        .on_update(move |log: &mut Log, u| log.updates.push((tag, u)))
        .on_end(move |log: &mut Log, e| log.ends.push((tag, e)))
        .on_cancel(move |log: &mut Log| log.cancels.push(tag))
}

struct Harness {
    root: RenderRoot<Log, AnyView<Log>>,
    build: Rc<dyn Fn() -> AnyView<Log>>,
    log: Log,
    clock_ms: f64,
}

impl Harness {
    fn new(build: impl Fn() -> AnyView<Log> + 'static) -> Self {
        let mut harness = Self {
            root: RenderRoot::new(),
            build: Rc::new(build),
            log: Log::default(),
            clock_ms: 0.0,
        };
        harness.frame();
        harness.frame();
        harness
    }

    fn frame(&mut self) {
        let build = Rc::clone(&self.build);
        let mut logic = move |_: &mut Log| build();
        self.root.rebuild(&mut logic, &mut self.log);
        self.root.layout(WINDOW);
        self.root.paint(
            &mut NullScene,
            FrameTime::from_nanos((self.clock_ms * 1_000_000.0) as u64),
        );
        self.clock_ms += 16.0;
    }

    fn pointer(&mut self, phase: PointerPhase, x: f64, y: f64) {
        self.root.event(
            &mut self.log,
            &InputEvent::Pointer(PointerEvent {
                phase,
                position: Point::new(x, y),
                button: PointerButton::Primary,
            }),
        );
    }

    /// Press at `from` and move to `to` in ten steps, a frame between each,
    /// leaving the finger down.
    fn press_and_move(&mut self, from: (f64, f64), to: (f64, f64)) {
        self.pointer(PointerPhase::Down, from.0, from.1);
        self.frame();
        for step in 1..=10 {
            let t = f64::from(step) / 10.0;
            self.pointer(
                PointerPhase::Move,
                from.0 + (to.0 - from.0) * t,
                from.1 + (to.1 - from.1) * t,
            );
            self.frame();
        }
    }

    /// [`press_and_move`](Self::press_and_move), then release at `to`.
    fn drag(&mut self, from: (f64, f64), to: (f64, f64)) {
        self.press_and_move(from, to);
        self.pointer(PointerPhase::Up, to.0, to.1);
        self.frame();
    }
}

fn assert_close(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() < 1e-4,
        "{what}: expected {expected}, got {actual}"
    );
}

/// The checks every completed pan from the zone shares: one start, strictly
/// increasing progress ending at `progress`, deltas summing to `travel`, and
/// one end at that progress with a velocity into the widget.
fn assert_completed_pan(log: &Log, tag: &str, progress: f32, travel: f32) {
    assert_eq!(log.starts, [tag], "one start");
    let seen = log.progress();
    assert!(seen.len() > 1, "several updates: {seen:?}");
    assert!(
        seen.windows(2).all(|w| w[1] > w[0]),
        "progress increases monotonically: {seen:?}"
    );
    assert_close(*seen.last().unwrap(), progress, "final update progress");
    let summed: f32 = log.updates.iter().map(|(_, u)| u.delta).sum();
    assert_close(summed, travel, "the deltas sum to the travel");
    assert!(
        log.updates.iter().all(|(t, u)| *t == tag && u.delta > 0.0),
        "every delta points into the widget"
    );
    assert_eq!(log.ends.len(), 1, "one end");
    let (end_tag, end) = log.ends[0];
    assert_eq!(end_tag, tag);
    assert_close(end.progress, progress, "end progress");
    assert!(
        end.velocity > 0.0,
        "release velocity into the widget: {end:?}"
    );
    assert!(log.cancels.is_empty(), "no cancel");
}

#[test]
fn a_drag_from_the_zone_reports_start_progress_and_end() {
    let child = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&child);
    let mut h = Harness::new(move || any(pan("pan", Grab(Rc::clone(&seen)))));
    h.drag((5.0, MID_Y), (155.0, MID_Y));
    assert_completed_pan(&h.log, "pan", 0.5, 150.0);
    // The claim is past the slop, so the first in-slop move reached the
    // child; then it was cancelled and heard nothing more.
    assert_eq!(
        *child.borrow(),
        [PointerPhase::Down, PointerPhase::Move, PointerPhase::Cancel],
        "the child sees the press until the claim cancels it"
    );
}

#[test]
fn a_tap_in_the_zone_reaches_the_child() {
    let mut h = Harness::new(|| {
        any(pan(
            "pan",
            GestureDetector::<Log, _>(Fill).on_tap(|log: &mut Log| log.taps += 1),
        ))
    });
    h.pointer(PointerPhase::Down, 5.0, MID_Y);
    h.frame();
    h.pointer(PointerPhase::Up, 5.0, MID_Y);
    h.frame();
    assert_eq!(h.log.taps, 1, "the child's tap fired");
    assert!(h.log.is_silent(), "the pan never started");
}

#[test]
fn a_vertical_drag_from_the_zone_scrolls_the_child() {
    let controller = ScrollController::new();
    let c = controller.clone();
    let mut h = Harness::new(move || {
        any(pan(
            "pan",
            scroll_view(Block(2000.0))
                .controller(c.clone())
                .physics(Clamping::new()),
        ))
    });
    h.drag((5.0, 300.0), (5.0, 100.0));
    assert!(
        controller.offset() > 100.0,
        "the scroll view scrolled (offset {})",
        controller.offset()
    );
    assert!(h.log.is_silent(), "the pan never started");
}

#[test]
fn a_drag_starting_outside_the_zone_never_starts() {
    let mut h = Harness::new(|| any(pan("pan", Fill)));
    h.drag((40.0, MID_Y), (190.0, MID_Y));
    assert!(h.log.is_silent());
}

#[test]
fn a_disabled_pan_never_starts() {
    let mut h = Harness::new(|| any(pan("pan", Fill).enabled(false)));
    h.drag((5.0, MID_Y), (155.0, MID_Y));
    assert!(h.log.is_silent());
}

#[test]
fn an_outward_drag_from_the_zone_never_starts() {
    let mut h = Harness::new(|| any(pan("pan", Fill).edge(EdgePanEdge::Trailing).zone(100.0)));
    // A rightward drag from the trailing zone runs toward the edge.
    h.drag((210.0, MID_Y), (290.0, MID_Y));
    assert!(h.log.is_silent());
}

#[test]
fn trailing_top_and_bottom_edges_pan_into_the_widget() {
    let cases = [
        (
            EdgePanEdge::Trailing,
            (295.0, MID_Y),
            (145.0, MID_Y),
            0.5,
            150.0,
        ),
        (EdgePanEdge::Top, (150.0, 5.0), (150.0, 205.0), 0.5, 200.0),
        (
            EdgePanEdge::Bottom,
            (150.0, 395.0),
            (150.0, 95.0),
            0.75,
            300.0,
        ),
    ];
    for (edge, from, to, progress, travel) in cases {
        let mut h = Harness::new(move || any(pan("pan", Fill).edge(edge)));
        h.drag(from, to);
        assert_completed_pan(&h.log, "pan", progress, travel);
    }
}

#[test]
fn extent_sets_the_travel_that_reaches_full_progress() {
    let mut h = Harness::new(|| any(pan("pan", Fill).extent(100.0)));
    h.press_and_move((5.0, MID_Y), (55.0, MID_Y));
    assert_close(*h.log.progress().last().unwrap(), 0.5, "50 of 100 px");
    for x in [105.0, 205.0] {
        h.pointer(PointerPhase::Move, x, MID_Y);
        h.frame();
    }
    assert_close(*h.log.progress().last().unwrap(), 1.0, "clamped at 1");
}

#[test]
fn a_cancel_mid_pan_fires_on_cancel_once() {
    let mut h = Harness::new(|| any(pan("pan", Fill)));
    h.press_and_move((5.0, MID_Y), (105.0, MID_Y));
    assert_eq!(h.log.starts, ["pan"]);
    h.pointer(PointerPhase::Cancel, 105.0, MID_Y);
    // The `Cancel` arm reaches no state; the next rebuild pays the callback.
    h.frame();
    assert_eq!(h.log.cancels, ["pan"], "the cancel fired");
    for _ in 0..3 {
        h.frame();
    }
    h.pointer(PointerPhase::Up, 105.0, MID_Y);
    h.frame();
    assert_eq!(h.log.cancels, ["pan"], "the cancel fired once");
    assert!(h.log.ends.is_empty(), "a cancelled pan never ends");
}

#[test]
fn removing_the_edge_pan_mid_pan_fires_on_cancel_once() {
    let shown = Rc::new(Cell::new(true));
    let flag = Rc::clone(&shown);
    let mut h = Harness::new(move || {
        if flag.get() {
            any(pan("pan", Fill))
        } else {
            any(Fill)
        }
    });
    h.press_and_move((5.0, MID_Y), (105.0, MID_Y));
    assert_eq!(h.log.starts, ["pan"]);
    shown.set(false);
    h.frame();
    assert_eq!(h.log.cancels, ["pan"], "removal cancels the pan");
    h.pointer(PointerPhase::Up, 105.0, MID_Y);
    h.frame();
    assert_eq!(h.log.cancels, ["pan"], "once");
    assert!(h.log.ends.is_empty());
}

// --- Arbitration with the navigator's pop swipe. ---

/// A navigator over a plain root page, with the pop swipe on.
fn nav(controller: &NavigatorController<Log>) -> frust_widgets::NavigatorView<Log> {
    navigator(controller, || Fill).pop_swipe(true)
}

/// Whether `controller` is running an interactive (swipe-driven) pop.
fn swiping(controller: &NavigatorController<Log>) -> bool {
    let t = controller.transition();
    t.active && t.is_pop && t.interactive
}

#[test]
fn inside_a_two_page_navigator_the_pop_swipe_wins() {
    let controller = NavigatorController::new();
    let c = controller.clone();
    let mut h = Harness::new(move || any(nav(&c)));
    controller.push(|| pan("pan", Fill));
    h.frame();
    assert_eq!(controller.depth(), 2);
    h.press_and_move((5.0, MID_Y), (155.0, MID_Y));
    assert!(swiping(&controller), "the navigator drives a swipe pop");
    h.pointer(PointerPhase::Up, 155.0, MID_Y);
    for _ in 0..3 {
        h.frame();
    }
    assert!(h.log.is_silent(), "the pan never started");
}

#[test]
fn inside_a_one_page_navigator_the_edge_pan_wins() {
    let controller = NavigatorController::new();
    let c = controller.clone();
    let mut h = Harness::new(move || any(navigator(&c, || pan("pan", Fill)).pop_swipe(true)));
    h.drag((5.0, MID_Y), (155.0, MID_Y));
    assert_completed_pan(&h.log, "pan", 0.5, 150.0);
    assert!(!controller.transition().active, "no pop on a root page");
}

#[test]
fn wrapping_a_two_page_navigator_the_pop_swipe_wins() {
    let controller = NavigatorController::new();
    let c = controller.clone();
    let mut h = Harness::new(move || any(pan("pan", nav(&c))));
    controller.push(|| Fill);
    h.frame();
    h.press_and_move((5.0, MID_Y), (155.0, MID_Y));
    assert!(swiping(&controller), "the navigator drives a swipe pop");
    h.pointer(PointerPhase::Up, 155.0, MID_Y);
    for _ in 0..3 {
        h.frame();
    }
    assert!(h.log.is_silent(), "the pan got no callbacks");
}

#[test]
fn wrapping_a_one_page_navigator_the_edge_pan_wins() {
    let controller = NavigatorController::new();
    let c = controller.clone();
    let mut h = Harness::new(move || any(pan("pan", nav(&c))));
    h.drag((5.0, MID_Y), (155.0, MID_Y));
    assert_completed_pan(&h.log, "pan", 0.5, 150.0);
    assert!(!controller.transition().active);
}

#[test]
fn an_edge_pan_between_two_navigators_passes_the_inner_arm_outward() {
    let outer = NavigatorController::new();
    let inner = NavigatorController::new();
    let o = outer.clone();
    let mut h = Harness::new(move || any(nav(&o)));
    {
        let inner = inner.clone();
        outer.push(move || pan("pan", nav(&inner)));
    }
    h.frame();
    inner.push(|| Fill);
    h.frame();
    assert_eq!((outer.depth(), inner.depth()), (2, 2));
    h.press_and_move((5.0, MID_Y), (155.0, MID_Y));
    assert!(swiping(&inner), "the inner navigator pops");
    assert!(
        !outer.transition().active,
        "the outer navigator deferred to the inner one through the pan"
    );
    h.pointer(PointerPhase::Up, 155.0, MID_Y);
    h.frame();
    assert!(h.log.is_silent(), "the pan got no callbacks");
}

#[test]
fn a_trailing_edge_pan_ignores_the_navigator_claim() {
    let controller = NavigatorController::new();
    let c = controller.clone();
    let page = Rc::new(RefCell::new(Vec::new()));
    let mut h =
        Harness::new(move || any(pan("pan", nav(&c)).edge(EdgePanEdge::Trailing).zone(300.0)));
    {
        let page = Rc::clone(&page);
        controller.push(move || Grab(Rc::clone(&page)));
    }
    h.frame();
    // The press is in both the navigator's left-edge zone and the pan's
    // whole-width trailing zone; the navigator arms, the pan ignores that.
    h.drag((15.0, MID_Y), (-135.0, MID_Y));
    assert_completed_pan(&h.log, "pan", 0.5, 150.0);
    assert!(
        !controller.transition().active,
        "the navigator never popped"
    );
    assert_eq!(controller.depth(), 2);
    assert_eq!(
        page.borrow().last(),
        Some(&PointerPhase::Cancel),
        "the pan's claim cancelled the page"
    );
}

// --- Nested edge pans. ---

#[test]
fn nested_edge_pans_on_the_same_edge_let_the_inner_one_win() {
    let mut h = Harness::new(|| any(pan("outer", pan("inner", Fill))));
    h.drag((5.0, MID_Y), (155.0, MID_Y));
    assert_completed_pan(&h.log, "inner", 0.5, 150.0);
}

#[test]
fn the_inner_edge_pan_wins_across_a_navigator_in_between() {
    let controller = NavigatorController::new();
    let c = controller.clone();
    let mut h = Harness::new(move || {
        any(pan(
            "outer",
            navigator(&c, || pan("inner", Fill)).pop_swipe(true),
        ))
    });
    h.drag((5.0, MID_Y), (155.0, MID_Y));
    assert_completed_pan(&h.log, "inner", 0.5, 150.0);
}

#[test]
fn nested_edge_pans_on_different_edges_do_not_defer() {
    // A press in the top-left corner lands in both zones. A rightward drag is
    // the outer leading pan's, a downward one the inner top pan's.
    let build = || any(pan("outer", pan("inner", Fill).edge(EdgePanEdge::Top)));
    let mut h = Harness::new(build);
    h.drag((5.0, 5.0), (155.0, 5.0));
    assert_completed_pan(&h.log, "outer", 0.5, 150.0);

    let mut h = Harness::new(build);
    h.drag((5.0, 5.0), (5.0, 205.0));
    assert_completed_pan(&h.log, "inner", 0.5, 200.0);
}
