//! A horizontal `page_view` inside a vertical host: a vertical `scroll_view`,
//! or a `GestureDetector` that defers to nested drags. The scroll claim a
//! surface writes on `Down` carries no axis, so this pins that a cross-axis
//! surface never leaves its registration where a vertical host would read it:
//! a vertical drag goes to the host, a horizontal drag pages.
//!
//! It also pins a limit of the opt-in. The detector's horizontal recognizer
//! reads no scroll claim and the pager hides its own-axis drag claim, so a
//! horizontal drag starts that recognizer while the pager pages: both act.
//!
//! Every frame is a full rebuild, layout and paint on a `RenderRoot`.

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, FrameTime, InputEvent, LayoutCtx, PaintCtx, PaintScene,
    PointerButton, PointerEvent, PointerPhase, RenderRoot, View, Widget,
};
use frust_widgets::{
    GestureDetector, GestureDetectorView, PageController, ScrollController, SizedBox, page_view,
    scroll_view,
};
use kurbo::{Point, Size};

const WINDOW: Size = Size::new(200.0, 400.0);
const PAGE_HEIGHT: f64 = 200.0;
const CONTENT_HEIGHT: f64 = 1200.0;
const PRESS: Point = Point::new(100.0, 100.0);
const TRAVEL: f64 = 120.0;

#[derive(Default)]
struct Log {
    v_starts: u32,
    h_starts: u32,
}

struct Block;

struct BlockWidget;

impl View<Log> for Block {
    type Element = BlockWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> BlockWidget {
        BlockWidget
    }

    fn rebuild(&self, _: &Self, _: &mut BlockWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl Widget for BlockWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(bc.max().width, PAGE_HEIGHT))
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
}

struct NullScene;

impl PaintScene for NullScene {
    fn fill_rect(&mut self, _origin: Point, _size: Size, _color: peniko::Color) {}
    fn draw_text(&mut self, _origin: Point, _text: &str) {}
}

/// The pages: three blocks, 200 px tall, at the top of the content.
fn pages(pager: &PageController) -> impl View<Log> + use<> {
    SizedBox(None, Some(PAGE_HEIGHT))
        .child(page_view::<Log, _>((Block, Block, Block)).controller(pager.clone()))
}

fn content(pager: &PageController) -> impl View<Log> + use<> {
    SizedBox(None, Some(CONTENT_HEIGHT)).child(pages(pager))
}

type Scene = GestureDetectorView<Log>;

/// Which fixture: a vertical scroll around the pages, or a detector with a
/// vertical drag opted into deferring to nested drags around them.
#[derive(Clone, Copy, PartialEq)]
enum Host {
    Scroll,
    Detector,
}

struct Harness {
    host: Host,
    scroll: ScrollController,
    pager: PageController,
    root: RenderRoot<Log, Scene>,
    log: Log,
    clock_ms: f64,
}

impl Harness {
    fn new(host: Host) -> Self {
        let mut harness = Self {
            host,
            scroll: ScrollController::new(),
            pager: PageController::new(),
            root: RenderRoot::new(),
            log: Log::default(),
            clock_ms: 0.0,
        };
        harness.frame();
        harness.frame();
        harness
    }

    fn frame(&mut self) {
        let host = self.host;
        let scroll = self.scroll.clone();
        let pager = self.pager.clone();
        let mut logic = move |_: &mut Log| {
            // The outer detector is only a root-type adapter in the scroll
            // fixture: with no drag callback wired it takes no part.
            let detector = GestureDetector::<Log, _>(match host {
                Host::Scroll => {
                    frust_core::any(scroll_view(content(&pager)).controller(scroll.clone()))
                }
                Host::Detector => frust_core::any(content(&pager)),
            });
            match host {
                Host::Scroll => detector,
                Host::Detector => detector
                    .defer_to_nested_drags()
                    .on_vertical_drag_start(|log: &mut Log, _| log.v_starts += 1)
                    .on_horizontal_drag_start(|log: &mut Log, _| log.h_starts += 1),
            }
        };
        self.root.rebuild(&mut logic, &mut self.log);
        self.root.layout(WINDOW);
        let mut sink = NullScene;
        self.root.paint(
            &mut sink,
            FrameTime::from_nanos((self.clock_ms * 1_000_000.0) as u64),
        );
        self.clock_ms += 16.0;
    }

    fn pointer(&mut self, phase: PointerPhase, at: Point) {
        self.root.event(
            &mut self.log,
            &InputEvent::Pointer(PointerEvent {
                phase,
                position: at,
                button: PointerButton::Primary,
            }),
        );
    }

    /// A steady drag of `(dx, dy)` finger px from [`PRESS`] in 10 px steps.
    fn drag(&mut self, dx: f64, dy: f64) {
        self.pointer(PointerPhase::Down, PRESS);
        self.frame();
        let steps = (dx.abs().max(dy.abs()) / 10.0).round() as usize;
        for step in 1..=steps {
            let f = step as f64 / steps as f64;
            self.pointer(
                PointerPhase::Move,
                Point::new(PRESS.x + dx * f, PRESS.y + dy * f),
            );
            self.frame();
        }
        self.pointer(PointerPhase::Up, Point::new(PRESS.x + dx, PRESS.y + dy));
        for _ in 0..90 {
            self.frame();
            self.root.event(&mut self.log, &InputEvent::Housekeeping);
        }
    }
}

#[test]
fn a_vertical_drag_on_the_pages_scrolls_the_outer_and_does_not_page() {
    let mut h = Harness::new(Host::Scroll);
    assert!(
        h.scroll.max_offset() > 0.0,
        "the outer has something to scroll"
    );
    h.drag(0.0, -TRAVEL);
    assert!(
        h.scroll.offset() > 0.0,
        "the outer scrolled (at {})",
        h.scroll.offset()
    );
    assert!(
        h.pager.page().abs() < 1e-6,
        "no paging (at {})",
        h.pager.page()
    );
}

#[test]
fn a_horizontal_drag_on_the_pages_pages_and_does_not_scroll_the_outer() {
    let mut h = Harness::new(Host::Scroll);
    h.drag(-TRAVEL, 0.0);
    assert!(h.pager.page() > 0.5, "paged (at {})", h.pager.page());
    assert!(
        h.scroll.offset().abs() < 1e-6,
        "the outer did not scroll (at {})",
        h.scroll.offset()
    );
}

#[test]
fn a_vertical_drag_on_the_pages_starts_an_opted_in_vertical_detector() {
    let mut h = Harness::new(Host::Detector);
    h.drag(0.0, -TRAVEL);
    assert_eq!(h.log.v_starts, 1, "the outer detector's drag started once");
    assert_eq!(h.log.h_starts, 0, "its horizontal recognizer stayed out");
    assert!(
        h.pager.page().abs() < 1e-6,
        "no paging (at {})",
        h.pager.page()
    );
}

/// The pager pages and the vertical recognizer stays out. The detector's own
/// horizontal recognizer still starts: the opt-in does not make a horizontal
/// drag defer to a horizontal pager.
#[test]
fn a_horizontal_drag_on_the_pages_pages_and_starts_no_vertical_detector_drag() {
    let mut h = Harness::new(Host::Detector);
    h.drag(-TRAVEL, 0.0);
    assert_eq!(h.log.v_starts, 0, "the vertical detector heard nothing");
    assert!(h.pager.page() > 0.5, "paged (at {})", h.pager.page());
    assert_eq!(
        h.log.h_starts, 1,
        "the horizontal recognizer starts alongside the pager"
    );
}
