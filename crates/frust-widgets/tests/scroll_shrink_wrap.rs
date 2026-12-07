//! `ScrollView::shrink_wrap`: the viewport is as tall as its content, up to
//! the bound the parent gives it.
//!
//! Every fixture is a full rebuild -> layout -> paint on a `RenderRoot`, so the
//! layout skip is live: a stale viewport size after a content-only change
//! would show here as the root's size not following the content.

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, FrameTime, InputEvent, LayoutCtx, PaintCtx, PaintScene,
    PointerButton, PointerEvent, PointerPhase, RenderRoot, View, Widget,
};
use frust_widgets::{
    Clamping, Column, ConstrainedBox, ConstrainedBoxView, CrossAxisAlignment, ScrollController,
    ScrollView, ScrollbarShow, ScrollbarStyle, SizedBox, scroll_view,
};
use kurbo::{Point, Size};

const WINDOW: Size = Size::new(200.0, 400.0);

/// A fixed-height block that paints nothing.
struct Block {
    height: f64,
}

struct BlockWidget {
    height: f64,
}

impl View<Cfg> for Block {
    type Element = BlockWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> BlockWidget {
        BlockWidget {
            height: self.height,
        }
    }

    fn rebuild(&self, _p: &Self, e: &mut BlockWidget, _c: &mut BuildCtx<'_>) -> ChangeFlags {
        if e.height != self.height {
            e.height = self.height;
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

/// Counts the rounded rects painted (the scrollbar's track and thumb).
#[derive(Default)]
struct NullScene {
    rounded: usize,
}

impl PaintScene for NullScene {
    fn fill_rect(&mut self, _origin: Point, _size: Size, _color: peniko::Color) {}
    fn draw_text(&mut self, _origin: Point, _text: &str) {}
    fn fill_rounded_rect(
        &mut self,
        _origin: Point,
        _size: Size,
        _radius: f64,
        _color: peniko::Color,
    ) {
        self.rounded += 1;
    }
}

/// What the app decides each frame.
#[derive(Clone, Copy)]
struct Cfg {
    content: f64,
    shrink: bool,
    /// The parent's minimum height for the scroll view.
    min: f64,
}

struct Harness {
    controller: ScrollController,
    root: RenderRoot<Cfg, ConstrainedBoxView<Cfg>>,
    cfg: Cfg,
    clock_ms: f64,
    /// Rounded rects the last frame painted.
    bars: usize,
}

impl Harness {
    fn new(content: f64, shrink: bool) -> Self {
        Self {
            controller: ScrollController::new(),
            root: RenderRoot::new(),
            cfg: Cfg {
                content,
                shrink,
                min: 0.0,
            },
            clock_ms: 0.0,
            bars: 0,
        }
    }

    /// One frame; returns the root's (the scroll view's) size.
    fn frame(&mut self) -> Size {
        let controller = self.controller.clone();
        let mut logic = move |cfg: &mut Cfg| {
            ConstrainedBox::<Cfg>().min_height(cfg.min).child(
                scroll_view(Block {
                    height: cfg.content,
                })
                .physics(Clamping::new())
                .controller(controller.clone())
                .scrollbar(ScrollbarStyle::new(ScrollbarShow::Always))
                .shrink_wrap(cfg.shrink),
            )
        };
        let mut cfg = self.cfg;
        self.root.rebuild(&mut logic, &mut cfg);
        let size = self.root.layout(WINDOW);
        let mut scene = NullScene::default();
        self.root.paint(
            &mut scene,
            FrameTime::from_nanos((self.clock_ms * 1_000_000.0) as u64),
        );
        self.bars = scene.rounded;
        self.clock_ms += 16.0;
        size
    }
}

#[test]
fn off_fills_the_bound() {
    let mut h = Harness::new(100.0, false);
    assert_eq!(h.frame().height, WINDOW.height);
    assert_eq!(h.controller.max_offset(), 0.0);
}

#[test]
fn on_with_short_content_is_as_tall_as_the_content() {
    let mut h = Harness::new(100.0, true);
    assert_eq!(h.frame().height, 100.0);
    assert_eq!(h.controller.max_offset(), 0.0);
}

#[test]
fn on_with_tall_content_is_capped_at_the_bound() {
    let mut h = Harness::new(900.0, true);
    assert_eq!(h.frame().height, WINDOW.height);
    assert_eq!(h.controller.max_offset(), 900.0 - WINDOW.height);
}

#[test]
fn the_parents_minimum_is_respected() {
    let mut h = Harness::new(100.0, true);
    h.cfg.min = 150.0;
    assert_eq!(h.frame().height, 150.0);
    assert_eq!(h.controller.max_offset(), 0.0);
}

#[test]
fn content_growing_and_shrinking_across_the_cap_follows() {
    let mut h = Harness::new(100.0, true);
    assert_eq!(h.frame().height, 100.0);

    // Grows past the cap: the viewport stops at the bound and scrolling starts.
    h.cfg.content = 700.0;
    assert_eq!(h.frame().height, WINDOW.height);
    assert_eq!(h.controller.max_offset(), 300.0);

    // Scrolled to the end, the content shrinks but still overflows: the offset
    // stays valid.
    h.controller.jump_to(300.0);
    h.frame();
    assert_eq!(h.controller.offset(), 300.0);
    h.cfg.content = 500.0;
    assert_eq!(h.frame().height, WINDOW.height);
    assert_eq!(h.controller.max_offset(), 100.0);
    assert_eq!(h.controller.offset(), 100.0);

    // Shrinks below the cap: the offset clamps to 0 and the viewport shrinks.
    h.cfg.content = 120.0;
    assert_eq!(h.frame().height, 120.0);
    assert_eq!(h.controller.max_offset(), 0.0);
    assert_eq!(h.controller.offset(), 0.0);

    // And growing back out resizes again.
    h.cfg.content = 250.0;
    assert_eq!(h.frame().height, 250.0);
}

#[test]
fn toggling_the_flag_relayouts() {
    let mut h = Harness::new(100.0, false);
    assert_eq!(h.frame().height, WINDOW.height);
    h.cfg.shrink = true;
    assert_eq!(h.frame().height, 100.0);
    h.cfg.shrink = false;
    assert_eq!(h.frame().height, WINDOW.height);
}

#[test]
fn a_fitting_view_paints_no_scrollbar_and_an_overflowing_one_does() {
    let mut fits = Harness::new(100.0, true);
    fits.frame();
    assert_eq!(fits.controller.max_offset(), 0.0);
    assert_eq!(fits.bars, 0, "no scrollbar without a scroll extent");

    let mut overflows = Harness::new(900.0, true);
    overflows.frame();
    assert!(overflows.controller.max_offset() > 0.0);
    assert!(overflows.bars > 0, "a scrollbar once the content overflows");

    // The same view crossing the cap gains and loses the bar.
    let mut h = Harness::new(100.0, true);
    h.frame();
    assert_eq!(h.bars, 0);
    h.cfg.content = 900.0;
    h.frame();
    assert!(h.bars > 0);
    h.cfg.content = 100.0;
    h.frame();
    assert_eq!(h.bars, 0);
}

// --- A drag over a view with nothing to scroll ------------------------------

/// An outer scroll view over a shrink-wrapped inner one (`inner` tall) and a
/// long tail. A drag that starts on the inner one moves the outer one only
/// when the inner one has nothing to scroll.
struct Nested {
    outer: ScrollController,
    inner: ScrollController,
    root: RenderRoot<Cfg, ScrollView<Cfg>>,
    inner_content: f64,
    shrink: bool,
    clock_ms: f64,
}

impl Nested {
    fn new(inner_content: f64, shrink: bool) -> Self {
        let mut n = Self {
            outer: ScrollController::new(),
            inner: ScrollController::new(),
            root: RenderRoot::new(),
            inner_content,
            shrink,
            clock_ms: 0.0,
        };
        n.frame();
        n.frame();
        n
    }

    fn frame(&mut self) {
        let (outer, inner) = (self.outer.clone(), self.inner.clone());
        let content = self.inner_content;
        let shrink = self.shrink;
        let mut logic = move |_: &mut Cfg| {
            scroll_view(
                Column((
                    SizedBox::<Cfg>(None, Some(100.0)).child(
                        scroll_view(Block { height: content })
                            .physics(Clamping::new())
                            .controller(inner.clone())
                            .shrink_wrap(shrink),
                    ),
                    Block { height: 2000.0 },
                ))
                .cross_axis(CrossAxisAlignment::Stretch),
            )
            .physics(Clamping::new())
            .controller(outer.clone())
        };
        let mut cfg = Cfg {
            content,
            shrink: true,
            min: 0.0,
        };
        self.root.rebuild(&mut logic, &mut cfg);
        self.root.layout(WINDOW);
        self.root.paint(
            &mut NullScene::default(),
            FrameTime::from_nanos((self.clock_ms * 1_000_000.0) as u64),
        );
        self.clock_ms += 16.0;
    }

    fn drag_up(&mut self) {
        let at = |n: &mut Self, phase, y| {
            let mut cfg = Cfg {
                content: 0.0,
                shrink: true,
                min: 0.0,
            };
            n.root.event(
                &mut cfg,
                &InputEvent::Pointer(PointerEvent {
                    phase,
                    position: Point::new(100.0, y),
                    button: PointerButton::Primary,
                }),
            );
        };
        at(self, PointerPhase::Down, 30.0);
        self.frame();
        for step in 1..=10 {
            at(self, PointerPhase::Move, 30.0 - 4.0 * step as f64);
            self.frame();
        }
        at(self, PointerPhase::Up, -10.0);
        self.frame();
    }
}

/// With the flag on and content that fits, the drag falls through to the outer
/// scrollable.
#[test]
fn a_drag_over_a_fitting_view_reaches_the_outer_scrollable() {
    let mut n = Nested::new(60.0, true);
    assert_eq!(n.inner.max_offset(), 0.0);
    n.drag_up();
    assert!(
        n.outer.offset() > 0.0,
        "the outer scroll view took the drag (at {})",
        n.outer.offset()
    );
    assert_eq!(n.inner.offset(), 0.0);
}

/// The same setup with the flag off and overflowing content keeps the drag in
/// the inner view; this fails if the flag (or the overflow) were ignored.
#[test]
fn a_drag_over_an_overflowing_view_belongs_to_it() {
    for shrink in [false, true] {
        let mut n = Nested::new(600.0, shrink);
        assert!(n.inner.max_offset() > 0.0, "shrink {shrink}");
        n.drag_up();
        assert!(
            n.inner.offset() > 0.0,
            "the inner view scrolled (shrink {shrink})"
        );
        assert_eq!(
            n.outer.offset(),
            0.0,
            "the outer one stayed put (shrink {shrink})"
        );
    }
}
