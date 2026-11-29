//! `ItemStrip` through the public API: nested inside a vertical scroll view
//! it keeps the axis-aware drag claim of the viewport it composes, its
//! viewport and item run report their clip to the inspector, and it sizes
//! its cross axis inside a column or a row.

use std::cell::RefCell;
use std::rc::Rc;

use frust_core::{
    AnyView, DiscardScene, FrameTime, InputEvent, InspectDetail, PointerButton, PointerEvent,
    PointerPhase, RenderRoot, ScrollAxis, any,
};
use frust_widgets::{
    Column, ItemSnap, ItemStrip, Row, ScrollController, SizedBox, item_strip, scroll_view,
};
use kurbo::{Point, Rect, Size};

/// The harness's build closure.
type Logic = Box<dyn FnMut(&mut ()) -> AnyView<()>>;

/// A shell over any root view: rebuild, layout and paint per frame.
struct Harness {
    root: RenderRoot<(), AnyView<()>>,
    logic: Logic,
    window: Size,
    ms: f64,
}

impl Harness {
    fn new(window: Size, logic: impl FnMut(&mut ()) -> AnyView<()> + 'static) -> Self {
        let mut root = RenderRoot::new();
        root.set_layout_audit(std::env::var_os("FRUST_LAYOUT_AUDIT").is_some_and(|v| v != "0"));
        let mut harness = Self {
            root,
            logic: Box::new(logic),
            window,
            ms: 0.0,
        };
        harness.frames(3);
        harness
    }

    fn frame(&mut self) {
        self.root.rebuild(&mut self.logic, &mut ());
        self.root.layout(self.window);
        assert_eq!(self.root.layout_audit_mismatches(), 0, "layout audit");
        self.ms += 16.0;
        self.root.paint(
            &mut DiscardScene,
            FrameTime::from_nanos((self.ms * 1_000_000.0) as u64),
        );
    }

    fn frames(&mut self, n: u32) {
        for _ in 0..n {
            self.frame();
        }
    }

    fn pointer(&mut self, phase: PointerPhase, at: Point) {
        self.root.event(
            &mut (),
            &InputEvent::Pointer(PointerEvent {
                phase,
                position: at,
                button: PointerButton::Primary,
            }),
        );
    }

    /// Press at `from`, move to `to` in `steps` moves with a frame after each,
    /// and release.
    fn drag(&mut self, from: Point, to: Point, steps: u32) {
        self.pointer(PointerPhase::Down, from);
        self.frame();
        for i in 1..=steps {
            self.pointer(
                PointerPhase::Move,
                from.lerp(to, f64::from(i) / f64::from(steps)),
            );
            self.frame();
        }
        self.pointer(PointerPhase::Up, to);
        self.frame();
    }
}

fn rows(n: usize, extent: f64) -> Vec<AnyView<()>> {
    (0..n)
        .map(|_| any(SizedBox::<()>(None, Some(extent))))
        .collect()
}

/// Eight 150 px items, centre-snapped.
fn strip(controller: &ScrollController) -> ItemStrip<()> {
    item_strip((0..8usize).map(|i| (i, SizedBox::<()>(Some(150.0), None))))
        .snap(ItemSnap::Center)
        .controller(controller.clone())
}

#[test]
fn strip_in_a_vertical_scroll_view_does_not_steal_vertical_drags() {
    let outer = ScrollController::new();
    let carousel = ScrollController::new();
    let (o, c) = (outer.clone(), carousel.clone());
    let mut h = Harness::new(Size::new(400.0, 600.0), move |_| {
        let mut content: Vec<AnyView<()>> = vec![any(SizedBox::<()>(None, Some(80.0)))];
        content.push(any(SizedBox::<()>(None, Some(200.0)).child(strip(&c))));
        content.extend(rows(20, 50.0));
        any(scroll_view(Column(content)).controller(o.clone()))
    });
    carousel.jump_to(325.0);
    h.frames(2);
    assert_eq!(carousel.offset(), 325.0);
    h.drag(Point::new(200.0, 250.0), Point::new(200.0, 50.0), 6);
    h.frames(30);
    assert!(outer.offset() > 0.0, "the outer took the vertical drag");
    assert_eq!(carousel.offset(), 325.0);
    // A horizontal drag over the strip is the strip's.
    outer.jump_to(0.0);
    h.frames(2);
    h.drag(Point::new(300.0, 180.0), Point::new(100.0, 180.0), 6);
    h.frames(60);
    assert!(carousel.offset() > 325.0, "the strip scrolled");
    assert_eq!(outer.offset(), 0.0);
}

#[test]
fn item_strip_reports_clip_detail() {
    let controller = ScrollController::new();
    let c = controller.clone();
    let h = Harness::new(Size::new(400.0, 100.0), move |_| any(strip(&c)));
    let nodes = h.root.inspect();
    assert_eq!(nodes[0].detail, Some(InspectDetail::Clip));
    let run = nodes
        .iter()
        .find(|n| n.type_name.contains("StripSliverWidget"))
        .expect("the item run's pod");
    assert_eq!(
        run.detail,
        Some(InspectDetail::Clip),
        "1200 px of items in 400"
    );

    let fits = Harness::new(Size::new(400.0, 100.0), |_| {
        any(item_strip([(0usize, SizedBox::<()>(Some(150.0), None))]))
    });
    let nodes = fits.root.inspect();
    assert_eq!(nodes[0].detail, Some(InspectDetail::Clip));
    let run = nodes
        .iter()
        .find(|n| n.type_name.contains("StripSliverWidget"))
        .expect("the item run's pod");
    assert_eq!(run.detail, None, "one item fits its viewport");
}

/// The window-space bounds of every node whose type name contains `needle`.
fn bounds(h: &Harness, needle: &str) -> Vec<Rect> {
    let nodes = h.root.inspect();
    let found = nodes.iter().filter(|n| n.type_name.contains(needle));
    found.map(|n| n.bounds).collect()
}

/// The strip's bounds.
fn strip_bounds(h: &Harness) -> Rect {
    bounds(h, "ItemStripWidget")[0]
}

/// Each item's window-space bounds, in strip order.
fn item_bounds(h: &Harness) -> Vec<Rect> {
    let nodes = h.root.inspect();
    let run = nodes
        .iter()
        .find(|n| n.type_name.contains("StripSliverWidget"))
        .expect("the item run's pod");
    let items = nodes.iter().filter(|n| n.parent == Some(run.id));
    items.map(|n| n.bounds).collect()
}

/// Items `(width, height)` as fixed-size boxes, keyed by index.
fn boxes(sizes: &[(f64, f64)]) -> ItemStrip<()> {
    let items = sizes.iter().enumerate();
    item_strip(
        items
            .map(|(i, &(w, h))| (i, SizedBox::<()>(Some(w), Some(h))))
            .collect::<Vec<_>>(),
    )
}

/// A hugging strip over `heights` (60 px items) above a 20 px sibling.
fn strip_over_sibling(heights: &Rc<RefCell<Vec<f64>>>) -> Harness {
    let heights = Rc::clone(heights);
    Harness::new(Size::new(400.0, 600.0), move |_| {
        let sizes: Vec<(f64, f64)> = heights.borrow().iter().map(|&h| (60.0, h)).collect();
        any(Column(vec![
            any(boxes(&sizes)),
            any(SizedBox::<()>(Some(100.0), Some(20.0))),
        ]))
    })
}

#[test]
fn hugs_tallest_child_under_unbounded_cross() {
    let heights = Rc::new(RefCell::new(vec![30.0, 50.0, 20.0]));
    let h = strip_over_sibling(&heights);
    assert_eq!(strip_bounds(&h), Rect::new(0.0, 0.0, 400.0, 50.0));
    let items = item_bounds(&h);
    assert_eq!(items.len(), 3);
    assert!(items.iter().all(|r| r.height() == 50.0), "{items:?}");
    assert_eq!(
        bounds(&h, "SizedBoxWidget").last().map(|r| r.y0),
        Some(50.0)
    );
}

#[test]
fn hugs_widest_child_vertical_axis() {
    let h = Harness::new(Size::new(400.0, 600.0), |_| {
        any(Row(vec![any(
            boxes(&[(30.0, 60.0), (50.0, 60.0)]).axis(ScrollAxis::Vertical)
        )]))
    });
    assert_eq!(strip_bounds(&h), Rect::new(0.0, 0.0, 50.0, 600.0));
    let items = item_bounds(&h);
    assert_eq!(items[0], Rect::new(0.0, 0.0, 50.0, 60.0));
    assert_eq!(items[1], Rect::new(0.0, 60.0, 50.0, 120.0));
}

#[test]
fn tight_cross_fills_and_stretches_children() {
    let h = Harness::new(Size::new(400.0, 600.0), |_| {
        any(Column(vec![any(
            SizedBox::<()>(None, Some(80.0)).child(boxes(&[(60.0, 30.0), (60.0, 50.0)]))
        )]))
    });
    assert_eq!(strip_bounds(&h), Rect::new(0.0, 0.0, 400.0, 80.0));
    let items = item_bounds(&h);
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|r| r.height() == 80.0), "{items:?}");
}

#[test]
fn unbounded_main_and_cross_shrink_wraps_both() {
    let h = Harness::new(Size::new(400.0, 600.0), |_| {
        let strip = boxes(&[(60.0, 30.0), (80.0, 50.0), (40.0, 20.0)]).gap(10.0);
        any(Column(vec![any(Row(vec![any(strip)]))]))
    });
    assert_eq!(strip_bounds(&h), Rect::new(0.0, 0.0, 200.0, 50.0));
    let items = item_bounds(&h);
    let lefts: Vec<f64> = items.iter().map(|r| r.x0).collect();
    assert_eq!(lefts, [0.0, 70.0, 160.0]);
}

#[test]
fn child_growth_on_rebuild_regrows_strip() {
    let heights = Rc::new(RefCell::new(vec![30.0, 50.0]));
    let mut h = strip_over_sibling(&heights);
    assert_eq!(strip_bounds(&h).height(), 50.0);
    heights.borrow_mut()[0] = 90.0;
    h.frame();
    assert_eq!(strip_bounds(&h), Rect::new(0.0, 0.0, 400.0, 90.0));
    assert!(item_bounds(&h).iter().all(|r| r.height() == 90.0));
    assert_eq!(
        bounds(&h, "SizedBoxWidget").last().map(|r| r.y0),
        Some(90.0)
    );
}
