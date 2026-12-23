//! An outer `GestureDetector` with a vertical (or horizontal) drag wired
//! around a widget that takes drags of its own: another detector, a
//! `pan_zoom`, a scroll view, or a custom widget that claims the drag
//! through `claim_drag`. The later tests cover `claim_drag_exclusive`, which
//! also holds off a scroll surface along the claimed axis.
//!
//! By default the outer detector starts its drag once, whatever sits below
//! it and whatever that widget claims. Built with `defer_to_nested_drags()`
//! it stands down for a claimant on its axis and for a scroll that can take
//! the drag's direction, and drags when neither holds. Every frame is a full
//! rebuild, layout and paint on a `RenderRoot`.

use frust_core::event::PointerId;
use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, Curve, EventCtx, EventResult, FrameTime,
    InputEvent, LONG_PRESS_MS, LayoutCtx, PaintCtx, PaintScene, PointerButton, PointerEvent,
    PointerPhase, RenderRoot, ScrollAxis, ScrollDelta, View, Widget, any,
};
use frust_widgets::{
    AnimateTo, Bouncing, Clamping, DragAxes, GestureDetector, GestureDetectorView, PageController,
    ScrollController, ScrollView, SizedBox, claim_drag, claim_drag_exclusive, column,
    custom_scroll_view, item_strip, list_view, page_view, pan_zoom, scroll_view, sliver_box,
};
use kurbo::{Point, Size, Vec2};
use std::rc::Rc;

const WINDOW: Size = Size::new(200.0, 400.0);
/// Where a drag's `Down` lands.
const PRESS_Y: f64 = 200.0;
/// The finger travel of a drag, well past every slop.
const TRAVEL: f64 = 120.0;
/// Content taller than the window: a scroll over it can scroll.
const LONG: f64 = 2000.0;
/// Content shorter than the window: a scroll over it has nothing to scroll.
const SHORT: f64 = 200.0;

/// What sits under the outer detector.
#[derive(Clone, Copy, Debug)]
enum Inner {
    VerticalDetector,
    HorizontalDetector,
    PanDetector,
    PanZoom,
    /// An unflagged scroll over [`LONG`] content.
    ScrollView,
    /// A `.yield_drag_at_edge()` scroll over [`LONG`] content.
    YieldingScroll,
    /// An unflagged scroll over [`SHORT`] content.
    FittingScroll,
    Claimant,
    /// A tap-only detector around a vertical drag detector.
    Middle,
    /// A vertical drag row inside an unflagged scroll over `height` px.
    VerticalRowIn {
        height: f64,
    },
    /// A horizontal drag row inside an unflagged scroll over `height` px.
    HorizontalRowIn {
        height: f64,
    },
    /// A vertical drag row inside an unflagged `Bouncing` scroll over
    /// `height` px.
    VerticalRowInBouncing {
        height: f64,
    },
    /// Plain content `height` px tall inside an unflagged `Bouncing` scroll:
    /// nothing below the scroll claims a drag.
    PlainInBouncing {
        height: f64,
    },
    /// [`Inner::VerticalRowInBouncing`] over [`SHORT`] content, wrapped in a
    /// detector with only a horizontal drag wired and no opt-in, counting
    /// its starts in `middle_starts`.
    VerticalRowInBouncingUnderHorizontalDetector,
    /// A vertical drag detector without the opt-in (counting its starts in
    /// `middle_starts`) around a `Bouncing` scroll over [`SHORT`] content
    /// holding a vertical drag row.
    VerticalRowInBouncingUnderVerticalDetector,
    /// A pan detector inside an unflagged scroll over `height` px.
    PanRowIn {
        height: f64,
    },
    /// Window-sized vertical drag rows in a clamping horizontal item strip
    /// three windows wide.
    VerticalRowsInStrip,
    /// A horizontal drag row in a long `Bouncing` vertical scroll, the one window-sized
    /// item of a `Bouncing` horizontal item strip (the strip's content fits).
    HorizontalRowInScrollInFittingStrip,
    /// A vertical drag detector that also fires a long press.
    LongPressDetector,
    /// A claimant in the top 100 px, blank content below.
    ClaimantOnTop,
    /// An unflagged clamping scroll whose content fits, holding a 150 px box
    /// with an unflagged clamping scroll over [`LONG`] content.
    LongScrollInFittingScroll,
    /// A `.yield_drag_at_edge()` clamping scroll over long content (a 150 px
    /// box holding an unflagged clamping scroll over [`LONG`] content, then
    /// blank content), resting at its top.
    LongScrollInYieldingScroll,
    /// [`Inner::LongScrollInFittingScroll`] with a `Bouncing` outer scroll.
    LongScrollInFittingBouncingScroll,
}

/// The four drag takers of the opt-in's headline promise.
const PROBES: [Inner; 4] = [
    Inner::VerticalDetector,
    Inner::PanDetector,
    Inner::PanZoom,
    Inner::ScrollView,
];

/// What the app saw.
#[derive(Default)]
struct Log {
    outer_starts: u32,
    inner_starts: u32,
    middle_starts: u32,
    pans: u32,
    long_presses: u32,
    /// The pointer phases a [`Steer`] received, in order.
    phases: Vec<PointerPhase>,
    /// Makes a [`Steer`] claim nothing on the presses that follow.
    unclaimed: bool,
    /// Where a [`Steer`] saw its last `Down`, in its own coordinates.
    pressed_at: Point,
}

/// A fixed-height leaf that paints nothing. With `claims` set it claims a
/// vertical drag on every primary `Down` and handles it, as a custom drag
/// widget would.
#[derive(Clone, Copy)]
struct Block {
    height: f64,
    claims: bool,
}

impl Block {
    fn plain(height: f64) -> Self {
        Self {
            height,
            claims: false,
        }
    }

    fn claimant(height: f64) -> Self {
        Self {
            height,
            claims: true,
        }
    }
}

impl View<Log> for Block {
    type Element = Block;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> Block {
        *self
    }

    fn rebuild(&self, _prev: &Self, element: &mut Block, _: &mut BuildCtx<'_>) -> ChangeFlags {
        *element = *self;
        ChangeFlags::NONE
    }
}

impl Widget for Block {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(WINDOW.width, self.height))
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}

    fn event(&mut self, _ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Pointer(p) if self.claims && p.phase == PointerPhase::Down => {
                claim_drag(DragAxes::VERTICAL);
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }
}

struct NullScene;

impl PaintScene for NullScene {
    fn fill_rect(&mut self, _origin: Point, _size: Size, _color: peniko::Color) {}
    fn draw_text(&mut self, _origin: Point, _text: &str) {}
}

fn vertical_detector(height: f64) -> GestureDetectorView<Log> {
    GestureDetector::<Log, _>(Block::plain(height))
        .on_vertical_drag_start(|log: &mut Log, _| log.inner_starts += 1)
}

fn horizontal_detector(height: f64) -> GestureDetectorView<Log> {
    GestureDetector::<Log, _>(Block::plain(height))
        .on_horizontal_drag_start(|log: &mut Log, _| log.inner_starts += 1)
}

/// An unflagged clamping scroll over `content`, driven by `controller`.
fn scroll(content: impl View<Log>, controller: &ScrollController) -> ScrollView<Log> {
    scroll_view(content)
        .physics(Clamping::new())
        .controller(controller.clone())
}

/// The view under the outer detector.
fn body(inner: Inner, controller: &ScrollController) -> AnyView<Log> {
    match inner {
        Inner::VerticalDetector => any(vertical_detector(WINDOW.height)),
        Inner::HorizontalDetector => any(horizontal_detector(WINDOW.height)),
        Inner::PanDetector => any(GestureDetector::<Log, _>(Block::plain(WINDOW.height))
            .on_pan_start(|log: &mut Log, _| log.inner_starts += 1)),
        Inner::PanZoom => {
            any(pan_zoom(Block::plain(WINDOW.height))
                .on_transform(|log: &mut Log, _| log.pans += 1))
        }
        Inner::ScrollView => any(scroll(Block::plain(LONG), controller)),
        Inner::YieldingScroll => any(scroll_view(Block::plain(LONG))
            .physics(Clamping::new())
            .controller(controller.clone())
            .yield_drag_at_edge()),
        Inner::FittingScroll => any(scroll(Block::plain(SHORT), controller)),
        Inner::Claimant => any(Block::claimant(WINDOW.height)),
        Inner::Middle => {
            any(GestureDetector::<Log, _>(vertical_detector(WINDOW.height))
                .on_tap(|_: &mut Log| {}))
        }
        Inner::VerticalRowIn { height } => any(scroll(vertical_detector(height), controller)),
        Inner::HorizontalRowIn { height } => any(scroll(horizontal_detector(height), controller)),
        Inner::VerticalRowInBouncing { height } => any(scroll_view(vertical_detector(height))
            .physics(Bouncing::new())
            .controller(controller.clone())),
        Inner::PlainInBouncing { height } => any(scroll_view(Block::plain(height))
            .physics(Bouncing::new())
            .controller(controller.clone())),
        Inner::VerticalRowInBouncingUnderHorizontalDetector => any(GestureDetector::<Log, _>(
            scroll_view(vertical_detector(SHORT))
                .physics(Bouncing::new())
                .controller(controller.clone()),
        )
        .on_horizontal_drag_start(|log: &mut Log, _| log.middle_starts += 1)),
        Inner::VerticalRowInBouncingUnderVerticalDetector => any(GestureDetector::<Log, _>(
            scroll_view(vertical_detector(SHORT))
                .physics(Bouncing::new())
                .controller(controller.clone()),
        )
        .on_vertical_drag_start(|log: &mut Log, _| log.middle_starts += 1)),
        Inner::PanRowIn { height } => any(scroll(
            GestureDetector::<Log, _>(Block::plain(height))
                .on_pan_start(|log: &mut Log, _| log.inner_starts += 1),
            controller,
        )),
        Inner::VerticalRowsInStrip => any(item_strip(
            (0u32..3).map(|key| (key, vertical_detector(WINDOW.height))),
        )
        .physics(Clamping::new())),
        Inner::HorizontalRowInScrollInFittingStrip => any(item_strip([(
            0u32,
            SizedBox::<Log>(Some(WINDOW.width), None).child(
                scroll_view(horizontal_detector(LONG))
                    .physics(Bouncing::new())
                    .controller(controller.clone()),
            ),
        )])
        .physics(Bouncing::new())),
        Inner::LongPressDetector => {
            any(vertical_detector(WINDOW.height)
                .on_long_press(|log: &mut Log| log.long_presses += 1))
        }
        Inner::LongScrollInFittingScroll => any(scroll(
            SizedBox::<Log>(Some(WINDOW.width), Some(150.0))
                .child(scroll(Block::plain(LONG), controller)),
            &ScrollController::new(),
        )),
        Inner::LongScrollInYieldingScroll => any(scroll_view(
            column()
                .child(
                    SizedBox::<Log>(Some(WINDOW.width), Some(150.0))
                        .child(scroll(Block::plain(LONG), controller)),
                )
                .child(Block::plain(LONG)),
        )
        .physics(Clamping::new())
        .controller(ScrollController::new())
        .yield_drag_at_edge()),
        Inner::LongScrollInFittingBouncingScroll => any(scroll_view(
            SizedBox::<Log>(Some(WINDOW.width), Some(150.0))
                .child(scroll(Block::plain(LONG), controller)),
        )
        .physics(Bouncing::new())
        .controller(ScrollController::new())),
        Inner::ClaimantOnTop => any(column()
            .child(Block::claimant(100.0))
            .child(Block::plain(WINDOW.height - 100.0))),
    }
}

/// The outer detector, counting its drag starts on one axis, around `inner`.
fn outer(
    inner: Inner,
    defer: bool,
    horizontal: bool,
    controller: &ScrollController,
) -> GestureDetectorView<Log> {
    let detector = GestureDetector::<Log, _>(body(inner, controller));
    let detector = if horizontal {
        detector.on_horizontal_drag_start(|log: &mut Log, _| log.outer_starts += 1)
    } else {
        detector.on_vertical_drag_start(|log: &mut Log, _| log.outer_starts += 1)
    };
    if defer {
        detector.defer_to_nested_drags()
    } else {
        detector
    }
}

struct Harness {
    inner: Inner,
    defer: bool,
    /// Whether the outer drags horizontally rather than vertically.
    horizontal: bool,
    controller: ScrollController,
    root: RenderRoot<Log, GestureDetectorView<Log>>,
    log: Log,
    clock_ms: f64,
}

impl Harness {
    fn new(inner: Inner, defer: bool) -> Self {
        Self::with_outer(inner, defer, false)
    }

    fn with_outer(inner: Inner, defer: bool, horizontal: bool) -> Self {
        let mut harness = Self {
            inner,
            defer,
            horizontal,
            controller: ScrollController::new(),
            root: RenderRoot::new(),
            log: Log::default(),
            clock_ms: 0.0,
        };
        harness.frame();
        harness.frame();
        harness
    }

    /// A harness whose outer detector defers to nested drags.
    fn deferring(inner: Inner) -> Self {
        Self::new(inner, true)
    }

    /// A harness whose outer detector drags horizontally and defers to
    /// nested drags.
    fn deferring_horizontal(inner: Inner) -> Self {
        Self::with_outer(inner, true, true)
    }

    fn frame(&mut self) {
        let (inner, defer, horizontal) = (self.inner, self.defer, self.horizontal);
        let controller = self.controller.clone();
        let mut logic = move |_: &mut Log| outer(inner, defer, horizontal, &controller);
        self.root.rebuild(&mut logic, &mut self.log);
        self.root.layout(WINDOW);
        self.root.paint(
            &mut NullScene,
            FrameTime::from_nanos((self.clock_ms * 1_000_000.0) as u64),
        );
        self.clock_ms += 16.0;
    }

    fn send(&mut self, event: InputEvent) {
        self.root.event(&mut self.log, &event);
    }

    fn pointer(&mut self, phase: PointerPhase, at: Point) {
        self.send(InputEvent::Pointer(PointerEvent {
            phase,
            position: at,
            button: PointerButton::Primary,
        }));
    }

    /// A steady drag from `from` by `by` in 10 px steps, a frame between
    /// each.
    fn drag(&mut self, from: Point, by: kurbo::Vec2) {
        self.pointer(PointerPhase::Down, from);
        self.frame();
        let steps = (by.hypot() / 10.0).round() as usize;
        for step in 1..=steps {
            self.pointer(PointerPhase::Move, from + by * (step as f64 / steps as f64));
            self.frame();
        }
        self.pointer(PointerPhase::Up, from + by);
        self.frame();
    }

    /// A finger-up drag of [`TRAVEL`] pressed at `y`.
    fn drag_up_from(&mut self, y: f64) {
        self.drag(Point::new(100.0, y), kurbo::Vec2::new(0.0, -TRAVEL));
    }

    /// A finger-up drag of [`TRAVEL`] pressed mid-window.
    fn drag_up(&mut self) {
        self.drag_up_from(PRESS_Y);
    }

    /// A finger-down drag of [`TRAVEL`], pressed high enough to stay inside.
    fn drag_down(&mut self) {
        self.drag(Point::new(100.0, 100.0), kurbo::Vec2::new(0.0, TRAVEL));
    }

    /// A finger-right drag of [`TRAVEL`] pressed mid-window.
    fn drag_right(&mut self) {
        self.drag(Point::new(40.0, PRESS_Y), kurbo::Vec2::new(TRAVEL, 0.0));
    }

    fn touch(&mut self, slot: u32, phase: PointerPhase, x: f64, y: f64) {
        self.send(InputEvent::PointerContact {
            pointer_id: PointerId::touch(slot),
            event: PointerEvent {
                phase,
                position: Point::new(x, y),
                button: PointerButton::Primary,
            },
        });
    }
}

#[test]
fn the_outer_detector_starts_once_over_every_nested_drag_taker() {
    for inner in PROBES.into_iter().chain([Inner::Claimant]) {
        let mut harness = Harness::new(inner, false);
        harness.drag_up();
        assert_eq!(
            harness.log.outer_starts, 1,
            "{inner:?}: one vertical drag starts the outer detector once"
        );
    }
}

#[test]
fn a_nested_detector_still_starts_its_own_drag_too() {
    for inner in [Inner::VerticalDetector, Inner::PanDetector] {
        let mut harness = Harness::new(inner, false);
        harness.drag_up();
        assert_eq!(harness.log.inner_starts, 1, "{inner:?}");
    }
}

#[test]
fn a_claim_outside_any_down_forward_changes_nothing() {
    claim_drag(DragAxes::BOTH);
    let mut harness = Harness::new(Inner::Claimant, false);
    harness.drag_up();
    assert_eq!(harness.log.outer_starts, 1);
}

#[test]
fn an_opted_in_outer_stands_down_and_the_inner_control_drags() {
    for inner in PROBES {
        let mut harness = Harness::deferring(inner);
        harness.drag_up();
        assert_eq!(
            harness.log.outer_starts, 0,
            "{inner:?}: the outer stands down"
        );
        match inner {
            Inner::VerticalDetector | Inner::PanDetector => {
                assert_eq!(harness.log.inner_starts, 1, "{inner:?}: the inner drags");
            }
            Inner::PanZoom => assert!(harness.log.pans > 0, "pan_zoom pans"),
            _ => assert!(harness.controller.offset() > 0.0, "the scroll scrolls"),
        }
    }
}

#[test]
fn a_custom_claimant_stands_the_opted_in_outer_down() {
    let mut harness = Harness::deferring(Inner::Claimant);
    harness.drag_up();
    assert_eq!(harness.log.outer_starts, 0);
}

#[test]
fn a_cross_axis_claimant_leaves_the_outer_its_own_axis() {
    let mut harness = Harness::deferring(Inner::HorizontalDetector);
    harness.drag_up();
    assert_eq!(
        harness.log.outer_starts, 1,
        "a vertical drag is the outer's"
    );
    assert_eq!(harness.log.inner_starts, 0);

    let mut harness = Harness::deferring(Inner::HorizontalDetector);
    harness.drag_right();
    assert_eq!(
        harness.log.inner_starts, 1,
        "a horizontal drag is the inner's"
    );
    assert_eq!(harness.log.outer_starts, 0);
}

#[test]
fn a_flagged_scroll_pinned_at_its_edge_hands_the_drag_up() {
    let mut harness = Harness::deferring(Inner::YieldingScroll);
    harness.drag_down();
    assert_eq!(harness.log.outer_starts, 1, "the scroll yields at its top");
    assert_eq!(harness.controller.offset(), 0.0);
}

#[test]
fn a_scroll_with_nothing_to_scroll_leaves_the_drag_to_the_outer() {
    let mut harness = Harness::deferring(Inner::FittingScroll);
    harness.drag_up_from(150.0);
    assert_eq!(harness.log.outer_starts, 1);
}

#[test]
fn a_claim_passes_through_a_detector_with_no_drag() {
    let mut harness = Harness::deferring(Inner::Middle);
    harness.drag_up();
    assert_eq!(
        harness.log.outer_starts, 0,
        "depth three: the outer stands down"
    );
    assert_eq!(harness.log.inner_starts, 1);
}

// A scroll with nothing to scroll passes the drag claims of its content up;
// one that can scroll hides them, and only its own scroll rule decides.

#[test]
fn a_vertical_row_in_a_fitting_scroll_stands_the_outer_down() {
    let mut harness = Harness::deferring(Inner::VerticalRowIn { height: SHORT });
    harness.drag_up_from(150.0);
    assert_eq!(harness.log.outer_starts, 0);
    assert_eq!(harness.log.inner_starts, 1, "the row drags");
}

#[test]
fn a_horizontal_row_in_a_fitting_scroll_leaves_a_vertical_drag_to_the_outer() {
    let mut harness = Harness::deferring(Inner::HorizontalRowIn { height: SHORT });
    harness.drag_up_from(150.0);
    assert_eq!(harness.log.outer_starts, 1);
}

#[test]
fn a_scroll_that_can_scroll_hides_its_rows_claim() {
    let row = Inner::VerticalRowIn { height: LONG };
    let mut harness = Harness::deferring(row);
    harness.drag_up();
    assert_eq!(
        harness.log.outer_starts, 0,
        "the scroll can take a finger-up drag"
    );

    // Pinned at its top, the scroll cannot take a finger-down drag; the
    // row's vertical claim would stand the outer down, so the outer
    // starting shows the claim never reached it.
    let mut harness = Harness::deferring(row);
    harness.drag_down();
    assert_eq!(harness.log.outer_starts, 1);
}

#[test]
fn a_claim_lasts_one_press() {
    let mut harness = Harness::deferring(Inner::ClaimantOnTop);
    let on_claimant = Point::new(100.0, 50.0);
    harness.pointer(PointerPhase::Down, on_claimant);
    harness.frame();
    harness.pointer(PointerPhase::Up, on_claimant);
    harness.frame();
    harness.drag_up_from(300.0);
    assert_eq!(
        harness.log.outer_starts, 1,
        "blank content: the outer drags"
    );
}

/// The claim is a `Down` snapshot: an inner detector that claimed the
/// vertical axis keeps the outer out even when its press resolves as a long
/// press rather than a drag, so neither drags.
#[test]
fn a_claimant_that_long_presses_keeps_the_outer_stood_down() {
    let mut harness = Harness::deferring(Inner::LongPressDetector);
    let from = Point::new(100.0, PRESS_Y);
    harness.pointer(PointerPhase::Down, from);
    let frames = (LONG_PRESS_MS / 16.0) as usize + 4;
    for _ in 0..frames {
        harness.frame();
    }
    for step in 1..=12 {
        harness.pointer(
            PointerPhase::Move,
            Point::new(100.0, PRESS_Y - 10.0 * step as f64),
        );
        harness.frame();
    }
    harness.pointer(PointerPhase::Up, Point::new(100.0, PRESS_Y - TRAVEL));
    harness.frame();
    assert_eq!(harness.log.long_presses, 1);
    assert_eq!(harness.log.inner_starts, 0);
    assert_eq!(harness.log.outer_starts, 0);
}

#[test]
fn a_second_finger_on_a_nested_pan_zoom_does_not_start_the_outer() {
    use PointerPhase::{Down, Move, Up};
    let mut harness = Harness::deferring(Inner::PanZoom);
    harness.touch(0, Down, 80.0, PRESS_Y);
    harness.frame();
    harness.touch(1, Down, 120.0, PRESS_Y);
    harness.frame();
    for step in 1..=12 {
        let dy = 10.0 * step as f64;
        harness.touch(0, Move, 80.0, PRESS_Y - dy);
        harness.touch(1, Move, 120.0, PRESS_Y - dy);
        harness.frame();
    }
    harness.touch(1, Up, 120.0, PRESS_Y - TRAVEL);
    harness.touch(0, Up, 80.0, PRESS_Y - TRAVEL);
    harness.frame();
    assert_eq!(harness.log.outer_starts, 0);
}

// A scroll surface always passes its content's cross-axis claims up, and its
// own-axis claims only when its takeover will not fire on this press.

#[test]
fn a_horizontal_row_in_a_long_vertical_scroll_stands_a_horizontal_outer_down() {
    let mut harness = Harness::deferring_horizontal(Inner::HorizontalRowIn { height: LONG });
    harness.drag_right();
    assert_eq!(harness.log.outer_starts, 0);
    assert_eq!(harness.log.inner_starts, 1, "the row drags");
}

// A scroll with nothing to scroll under an opted-in detector leaves a press
// whose content claimed the scroll's own axis to that content: it takes
// nothing over (no rubber-band) and passes the claim up. Without an opted-in
// host, with nothing claiming its axis, or with content that can scroll, it
// takes the press as before.

/// A fitting `Bouncing` scroll would rubber-band, but under an opted-in
/// detector the row's vertical claim wins the press: the scroll stays out
/// and passes the claim up, so the row drags alone.
#[test]
fn a_fitting_bouncing_scroll_leaves_the_press_to_its_vertical_row() {
    let mut harness = Harness::deferring(Inner::VerticalRowInBouncing { height: SHORT });
    harness.drag_up_from(150.0);
    assert_eq!(harness.log.inner_starts, 1, "the row drags");
    assert_eq!(harness.log.outer_starts, 0, "the outer stands down");
    assert_eq!(harness.controller.offset(), 0.0);
}

/// With no opted-in host the fitting `Bouncing` scroll takes the press over
/// and cancels the row, and the outer drags, as before the rule.
#[test]
fn a_fitting_bouncing_scroll_under_a_plain_outer_takes_the_press() {
    let mut harness = Harness::new(Inner::VerticalRowInBouncing { height: SHORT }, false);
    harness.drag_up_from(150.0);
    assert_eq!(harness.log.inner_starts, 0, "the scroll cancels the row");
    assert_eq!(harness.log.outer_starts, 1);
    assert_eq!(harness.controller.offset(), 0.0);
}

/// Nothing below the fitting `Bouncing` scroll claims a drag, so the rule
/// does not apply: the scroll takes the press to rubber-band, and its scroll
/// claim is not registered, so the opted-in outer drags too.
#[test]
fn a_fitting_bouncing_scroll_of_plain_content_still_takes_the_press() {
    let mut harness = Harness::deferring(Inner::PlainInBouncing { height: SHORT });
    harness.drag_up_from(150.0);
    assert_eq!(harness.log.outer_starts, 1);
    assert_eq!(harness.controller.offset(), 0.0);
}

/// The opt-in reaches the scroll through a detector with a drag wired but
/// no opt-in of its own: the row drags, and neither detector above it does.
#[test]
fn the_opt_in_reaches_a_fitting_scroll_through_a_plain_drag_detector() {
    let mut harness = Harness::deferring(Inner::VerticalRowInBouncingUnderHorizontalDetector);
    harness.drag_up_from(150.0);
    assert_eq!(harness.log.inner_starts, 1, "the row drags");
    assert_eq!(harness.log.outer_starts, 0, "the outer stands down");
    assert_eq!(harness.log.middle_starts, 0, "a vertical drag");
    assert_eq!(harness.controller.offset(), 0.0);
}

/// A `Bouncing` scroll that can scroll takes a finger-up drag as before:
/// the rule is for content that fits only.
#[test]
fn a_long_bouncing_scroll_keeps_taking_the_press_from_its_row() {
    let mut harness = Harness::deferring(Inner::VerticalRowInBouncing { height: LONG });
    harness.drag_up();
    assert_eq!(harness.log.outer_starts, 0, "the scroll can take the drag");
    assert_eq!(harness.log.inner_starts, 0, "the scroll cancels the row");
    assert!(harness.controller.offset() > 0.0, "the scroll scrolls");
}

/// The decision is per press and nothing of it leaks into the next: the
/// scroll forwards the whole row (there is no blank content under it), so a
/// second identical press is left to the row again, and the scroll never
/// moves.
#[test]
fn a_fitting_bouncing_scroll_decides_every_press_afresh() {
    let mut harness = Harness::deferring(Inner::VerticalRowInBouncing { height: SHORT });
    for press in 1..=2 {
        harness.drag_up_from(150.0);
        assert_eq!(
            (harness.log.inner_starts, harness.log.outer_starts),
            (press, 0),
            "press {press}: the row drags, the outer stands down"
        );
        assert_eq!(harness.controller.offset(), 0.0, "press {press}");
    }
}

#[test]
fn a_pan_in_a_long_vertical_scroll_stands_a_horizontal_outer_down() {
    let mut harness = Harness::deferring_horizontal(Inner::PanRowIn { height: LONG });
    harness.drag_right();
    assert_eq!(harness.log.outer_starts, 0);
    assert_eq!(harness.log.inner_starts, 1, "the pan drags");
}

/// Pinned at its leading edge under `Clamping`, the strip's scroll claim
/// cannot take a finger-down drag, so only the row's passed-up vertical
/// claim stands the outer down.
#[test]
fn a_vertical_row_in_a_horizontal_strip_stands_a_vertical_outer_down() {
    let mut harness = Harness::deferring(Inner::VerticalRowsInStrip);
    harness.drag_down();
    assert_eq!(harness.log.outer_starts, 0);
    assert_eq!(harness.log.inner_starts, 1, "the row drags");
}

/// The strip's content fits and `Bouncing` would take a horizontal press to
/// rubber-band. The vertical scroll in between registers as able to take
/// both directions, on the other axis, which the strip discards; it passes
/// the row's horizontal claim up as a cross-axis claim. Under the opted-in
/// outer that is a claim on the strip's own axis, so the strip leaves the
/// press to the row and passes the claim on up: the row drags, the outer
/// stands down. Never neither, never both.
#[test]
fn a_fitting_bouncing_strip_over_a_vertical_scroll_leaves_the_drag_to_the_row() {
    let mut harness = Harness::deferring_horizontal(Inner::HorizontalRowInScrollInFittingStrip);
    harness.drag_right();
    assert_eq!(harness.log.inner_starts, 1, "the row drags");
    assert_eq!(harness.log.outer_starts, 0, "the outer stands down");
}

/// A scroll that fits, over a box holding a scroll that can scroll: the
/// middle surface cannot take the press, so the inner's report reaches the
/// detector above through it.
#[test]
fn a_long_scroll_under_a_fitting_scroll_stands_the_opted_in_outer_down() {
    let mut harness = Harness::deferring(Inner::LongScrollInFittingScroll);
    harness.drag_up_from(100.0);
    assert_eq!(harness.log.outer_starts, 0, "the outer stands down");
    assert!(harness.controller.offset() > 0.0, "the inner scrolls");
}

#[test]
fn a_pinned_inner_under_a_fitting_scroll_leaves_a_finger_down_drag_to_the_outer() {
    let mut harness = Harness::deferring(Inner::LongScrollInFittingScroll);
    harness.drag_down();
    assert_eq!(harness.log.outer_starts, 1, "the inner cannot take it");
    assert_eq!(harness.controller.offset(), 0.0);
}

#[test]
fn a_long_scroll_under_a_fitting_scroll_is_unchanged_without_the_opt_in() {
    let mut harness = Harness::new(Inner::LongScrollInFittingScroll, false);
    harness.drag_up_from(100.0);
    assert_eq!(harness.log.outer_starts, 1, "both act, as before");
    assert!(harness.controller.offset() > 0.0, "the inner scrolls");
}

/// A flagged scroll over long content reports itself, so its own yield
/// stays in force: the detector stands down for the nested scroll below it,
/// as the flagged surface's report says it can take a finger-up drag.
#[test]
fn a_flagged_scroll_keeps_its_own_report_over_a_nested_scroll() {
    let mut harness = Harness::new(Inner::LongScrollInYieldingScroll, false);
    harness.drag_up_from(100.0);
    assert_eq!(harness.log.outer_starts, 0, "the outer stands down");
    assert!(harness.controller.offset() > 0.0, "the inner scrolls");
}

/// A fitting `Bouncing` scroll leaves its own report empty, so the nested
/// scroll's state is handed up through it.
#[test]
fn a_long_scroll_under_a_fitting_bouncing_scroll_stands_the_outer_down() {
    let mut harness = Harness::deferring(Inner::LongScrollInFittingBouncingScroll);
    harness.drag_up_from(100.0);
    assert_eq!(harness.log.outer_starts, 0, "the outer stands down");
    assert!(harness.controller.offset() > 0.0, "the inner scrolls");
}

#[test]
fn a_non_opted_middle_detector_still_starts_when_the_outer_defers_to_a_nested_claimant() {
    let mut harness = Harness::deferring(Inner::VerticalRowInBouncingUnderVerticalDetector);
    harness.drag_up();
    assert_eq!(harness.log.inner_starts, 1, "the claiming control drags");
    assert_eq!(
        harness.log.middle_starts, 1,
        "the middle detector has no opt-in, so it starts as well"
    );
    assert_eq!(
        harness.log.outer_starts, 0,
        "the opted-in outer stands down: the non-opted middle forwards the claim up"
    );
}

// An exclusive claim keeps a press from a scroll surface along the claimed
// axis, however long its content. Most run a surface as the root view; some put
// a detector around the surface or around the claimant.

/// What a [`Steer`] claims on a primary `Down`.
#[derive(Clone, Copy, Debug)]
enum Claim {
    Plain(DragAxes),
    Exclusive(DragAxes),
}

/// A window-sized custom drag widget: it captures the pointer on `Down`, makes
/// its claim and records every pointer phase it receives.
#[derive(Clone, Copy)]
struct Steer(Claim);

impl View<Log> for Steer {
    type Element = Steer;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> Steer {
        *self
    }

    fn rebuild(&self, _prev: &Self, element: &mut Steer, _: &mut BuildCtx<'_>) -> ChangeFlags {
        *element = *self;
        ChangeFlags::NONE
    }
}

impl Widget for Steer {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(WINDOW)
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        ctx.state_mut::<Log>().phases.push(p.phase);
        if p.phase == PointerPhase::Down {
            ctx.capture_pointer();
            ctx.state_mut::<Log>().pressed_at = p.position;
            if !ctx.state_mut::<Log>().unclaimed {
                match self.0 {
                    Claim::Plain(axes) => claim_drag(axes),
                    Claim::Exclusive(axes) => claim_drag_exclusive(axes),
                }
            }
        }
        EventResult::Handled
    }
}

/// A scroll surface kind and the axis it scrolls along. `ScrollView` and
/// `ListView` are vertical only.
#[derive(Clone, Copy, Debug)]
enum Surface {
    Scroll,
    List,
    Strip(ScrollAxis),
    Custom(ScrollAxis),
}

const SURFACES: [Surface; 6] = [
    Surface::Scroll,
    Surface::List,
    Surface::Strip(ScrollAxis::Horizontal),
    Surface::Strip(ScrollAxis::Vertical),
    Surface::Custom(ScrollAxis::Horizontal),
    Surface::Custom(ScrollAxis::Vertical),
];

const HORIZONTAL_STRIP: Surface = Surface::Strip(ScrollAxis::Horizontal);

#[derive(Clone, Copy, Debug)]
enum Feel {
    Clamping,
    Bouncing,
}

const FEELS: [Feel; 2] = [Feel::Clamping, Feel::Bouncing];

/// `view`, erased, with the physics `feel` names.
macro_rules! with_feel {
    ($feel:expr, $view:expr) => {
        match $feel {
            Feel::Clamping => any($view.physics(Clamping::new())),
            Feel::Bouncing => any($view.physics(Bouncing::new())),
        }
    };
}

impl Surface {
    fn axis(self) -> ScrollAxis {
        match self {
            Surface::Scroll | Surface::List => ScrollAxis::Vertical,
            Surface::Strip(axis) | Surface::Custom(axis) => axis,
        }
    }

    fn drag_axes(self) -> DragAxes {
        match self.axis() {
            ScrollAxis::Horizontal => DragAxes::HORIZONTAL,
            ScrollAxis::Vertical => DragAxes::VERTICAL,
        }
    }

    /// This surface over three window-sized copies of `child`, so its content
    /// overflows along its axis.
    fn over<V: View<Log> + Clone + 'static>(
        self,
        feel: Feel,
        child: V,
        controller: &ScrollController,
    ) -> AnyView<Log> {
        macro_rules! finish {
            ($view:expr) => {
                with_feel!(feel, $view.controller(controller.clone()))
            };
        }
        match self {
            Surface::Scroll => finish!(scroll_view(
                column()
                    .child(child.clone())
                    .child(child.clone())
                    .child(child)
            )),
            Surface::List => finish!(list_view(3, WINDOW.height, move |_| child.clone())),
            Surface::Strip(axis) => {
                finish!(item_strip((0u32..3).map(|key| (key, child.clone()))).axis(axis))
            }
            Surface::Custom(axis) => finish!(
                custom_scroll_view((
                    sliver_box(child.clone()),
                    sliver_box(child.clone()),
                    sliver_box(child),
                ))
                .axis(axis)
            ),
        }
    }
}

/// A view tree of its own with a frame clock, as [`Harness`] is for the outer
/// detector.
struct Rig {
    root: RenderRoot<Log, AnyView<Log>>,
    view: Box<dyn Fn() -> AnyView<Log>>,
    log: Log,
    clock_ms: f64,
}

impl Rig {
    fn new(view: impl Fn() -> AnyView<Log> + 'static) -> Self {
        let mut rig = Self {
            root: RenderRoot::new(),
            view: Box::new(view),
            log: Log::default(),
            clock_ms: 0.0,
        };
        rig.frame();
        rig.frame();
        rig
    }

    /// `surface` over [`Steer`]s making `claim`.
    fn steering(surface: Surface, feel: Feel, claim: Claim) -> (Self, ScrollController) {
        let controller = ScrollController::new();
        let driven = controller.clone();
        let rig = Self::new(move || surface.over(feel, Steer(claim), &driven));
        (rig, controller)
    }

    fn frame(&mut self) {
        let view = &self.view;
        self.root.rebuild(&mut |_: &mut Log| view(), &mut self.log);
        self.root.layout(WINDOW);
        self.root.paint(
            &mut NullScene,
            FrameTime::from_nanos((self.clock_ms * 1_000_000.0) as u64),
        );
        self.clock_ms += 16.0;
    }

    fn pointer(&mut self, phase: PointerPhase, at: Point) {
        let event = InputEvent::Pointer(PointerEvent {
            phase,
            position: at,
            button: PointerButton::Primary,
        });
        self.root.event(&mut self.log, &event);
        self.frame();
    }

    /// A drag of ten equal steps from `from` by `by`.
    fn drag(&mut self, from: Point, by: Vec2) {
        self.pointer(PointerPhase::Down, from);
        for step in 1..=10 {
            self.pointer(PointerPhase::Move, from + by * (f64::from(step) / 10.0));
        }
        self.pointer(PointerPhase::Up, from + by);
    }

    /// A 100 px drag toward the content's end along `axis`.
    fn drag_along(&mut self, axis: ScrollAxis) {
        match axis {
            ScrollAxis::Horizontal => self.drag(Point::new(150.0, 200.0), Vec2::new(-100.0, 0.0)),
            ScrollAxis::Vertical => self.drag(Point::new(100.0, 250.0), Vec2::new(0.0, -100.0)),
        }
    }

    /// What the child received since the last call.
    fn take_phases(&mut self) -> Vec<PointerPhase> {
        std::mem::take(&mut self.log.phases)
    }
}

/// The child had the whole press: `Down`, the ten moves and `Up`.
fn assert_whole_press(phases: &[PointerPhase], context: &str) {
    let mut whole = vec![PointerPhase::Down];
    whole.extend([PointerPhase::Move; 10]);
    whole.push(PointerPhase::Up);
    assert_eq!(phases, whole, "{context}");
}

/// The surface took the press over: one `Cancel`, and no `Up`.
fn assert_taken_over(phases: &[PointerPhase], context: &str) {
    assert_eq!(phases.first(), Some(&PointerPhase::Down), "{context}");
    assert_eq!(phases.last(), Some(&PointerPhase::Cancel), "{context}");
    assert!(!phases.contains(&PointerPhase::Up), "{context}");
}

#[test]
fn an_exclusive_claim_keeps_the_drag_from_an_overflowing_horizontal_strip() {
    for feel in FEELS {
        for axes in [DragAxes::HORIZONTAL, DragAxes::BOTH] {
            let (mut rig, controller) =
                Rig::steering(HORIZONTAL_STRIP, feel, Claim::Exclusive(axes));
            rig.drag_along(ScrollAxis::Horizontal);
            let context = format!("{feel:?} {axes:?}");
            assert!(controller.max_offset() > 0.0, "{context}: it overflows");
            assert_eq!(controller.offset(), 0.0, "{context}");
            assert_whole_press(&rig.take_phases(), &context);
        }
    }
}

#[test]
fn every_scroll_surface_stands_down_for_an_exclusive_claim_on_its_axis() {
    for surface in SURFACES {
        for feel in FEELS {
            let claim = Claim::Exclusive(surface.drag_axes());
            let (mut rig, controller) = Rig::steering(surface, feel, claim);
            rig.drag_along(surface.axis());
            let context = format!("{surface:?} {feel:?}");
            assert_eq!(controller.offset(), 0.0, "{context}");
            assert_whole_press(&rig.take_phases(), &context);
        }
    }
}

#[test]
fn a_plain_claim_still_loses_the_drag_to_the_surface() {
    for surface in SURFACES {
        for feel in FEELS {
            let claim = Claim::Plain(surface.drag_axes());
            let (mut rig, controller) = Rig::steering(surface, feel, claim);
            rig.drag_along(surface.axis());
            let context = format!("{surface:?} {feel:?}");
            assert!(controller.offset() > 0.0, "{context}: it scrolls");
            assert_taken_over(&rig.take_phases(), &context);
        }
    }
}

#[test]
fn an_exclusive_cross_axis_claim_leaves_the_surface_its_own_axis() {
    for feel in FEELS {
        let claim = Claim::Exclusive(DragAxes::VERTICAL);
        let (mut rig, controller) = Rig::steering(HORIZONTAL_STRIP, feel, claim);
        rig.drag_along(ScrollAxis::Horizontal);
        assert!(controller.offset() > 0.0, "{feel:?}: it scrolls");
        assert_taken_over(&rig.take_phases(), &format!("{feel:?}"));
    }
}

/// `surface` over one window-sized copy of the same surface over [`Steer`]s
/// making `claim`, then two window-sized blocks: the outer and the inner both
/// overflow. Returns their controllers, outer first. `surface` is
/// [`Surface::Scroll`] or [`HORIZONTAL_STRIP`].
fn nested(surface: Surface, feel: Feel, claim: Claim) -> (Rig, ScrollController, ScrollController) {
    let (outer, inner) = (ScrollController::new(), ScrollController::new());
    let (outer_view, inner_view) = (outer.clone(), inner.clone());
    let rig = Rig::new(move || {
        // One inner surface only, so its controller reads that one. Bounded to
        // the window: unbounded along the outer's axis, it would grow to its
        // content and have nothing to scroll.
        let bounded = any(SizedBox::<Log>(Some(WINDOW.width), Some(WINDOW.height))
            .child(surface.over(feel, Steer(claim), &inner_view)));
        let block = || any(Block::plain(WINDOW.height));
        let slots = [bounded, block(), block()];
        match surface {
            Surface::Scroll => {
                let [first, second, third] = slots;
                with_feel!(
                    feel,
                    scroll_view(column().child(first).child(second).child(third))
                        .controller(outer_view.clone())
                )
            }
            Surface::Strip(ScrollAxis::Horizontal) => {
                let mut slots = slots.map(Some);
                let strip = item_strip(
                    [0u32, 1, 2]
                        .map(|key| (key, Nested(Rc::new(slots[key as usize].take().unwrap())))),
                )
                .controller(outer_view.clone());
                with_feel!(feel, strip)
            }
            _ => unreachable!("no nested layout for {surface:?}"),
        }
    });
    assert!(outer.max_offset() > 0.0, "{surface:?}: the outer overflows");
    assert!(inner.max_offset() > 0.0, "{surface:?}: the inner overflows");
    (rig, outer, inner)
}

/// Scroll the outer surface 50 px on, then drag 100 px back toward the start
/// on the inner one. The inner rests at its leading edge, so under `Clamping`
/// only the outer can move on this drag.
fn drag_back_from_fifty(rig: &mut Rig, outer: &ScrollController, axis: ScrollAxis) {
    outer.jump_to(50.0);
    rig.frame();
    rig.frame();
    assert_eq!(outer.offset(), 50.0, "the outer starts scrolled on");
    match axis {
        ScrollAxis::Horizontal => rig.drag(Point::new(40.0, 200.0), Vec2::new(100.0, 0.0)),
        ScrollAxis::Vertical => rig.drag(Point::new(100.0, 100.0), Vec2::new(0.0, 100.0)),
    }
}

#[test]
fn nested_surfaces_along_one_axis_all_stand_down() {
    for surface in [Surface::Scroll, HORIZONTAL_STRIP] {
        for feel in FEELS {
            let claim = Claim::Exclusive(surface.drag_axes());
            let context = format!("{surface:?} {feel:?}");

            let (mut rig, outer, inner) = nested(surface, feel, claim);
            rig.drag_along(surface.axis());
            assert_eq!(inner.offset(), 0.0, "{context}: inner");
            assert_eq!(outer.offset(), 0.0, "{context}: outer");
            assert_whole_press(&rig.take_phases(), &context);

            // The inner cannot take this direction under `Clamping`, so only
            // the mark passed up keeps the outer out.
            let (mut rig, outer, inner) = nested(surface, feel, claim);
            drag_back_from_fifty(&mut rig, &outer, surface.axis());
            assert_eq!(inner.offset(), 0.0, "{context}: inner, back");
            assert_eq!(outer.offset(), 50.0, "{context}: outer, back");
            assert_whole_press(&rig.take_phases(), &context);
        }
    }
}

#[test]
fn nested_surfaces_along_one_axis_still_scroll_under_a_plain_claim() {
    for surface in [Surface::Scroll, HORIZONTAL_STRIP] {
        for feel in FEELS {
            let claim = Claim::Plain(surface.drag_axes());
            let context = format!("{surface:?} {feel:?}");

            let (mut rig, outer, inner) = nested(surface, feel, claim);
            rig.drag_along(surface.axis());
            assert!(inner.offset() > 0.0, "{context}: the inner scrolls");
            assert_eq!(outer.offset(), 0.0, "{context}: innermost wins");
            assert_taken_over(&rig.take_phases(), &context);

            let (mut rig, outer, _inner) = nested(surface, feel, claim);
            drag_back_from_fifty(&mut rig, &outer, surface.axis());
            assert_taken_over(&rig.take_phases(), &context);
            match feel {
                Feel::Clamping => {
                    assert!(outer.offset() < 50.0, "{context}: the outer scrolls");
                }
                // The inner rubber-bands the drag itself.
                Feel::Bouncing => assert_eq!(outer.offset(), 50.0, "{context}"),
            }
        }
    }
}

/// A shared view, so a surface can repeat it.
#[derive(Clone)]
struct Nested(Rc<AnyView<Log>>);

impl View<Log> for Nested {
    type Element = <AnyView<Log> as View<Log>>::Element;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> Self::Element {
        self.0.build(ctx)
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut Self::Element,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        self.0.rebuild(&prev.0, element, ctx)
    }
}

#[test]
fn a_flinging_surface_takes_the_press_despite_an_exclusive_claim() {
    for feel in FEELS {
        let claim = Claim::Exclusive(DragAxes::HORIZONTAL);
        let (mut rig, controller) = Rig::steering(HORIZONTAL_STRIP, feel, claim);
        rig.log.unclaimed = true;
        rig.drag_along(ScrollAxis::Horizontal);
        let released = controller.offset();
        rig.frame();
        rig.frame();
        assert!(controller.offset() > released, "{feel:?}: flinging");
        rig.take_phases();

        rig.log.unclaimed = false;
        let from = Point::new(150.0, 200.0);
        rig.pointer(PointerPhase::Down, from);
        let caught = controller.offset();
        rig.frame();
        assert_eq!(controller.offset(), caught, "{feel:?}: the fling stops");
        for step in 1..=10 {
            let by = Vec2::new(-10.0 * f64::from(step), 0.0);
            rig.pointer(PointerPhase::Move, from + by);
        }
        assert!(controller.offset() > caught, "{feel:?}: the strip drags");
        rig.pointer(PointerPhase::Up, from + Vec2::new(-100.0, 0.0));
        assert_taken_over(&rig.take_phases(), &format!("{feel:?}"));
    }
}

#[test]
fn an_overscrolled_bouncing_surface_takes_the_press_despite_an_exclusive_claim() {
    let claim = Claim::Exclusive(DragAxes::HORIZONTAL);
    let (mut rig, _controller) = Rig::steering(HORIZONTAL_STRIP, Feel::Bouncing, claim);
    // Pull past the leading edge and release: the press below lands on the
    // strip while it is still displaced.
    rig.log.unclaimed = true;
    rig.drag(Point::new(40.0, 200.0), Vec2::new(150.0, 0.0));
    rig.take_phases();
    rig.log.unclaimed = false;
    rig.drag_along(ScrollAxis::Horizontal);
    // The child saw the `Down` at x 150 shifted by the strip's displacement.
    let displaced = 150.0 - rig.log.pressed_at.x;
    assert!(displaced > 1.0, "displaced at the Down: {displaced}");
    assert_taken_over(&rig.take_phases(), "the strip takes the press");
}

#[test]
fn a_wheel_over_an_exclusive_claimant_still_scrolls_the_surface() {
    for surface in SURFACES {
        let claim = Claim::Exclusive(surface.drag_axes());
        let (mut rig, controller) = Rig::steering(surface, Feel::Clamping, claim);
        // Claim first, so the wheel arrives after a press that was left alone.
        rig.drag_along(surface.axis());
        let event = InputEvent::Scroll {
            position: Point::new(100.0, 200.0),
            delta: match surface.axis() {
                ScrollAxis::Horizontal => ScrollDelta::Pixels(40.0, 0.0),
                ScrollAxis::Vertical => ScrollDelta::Pixels(0.0, 40.0),
            },
        };
        rig.root.event(&mut rig.log, &event);
        rig.frame();
        assert_eq!(controller.offset(), 40.0, "{surface:?}");
    }
}

#[test]
fn the_exclusive_decision_lasts_one_press() {
    for feel in FEELS {
        let claim = Claim::Exclusive(DragAxes::HORIZONTAL);
        let (mut rig, controller) = Rig::steering(HORIZONTAL_STRIP, feel, claim);
        rig.drag_along(ScrollAxis::Horizontal);
        assert_eq!(controller.offset(), 0.0, "{feel:?}");
        rig.take_phases();
        rig.log.unclaimed = true;
        rig.drag_along(ScrollAxis::Horizontal);
        assert!(controller.offset() > 0.0, "{feel:?}: it scrolls");
        assert_taken_over(&rig.take_phases(), &format!("{feel:?}"));
    }
}

#[test]
fn a_page_view_does_not_page_under_an_exclusive_claim_on_its_axis() {
    for feel in FEELS {
        for (claim, pages) in [
            (Claim::Exclusive(DragAxes::HORIZONTAL), false),
            (Claim::Plain(DragAxes::HORIZONTAL), true),
        ] {
            let controller = PageController::new();
            let driven = controller.clone();
            let mut rig = Rig::new(move || {
                let pages = page_view((Steer(claim), Steer(claim), Steer(claim)))
                    .controller(driven.clone());
                with_feel!(feel, pages)
            });
            rig.drag(Point::new(180.0, 200.0), Vec2::new(-150.0, 0.0));
            for _ in 0..60 {
                rig.frame();
            }
            assert_eq!(controller.page() > 0.0, pages, "{feel:?} {claim:?}");
            let phases = rig.take_phases();
            if pages {
                assert_taken_over(&phases, "a plain claim");
            } else {
                assert_whole_press(&phases, "an exclusive claim");
            }
        }
    }
}

#[test]
fn an_exclusive_claim_survives_a_detector_around_the_claimant() {
    for feel in FEELS {
        let controller = ScrollController::new();
        let driven = controller.clone();
        let mut rig = Rig::new(move || {
            let child = Nested(Rc::new(any(GestureDetector::<Log, _>(Steer(
                Claim::Exclusive(DragAxes::HORIZONTAL),
            ))
            .on_tap(|_: &mut Log| {})
            .on_vertical_drag_start(|log: &mut Log, _| log.inner_starts += 1))));
            HORIZONTAL_STRIP.over(feel, child, &driven)
        });
        rig.drag_along(ScrollAxis::Horizontal);
        assert_eq!(controller.offset(), 0.0, "{feel:?}");
        assert_whole_press(&rig.take_phases(), &format!("{feel:?}"));

        // The detector's own cross-axis drag is live, and takes its press.
        rig.drag(Point::new(100.0, 250.0), Vec2::new(0.0, -100.0));
        assert_eq!(rig.log.inner_starts, 1, "{feel:?}: a vertical drag");
        // A detector's drag forwards the press on; it sends no `Cancel`.
        assert_whole_press(&rig.take_phases(), &format!("{feel:?}"));
    }
}

/// A detector dragging along `surface`'s axis around that surface over
/// [`Steer`]s making `claim`.
fn detector_above(
    surface: Surface,
    feel: Feel,
    claim: Claim,
    defer: bool,
) -> (Rig, ScrollController) {
    let controller = ScrollController::new();
    let driven = controller.clone();
    let rig = Rig::new(move || {
        let detector = GestureDetector::<Log, _>(surface.over(feel, Steer(claim), &driven));
        let detector = match surface.axis() {
            ScrollAxis::Horizontal => {
                detector.on_horizontal_drag_start(|log: &mut Log, _| log.outer_starts += 1)
            }
            ScrollAxis::Vertical => {
                detector.on_vertical_drag_start(|log: &mut Log, _| log.outer_starts += 1)
            }
        };
        any(if defer {
            detector.defer_to_nested_drags()
        } else {
            detector
        })
    });
    assert!(controller.max_offset() > 0.0, "{surface:?}: it overflows");
    (rig, controller)
}

#[test]
fn a_deferring_detector_above_stands_down_for_an_exclusive_claim() {
    for surface in [Surface::Scroll, HORIZONTAL_STRIP] {
        for feel in FEELS {
            let claim = Claim::Exclusive(surface.drag_axes());
            let (mut rig, controller) = detector_above(surface, feel, claim, true);
            rig.drag_along(surface.axis());
            let context = format!("{surface:?} {feel:?}");
            assert_eq!(rig.log.outer_starts, 0, "{context}: the detector");
            assert_eq!(controller.offset(), 0.0, "{context}: the surface");
            assert_whole_press(&rig.take_phases(), &context);
        }
    }
}

/// Without `defer_to_nested_drags()` the exclusive claim holds off the surface
/// only: the detector starts its drag as well, and since a detector forwards
/// the press on while it drags, the claimant keeps receiving it. Both act.
#[test]
fn a_plain_detector_above_drags_along_with_an_exclusive_claimant() {
    for surface in [Surface::Scroll, HORIZONTAL_STRIP] {
        for feel in FEELS {
            let claim = Claim::Exclusive(surface.drag_axes());
            let (mut rig, controller) = detector_above(surface, feel, claim, false);
            rig.drag_along(surface.axis());
            let context = format!("{surface:?} {feel:?}");
            assert_eq!(rig.log.outer_starts, 1, "{context}: the detector");
            assert_eq!(controller.offset(), 0.0, "{context}: the surface");
            assert_whole_press(&rig.take_phases(), &context);
        }
    }
}

/// Pull the horizontal strip past its leading edge with nothing claiming, so
/// the presses that follow land on a displaced surface.
fn overscroll(rig: &mut Rig) {
    rig.log.unclaimed = true;
    rig.drag(Point::new(40.0, 200.0), Vec2::new(150.0, 0.0));
}

/// A tap with no frame run between or after its two events. Its `Down` halts
/// whatever moves the surface under it and its release starts nothing.
fn tap_without_a_frame(rig: &mut Rig) {
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        let event = InputEvent::Pointer(PointerEvent {
            phase,
            position: Point::new(150.0, 200.0),
            button: PointerButton::Primary,
        });
        rig.root.event(&mut rig.log, &event);
    }
}

/// A surface held still past its edge is not at rest either. It stays that way
/// only until the next layout pass, so the press follows the tap at once.
#[test]
fn a_surface_displaced_but_still_takes_the_press_despite_an_exclusive_claim() {
    let claim = Claim::Exclusive(DragAxes::HORIZONTAL);
    let (mut rig, _controller) = Rig::steering(HORIZONTAL_STRIP, Feel::Bouncing, claim);
    overscroll(&mut rig);
    tap_without_a_frame(&mut rig);
    let held = 150.0 - rig.log.pressed_at.x;
    assert!(held > 1.0, "displaced: {held}");
    rig.take_phases();

    rig.log.unclaimed = false;
    rig.drag_along(ScrollAxis::Horizontal);
    assert_eq!(150.0 - rig.log.pressed_at.x, held, "the tap stopped it");
    assert_taken_over(&rig.take_phases(), "the strip takes the press");
}

/// The layout pass after such a tap puts the surface back in range, where it
/// is at rest and leaves the next press to the claimant.
#[test]
fn a_layout_after_the_tap_puts_the_surface_back_at_rest() {
    let claim = Claim::Exclusive(DragAxes::HORIZONTAL);
    let (mut rig, _controller) = Rig::steering(HORIZONTAL_STRIP, Feel::Bouncing, claim);
    overscroll(&mut rig);
    tap_without_a_frame(&mut rig);
    rig.frame();
    rig.take_phases();

    rig.log.unclaimed = false;
    rig.drag_along(ScrollAxis::Horizontal);
    assert_eq!(rig.log.pressed_at.x, 150.0, "back in range");
    assert_whole_press(&rig.take_phases(), "the claimant has the drag");
}

// With the outer of two same-axis surfaces moving at the `Down`, the outer
// keeps its ordinary rule and the ordinary innermost-wins rule decides between
// the two. That is not a property of the exclusive claim.

/// A vertical scroll holding a 50 px block, then a 300 px scroll over
/// exclusive claimants, then more blocks; the outer is flinging and the press
/// has landed on the inner. Returns the controllers, outer first, and where
/// the press landed.
fn pressed_on_inner_of_a_flinging_outer(
    feel: Feel,
) -> (Rig, ScrollController, ScrollController, Point) {
    let (outer, inner) = (ScrollController::new(), ScrollController::new());
    let (outer_view, inner_view) = (outer.clone(), inner.clone());
    let mut rig =
        Rig::new(move || {
            let claim = Claim::Exclusive(DragAxes::VERTICAL);
            let nested = SizedBox::<Log>(Some(WINDOW.width), Some(300.0))
                .child(Surface::Scroll.over(feel, Steer(claim), &inner_view));
            with_feel!(
                feel,
                scroll_view(
                    column()
                        .child(Block::plain(50.0))
                        .child(nested)
                        .child(Block::plain(WINDOW.height))
                        .child(Block::plain(WINDOW.height))
                )
                .controller(outer_view.clone())
            )
        });
    // A press on the top block flings the outer alone.
    rig.drag(Point::new(100.0, 40.0), Vec2::new(0.0, -100.0));
    let released = outer.offset();
    rig.frame();
    assert!(outer.offset() > released, "{feel:?}: flinging");
    assert!(inner.max_offset() > 0.0, "{feel:?}: the inner overflows");
    assert!(rig.take_phases().is_empty(), "{feel:?}: not the claimant");

    let at = Point::new(100.0, 200.0 - outer.offset());
    rig.pointer(PointerPhase::Down, at);
    (rig, outer, inner, at)
}

/// Finish a press begun at `from` with ten moves of `by` in all.
fn finish_drag(rig: &mut Rig, from: Point, by: Vec2) {
    for step in 1..=10 {
        rig.pointer(PointerPhase::Move, from + by * (f64::from(step) / 10.0));
    }
    rig.pointer(PointerPhase::Up, from + by);
}

#[test]
fn a_moving_outer_leaves_the_claimant_a_drag_the_inner_could_consume() {
    for feel in FEELS {
        let (mut rig, outer, inner, at) = pressed_on_inner_of_a_flinging_outer(feel);
        let caught = outer.offset();
        finish_drag(&mut rig, at, Vec2::new(0.0, -100.0));
        assert_eq!(outer.offset(), caught, "{feel:?}: outer");
        assert_eq!(inner.offset(), 0.0, "{feel:?}: inner");
        assert_whole_press(&rig.take_phases(), &format!("{feel:?}"));
    }
}

/// The inner rests at its leading edge: `Clamping` cannot consume a drag back
/// toward the start, so the outer takes it; `Bouncing` can, so it does not.
#[test]
fn a_moving_outer_takes_a_drag_only_an_inner_clamping_surface_cannot_consume() {
    for feel in FEELS {
        let (mut rig, outer, inner, at) = pressed_on_inner_of_a_flinging_outer(feel);
        let caught = outer.offset();
        finish_drag(&mut rig, at, Vec2::new(0.0, 100.0));
        assert_eq!(inner.offset(), 0.0, "{feel:?}: inner");
        match feel {
            Feel::Clamping => {
                assert!(outer.offset() < caught, "the outer scrolls back");
                assert_taken_over(&rig.take_phases(), "Clamping");
            }
            Feel::Bouncing => {
                assert_eq!(outer.offset(), caught, "Bouncing: outer");
                assert_whole_press(&rig.take_phases(), "Bouncing");
            }
        }
    }
}

/// A tap that stops a page animation leaves the view between pages and at
/// rest, so it stands down for the claimant and nothing snaps it back.
#[test]
fn a_page_view_stopped_between_pages_stays_there_under_an_exclusive_claimant() {
    let controller = PageController::new();
    let driven = controller.clone();
    let mut rig = Rig::new(move || {
        let claim = Claim::Exclusive(DragAxes::HORIZONTAL);
        any(page_view((Steer(claim), Steer(claim), Steer(claim))).controller(driven.clone()))
    });
    let slow = AnimateTo {
        duration_ms: 1000.0,
        curve: Curve::Linear,
    };
    controller.animate_to_page(1, slow);
    for _ in 0..30 {
        rig.frame();
    }
    let at = Point::new(100.0, 200.0);
    rig.pointer(PointerPhase::Down, at);
    rig.pointer(PointerPhase::Up, at);
    let stopped = controller.page();
    assert!(stopped > 0.0 && stopped < 1.0, "between pages: {stopped}");
    rig.take_phases();

    rig.drag(Point::new(150.0, 200.0), Vec2::new(-100.0, 0.0));
    for _ in 0..60 {
        rig.frame();
    }
    assert_eq!(controller.page(), stopped, "nothing snaps it");
    assert_whole_press(&rig.take_phases(), "the claimant has the drag");

    controller.animate_to_page(1, slow);
    for _ in 0..90 {
        rig.frame();
    }
    assert_eq!(controller.page(), 1.0, "a programmatic move still snaps");
}
