//! An outer `GestureDetector` with a vertical drag wired around a widget that
//! takes vertical drags of its own: another detector, a `pan_zoom`, a scroll
//! view, or a custom widget that claims the drag through `claim_drag`.
//!
//! These pin what one vertical drag past the slop does today: the outer
//! detector starts its drag once, whatever sits below it and whatever that
//! widget claims. Every frame is a full rebuild, layout and paint on a
//! `RenderRoot`.

use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, FrameTime, InputEvent,
    LayoutCtx, PaintCtx, PaintScene, PointerButton, PointerEvent, PointerPhase, RenderRoot, View,
    Widget, any,
};
use frust_widgets::{
    Clamping, DragAxes, GestureDetector, GestureDetectorView, claim_drag, pan_zoom, scroll_view,
};
use kurbo::{Point, Size};

const WINDOW: Size = Size::new(200.0, 400.0);
/// Where the drag's `Down` lands.
const PRESS_Y: f64 = 200.0;
/// The finger travel of the drag, well past every slop.
const TRAVEL: f64 = 120.0;

/// What sits under the outer detector.
#[derive(Clone, Copy, Debug)]
enum Inner {
    VerticalDetector,
    PanDetector,
    PanZoom,
    ScrollView,
    Claimant,
}

const INNERS: [Inner; 5] = [
    Inner::VerticalDetector,
    Inner::PanDetector,
    Inner::PanZoom,
    Inner::ScrollView,
    Inner::Claimant,
];

/// What the app saw.
#[derive(Default)]
struct Log {
    outer_starts: u32,
    inner_starts: u32,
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

/// The outer detector, counting its drag starts, around `inner`.
fn outer(inner: Inner) -> GestureDetectorView<Log> {
    let body: AnyView<Log> = match inner {
        Inner::VerticalDetector => any(GestureDetector::<Log, _>(Block::plain(WINDOW.height))
            .on_vertical_drag_start(|log: &mut Log, _| log.inner_starts += 1)),
        Inner::PanDetector => any(GestureDetector::<Log, _>(Block::plain(WINDOW.height))
            .on_pan_start(|log: &mut Log, _| log.inner_starts += 1)),
        Inner::PanZoom => any(pan_zoom(Block::plain(WINDOW.height))),
        Inner::ScrollView => any(scroll_view(Block::plain(2000.0)).physics(Clamping::new())),
        Inner::Claimant => any(Block {
            height: WINDOW.height,
            claims: true,
        }),
    };
    GestureDetector::<Log, _>(body).on_vertical_drag_start(|log: &mut Log, _| log.outer_starts += 1)
}

struct Harness {
    inner: Inner,
    root: RenderRoot<Log, GestureDetectorView<Log>>,
    log: Log,
    clock_ms: f64,
}

impl Harness {
    fn new(inner: Inner) -> Self {
        let mut harness = Self {
            inner,
            root: RenderRoot::new(),
            log: Log::default(),
            clock_ms: 0.0,
        };
        harness.frame();
        harness.frame();
        harness
    }

    fn frame(&mut self) {
        let inner = self.inner;
        let mut logic = move |_: &mut Log| outer(inner);
        self.root.rebuild(&mut logic, &mut self.log);
        self.root.layout(WINDOW);
        self.root.paint(
            &mut NullScene,
            FrameTime::from_nanos((self.clock_ms * 1_000_000.0) as u64),
        );
        self.clock_ms += 16.0;
    }

    fn pointer(&mut self, phase: PointerPhase, y: f64) {
        let event = InputEvent::Pointer(PointerEvent {
            phase,
            position: Point::new(100.0, y),
            button: PointerButton::Primary,
        });
        self.root.event(&mut self.log, &event);
    }

    /// A steady finger-up drag of [`TRAVEL`] px in 10 px steps, a frame
    /// between each.
    fn drag_up(&mut self) {
        self.pointer(PointerPhase::Down, PRESS_Y);
        self.frame();
        let steps = (TRAVEL / 10.0) as usize;
        for step in 1..=steps {
            self.pointer(PointerPhase::Move, PRESS_Y - 10.0 * step as f64);
            self.frame();
        }
        self.pointer(PointerPhase::Up, PRESS_Y - TRAVEL);
        self.frame();
    }
}

#[test]
fn the_outer_detector_starts_once_over_every_nested_drag_taker() {
    for inner in INNERS {
        let mut harness = Harness::new(inner);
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
        let mut harness = Harness::new(inner);
        harness.drag_up();
        assert_eq!(harness.log.inner_starts, 1, "{inner:?}");
    }
}

#[test]
fn a_claim_outside_any_down_forward_changes_nothing() {
    claim_drag(DragAxes::BOTH);
    let mut harness = Harness::new(Inner::Claimant);
    harness.drag_up();
    assert_eq!(harness.log.outer_starts, 1);
}
