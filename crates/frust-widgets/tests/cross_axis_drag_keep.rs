//! A child with a vertical or horizontal drag inside a scroll surface that
//! scrolls across that drag's axis. Once the child's drag is recognised the
//! surface stays out until the press ends, however far the finger drifts
//! along the surface's own axis. Before that the surface arbitrates as ever:
//! whichever slop is crossed first wins, and a `Move` that crosses both is
//! the surface's.
//!
//! `ScrollView` scrolls vertically only, so the horizontal surface here is a
//! `custom_scroll_view` along the horizontal axis; both run on the same
//! gesture core. Every frame is a full rebuild, layout and paint on a
//! `RenderRoot`.

use frust_core::event::PointerId;
use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, FrameTime, InputEvent, LayoutCtx, PaintCtx,
    PaintScene, PointerButton, PointerEvent, PointerPhase, RenderRoot, ScrollAxis, View, Widget,
    any,
};
use frust_widgets::{
    Clamping, GestureDetector, GestureDetectorView, ScrollController, column, custom_scroll_view,
    list_view, pan_zoom, pinch_detector, scroll_view,
};
use kurbo::{Point, Size, Vec2};

const WINDOW: Size = Size::new(400.0, 400.0);
/// The child's side along the surface's axis; blank content follows it.
const CHILD: f64 = 250.0;
/// The blank content's extent: every surface has plenty to scroll.
const BLANK: f64 = 2000.0;
/// A press on the child, with room to move up and left.
const ON_CHILD: Point = Point::new(200.0, 200.0);
/// A press on the blank content, right of (or below) the child.
const ON_BLANK: Point = Point::new(350.0, 350.0);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scene {
    /// A vertical-drag child in a horizontal surface.
    VerticalInHorizontal,
    PanInHorizontal,
    TapInHorizontal,
    /// A vertical drag and a followed long press on one child.
    LongPressAndDragInHorizontal,
    /// A vertical-drag detector around a followed long press around a pinch.
    DragOverLongPressOverPinch,
    /// A pinch around a vertical-drag child in a horizontal surface.
    PinchOverVertical,
    /// The same with a pan-zoom in the pinch's place.
    PanZoomOverVertical,
    /// A pinch around a horizontal-drag child in a vertical `ScrollView`.
    PinchOverHorizontal,
    /// A followed long press around a vertical-drag detector.
    LongPressOverDrag,
    /// A vertical-drag detector around another.
    DragOverDrag,
    HorizontalInScrollView,
    HorizontalInListView,
    VerticalInScrollView,
    /// A vertical-drag child in a horizontal surface in a vertical
    /// `ScrollView`, which may leave its edge drags to a detector.
    VerticalInBoth {
        outer_yields: bool,
    },
}

struct Log {
    /// The child's drag callbacks, without the updates.
    events: Vec<&'static str>,
    updates: u32,
    /// The sum of the updates' deltas.
    dragged: Vec2,
    long: Vec<&'static str>,
    long_moves: u32,
    /// What the pinch or the pan-zoom around the child reported.
    scales: u32,
    child_shown: bool,
}

impl Default for Log {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            updates: 0,
            dragged: Vec2::ZERO,
            long: Vec::new(),
            long_moves: 0,
            scales: 0,
            child_shown: true,
        }
    }
}

/// A leaf of a fixed size that paints nothing and takes no events.
#[derive(Clone, Copy)]
struct Block(Size);

impl View<Log> for Block {
    type Element = Block;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> Block {
        *self
    }

    fn rebuild(&self, _: &Self, element: &mut Block, _: &mut BuildCtx<'_>) -> ChangeFlags {
        *element = *self;
        ChangeFlags::NONE
    }
}

impl Widget for Block {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(self.0)
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
}

struct NullScene;

impl PaintScene for NullScene {
    fn fill_rect(&mut self, _origin: Point, _size: Size, _color: peniko::Color) {}
    fn draw_text(&mut self, _origin: Point, _text: &str) {}
}

fn on_update(log: &mut Log, delta: Vec2) {
    log.updates += 1;
    log.dragged += delta;
}

fn vertical(child: impl View<Log>) -> GestureDetectorView<Log> {
    GestureDetector::<Log, _>(child)
        .on_vertical_drag_start(|log: &mut Log, _| log.events.push("start"))
        .on_vertical_drag_update(|log: &mut Log, d| on_update(log, d.delta))
        .on_vertical_drag_end(|log: &mut Log, _| log.events.push("end"))
        .on_vertical_drag_cancel(|log: &mut Log| log.events.push("cancel"))
}

fn horizontal(child: impl View<Log>) -> GestureDetectorView<Log> {
    GestureDetector::<Log, _>(child)
        .on_horizontal_drag_start(|log: &mut Log, _| log.events.push("start"))
        .on_horizontal_drag_update(|log: &mut Log, d| on_update(log, d.delta))
        .on_horizontal_drag_end(|log: &mut Log, _| log.events.push("end"))
        .on_horizontal_drag_cancel(|log: &mut Log| log.events.push("cancel"))
}

fn pan(child: impl View<Log>) -> GestureDetectorView<Log> {
    GestureDetector::<Log, _>(child)
        .on_pan_start(|log: &mut Log, _| log.events.push("start"))
        .on_pan_update(|log: &mut Log, d| on_update(log, d.delta))
        .on_pan_end(|log: &mut Log, _| log.events.push("end"))
        .on_pan_cancel(|log: &mut Log| log.events.push("cancel"))
}

fn follow(detector: GestureDetectorView<Log>) -> GestureDetectorView<Log> {
    detector
        .on_long_press(|log: &mut Log| log.long.push("fire"))
        .on_long_press_move_update(|log: &mut Log, _| log.long_moves += 1)
        .on_long_press_end(|log: &mut Log, _| log.long.push("end"))
        .on_long_press_cancel(|log: &mut Log| log.long.push("cancel"))
}

fn child(scene: Scene) -> GestureDetectorView<Log> {
    let block = Block(Size::new(CHILD, CHILD));
    match scene {
        Scene::VerticalInHorizontal
        | Scene::PinchOverVertical
        | Scene::PanZoomOverVertical
        | Scene::LongPressOverDrag
        | Scene::DragOverDrag
        | Scene::VerticalInScrollView
        | Scene::VerticalInBoth { .. } => vertical(block),
        Scene::PinchOverHorizontal
        | Scene::HorizontalInScrollView
        | Scene::HorizontalInListView => horizontal(block),
        Scene::PanInHorizontal => pan(block),
        Scene::TapInHorizontal => {
            GestureDetector::<Log, _>(block).on_tap(|log: &mut Log| log.events.push("tap"))
        }
        Scene::LongPressAndDragInHorizontal => follow(vertical(block)),
        Scene::DragOverLongPressOverPinch => vertical(follow(GestureDetector::<Log, _>(
            pinch_detector(block).on_scale(|_: &mut Log, _| {}),
        ))),
    }
}

/// The child, or a plain block once it left the tree, inside what the scene
/// keeps around it.
fn content(scene: Scene, shown: bool) -> AnyView<Log> {
    let child = if shown {
        any(child(scene))
    } else {
        any(Block(Size::new(CHILD, CHILD)))
    };
    match scene {
        Scene::PinchOverVertical | Scene::PinchOverHorizontal => {
            any(pinch_detector(child).on_scale(|log: &mut Log, _| log.scales += 1))
        }
        Scene::PanZoomOverVertical => {
            any(pan_zoom(child).on_transform(|log: &mut Log, _| log.scales += 1))
        }
        Scene::LongPressOverDrag => any(follow(GestureDetector::<Log, _>(child))),
        Scene::DragOverDrag => any(vertical(child)),
        _ => child,
    }
}

/// The surface along the scene's scroll axis holding `child` then blank
/// content.
fn body(
    scene: Scene,
    child: AnyView<Log>,
    inner: &ScrollController,
    outer: &ScrollController,
) -> AnyView<Log> {
    let blank = Block(Size::new(BLANK, BLANK));
    let across = |child: AnyView<Log>| {
        custom_scroll_view((child, blank))
            .axis(ScrollAxis::Horizontal)
            .physics(Clamping::new())
            .controller(inner.clone())
    };
    match scene {
        Scene::PinchOverHorizontal
        | Scene::HorizontalInScrollView
        | Scene::VerticalInScrollView => any(scroll_view(column().child(child).child(blank))
            .physics(Clamping::new())
            .controller(inner.clone())),
        Scene::VerticalInBoth { outer_yields } => {
            let row = frust_widgets::SizedBox::<Log>(Some(WINDOW.width), Some(CHILD))
                .child(across(child));
            let view = scroll_view(column().child(row).child(blank))
                .physics(Clamping::new())
                .controller(outer.clone());
            if outer_yields {
                any(view.yield_drag_at_edge())
            } else {
                any(view)
            }
        }
        _ => any(across(child)),
    }
}

/// The whole tree for `log`: the child leaves it once `child_shown` clears.
fn tree(
    scene: Scene,
    log: &Log,
    inner: &ScrollController,
    outer: &ScrollController,
) -> AnyView<Log> {
    if scene == Scene::HorizontalInListView {
        let shown = log.child_shown;
        return any(list_view(20, CHILD, move |index| {
            if index == 0 && shown {
                any(child(scene))
            } else {
                any(Block(Size::new(CHILD, CHILD)))
            }
        })
        .physics(Clamping::new())
        .controller(inner.clone()));
    }
    body(scene, content(scene, log.child_shown), inner, outer)
}

struct Harness {
    scene: Scene,
    /// The surface nearest the child.
    inner: ScrollController,
    /// The outer surface of [`Scene::VerticalInBoth`].
    outer: ScrollController,
    root: RenderRoot<Log, AnyView<Log>>,
    log: Log,
    clock_ms: f64,
    at: Point,
}

impl Harness {
    fn new(scene: Scene) -> Self {
        let mut harness = Self {
            scene,
            inner: ScrollController::new(),
            outer: ScrollController::new(),
            root: RenderRoot::new(),
            log: Log::default(),
            clock_ms: 0.0,
            at: Point::ZERO,
        };
        harness.frame();
        harness.frame();
        assert!(harness.inner.max_offset() > 0.0, "{scene:?} can scroll");
        harness
    }

    fn frame(&mut self) {
        let scene = self.scene;
        let (inner, outer) = (self.inner.clone(), self.outer.clone());
        let mut logic = move |log: &mut Log| tree(scene, log, &inner, &outer);
        self.root.rebuild(&mut logic, &mut self.log);
        self.root.layout(WINDOW);
        self.root.paint(
            &mut NullScene,
            FrameTime::from_nanos((self.clock_ms * 1_000_000.0) as u64),
        );
        self.clock_ms += 16.0;
    }

    fn pointer(&mut self, phase: PointerPhase, at: Point) {
        self.contact(0, phase, at);
        self.at = at;
        self.frame();
    }

    /// One event of finger `slot`, with no frame after it.
    fn contact(&mut self, slot: u32, phase: PointerPhase, at: Point) {
        let event = InputEvent::PointerContact {
            pointer_id: PointerId::touch(slot),
            event: PointerEvent {
                phase,
                position: at,
                button: PointerButton::Primary,
            },
        };
        self.root.event(&mut self.log, &event);
    }

    fn down(&mut self, at: Point) {
        self.pointer(PointerPhase::Down, at);
    }

    /// Move the finger by `by` in `steps` equal Moves, a frame after each.
    fn drag(&mut self, by: Vec2, steps: u32) {
        let from = self.at;
        for step in 1..=steps {
            let part = f64::from(step) / f64::from(steps);
            self.pointer(PointerPhase::Move, from + by * part);
        }
    }

    fn up(&mut self) {
        self.pointer(PointerPhase::Up, self.at);
    }

    /// Hold the finger still past the long-press threshold.
    fn hold(&mut self) {
        for _ in 0..50 {
            self.frame();
        }
    }

    /// A new press on the blank content, dragged along the inner surface's
    /// axis, scrolls it.
    fn assert_next_press_scrolls(&mut self, along: Vec2, what: &str) {
        let before = self.inner.offset();
        self.down(ON_BLANK);
        self.drag(along, 8);
        self.up();
        assert!(self.inner.offset() > before, "{what}: the surface scrolls");
    }
}

const UP: Vec2 = Vec2::new(0.0, -40.0);
const LEFT: Vec2 = Vec2::new(-40.0, 0.0);

#[test]
fn a_recognised_vertical_drag_survives_sideways_drift() {
    let mut h = Harness::new(Scene::VerticalInHorizontal);
    h.down(ON_CHILD);
    h.drag(UP, 4);
    assert_eq!(h.log.events, ["start"]);
    let updates = h.log.updates;
    h.drag(Vec2::new(-40.0, -60.0), 6);
    assert_eq!(h.log.updates, updates + 6, "every Move reaches the drag");
    h.up();
    h.frame();
    assert_eq!(h.log.events, ["start", "end"]);
    // The slop is crossed at 20 px; the rest of the 100 px is reported.
    assert!((h.log.dragged.y + 80.0).abs() < 1e-6, "{}", h.log.dragged);
    assert_eq!(h.inner.offset(), 0.0);
    h.assert_next_press_scrolls(LEFT, "after Up");
}

#[test]
fn a_sideways_drag_from_the_child_still_scrolls() {
    let mut h = Harness::new(Scene::VerticalInHorizontal);
    h.down(ON_CHILD);
    h.drag(LEFT, 4);
    h.drag(UP, 4);
    h.up();
    h.frame();
    assert!(h.inner.offset() > 0.0);
    assert!(h.log.events.is_empty(), "{:?}", h.log.events);
}

/// A swipe of 62 px, 30 degrees off one axis, in six Moves: one slop is
/// crossed on the third, the other not before the fourth.
#[test]
fn a_short_diagonal_swipe_goes_to_the_slop_crossed_first() {
    let long = -62.0 * 30f64.to_radians().cos();
    let short = -62.0 * 30f64.to_radians().sin();

    let mut h = Harness::new(Scene::VerticalInHorizontal);
    h.down(ON_CHILD);
    h.drag(Vec2::new(short, long), 6);
    h.up();
    h.frame();
    assert_eq!(h.log.events, ["start", "end"], "the vertical slop first");
    assert_eq!(h.log.updates, 3);
    assert_eq!(h.inner.offset(), 0.0);

    let mut h = Harness::new(Scene::VerticalInHorizontal);
    h.down(ON_CHILD);
    h.drag(Vec2::new(long, short), 6);
    h.up();
    h.frame();
    assert!(h.log.events.is_empty(), "the horizontal slop first");
    assert!(h.inner.offset() > 0.0);
}

/// The surface sees each Move before the child does, so one Move across both
/// slops is the surface's, however vertical it is.
#[test]
fn one_move_across_both_slops_is_the_surfaces() {
    let mut h = Harness::new(Scene::VerticalInHorizontal);
    h.down(ON_CHILD);
    h.drag(Vec2::new(-20.0, -60.0), 1);
    h.drag(LEFT, 4);
    h.up();
    h.frame();
    assert!(h.log.events.is_empty(), "{:?}", h.log.events);
    assert!(h.inner.offset() > 0.0);
}

#[test]
fn a_recognised_horizontal_drag_survives_vertical_drift() {
    for scene in [Scene::HorizontalInScrollView, Scene::HorizontalInListView] {
        let mut h = Harness::new(scene);
        h.down(ON_CHILD);
        h.drag(LEFT, 4);
        h.drag(Vec2::new(-60.0, -40.0), 6);
        h.up();
        h.frame();
        assert_eq!(h.log.events, ["start", "end"], "{scene:?}");
        assert!((h.log.dragged.x + 80.0).abs() < 1e-6, "{scene:?}");
        assert_eq!(h.inner.offset(), 0.0, "{scene:?}");
        h.assert_next_press_scrolls(UP, "after Up");

        let mut h = Harness::new(scene);
        h.down(ON_CHILD);
        h.drag(UP, 4);
        h.up();
        h.frame();
        assert!(h.log.events.is_empty(), "{scene:?}");
        assert!(h.inner.offset() > 0.0, "{scene:?}: a vertical drag scrolls");
    }
}

/// The outer surface runs along the child's own axis, so its rule is the
/// same-axis one: it takes the vertical drag at the slop, before the child's
/// recogniser sees that Move, and the child's drag never starts. The
/// horizontal surface between them never scrolls.
#[test]
fn an_outer_surface_along_the_drag_takes_it_as_before() {
    let mut h = Harness::new(Scene::VerticalInBoth {
        outer_yields: false,
    });
    h.down(ON_CHILD);
    h.drag(UP, 4);
    h.drag(Vec2::new(-40.0, -60.0), 6);
    assert!(h.log.events.is_empty(), "{:?}", h.log.events);
    assert_eq!(h.outer.offset(), 80.0);
    assert_eq!(h.inner.offset(), 0.0);
}

/// An outer surface that leaves the pull at its top edge to the content lets
/// the child's drag start. The horizontal surface then stays out; the outer
/// one stays out too, even once the finger turns back up, by its own rule: a
/// yield lasts the press (scroll_edge_yield.rs,
/// `the_decision_holds_for_the_whole_gesture`).
#[test]
fn both_surfaces_stay_out_of_a_drag_the_outer_one_yielded() {
    let mut h = Harness::new(Scene::VerticalInBoth { outer_yields: true });
    h.down(ON_CHILD);
    h.drag(-UP, 4);
    assert_eq!(h.log.events, ["start"]);
    h.drag(LEFT, 4);
    h.drag(UP * 3.0, 12);
    h.up();
    h.frame();
    assert_eq!(h.log.events, ["start", "end"]);
    assert_eq!(h.inner.offset(), 0.0, "the horizontal surface");
    assert_eq!(h.outer.offset(), 0.0, "the vertical surface");
}

/// The same-axis expectation of the scroll view test in gesture.rs: no start,
/// no cancel, no end.
#[test]
fn a_surface_along_the_drag_still_wins_it() {
    let mut h = Harness::new(Scene::VerticalInScrollView);
    h.down(ON_CHILD);
    h.drag(UP, 4);
    h.drag(LEFT, 4);
    h.up();
    h.frame();
    assert!(h.log.events.is_empty(), "{:?}", h.log.events);
    assert!(h.inner.offset() > 0.0);
}

#[test]
fn a_started_pan_still_loses_the_press_to_the_surface() {
    let mut h = Harness::new(Scene::PanInHorizontal);
    h.down(ON_CHILD);
    h.drag(UP, 4);
    assert_eq!(h.log.events, ["start"]);
    h.drag(LEFT, 4);
    h.up();
    h.frame();
    assert_eq!(h.log.events, ["start", "cancel"]);
    assert!(h.inner.offset() > 0.0);
}

#[test]
fn a_tap_detector_holds_no_surface_off() {
    let mut h = Harness::new(Scene::TapInHorizontal);
    h.down(ON_CHILD);
    h.drag(UP, 4);
    h.drag(LEFT, 4);
    h.up();
    assert!(h.log.events.is_empty());
    assert!(h.inner.offset() > 0.0);
}

#[test]
fn the_surface_scrolls_again_after_a_cancel() {
    let mut h = Harness::new(Scene::VerticalInHorizontal);
    h.down(ON_CHILD);
    h.drag(UP, 4);
    h.pointer(PointerPhase::Cancel, h.at);
    h.frame();
    assert_eq!(h.log.events, ["start", "cancel"]);
    h.assert_next_press_scrolls(LEFT, "after Cancel");
}

#[test]
fn the_surface_scrolls_on_a_second_down_with_no_up() {
    let mut h = Harness::new(Scene::VerticalInHorizontal);
    h.down(ON_CHILD);
    h.drag(UP, 4);
    // Straight into the next press: this Down follows no Up.
    h.assert_next_press_scrolls(LEFT, "after a second Down");
}

#[test]
fn the_surface_scrolls_again_once_the_child_is_removed_mid_drag() {
    let mut h = Harness::new(Scene::VerticalInHorizontal);
    h.down(ON_CHILD);
    h.drag(UP, 4);
    h.log.child_shown = false;
    h.frame();
    assert_eq!(h.log.events, ["start", "cancel"]);
    h.drag(LEFT, 4);
    h.up();
    assert!(
        h.inner.offset() > 0.0,
        "the same press is the surface's again"
    );
    h.assert_next_press_scrolls(LEFT, "after the removal");
}

/// One child with both wired: a fired long press keeps the press, so no drag
/// starts, and the surface stays out until the Up.
#[test]
fn a_followed_long_press_then_a_drag_holds_the_surface_off_until_up() {
    let mut h = Harness::new(Scene::LongPressAndDragInHorizontal);
    h.down(ON_CHILD);
    h.hold();
    assert_eq!(h.log.long, ["fire"]);
    h.drag(UP, 4);
    h.drag(LEFT, 4);
    h.up();
    h.frame();
    assert_eq!(h.log.long, ["fire", "end"]);
    assert_eq!(h.log.long_moves, 8);
    assert!(h.log.events.is_empty(), "{:?}", h.log.events);
    assert_eq!(h.inner.offset(), 0.0);
    h.assert_next_press_scrolls(LEFT, "after Up");

    // The reverse: a recognised drag held still never long-presses.
    let mut h = Harness::new(Scene::LongPressAndDragInHorizontal);
    h.down(ON_CHILD);
    h.drag(UP, 4);
    h.hold();
    h.drag(LEFT, 4);
    h.up();
    h.frame();
    assert!(h.log.long.is_empty(), "{:?}", h.log.long);
    assert_eq!(h.log.events, ["start", "end"]);
    assert_eq!(h.inner.offset(), 0.0);
    h.assert_next_press_scrolls(LEFT, "after Up");
}

/// Two detectors and a pinch share the surface's one veto. A second finger
/// ends the long press and its lift clears the pinch's veto, both while the
/// drag still needs the surface to stay out.
#[test]
fn a_long_press_or_pinch_that_ends_first_leaves_the_drags_veto_up() {
    let mut h = Harness::new(Scene::DragOverLongPressOverPinch);
    h.down(ON_CHILD);
    h.hold();
    h.drag(UP, 4);
    assert_eq!(h.log.long, ["fire"]);
    assert_eq!(h.log.events, ["start"], "the outer detector drags");
    let second = ON_CHILD + Vec2::new(20.0, 20.0);
    h.contact(1, PointerPhase::Down, second);
    assert_eq!(h.log.long, ["fire", "cancel"], "a second finger ends it");
    h.contact(1, PointerPhase::Up, second);
    h.drag(LEFT, 4);
    h.up();
    h.frame();
    assert_eq!(h.log.events, ["start", "end"]);
    assert_eq!(h.inner.offset(), 0.0);
    h.assert_next_press_scrolls(LEFT, "after Up");
}

/// A pinch or pan-zoom around the child begins during the child's drag, along
/// `drag`, and cancels it. The two-finger gesture still needs the surface to
/// stay out while its first finger alone travels `along` the surface's axis.
fn assert_a_stolen_drag_leaves_the_pinch_its_veto(scene: Scene, drag: Vec2, along: Vec2) {
    let mut h = Harness::new(scene);
    h.down(ON_CHILD);
    h.drag(drag, 4);
    assert_eq!(h.log.events, ["start"], "{scene:?}");
    let second = ON_CHILD + Vec2::new(30.0, 30.0);
    h.contact(1, PointerPhase::Down, second);
    h.drag(along, 1);
    h.frame();
    assert_eq!(h.log.events, ["start", "cancel"], "{scene:?}: stolen");
    for step in 1..=4 {
        let scales = h.log.scales;
        h.drag(along * 0.5, 1);
        assert_eq!(h.inner.offset(), 0.0, "{scene:?}: scrolled, step {step}");
        assert!(h.log.scales > scales, "{scene:?}: no update, step {step}");
    }
    h.up();
    h.contact(1, PointerPhase::Up, second);
    h.assert_next_press_scrolls(along, "after the pinch");
}

#[test]
fn a_pinch_that_steals_a_vertical_drag_keeps_the_surface_out() {
    assert_a_stolen_drag_leaves_the_pinch_its_veto(Scene::PinchOverVertical, UP, LEFT);
}

#[test]
fn a_pinch_that_steals_a_horizontal_drag_keeps_the_scroll_view_out() {
    assert_a_stolen_drag_leaves_the_pinch_its_veto(Scene::PinchOverHorizontal, LEFT, UP);
}

#[test]
fn a_pan_zoom_that_steals_a_drag_keeps_the_surface_out() {
    assert_a_stolen_drag_leaves_the_pinch_its_veto(Scene::PanZoomOverVertical, UP, LEFT);
}

/// The pinch keeps the second finger to itself, so the detector beneath never
/// hears it come or go.
#[test]
fn a_second_finger_tapping_a_pinch_above_leaves_the_drag_running() {
    let mut h = Harness::new(Scene::PinchOverVertical);
    h.down(ON_CHILD);
    h.drag(UP, 4);
    let second = ON_CHILD + Vec2::new(30.0, 30.0);
    h.contact(1, PointerPhase::Down, second);
    h.contact(1, PointerPhase::Up, second);
    let updates = h.log.updates;
    h.drag(LEFT, 1);
    h.drag(UP, 4);
    assert_eq!(h.log.updates, updates + 5, "every Move reaches the drag");
    h.up();
    h.frame();
    assert_eq!(h.log.events, ["start", "end"]);
    assert_eq!(h.inner.offset(), 0.0);
    h.assert_next_press_scrolls(LEFT, "after Up");
}

/// The first Move after the removal already crosses the surface's slop, and
/// the surface sees it before the long press could raise anything again.
#[test]
fn removing_a_dragging_child_leaves_the_long_press_its_veto() {
    let mut h = Harness::new(Scene::LongPressOverDrag);
    h.down(ON_CHILD);
    h.hold();
    h.drag(UP, 4);
    assert_eq!(h.log.long, ["fire"]);
    assert_eq!(h.log.events, ["start"], "the inner detector drags");
    h.log.child_shown = false;
    h.frame();
    assert_eq!(h.log.events, ["start", "cancel"]);
    let moves = h.log.long_moves;
    h.drag(LEFT, 1);
    h.drag(LEFT, 4);
    assert_eq!(h.log.long_moves, moves + 5);
    h.up();
    h.frame();
    assert_eq!(h.log.long, ["fire", "end"]);
    assert_eq!(h.inner.offset(), 0.0);
    h.assert_next_press_scrolls(LEFT, "after Up");
}

#[test]
fn removing_the_inner_of_two_drags_leaves_the_outer_its_hold() {
    let mut h = Harness::new(Scene::DragOverDrag);
    h.down(ON_CHILD);
    h.drag(UP, 4);
    assert_eq!(h.log.events, ["start", "start"], "both detectors drag");
    h.log.child_shown = false;
    h.frame();
    assert_eq!(h.log.events, ["start", "start", "cancel"]);
    let updates = h.log.updates;
    h.drag(LEFT, 1);
    h.drag(LEFT, 4);
    assert_eq!(h.log.updates, updates + 5, "the outer drag goes on");
    h.up();
    h.frame();
    assert_eq!(h.log.events, ["start", "start", "cancel", "end"]);
    assert_eq!(h.inner.offset(), 0.0);
    h.assert_next_press_scrolls(LEFT, "after Up");
}
