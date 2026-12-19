//! `EventOutcome::scroll_consumed`: what a `RenderRoot::event` pass reports
//! about the scroll its surfaces applied.
//!
//! Every fixture is a real `ScrollView`, `ListView` or horizontal
//! `CustomScrollView` under a `RenderRoot`, each frame a full rebuild, layout
//! and paint. A surface's position is read from what it publishes to its
//! controller (`offset + overscroll`, the stored position past-edge
//! displacement included), so each pass's report is checked against the
//! position change that pass actually caused.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, Component, EventCtx, EventOutcome,
    EventResult, FrameTime, HostedSurface, HostedSurfaceId, InputEvent, LayoutCtx,
    OverlayEventKind, PaintCtx, PaintScene, PointerButton, PointerEvent, PointerPhase, RenderRoot,
    ScrollAxis, ScrollDelta, View, Widget, any, component,
};
use frust_widgets::{
    Bouncing, Clamping, CustomScrollView, GestureDetector, ScrollController, ScrollInfo,
    ScrollSubscription, SizedBox, custom_scroll_view, list_view, scroll_view,
};
use kurbo::{Point, Size, Vec2};

const WINDOW: Size = Size::new(200.0, 400.0);
const ROW: f64 = 50.0;
/// Rows in every vertical surface: 2000 px of content in a 400 px window.
const ROWS: usize = 40;
const PRESS: Point = Point::new(100.0, 200.0);
const TRAVEL: f64 = 120.0;
/// Where a "scrolled" surface sits: well inside both edges.
const MIDDLE: f64 = 600.0;

#[derive(Default)]
struct Log {
    taps: u32,
}

/// A block of a fixed size that paints nothing and is hit by any press inside it.
#[derive(Clone, Copy)]
struct Block(Size);

struct BlockWidget(Size);

impl View<Log> for Block {
    type Element = BlockWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> BlockWidget {
        BlockWidget(self.0)
    }

    fn rebuild(&self, _: &Self, element: &mut BlockWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
        if element.0 != self.0 {
            element.0 = self.0;
            return ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        ChangeFlags::NONE
    }
}

impl Widget for BlockWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(self.0)
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
}

fn row() -> Block {
    Block(Size::new(WINDOW.width, ROW))
}

struct NullScene;

impl PaintScene for NullScene {
    fn fill_rect(&mut self, _origin: Point, _size: Size, _color: peniko::Color) {}
    fn draw_text(&mut self, _origin: Point, _text: &str) {}
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Surface {
    Scroll,
    List,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Feel {
    Bouncing,
    Clamping,
}

const SURFACES: [Surface; 2] = [Surface::Scroll, Surface::List];
const FEELS: [Feel; 2] = [Feel::Bouncing, Feel::Clamping];

/// A vertical surface over [`ROWS`] rows of content.
fn vertical(surface: Surface, feel: Feel, yields: bool, c: &ScrollController) -> AnyView<Log> {
    macro_rules! finish {
        ($view:expr) => {{
            let view = $view.controller(c.clone());
            let view = match feel {
                Feel::Bouncing => view.physics(Bouncing::new()),
                Feel::Clamping => view.physics(Clamping::new()),
            };
            if yields {
                any(view.yield_drag_at_edge())
            } else {
                any(view)
            }
        }};
    }
    match surface {
        Surface::Scroll => {
            finish!(scroll_view(Block(Size::new(
                WINDOW.width,
                ROWS as f64 * ROW
            ))))
        }
        Surface::List => finish!(list_view(ROWS, ROW, |_| row())),
    }
}

/// A horizontal surface over 2000 px of content.
fn horizontal(c: &ScrollController) -> CustomScrollView<Log> {
    custom_scroll_view(Block(Size::new(2000.0, WINDOW.height)))
        .axis(ScrollAxis::Horizontal)
        .physics(Clamping::new())
        .controller(c.clone())
}

/// One surface's latest published position.
struct Tracked {
    controller: ScrollController,
    last: Rc<Cell<Option<ScrollInfo>>>,
    published: Rc<Cell<u32>>,
    _subscription: ScrollSubscription,
}

impl Tracked {
    fn new() -> Self {
        let controller = ScrollController::new();
        let last = Rc::new(Cell::new(None));
        let published = Rc::new(Cell::new(0));
        let subscription = {
            let (last, published) = (Rc::clone(&last), Rc::clone(&published));
            controller.on_change(move |info| {
                last.set(Some(info));
                published.set(published.get() + 1);
            })
        };
        Self {
            controller,
            last,
            published,
            _subscription: subscription,
        }
    }

    /// The stored position, past-edge displacement included.
    fn pixels(&self) -> f64 {
        match self.last.get() {
            Some(info) => info.offset + info.overscroll,
            None => self.controller.offset(),
        }
    }

    fn overscroll(&self) -> f64 {
        self.last.get().map_or(0.0, |info| info.overscroll)
    }
}

type Build = Rc<dyn Fn() -> AnyView<Log>>;

struct Harness {
    build: Build,
    root: RenderRoot<Log, AnyView<Log>>,
    log: Log,
    clock_ms: f64,
}

impl Harness {
    fn new(build: impl Fn() -> AnyView<Log> + 'static) -> Self {
        let mut harness = Self {
            build: Rc::new(build),
            root: RenderRoot::new(),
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

    fn send(&mut self, event: InputEvent) -> EventOutcome {
        self.root.event(&mut self.log, &event)
    }

    fn pointer(&mut self, phase: PointerPhase, at: Point) -> EventOutcome {
        self.send(InputEvent::Pointer(PointerEvent {
            phase,
            position: at,
            button: PointerButton::Primary,
        }))
    }

    /// Put `surface` at `offset` and let everything settle.
    fn scroll_to(&mut self, surface: &Tracked, offset: f64) {
        surface.controller.jump_to(offset);
        for _ in 0..3 {
            self.frame();
            self.send(InputEvent::Housekeeping);
        }
        assert!(
            (surface.pixels() - offset).abs() < 1e-6,
            "placed at {offset}"
        );
    }

    /// A steady drag of `(dx, dy)` finger px from [`PRESS`] in 10 px steps, a frame between
    /// each. Returns every pass's outcome, `Down` first and `Up` last, beside the change in
    /// each `watched` surface's position across that pass.
    fn drag(&mut self, dx: f64, dy: f64, watched: &[&Tracked]) -> Vec<(EventOutcome, Vec<f64>)> {
        let steps = (dx.abs().max(dy.abs()) / 10.0).round() as usize;
        let mut passes = Vec::new();
        for step in 0..=steps + 1 {
            let f = step.min(steps) as f64 / steps as f64;
            let at = Point::new(PRESS.x + dx * f, PRESS.y + dy * f);
            let phase = match step {
                0 => PointerPhase::Down,
                s if s > steps => PointerPhase::Up,
                _ => PointerPhase::Move,
            };
            let before: Vec<f64> = watched.iter().map(|s| s.pixels()).collect();
            let outcome = self.pointer(phase, at);
            let moved = watched
                .iter()
                .zip(before)
                .map(|(s, before)| s.pixels() - before)
                .collect();
            passes.push((outcome, moved));
            if phase != PointerPhase::Up {
                self.frame();
            }
        }
        passes
    }
}

fn assert_close(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "{what}: expected {expected}, got {actual}"
    );
}

/// One vertical surface: every pass reports exactly the change in its position, on `y`.
fn vertical_drag(h: &mut Harness, s: &Tracked, dy: f64, what: &str) -> f64 {
    let passes = h.drag(0.0, dy, &[s]);
    let mut total = 0.0;
    for (n, (outcome, moved)) in passes.iter().enumerate() {
        assert_eq!(outcome.scroll_consumed.x, 0.0, "{what}: pass {n} x");
        assert_close(
            outcome.scroll_consumed.y,
            moved[0],
            &format!("{what}: pass {n}"),
        );
        total += outcome.scroll_consumed.y;
    }
    total
}

fn single(surface: Surface, feel: Feel, yields: bool) -> (Harness, Rc<Tracked>) {
    let tracked = Rc::new(Tracked::new());
    let controller = tracked.controller.clone();
    let h = Harness::new(move || vertical(surface, feel, yields, &controller));
    (h, tracked)
}

#[test]
fn a_drag_in_the_middle_reports_the_offset_it_applied_with_its_sign() {
    for surface in SURFACES {
        for feel in FEELS {
            for dy in [-TRAVEL, TRAVEL] {
                let what = format!("{surface:?} {feel:?} finger {dy}");
                let (mut h, s) = single(surface, feel, false);
                h.scroll_to(&s, MIDDLE);
                let total = vertical_drag(&mut h, &s, dy, &what);
                assert!(total != 0.0, "{what}: the surface moved");
                // The offset moves opposite the finger: up scrolls toward the end.
                assert_eq!(total.signum(), -dy.signum(), "{what}: sign");
                assert_close(total, s.pixels() - MIDDLE, &what);
            }
        }
    }
}

#[test]
fn a_pull_past_the_top_reports_only_the_displacement_the_surface_holds() {
    for surface in SURFACES {
        let what = format!("{surface:?} clamping");
        let (mut h, s) = single(surface, Feel::Clamping, false);
        let total = vertical_drag(&mut h, &s, TRAVEL, &what);
        assert_eq!(total, 0.0, "{what}: the boundary rejected all of it");

        let what = format!("{surface:?} bouncing");
        let (mut h, s) = single(surface, Feel::Bouncing, false);
        let total = vertical_drag(&mut h, &s, TRAVEL, &what);
        assert!(total < 0.0, "{what}: displaced past the top ({total})");
        assert!(total > -TRAVEL, "{what}: less than the finger travelled");
    }
}

#[test]
fn a_bouncing_pull_reports_the_displacement_held_at_the_last_move() {
    for surface in SURFACES {
        for at_end in [false, true] {
            let what = format!("{surface:?} at end {at_end}");
            let (mut h, s) = single(surface, Feel::Bouncing, false);
            if at_end {
                let end = s.controller.max_offset();
                h.scroll_to(&s, end);
            }
            // The `Up` starts the settle; stop at the last `Move` to read the hold.
            let travel = if at_end { -TRAVEL } else { TRAVEL };
            let steps = (TRAVEL / 10.0) as usize;
            h.pointer(PointerPhase::Down, PRESS);
            h.frame();
            let mut total = 0.0;
            for step in 1..=steps {
                let at = Point::new(PRESS.x, PRESS.y + travel * step as f64 / steps as f64);
                total += h.pointer(PointerPhase::Move, at).scroll_consumed.y;
                h.frame();
            }
            assert!(s.overscroll() != 0.0, "{what}: held past the edge");
            assert_close(total, s.overscroll(), &what);
        }
    }
}

#[test]
fn a_pull_past_the_end_reports_only_the_displacement_the_surface_holds() {
    for surface in SURFACES {
        for feel in FEELS {
            let what = format!("{surface:?} {feel:?}");
            let (mut h, s) = single(surface, feel, false);
            let end = s.controller.max_offset();
            h.scroll_to(&s, end);
            let total = vertical_drag(&mut h, &s, -TRAVEL, &what);
            match feel {
                Feel::Clamping => assert_eq!(total, 0.0, "{what}: pinned"),
                Feel::Bouncing => assert!(total > 0.0, "{what}: displaced past the end"),
            }
        }
    }
}

#[test]
fn a_surface_yielding_at_its_top_reports_nothing_and_takes_nothing() {
    for surface in SURFACES {
        let what = format!("{surface:?}");
        let (mut h, s) = single(surface, Feel::Bouncing, true);
        let published = s.published.get();
        let total = vertical_drag(&mut h, &s, TRAVEL, &what);
        assert_eq!(total, 0.0, "{what}: zero");
        assert_eq!(
            s.published.get(),
            published,
            "{what}: the surface never moved"
        );
    }
}

#[test]
fn a_horizontal_surface_reports_on_x_only() {
    let s = Rc::new(Tracked::new());
    let controller = s.controller.clone();
    let mut h = Harness::new(move || any(horizontal(&controller)));
    h.scroll_to(&s, MIDDLE);
    let passes = h.drag(-TRAVEL, 0.0, &[&s]);
    let mut total = 0.0;
    for (n, (outcome, moved)) in passes.iter().enumerate() {
        assert_eq!(outcome.scroll_consumed.y, 0.0, "pass {n} y");
        assert_close(outcome.scroll_consumed.x, moved[0], &format!("pass {n}"));
        total += outcome.scroll_consumed.x;
    }
    assert!(
        total > 0.0,
        "a finger moving left scrolls toward the end ({total})"
    );
}

#[test]
fn nested_surfaces_report_the_sum_of_what_each_applied_in_the_pass() {
    let outer = Rc::new(Tracked::new());
    let inner = Rc::new(Tracked::new());
    let (oc, ic) = (outer.controller.clone(), inner.controller.clone());
    let build = move || {
        let strip = SizedBox(None, Some(WINDOW.height)).child(horizontal(&ic));
        any(
            scroll_view(SizedBox(None, Some(ROWS as f64 * ROW)).child(strip))
                .physics(Clamping::new())
                .controller(oc.clone()),
        )
    };
    let mut h = Harness::new(build);
    h.scroll_to(&inner, MIDDLE);
    let mut totals = Vec2::ZERO;
    for (dx, dy) in [(-TRAVEL, 0.0), (0.0, -TRAVEL), (-TRAVEL, -TRAVEL)] {
        for (n, (outcome, moved)) in h.drag(dx, dy, &[&inner, &outer]).iter().enumerate() {
            let what = format!("drag ({dx}, {dy}) pass {n}");
            assert_close(
                outcome.scroll_consumed.x,
                moved[0],
                &format!("{what}: inner"),
            );
            assert_close(
                outcome.scroll_consumed.y,
                moved[1],
                &format!("{what}: outer"),
            );
            totals += outcome.scroll_consumed;
        }
        for _ in 0..120 {
            h.frame();
            h.send(InputEvent::Housekeeping);
        }
    }
    assert!(
        totals.x > 0.0 && totals.y > 0.0,
        "both surfaces moved ({totals:?})"
    );
}

#[test]
fn a_wheel_reports_the_step_it_applied() {
    for surface in SURFACES {
        let what = format!("{surface:?}");
        let (mut h, s) = single(surface, Feel::Clamping, false);
        h.scroll_to(&s, MIDDLE);
        let notch = |dy| InputEvent::Scroll {
            position: PRESS,
            delta: ScrollDelta::Pixels(0.0, dy),
        };
        let outcome = h.send(notch(30.0));
        assert_eq!(outcome.scroll_consumed, Vec2::new(0.0, 30.0), "{what}");
        assert_close(s.pixels(), MIDDLE + 30.0, &what);
        h.scroll_to(&s, 0.0);
        assert_eq!(
            h.send(notch(-30.0)).scroll_consumed,
            Vec2::ZERO,
            "{what}: pinned"
        );
    }
}

/// A component whose build is one vertical list.
struct Listed(ScrollController);

impl Component for Listed {
    type State = Log;

    fn init(&self) -> Log {
        Log::default()
    }

    fn build(&self, _state: &mut Log) -> impl View<Log> {
        vertical(Surface::List, Feel::Clamping, false, &self.0)
    }
}

#[test]
fn a_surface_inside_a_component_reports_through_its_boundary() {
    let s = Rc::new(Tracked::new());
    let controller = s.controller.clone();
    let mut h = Harness::new(move || any(component(Listed(controller.clone()))));
    h.scroll_to(&s, MIDDLE);
    let total = vertical_drag(&mut h, &s, -TRAVEL, "component");
    assert!(total > 0.0, "the list inside the component moved");
    assert_close(total, s.pixels() - MIDDLE, "component");
}

#[test]
fn a_tap_reports_nothing() {
    for surface in SURFACES {
        let (mut h, s) = single(surface, Feel::Bouncing, false);
        h.scroll_to(&s, MIDDLE);
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            let outcome = h.pointer(phase, PRESS);
            assert_eq!(outcome.scroll_consumed, Vec2::ZERO, "{surface:?} {phase:?}");
        }
    }
}

#[test]
fn a_tree_with_no_scroll_surface_reports_nothing() {
    let mut h = Harness::new(|| {
        any(GestureDetector::<Log, _>(Block(WINDOW)).on_tap(|log: &mut Log| log.taps += 1))
    });
    for (outcome, _) in h.drag(0.0, TRAVEL, &[]) {
        assert_eq!(outcome.scroll_consumed, Vec2::ZERO);
    }
    h.pointer(PointerPhase::Down, PRESS);
    let up = h.pointer(PointerPhase::Up, PRESS);
    assert!(up.handled && h.log.taps == 1, "the detector took the tap");
    assert_eq!(up.scroll_consumed, Vec2::ZERO);
}

/// A root holding a `ListView` inside a [`HostedSurface`], forwarding every event to it.
struct HostedRoot(ChildPod);

impl Widget for HostedRoot {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.0.layout_child(ctx, &bc.loosen());
        bc.max()
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.0.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        self.0.event_child(ctx, event)
    }
}

struct Hosted {
    id: HostedSurfaceId,
    controller: ScrollController,
}

impl View<Log> for Hosted {
    type Element = HostedRoot;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> HostedRoot {
        let list = list_view(ROWS, ROW, |_| row())
            .physics(Clamping::new())
            .controller(self.controller.clone())
            .build(ctx);
        HostedRoot(ChildPod::new(Box::new(HostedSurface::new(
            self.id,
            Box::new(list),
        ))))
    }

    fn rebuild(&self, _: &Self, _: &mut HostedRoot, _: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

#[test]
fn a_hosted_surfaces_input_reports_the_scroll_its_list_applied() {
    let id = HostedSurfaceId::next();
    let s = Rc::new(Tracked::new());
    let controller = s.controller.clone();
    let mut root: RenderRoot<Log, Hosted> = RenderRoot::new();
    let mut log = Log::default();
    let frames = RefCell::new(0.0f64);
    let frame = |root: &mut RenderRoot<Log, Hosted>, log: &mut Log| {
        let controller = controller.clone();
        root.rebuild(
            &mut move |_: &mut Log| Hosted {
                id,
                controller: controller.clone(),
            },
            log,
        );
        root.layout(WINDOW);
        let now = *frames.borrow();
        root.paint(&mut NullScene, FrameTime::from_nanos((now * 1e6) as u64));
        *frames.borrow_mut() += 16.0;
    };
    frame(&mut root, &mut log);
    assert!(root.report_hosted_surface(id, Some(WINDOW), true));
    frame(&mut root, &mut log);
    frame(&mut root, &mut log);

    // Built the way the shell's `hosted_pointer_event` builds it.
    let hosted = |phase, y| {
        id.event(OverlayEventKind::Pointer(PointerEvent {
            phase,
            position: Point::new(PRESS.x, y),
            button: PointerButton::Primary,
        }))
    };
    let mut total = 0.0;
    root.event(&mut log, &hosted(PointerPhase::Down, PRESS.y));
    frame(&mut root, &mut log);
    for step in 1..=12 {
        let before = s.pixels();
        let y = PRESS.y - 10.0 * step as f64;
        let outcome = root.event(&mut log, &hosted(PointerPhase::Move, y));
        assert_close(
            outcome.scroll_consumed.y,
            s.pixels() - before,
            &format!("move {step}"),
        );
        total += outcome.scroll_consumed.y;
        frame(&mut root, &mut log);
    }
    let up = root.event(&mut log, &hosted(PointerPhase::Up, PRESS.y - TRAVEL));
    assert_eq!(up.scroll_consumed, Vec2::ZERO);
    assert!(
        total > 0.0,
        "the hosted list scrolled toward its end ({total})"
    );
}
