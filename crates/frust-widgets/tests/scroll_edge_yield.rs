//! A `GestureDetector` with vertical drag callbacks wrapped around a
//! same-axis `ScrollView` or `ListView` — the bottom-sheet-over-a-list shape.
//!
//! Every frame is a full rebuild → layout → paint on a `RenderRoot`, so the
//! detector's velocity samples are stamped by a real paint clock. The fixture
//! records what each party did with one drag: the detector's start/update/end
//! callbacks, and every `ScrollInfo` the scroll surface published while the
//! finger was down.

use std::cell::RefCell;
use std::rc::Rc;

use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, Curve, FrameTime, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, PointerButton, PointerEvent, PointerPhase, RenderRoot, View, Widget, any,
};
use frust_widgets::{
    AnimateTo, Bouncing, Clamping, DragEndDetails, DragStartBehavior, DragStartDetails,
    DragUpdateDetails, GestureDetector, GestureDetectorView, ListView, ScrollController,
    ScrollInfo, ScrollSubscription, ScrollView, SizedBox, column, list_view, scroll_view,
};
use kurbo::{Point, Size};

const WINDOW: Size = Size::new(200.0, 400.0);
const ROW: f64 = 50.0;
/// Rows in a list that scrolls: 2000 px of content in a 400 px window.
const LONG: usize = 40;
/// Rows in a list with nothing to scroll: 200 px in a 400 px window.
const SHORT: usize = 4;
/// Where every drag's `Down` lands.
const PRESS_Y: f64 = 200.0;
/// The finger travel of every drag.
const TRAVEL: f64 = 120.0;

/// The scroll surface under the detector.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Surface {
    Scroll,
    List,
}

/// The physics the surface is given — always named, never the platform default.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Feel {
    Bouncing,
    Clamping,
}

/// What the app saw.
#[derive(Default)]
struct Log {
    starts: Vec<DragStartDetails>,
    updates: Vec<DragUpdateDetails>,
    ends: Vec<DragEndDetails>,
    cancels: u32,
    row_taps: Vec<usize>,
    row_long_presses: Vec<usize>,
    refreshes: u32,
    h_starts: u32,
    h_updates: u32,
}

/// A row: a fixed-height block that paints nothing and is hit by any press
/// inside it.
struct Block {
    height: f64,
}

struct BlockWidget {
    height: f64,
}

impl View<Log> for Block {
    type Element = BlockWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> BlockWidget {
        BlockWidget {
            height: self.height,
        }
    }

    fn rebuild(
        &self,
        _prev: &Self,
        element: &mut BlockWidget,
        _: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        if element.height != self.height {
            element.height = self.height;
            return ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        ChangeFlags::NONE
    }
}

impl Widget for BlockWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(bc.max().width, self.height))
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
}

struct NullScene;

impl PaintScene for NullScene {
    fn fill_rect(&mut self, _origin: Point, _size: Size, _color: peniko::Color) {}
    fn draw_text(&mut self, _origin: Point, _text: &str) {}
}

/// A row that hears its own tap and long press.
fn row(index: usize, height: f64) -> GestureDetectorView<Log> {
    GestureDetector::<Log, _>(Block { height })
        .on_tap(move |log: &mut Log| log.row_taps.push(index))
        .on_long_press(move |log: &mut Log| log.row_long_presses.push(index))
}

/// One fixture: which surface, which physics, how many rows, and whether the
/// surface opts into yielding at its edge.
#[derive(Clone, Copy, Debug)]
struct Fixture {
    surface: Surface,
    feel: Feel,
    rows: usize,
    yields: bool,
    /// Whether the detector also has a horizontal drag wired.
    both: bool,
}

impl Fixture {
    fn new(surface: Surface, feel: Feel) -> Self {
        Self {
            surface,
            feel,
            rows: LONG,
            yields: false,
            both: false,
        }
    }

    fn both_axes(self) -> Self {
        Self { both: true, ..self }
    }

    fn yielding(self) -> Self {
        Self {
            yields: true,
            ..self
        }
    }

    fn short(self) -> Self {
        Self {
            rows: SHORT,
            ..self
        }
    }
}

fn scroll_surface(fixture: Fixture, controller: &ScrollController) -> ScrollView<Log> {
    let content = row(0, fixture.rows as f64 * ROW);
    let view = scroll_view(content)
        .controller(controller.clone())
        .on_refresh_release(|log: &mut Log| log.refreshes += 1);
    let view = match fixture.feel {
        Feel::Bouncing => view.physics(Bouncing::new()),
        Feel::Clamping => view.physics(Clamping::new()),
    };
    if fixture.yields {
        view.yield_drag_at_edge()
    } else {
        view
    }
}

fn list_surface(fixture: Fixture, controller: &ScrollController) -> ListView<Log> {
    let view = list_view(fixture.rows, ROW, |i| row(i, ROW))
        .controller(controller.clone())
        .on_refresh_release(|log: &mut Log| log.refreshes += 1);
    let view = match fixture.feel {
        Feel::Bouncing => view.physics(Bouncing::new()),
        Feel::Clamping => view.physics(Clamping::new()),
    };
    if fixture.yields {
        view.yield_drag_at_edge()
    } else {
        view
    }
}

/// The sheet: a detector with every vertical drag callback wired, reporting
/// its start at the `Down` so the updates sum to the whole travel.
fn sheet(fixture: Fixture, controller: &ScrollController) -> GestureDetectorView<Log> {
    let body: AnyView<Log> = match fixture.surface {
        Surface::Scroll => any(scroll_surface(fixture, controller)),
        Surface::List => any(list_surface(fixture, controller)),
    };
    let detector = GestureDetector::<Log, _>(body)
        .drag_start_behavior(DragStartBehavior::Down)
        .on_vertical_drag_start(|log: &mut Log, d| log.starts.push(d))
        .on_vertical_drag_update(|log: &mut Log, d| log.updates.push(d))
        .on_vertical_drag_end(|log: &mut Log, d| log.ends.push(d))
        .on_vertical_drag_cancel(|log: &mut Log| log.cancels += 1);
    if fixture.both {
        detector
            .on_horizontal_drag_start(|log: &mut Log, _| log.h_starts += 1)
            .on_horizontal_drag_update(|log: &mut Log, _| log.h_updates += 1)
    } else {
        detector
    }
}

struct Harness {
    fixture: Fixture,
    controller: ScrollController,
    published: Rc<RefCell<Vec<ScrollInfo>>>,
    _subscription: ScrollSubscription,
    root: RenderRoot<Log, GestureDetectorView<Log>>,
    log: Log,
    clock_ms: f64,
}

impl Harness {
    fn new(fixture: Fixture) -> Self {
        let controller = ScrollController::new();
        let published = Rc::new(RefCell::new(Vec::new()));
        let subscription = {
            let published = published.clone();
            controller.on_change(move |info| published.borrow_mut().push(info))
        };
        let mut harness = Self {
            fixture,
            controller,
            published,
            _subscription: subscription,
            root: RenderRoot::new(),
            log: Log::default(),
            clock_ms: 0.0,
        };
        harness.frame();
        harness.frame();
        harness.published.borrow_mut().clear();
        harness
    }

    fn frame(&mut self) {
        let fixture = self.fixture;
        let controller = self.controller.clone();
        let mut logic = move |_: &mut Log| sheet(fixture, &controller);
        self.root.rebuild(&mut logic, &mut self.log);
        self.root.layout(WINDOW);
        let mut sink = NullScene;
        self.root.paint(
            &mut sink,
            FrameTime::from_nanos((self.clock_ms * 1_000_000.0) as u64),
        );
        self.clock_ms += 16.0;
    }

    fn event(&mut self, event: InputEvent) {
        self.root.event(&mut self.log, &event);
    }

    fn pointer(&mut self, phase: PointerPhase, y: f64) {
        self.pointer_at(phase, 100.0, y);
    }

    fn pointer_at(&mut self, phase: PointerPhase, x: f64, y: f64) {
        self.event(InputEvent::Pointer(PointerEvent {
            phase,
            position: Point::new(x, y),
            button: PointerButton::Primary,
        }));
    }

    /// Put the surface at `offset` and let everything settle, then forget
    /// what the move published.
    fn scroll_to(&mut self, offset: f64) {
        self.controller.jump_to(offset);
        for _ in 0..3 {
            self.frame();
            self.event(InputEvent::Housekeeping);
        }
        assert!(
            (self.controller.offset() - offset).abs() < 1e-6,
            "the fixture reached {offset} (at {})",
            self.controller.offset()
        );
        self.published.borrow_mut().clear();
    }

    fn scroll_to_end(&mut self) {
        let end = self.controller.max_offset();
        assert!(end > 0.0, "the fixture has something to scroll");
        self.scroll_to(end);
    }

    /// A steady drag of `dy` finger px (positive = finger down) in 10 px
    /// steps, a frame between each, released at speed.
    fn drag(&mut self, dy: f64) {
        self.pointer(PointerPhase::Down, PRESS_Y);
        self.frame();
        let steps = (dy.abs() / 10.0).round() as usize;
        for step in 1..=steps {
            self.pointer(
                PointerPhase::Move,
                PRESS_Y + dy * step as f64 / steps as f64,
            );
            self.frame();
        }
        self.pointer(PointerPhase::Up, PRESS_Y + dy);
    }

    /// The surface's published positions while the finger was down.
    fn published(&self) -> Vec<ScrollInfo> {
        self.published.borrow().clone()
    }

    /// Whether the surface moved, or showed a pull, during the drag.
    fn surface_moved(&self) -> bool {
        !self.published().is_empty()
    }

    fn overscrolled(&self) -> bool {
        self.published().iter().any(|info| info.overscroll != 0.0)
    }

    fn detector_started(&self) -> bool {
        !self.log.starts.is_empty()
    }

    /// The sum of the detector's update deltas along the axis.
    fn detector_travel(&self) -> f64 {
        self.log
            .updates
            .iter()
            .map(|d| {
                d.primary_delta
                    .expect("a vertical drag reports its primary delta")
            })
            .sum()
    }
}

fn assert_close(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() < 1e-6,
        "{what}: expected {expected}, got {actual}"
    );
}

const SURFACES: [Surface; 2] = [Surface::Scroll, Surface::List];
const FEELS: [Feel; 2] = [Feel::Bouncing, Feel::Clamping];

/// Where the surface sits when the drag begins.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Start {
    Top,
    Middle,
    End,
}

/// What each party did with one drag.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Outcome {
    /// The detector's vertical drag started.
    detector: bool,
    /// The surface published a new position while the finger was down.
    surface: bool,
    /// One of those positions was displaced past an edge.
    overscroll: bool,
    /// The release fired the surface's pull-to-refresh.
    refresh: bool,
}

/// The shorthand the behaviour tables are written in.
const fn outcome(detector: bool, surface: bool, overscroll: bool, refresh: bool) -> Outcome {
    Outcome {
        detector,
        surface,
        overscroll,
        refresh,
    }
}

fn place(h: &mut Harness, start: Start) {
    match start {
        Start::Top => {}
        Start::Middle => h.scroll_to(MIDDLE),
        Start::End => h.scroll_to_end(),
    }
}

fn run(fixture: Fixture, start: Start, dy: f64) -> (Harness, Outcome) {
    let mut h = Harness::new(fixture);
    place(&mut h, start);
    h.drag(dy);
    let outcome = Outcome {
        detector: h.detector_started(),
        surface: h.surface_moved(),
        overscroll: h.overscrolled(),
        refresh: h.log.refreshes > 0,
    };
    (h, outcome)
}

/// Where a "scrolled" surface sits: well inside both edges.
const MIDDLE: f64 = 600.0;

// --- Step 1: today's behaviour, without the opt-in --------------------------

/// Without `.yield_drag_at_edge()` both parties act on every same-axis drag:
/// the detector's recogniser and the surface reach their slops on the same
/// `Move`, and the surface cancels only its own content. At an edge the
/// bouncing surface overscrolls; the clamping one takes the drag pinned —
/// nothing is published, but its edge pull fires pull-to-refresh at the top.
/// This is the behaviour an app that does not opt in keeps.
#[test]
fn without_the_flag_both_the_detector_and_the_surface_act() {
    // (start, finger dy, bouncing, clamping)
    let cases = [
        (
            Start::Top,
            TRAVEL,
            outcome(true, true, true, false),
            outcome(true, false, false, true),
        ),
        (
            Start::Middle,
            TRAVEL,
            outcome(true, true, false, false),
            outcome(true, true, false, false),
        ),
        (
            Start::Top,
            -TRAVEL,
            outcome(true, true, false, false),
            outcome(true, true, false, false),
        ),
        (
            Start::End,
            -TRAVEL,
            outcome(true, true, true, false),
            outcome(true, false, false, false),
        ),
    ];
    for surface in SURFACES {
        for (start, dy, bouncing, clamping) in cases {
            for (feel, expected) in [(Feel::Bouncing, bouncing), (Feel::Clamping, clamping)] {
                let what = format!("{surface:?} {feel:?} from {start:?}, finger {dy}");
                let (h, got) = run(Fixture::new(surface, feel), start, dy);
                assert_eq!(got, expected, "{what}");
                assert_close(h.detector_travel(), dy, &what);
                assert_eq!(h.log.ends.len(), 1, "{what}: the detector's drag ended");
                assert_eq!(h.log.cancels, 0, "{what}");
            }
        }
    }
}

/// Without the flag a scroll with nothing to scroll is left alone by both
/// physics' drag gates only when it clamps; a bouncing one still takes the
/// drag and overscrolls, beside the detector.
#[test]
fn without_the_flag_a_surface_with_nothing_to_scroll_still_acts_when_it_bounces() {
    for surface in SURFACES {
        for dy in [TRAVEL, -TRAVEL] {
            let (_, got) = run(
                Fixture::new(surface, Feel::Bouncing).short(),
                Start::Top,
                dy,
            );
            assert_eq!(got, outcome(true, true, true, false), "{surface:?} {dy}");
            let (_, got) = run(
                Fixture::new(surface, Feel::Clamping).short(),
                Start::Top,
                dy,
            );
            assert_eq!(got, outcome(true, false, false, false), "{surface:?} {dy}");
        }
    }
}

// --- The opt-in --------------------------------------------------------------

/// Every flagged fixture: both surfaces under both physics.
fn flagged() -> impl Iterator<Item = Fixture> {
    SURFACES.into_iter().flat_map(|surface| {
        FEELS
            .into_iter()
            .map(move |feel| Fixture::new(surface, feel).yielding())
    })
}

/// The detector took the whole drag of `dy` and the surface did nothing,
/// before or after the release.
fn assert_detector_took_it(mut h: Harness, dy: f64, what: &str) {
    assert_eq!(h.log.starts.len(), 1, "{what}: the detector's drag started");
    assert_eq!(
        h.log.starts[0].position,
        Point::new(100.0, PRESS_Y),
        "{what}: it starts at the Down"
    );
    assert_close(h.detector_travel(), dy, &format!("{what}: the full travel"));
    assert_eq!(h.log.ends.len(), 1, "{what}: the drag ended");
    assert_eq!(h.log.cancels, 0, "{what}: and was never cancelled");
    let velocity = h.log.ends[0]
        .primary_velocity
        .expect("a vertical drag reports its primary velocity");
    assert!(
        velocity * dy > 0.0,
        "{what}: the end reports the release velocity along the drag ({velocity})"
    );
    let before = h.controller.offset();
    for _ in 0..30 {
        h.frame();
        h.event(InputEvent::Housekeeping);
    }
    assert!(
        h.published().is_empty(),
        "{what}: the surface published nothing: {:?}",
        h.published()
    );
    assert_eq!(
        h.controller.offset(),
        before,
        "{what}: the offset is unchanged"
    );
    assert_eq!(h.log.refreshes, 0, "{what}: no pull-to-refresh");
}

/// The surface took the whole drag and the detector's drag never started.
fn assert_surface_took_it(h: &Harness, from: f64, dy: f64, what: &str) {
    assert!(
        h.log.starts.is_empty(),
        "{what}: the detector's drag never started"
    );
    assert!(h.log.updates.is_empty(), "{what}: no update");
    assert!(h.log.ends.is_empty(), "{what}: no end");
    assert_eq!(h.log.cancels, 0, "{what}: no cancel");
    let published = h.published();
    let last = published.last().expect("the surface scrolled");
    // The offset moves opposite the finger, by the travel past the slop.
    let moved = from - last.offset;
    assert!(
        moved * dy > 0.0 && moved.abs() > dy.abs() / 2.0,
        "{what}: the surface scrolled with the finger (moved {moved})"
    );
    assert!(
        published.iter().all(|info| info.overscroll == 0.0),
        "{what}: in range throughout"
    );
}

#[test]
fn at_the_top_a_downward_drag_is_the_detectors_and_the_surface_stays_put() {
    for fixture in flagged() {
        let what = format!("{fixture:?}");
        let (h, _) = run(fixture, Start::Top, TRAVEL);
        assert_detector_took_it(h, TRAVEL, &what);
    }
}

#[test]
fn scrolled_a_downward_drag_scrolls_and_the_detector_never_starts() {
    for fixture in flagged() {
        let (h, _) = run(fixture, Start::Middle, TRAVEL);
        assert_surface_took_it(&h, MIDDLE, TRAVEL, &format!("{fixture:?}"));
    }
}

#[test]
fn at_the_end_an_upward_drag_is_the_detectors_and_the_surface_stays_put() {
    for fixture in flagged() {
        let what = format!("{fixture:?}");
        let (h, _) = run(fixture, Start::End, -TRAVEL);
        assert_detector_took_it(h, -TRAVEL, &what);
    }
}

#[test]
fn an_upward_drag_mid_list_or_at_the_top_scrolls_and_the_detector_never_starts() {
    for fixture in flagged() {
        let (h, _) = run(fixture, Start::Middle, -TRAVEL);
        assert_surface_took_it(&h, MIDDLE, -TRAVEL, &format!("{fixture:?} mid-list"));
        let (h, _) = run(fixture, Start::Top, -TRAVEL);
        assert_surface_took_it(&h, 0.0, -TRAVEL, &format!("{fixture:?} at the top"));
    }
}

#[test]
fn at_the_end_a_downward_drag_scrolls_and_the_detector_never_starts() {
    for fixture in flagged() {
        let mut h = Harness::new(fixture);
        h.scroll_to_end();
        let end = h.controller.offset();
        h.drag(TRAVEL);
        assert_surface_took_it(&h, end, TRAVEL, &format!("{fixture:?}"));
    }
}

#[test]
fn with_nothing_to_scroll_the_detector_takes_the_drag_both_ways() {
    for fixture in flagged() {
        let fixture = fixture.short();
        for dy in [TRAVEL, -TRAVEL] {
            let what = format!("{fixture:?} finger {dy}");
            let (h, _) = run(fixture, Start::Top, dy);
            assert_detector_took_it(h, dy, &what);
        }
    }
}

/// A flagged surface with nothing to scroll takes neither direction even
/// while it is moving at the `Down` (a controller tween still running): its
/// claim is not registered, so the detector does not stand down, and the
/// surface must not take the drag as well.
#[test]
fn with_nothing_to_scroll_a_moving_surface_still_leaves_the_drag_to_the_detector() {
    for fixture in flagged() {
        let fixture = fixture.short();
        for dy in [TRAVEL, -TRAVEL] {
            let what = format!("{fixture:?} finger {dy}, tween running");
            let mut h = Harness::new(fixture);
            place(&mut h, Start::Top);
            h.controller.animate_to(
                0.0,
                AnimateTo {
                    duration_ms: 2000.0,
                    curve: Curve::Linear,
                },
            );
            h.frame();
            h.frame();
            assert!(
                h.controller.is_animating(),
                "{what}: the tween is running at the Down"
            );
            h.published.borrow_mut().clear();
            h.drag(dy);
            assert_detector_took_it(h, dy, &what);
        }
    }
}

/// The decision is taken once, at the slop: a drag the surface yielded stays
/// the detector's when the finger turns back, and one it took stays its own.
#[test]
fn the_decision_holds_for_the_whole_gesture() {
    for fixture in flagged() {
        let what = format!("{fixture:?}");
        // Down at the top, then back up past the start: still the detector's.
        let mut h = Harness::new(fixture);
        h.pointer(PointerPhase::Down, PRESS_Y);
        h.frame();
        for y in [PRESS_Y + 30.0, PRESS_Y + 60.0, PRESS_Y, PRESS_Y - 60.0] {
            h.pointer(PointerPhase::Move, y);
            h.frame();
        }
        h.pointer(PointerPhase::Up, PRESS_Y - 60.0);
        assert_eq!(h.log.starts.len(), 1, "{what}: the detector kept the drag");
        assert_close(h.detector_travel(), -60.0, &what);
        assert!(h.published().is_empty(), "{what}: the surface stayed out");

        // Up from the top, then down past the start: still the surface's.
        let mut h = Harness::new(fixture);
        h.pointer(PointerPhase::Down, PRESS_Y);
        h.frame();
        for y in [PRESS_Y - 30.0, PRESS_Y - 60.0, PRESS_Y, PRESS_Y + 60.0] {
            h.pointer(PointerPhase::Move, y);
            h.frame();
        }
        h.pointer(PointerPhase::Up, PRESS_Y + 60.0);
        assert!(
            h.log.starts.is_empty(),
            "{what}: the detector never started"
        );
        assert!(
            !h.published().is_empty(),
            "{what}: the surface kept the drag"
        );
    }
}

/// The row under the press for `start`: the list's row at the press, or the
/// scroll view's single content block.
fn pressed_row(fixture: Fixture, offset: f64) -> usize {
    match fixture.surface {
        Surface::Scroll => 0,
        Surface::List => ((offset + PRESS_Y) / ROW) as usize,
    }
}

#[test]
fn a_tap_and_a_long_press_on_a_row_still_reach_the_row() {
    for surface in SURFACES {
        for feel in FEELS {
            for yields in [false, true] {
                for start in [Start::Top, Start::Middle, Start::End] {
                    let fixture = Fixture {
                        yields,
                        ..Fixture::new(surface, feel)
                    };
                    let what = format!("{fixture:?} at {start:?}");

                    let mut h = Harness::new(fixture);
                    place(&mut h, start);
                    let row = pressed_row(fixture, h.controller.offset());
                    h.pointer(PointerPhase::Down, PRESS_Y);
                    h.frame();
                    h.pointer(PointerPhase::Up, PRESS_Y);
                    assert_eq!(h.log.row_taps, vec![row], "{what}: the tap");
                    assert!(h.log.row_long_presses.is_empty(), "{what}");

                    let mut h = Harness::new(fixture);
                    place(&mut h, start);
                    h.pointer(PointerPhase::Down, PRESS_Y);
                    for _ in 0..50 {
                        h.frame();
                    }
                    h.pointer(PointerPhase::Up, PRESS_Y);
                    assert_eq!(h.log.row_long_presses, vec![row], "{what}: the long press");
                    assert!(h.log.row_taps.is_empty(), "{what}: and no tap");
                    assert!(h.log.starts.is_empty(), "{what}: no drag");
                }
            }
        }
    }
}

// --- A detector between two scroll surfaces ----------------------------------

/// A page (an outer clamping `ScrollView`) whose first 300 px are a sheet: a
/// vertical-drag detector around an inner clamping list.
fn page(inner: &ScrollController, outer: &ScrollController, yields: bool) -> ScrollView<Log> {
    let list = list_view(LONG, ROW, |i| row(i, ROW))
        .physics(Clamping::new())
        .controller(inner.clone());
    let list = if yields {
        list.yield_drag_at_edge()
    } else {
        list
    };
    let sheet = GestureDetector::<Log, _>(list)
        .on_vertical_drag_start(|log: &mut Log, d| log.starts.push(d))
        .on_vertical_drag_update(|log: &mut Log, d| log.updates.push(d))
        .on_vertical_drag_end(|log: &mut Log, d| log.ends.push(d))
        .on_vertical_drag_cancel(|log: &mut Log| log.cancels += 1);
    let content = column()
        .child(SizedBox(None, Some(300.0)).child(sheet))
        .child(Block { height: 1000.0 });
    scroll_view(content)
        .physics(Clamping::new())
        .controller(outer.clone())
}

/// Run one finger-down drag of [`TRAVEL`] pressed inside the sheet, with the
/// inner list at `inner_at` and the page at `outer_at`; returns how far each
/// moved (offset after minus before) and the app log.
fn drag_in_page(yields: bool, inner_at: f64, outer_at: f64) -> (f64, f64, Log) {
    let inner = ScrollController::new();
    let outer = ScrollController::new();
    let mut root: RenderRoot<Log, ScrollView<Log>> = RenderRoot::new();
    let mut log = Log::default();
    let mut clock_ms = 0.0;
    let mut frame = |root: &mut RenderRoot<Log, ScrollView<Log>>, log: &mut Log| {
        let (inner, outer) = (inner.clone(), outer.clone());
        let mut logic = move |_: &mut Log| page(&inner, &outer, yields);
        root.rebuild(&mut logic, log);
        root.layout(WINDOW);
        root.paint(
            &mut NullScene,
            FrameTime::from_nanos((clock_ms * 1_000_000.0) as u64),
        );
        clock_ms += 16.0;
    };
    frame(&mut root, &mut log);
    inner.jump_to(inner_at);
    outer.jump_to(outer_at);
    for _ in 0..3 {
        frame(&mut root, &mut log);
        root.event(&mut log, &InputEvent::Housekeeping);
    }
    let (inner_before, outer_before) = (inner.offset(), outer.offset());
    assert_eq!((inner_before, outer_before), (inner_at, outer_at));
    let press = |phase, y: f64| {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: Point::new(100.0, y),
            button: PointerButton::Primary,
        })
    };
    // Pressed 50 px above the sheet's bottom edge, wherever the page has
    // scrolled it to.
    let y = 250.0 - outer_at;
    root.event(&mut log, &press(PointerPhase::Down, y));
    frame(&mut root, &mut log);
    for step in 1..=12 {
        root.event(&mut log, &press(PointerPhase::Move, y + 10.0 * step as f64));
        frame(&mut root, &mut log);
    }
    root.event(&mut log, &press(PointerPhase::Up, y + TRAVEL));
    (
        inner.offset() - inner_before,
        outer.offset() - outer_before,
        log,
    )
}

/// The detector reads the claim an enclosing surface's cell already carries,
/// so a page's arbitration with the list inside the sheet is the same with
/// the detector between them as without it.
#[test]
fn a_detector_between_two_surfaces_leaves_their_arbitration_alone() {
    // A scrolled inner list takes a finger-down drag; the page defers to it,
    // flag or no flag. With the flag the sheet stands down too.
    for yields in [false, true] {
        let (inner, outer, log) = drag_in_page(yields, MIDDLE, 0.0);
        assert!(
            inner < -50.0,
            "yields {yields}: the inner list scrolled ({inner})"
        );
        assert_eq!(outer, 0.0, "yields {yields}: the page deferred to it");
        assert_eq!(
            !log.starts.is_empty(),
            !yields,
            "yields {yields}: the sheet"
        );
    }
    // An inner list at its top with the page scrolled down: the clamping
    // list cannot take a finger-down drag, so the page takes it over — on
    // the crossing `Move`, before the sheet below it sees that move — flag or
    // no flag.
    for yields in [false, true] {
        let (inner, outer, log) = drag_in_page(yields, 0.0, 200.0);
        assert_eq!(inner, 0.0, "yields {yields}: the inner list stayed put");
        assert!(
            outer < -50.0,
            "yields {yields}: the page scrolled ({outer})"
        );
        assert!(
            log.starts.is_empty(),
            "yields {yields}: the sheet never started"
        );
        assert_eq!(log.cancels, 0, "yields {yields}");
    }
}

// --- One decision, taken at the Down ----------------------------------------

/// Flick the finger by `dy` in 20 px steps a frame apart and release at speed,
/// then run frames until the surface first reaches `edge_offset` — the fling
/// has arrived while its motion (a clamped fling's recoil, a bouncing spring)
/// is still live — and forget what the flick published.
fn fling_into(h: &mut Harness, dy: f64, edge_offset: f64) {
    h.pointer(PointerPhase::Down, PRESS_Y);
    h.frame();
    for step in 1..=8 {
        h.pointer(PointerPhase::Move, PRESS_Y + dy * step as f64 / 8.0);
        h.frame();
    }
    h.pointer(PointerPhase::Up, PRESS_Y + dy);
    for _ in 0..200 {
        if (h.controller.offset() - edge_offset).abs() < 1e-6 {
            break;
        }
        h.frame();
        h.event(InputEvent::Housekeeping);
    }
    assert_close(h.controller.offset(), edge_offset, "the fling arrived");
    h.published.borrow_mut().clear();
    h.log = Log::default();
}

/// A press during the recoil of a fling that reached an edge, dragged back
/// the way it came: the surface was moving at the `Down`, so it takes the
/// drag and the detector, which reads the same decision, never starts.
#[test]
fn a_press_during_the_recoil_of_a_fling_is_the_surfaces_alone() {
    for fixture in flagged() {
        // Flung down into the top (the finger moved down), then dragged down.
        let what = format!("{fixture:?} at the top");
        let mut h = Harness::new(fixture);
        h.scroll_to(100.0);
        fling_into(&mut h, 160.0, 0.0);
        h.drag(TRAVEL);
        assert!(
            h.log.starts.is_empty(),
            "{what}: the detector never started"
        );
        assert!(h.log.updates.is_empty(), "{what}: no update");
        assert!(
            h.surface_moved() || h.log.refreshes > 0,
            "{what}: the surface acted (a pinned clamp publishes nothing)"
        );

        // Flung up into the end (the finger moved up), then dragged up.
        let what = format!("{fixture:?} at the end");
        let mut h = Harness::new(fixture);
        let end = h.controller.max_offset();
        h.scroll_to(end - 100.0);
        fling_into(&mut h, -160.0, end);
        h.drag(-TRAVEL);
        assert!(
            h.log.starts.is_empty(),
            "{what}: the detector never started"
        );
        assert!(h.log.updates.is_empty(), "{what}: no update");
        // A clamped surface pinned at its end publishes nothing, so only the
        // bouncing one shows its takeover.
        assert!(
            fixture.feel == Feel::Clamping || h.surface_moved(),
            "{what}: the surface acted"
        );
    }
}

/// The offset moves between the `Down` and the slop `Move` (a controller
/// jump): the two decisions still agree, so exactly one party acts.
#[test]
fn an_offset_that_moves_between_the_down_and_the_slop_still_has_one_actor() {
    for fixture in flagged() {
        // Down at the top (a finger-down drag is the detector's), the page
        // jumps to the middle before the slop: still the detector's alone.
        let what = format!("{fixture:?} top, then mid");
        let mut h = Harness::new(fixture);
        h.pointer(PointerPhase::Down, PRESS_Y);
        h.frame();
        h.controller.jump_to(MIDDLE);
        for _ in 0..3 {
            h.frame();
            h.event(InputEvent::Housekeeping);
        }
        h.published.borrow_mut().clear();
        for step in 1..=12 {
            h.pointer(PointerPhase::Move, PRESS_Y + 10.0 * step as f64);
            h.frame();
        }
        h.pointer(PointerPhase::Up, PRESS_Y + TRAVEL);
        assert!(h.detector_started(), "{what}: the detector acted");
        assert!(!h.surface_moved(), "{what}: the surface stayed out");

        // Down mid-list (the surface takes a finger-down drag), the page
        // jumps to the top before the slop: still the surface's alone.
        let what = format!("{fixture:?} mid, then top");
        let mut h = Harness::new(fixture);
        h.scroll_to(MIDDLE);
        h.pointer(PointerPhase::Down, PRESS_Y);
        h.frame();
        h.controller.jump_to(0.0);
        for _ in 0..3 {
            h.frame();
            h.event(InputEvent::Housekeeping);
        }
        h.published.borrow_mut().clear();
        for step in 1..=12 {
            h.pointer(PointerPhase::Move, PRESS_Y + 10.0 * step as f64);
            h.frame();
        }
        h.pointer(PointerPhase::Up, PRESS_Y + TRAVEL);
        assert!(!h.detector_started(), "{what}: the detector stood down");
        assert!(
            h.surface_moved() || h.log.refreshes > 0,
            "{what}: the surface acted (a pinned clamp publishes nothing)"
        );
    }
}

/// At the top, a drag up past the slop is the surface's; turning back down
/// past the `Down` by more than the detector's slop never starts the detector.
#[test]
fn a_reversal_after_the_surface_took_the_drag_never_starts_the_detector() {
    for fixture in flagged() {
        let what = format!("{fixture:?}");
        let mut h = Harness::new(fixture);
        h.pointer(PointerPhase::Down, PRESS_Y);
        h.frame();
        for y in [
            PRESS_Y - 10.0,
            PRESS_Y - 30.0,
            PRESS_Y - 50.0,
            PRESS_Y - 20.0,
            PRESS_Y + 10.0,
            PRESS_Y + 40.0,
            PRESS_Y + 80.0,
        ] {
            h.pointer(PointerPhase::Move, y);
            h.frame();
        }
        h.pointer(PointerPhase::Up, PRESS_Y + 80.0);
        assert!(
            h.log.starts.is_empty(),
            "{what}: the detector never started"
        );
        assert!(h.log.updates.is_empty(), "{what}");
        assert!(h.surface_moved(), "{what}: the surface kept the drag");
    }
}

/// Pinned, unchanged behaviour. With a vertical and a horizontal drag wired
/// over a flagged surface, a diagonal drag that the vertical recogniser wins
/// and the surface takes is the scroll's: the vertical one stands down and the
/// horizontal recogniser gets nothing for the rest of the press.
#[test]
fn a_diagonal_drag_over_a_flagged_surface_pins_what_the_horizontal_recogniser_gets() {
    for feel in FEELS {
        let fixture = Fixture::new(Surface::Scroll, feel).yielding().both_axes();
        let what = format!("{feel:?}");
        let mut h = Harness::new(fixture);
        h.scroll_to(MIDDLE);
        // Finger up 40 and right 30: vertical crosses its slop first.
        h.pointer_at(PointerPhase::Down, 100.0, PRESS_Y);
        h.frame();
        for step in 1..=4 {
            h.pointer_at(
                PointerPhase::Move,
                100.0 + 7.5 * step as f64,
                PRESS_Y - 10.0 * step as f64,
            );
            h.frame();
        }
        h.pointer_at(PointerPhase::Up, 130.0, PRESS_Y - 40.0);
        assert!(
            h.log.starts.is_empty(),
            "{what}: the vertical never started"
        );
        assert_eq!(h.log.h_starts, 0, "{what}: the horizontal gets nothing");
        assert_eq!(h.log.h_updates, 0, "{what}");
        assert!(h.surface_moved(), "{what}: the surface took it");
    }
}

/// A flagged `outer` resting at its top, wrapping an un-flagged inner list
/// scrolled mid-content, under the detector: pinned as today's behaviour. The
/// outer defers to the inner it registered (so it does not yield), the inner
/// scrolls, and the detector — which reads the outer's own claim, resting at
/// the top — starts its drag beside it.
#[test]
fn a_flagged_surface_at_its_top_wrapping_an_unflagged_one_mid_content_is_pinned() {
    for feel in FEELS {
        let inner = ScrollController::new();
        let outer = ScrollController::new();
        let view = move |inner: &ScrollController, outer: &ScrollController| {
            let list = list_view(LONG, ROW, |i| row(i, ROW))
                .physics(Clamping::new())
                .controller(inner.clone());
            let content = column()
                .child(SizedBox(None, Some(400.0)).child(list))
                .child(Block { height: 1000.0 });
            let scroll = scroll_view(content).controller(outer.clone());
            let scroll = match feel {
                Feel::Bouncing => scroll.physics(Bouncing::new()),
                Feel::Clamping => scroll.physics(Clamping::new()),
            };
            GestureDetector::<Log, _>(scroll.yield_drag_at_edge())
                .on_vertical_drag_start(|log: &mut Log, d| log.starts.push(d))
                .on_vertical_drag_update(|log: &mut Log, d| log.updates.push(d))
        };
        let mut root: RenderRoot<Log, GestureDetectorView<Log>> = RenderRoot::new();
        let mut log = Log::default();
        let mut clock_ms = 0.0;
        let mut frame = |root: &mut RenderRoot<Log, GestureDetectorView<Log>>, log: &mut Log| {
            let (i, o) = (inner.clone(), outer.clone());
            let mut logic = move |_: &mut Log| view(&i, &o);
            root.rebuild(&mut logic, log);
            root.layout(WINDOW);
            root.paint(
                &mut NullScene,
                FrameTime::from_nanos((clock_ms * 1_000_000.0) as u64),
            );
            clock_ms += 16.0;
        };
        frame(&mut root, &mut log);
        inner.jump_to(MIDDLE);
        for _ in 0..3 {
            frame(&mut root, &mut log);
            root.event(&mut log, &InputEvent::Housekeeping);
        }
        let press = |phase, y: f64| {
            InputEvent::Pointer(PointerEvent {
                phase,
                position: Point::new(100.0, y),
                button: PointerButton::Primary,
            })
        };
        root.event(&mut log, &press(PointerPhase::Down, PRESS_Y));
        frame(&mut root, &mut log);
        for step in 1..=12 {
            root.event(
                &mut log,
                &press(PointerPhase::Move, PRESS_Y + 10.0 * step as f64),
            );
            frame(&mut root, &mut log);
        }
        root.event(&mut log, &press(PointerPhase::Up, PRESS_Y + TRAVEL));
        let what = format!("{feel:?}");
        assert!(inner.offset() < MIDDLE - 50.0, "{what}: the inner scrolled");
        assert_eq!(outer.offset(), 0.0, "{what}: the outer deferred and stayed");
        assert_eq!(log.starts.len(), 1, "{what}: the detector started too");
    }
}

/// A vertical drag detector over a flagged long scroll resting at its top,
/// with a scroll whose content fits between them when `through_surface`.
/// Press, drag finger-up so the flagged scroll takes the drag and scrolls,
/// then reverse finger-down past the press point. Returns the controller's
/// offset after the upward leg, its offset after the reversal, and the
/// detector's drag start count.
fn reversal_through(through_surface: bool) -> (f64, f64, usize) {
    let flagged = ScrollController::new();
    let view = move |flagged: &ScrollController| {
        let long = list_view(LONG, ROW, |i| row(i, ROW))
            .physics(Clamping::new())
            .controller(flagged.clone())
            .yield_drag_at_edge();
        let content: AnyView<Log> = if through_surface {
            any(scroll_view(SizedBox(None, Some(400.0)).child(long)).physics(Clamping::new()))
        } else {
            any(long)
        };
        GestureDetector::<Log, _>(content)
            .on_vertical_drag_start(|log: &mut Log, d| log.starts.push(d))
    };
    let mut root: RenderRoot<Log, GestureDetectorView<Log>> = RenderRoot::new();
    let mut log = Log::default();
    let mut clock_ms = 0.0;
    let mut frame = |root: &mut RenderRoot<Log, GestureDetectorView<Log>>, log: &mut Log| {
        let f = flagged.clone();
        let mut logic = move |_: &mut Log| view(&f);
        root.rebuild(&mut logic, log);
        root.layout(WINDOW);
        root.paint(
            &mut NullScene,
            FrameTime::from_nanos((clock_ms * 1_000_000.0) as u64),
        );
        clock_ms += 16.0;
    };
    frame(&mut root, &mut log);
    frame(&mut root, &mut log);
    let press = |phase, y: f64| {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: Point::new(100.0, y),
            button: PointerButton::Primary,
        })
    };
    root.event(&mut log, &press(PointerPhase::Down, PRESS_Y));
    frame(&mut root, &mut log);
    for y in [PRESS_Y - 10.0, PRESS_Y - 30.0, PRESS_Y - 50.0] {
        root.event(&mut log, &press(PointerPhase::Move, y));
        frame(&mut root, &mut log);
    }
    let after_up = flagged.offset();
    for y in [
        PRESS_Y - 20.0,
        PRESS_Y + 10.0,
        PRESS_Y + 40.0,
        PRESS_Y + 80.0,
    ] {
        root.event(&mut log, &press(PointerPhase::Move, y));
        frame(&mut root, &mut log);
    }
    let after_reversal = flagged.offset();
    root.event(&mut log, &press(PointerPhase::Up, PRESS_Y + 80.0));
    (after_up, after_reversal, log.starts.len())
}

/// Pinned behaviour: the detector stands down once, at the slop crossing of
/// the first upward move, because the press-time report handed up from the
/// flagged scroll is what the detector reads then. It stays out for the rest
/// of the press, so the later reversal never starts it, with or without a
/// fitting scroll between them. This pins that stand-down only; it does not
/// exercise forwarding of the flagged scroll's `took_drag` mark, which this
/// first move does not need.
#[test]
fn a_reversal_through_another_surface_never_starts_the_detector_either() {
    let (direct_up, direct_back, direct_starts) = reversal_through(false);
    assert!(
        direct_up > 0.0,
        "direct: the flagged scroll took the drag upward"
    );
    assert!(
        direct_back < direct_up,
        "direct: the reversal reached the flagged scroll ({direct_back} vs {direct_up})"
    );
    assert_eq!(direct_starts, 0, "direct: the detector never starts");

    let (via_up, via_back, via_starts) = reversal_through(true);
    assert!(
        via_up > 0.0,
        "via a surface: the flagged scroll took the drag upward"
    );
    assert!(
        via_back < via_up,
        "via a surface: the reversal reached the flagged scroll ({via_back} vs {via_up})"
    );
    assert_eq!(via_starts, 0, "via a surface: the detector never starts");
}
