//! `ItemStrip` through the public API: nested inside a vertical scroll view
//! it keeps the axis-aware drag claim of the viewport it composes, and its
//! viewport and item run report their clip to the inspector.

use frust_core::{
    AnyView, DiscardScene, FrameTime, InputEvent, InspectDetail, PointerButton, PointerEvent,
    PointerPhase, RenderRoot, any,
};
use frust_widgets::{
    Column, ItemSnap, ItemStrip, ScrollController, SizedBox, item_strip, scroll_view,
};
use kurbo::{Point, Size};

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
        let mut harness = Self {
            root: RenderRoot::new(),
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
