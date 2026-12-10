//! Scroll-in-scroll with no detector anywhere: a long scroll around a scroll
//! whose content fits, around a long scroll. The middle scroll has nothing
//! to scroll, so its own claim report is unregistered and it hands the
//! inner scroll's report up to the ambient scroll-claim host. Every frame is
//! a full rebuild, layout and paint on a `RenderRoot`.

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, FrameTime, InputEvent, LayoutCtx, PaintCtx, PaintScene,
    PointerButton, PointerEvent, PointerPhase, RenderRoot, View, Widget,
};
use frust_widgets::{Clamping, ScrollController, ScrollView, SizedBox, column, scroll_view};
use kurbo::{Point, Size};

const WINDOW: Size = Size::new(200.0, 400.0);
const LONG: f64 = 2000.0;
const PRESS_Y: f64 = 200.0;
const TRAVEL: f64 = 120.0;

struct Block {
    height: f64,
}

struct BlockWidget {
    height: f64,
}

impl View<()> for Block {
    type Element = BlockWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> BlockWidget {
        BlockWidget {
            height: self.height,
        }
    }

    fn rebuild(&self, _: &Self, _: &mut BlockWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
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

struct Harness {
    outer: ScrollController,
    inner: ScrollController,
    root: RenderRoot<(), ScrollView<()>>,
    clock_ms: f64,
}

fn tree(outer: &ScrollController, inner: &ScrollController) -> ScrollView<()> {
    let inner_scroll = scroll_view(Block { height: LONG })
        .physics(Clamping::new())
        .controller(inner.clone());
    let middle = scroll_view(SizedBox::<()>(None, Some(WINDOW.height)).child(inner_scroll))
        .physics(Clamping::new())
        .controller(ScrollController::new());
    scroll_view(column().child(middle).child(Block { height: LONG }))
        .physics(Clamping::new())
        .controller(outer.clone())
}

impl Harness {
    fn new() -> Self {
        let mut h = Self {
            outer: ScrollController::new(),
            inner: ScrollController::new(),
            root: RenderRoot::new(),
            clock_ms: 0.0,
        };
        h.frame();
        h.frame();
        h
    }

    fn frame(&mut self) {
        let (outer, inner) = (self.outer.clone(), self.inner.clone());
        let mut logic = move |_: &mut ()| tree(&outer, &inner);
        self.root.rebuild(&mut logic, &mut ());
        self.root.layout(WINDOW);
        self.root.paint(
            &mut NullScene,
            FrameTime::from_nanos((self.clock_ms * 1_000_000.0) as u64),
        );
        self.clock_ms += 16.0;
    }

    fn pointer(&mut self, phase: PointerPhase, y: f64) {
        self.root.event(
            &mut (),
            &InputEvent::Pointer(PointerEvent {
                phase,
                position: Point::new(100.0, y),
                button: PointerButton::Primary,
            }),
        );
    }

    fn scroll_inner_to(&mut self, offset: f64) {
        self.inner.jump_to(offset);
        for _ in 0..3 {
            self.frame();
            self.root.event(&mut (), &InputEvent::Housekeeping);
        }
    }

    /// A steady drag of `dy` finger px (positive = finger down).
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
        self.frame();
    }
}

#[test]
fn a_drag_over_an_inner_scroll_mid_content_moves_only_the_inner_scroll() {
    let mut h = Harness::new();
    h.scroll_inner_to(500.0);
    h.drag(-TRAVEL);
    assert!(
        h.inner.offset() > 500.0,
        "the inner scroll moved (at {})",
        h.inner.offset()
    );
    assert_eq!(h.outer.offset(), 0.0, "the outer scroll stayed put");
}

#[test]
fn a_drag_the_inner_scroll_cannot_consume_moves_the_outer_scroll() {
    let mut h = Harness::new();
    h.scroll_inner_to(LONG - WINDOW.height);
    let inner_at_end = h.inner.offset();
    h.drag(-TRAVEL);
    assert_eq!(
        h.inner.offset(),
        inner_at_end,
        "the inner scroll is at its end and cannot take a finger-up drag"
    );
    assert!(
        h.outer.offset() > 0.0,
        "the outer scroll takes the drag the inner refused (at {})",
        h.outer.offset()
    );
}
