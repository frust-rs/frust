//! `bounds_probe`: the window rectangle of a wrapped view as of its last paint, the one
//! first-paint callback, and the wrapper's transparency to layout, input and semantics.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

use frust_core::accesskit::{NodeId, Role};
use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, Curve, EventCtx, EventResult, FrameTime,
    InputEvent, LayoutCtx, PaintCtx, PaintScene, PointerButton, PointerEvent, PointerPhase,
    RenderRoot, RetainedLedger, SemanticsCtx, SliverConstraints, SliverGeometry, SliverWidget,
    View, Widget, any,
};
use frust_text::TextContext;
use frust_widgets::{
    AnimateTo, BoundsProbe, EdgeInsets, Padding, ScrollController, SizedBox, bounds_probe, button,
    column, repaint_boundary, scroll_view, with_baseline,
};
use kurbo::{Point, Rect, Size};

const WINDOW: Size = Size::new(400.0, 600.0);
const LEAF: Size = Size::new(50.0, 40.0);

/// What the callbacks and the leaves saw.
#[derive(Default)]
struct App {
    first_paints: u32,
    downs: Vec<Point>,
}

/// A 50x40 leaf that logs each press's local position and publishes one button node.
struct Leaf;

struct LeafWidget;

impl View<App> for Leaf {
    type Element = LeafWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> LeafWidget {
        LeafWidget
    }

    fn rebuild(&self, _: &Self, _: &mut LeafWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl Widget for LeafWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(LEAF)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        scene.fill_rect(ctx.origin(), ctx.size(), peniko::Color::BLACK);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                ctx.state_mut::<App>().downs.push(p.position);
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        ctx.push_node(Role::Button, |node| node.set_label("leaf"));
    }
}

/// Records fills and the keys of the pages a boundary records or draws.
#[derive(Default)]
struct Rec {
    fills: Vec<(Point, Size)>,
    recorded: Vec<u64>,
    drawn: usize,
}

impl PaintScene for Rec {
    fn fill_rect(&mut self, origin: Point, size: Size, _color: peniko::Color) {
        self.fills.push((origin, size));
    }

    fn draw_text(&mut self, _origin: Point, _text: &str) {}

    fn push_retained(&mut self, key: u64, _: Point, _: Size, _: f32, _: f64) {
        self.recorded.push(key);
    }

    fn draw_retained(&mut self, _: u64, _: Point, _: Size, _: f32, _: f64) {
        self.drawn += 1;
    }
}

struct Harness<F> {
    root: RenderRoot<App, AnyView<App>>,
    logic: F,
    app: App,
    text: TextContext,
    frames: u64,
}

impl<F: FnMut(&mut App) -> AnyView<App>> Harness<F> {
    fn new(logic: F) -> Self {
        Self {
            root: RenderRoot::new(),
            logic,
            app: App::default(),
            text: TextContext::new(),
            frames: 0,
        }
    }

    fn rebuild_and_layout(&mut self) {
        self.root.rebuild(&mut self.logic, &mut self.app);
        self.root
            .layout_with_text(WINDOW, &mut self.text as &mut dyn Any);
    }

    /// One whole frame, returning what it painted and its paint serial.
    fn frame(&mut self) -> (Rec, u64) {
        self.rebuild_and_layout();
        let mut scene = Rec::default();
        let time = FrameTime::from_nanos(self.frames * 16_000_000);
        self.frames += 1;
        let serial = self.root.paint(&mut scene, time).paint_serial;
        (scene, serial)
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }

    fn press(&mut self, position: Point) {
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            self.root.event(
                &mut self.app,
                &InputEvent::Pointer(PointerEvent {
                    phase,
                    position,
                    button: PointerButton::Primary,
                }),
            );
        }
    }
}

fn counted(probe: &BoundsProbe) -> impl View<App> + use<> {
    bounds_probe(probe, Leaf).on_first_paint(|app: &mut App| app.first_paints += 1)
}

/// A scroll view whose probed leaf starts at `top`, below a filler.
fn scrolled(
    probe: &BoundsProbe,
    controller: &ScrollController,
    top: f64,
) -> impl View<App> + use<> {
    scroll_view(
        column()
            .child(SizedBox(Some(50.0), Some(top)))
            .child(counted(probe))
            .child(SizedBox(Some(50.0), Some(2000.0))),
    )
    .controller(controller.clone())
}

#[test]
fn the_rect_is_none_until_paint_then_the_childs_window_rect() {
    let probe = BoundsProbe::new();
    let view_probe = probe.clone();
    let mut h = Harness::new(move |_: &mut App| {
        any(Padding(
            EdgeInsets::all(20.0),
            column().child(bounds_probe(&view_probe, Leaf)),
        ))
    });
    assert_eq!(probe.rect(), None, "nothing built");
    h.rebuild_and_layout();
    assert_eq!(probe.rect(), None, "laid out but not painted");
    let (scene, _) = h.frame();
    let rect = probe.rect().expect("painted");
    assert_eq!(rect.origin().y, 20.0);
    assert_eq!(rect.size(), LEAF);
    assert_eq!(scene.fills, vec![(rect.origin(), rect.size())]);
}

#[test]
fn the_rect_follows_the_scroll_offset() {
    let (probe, controller) = (BoundsProbe::new(), ScrollController::new());
    let (p, c) = (probe.clone(), controller.clone());
    let mut h = Harness::new(move |_: &mut App| any(scrolled(&p, &c, 100.0)));
    h.frames(2);
    assert_eq!(probe.rect().map(|r| r.y0), Some(100.0));
    controller.jump_to(30.0);
    h.frames(2);
    assert_eq!(probe.rect().map(|r| r.y0), Some(70.0));
}

#[test]
fn the_rect_is_none_after_teardown() {
    let probe = BoundsProbe::new();
    let view_probe = probe.clone();
    let mut mounted = true;
    let mut h = Harness::new(move |_: &mut App| {
        let view = if mounted {
            any(bounds_probe(&view_probe, Leaf))
        } else {
            any(Leaf)
        };
        mounted = false;
        view
    });
    h.frame();
    assert!(probe.rect().is_some());
    h.frame();
    assert_eq!(probe.rect(), None);
}

#[test]
fn a_rebuild_with_another_probe_moves_the_rect_to_it() {
    let (first, second) = (BoundsProbe::new(), BoundsProbe::new());
    let mut next = vec![second.clone(), first.clone()];
    let mut h = Harness::new(move |_: &mut App| {
        let probe = next.pop().expect("two frames");
        any(bounds_probe(&probe, Leaf))
    });
    h.frame();
    assert!(first.rect().is_some() && second.rect().is_none());
    h.frame();
    assert!(first.rect().is_none() && second.rect().is_some());
}

/// Ease a scroll view to offset 50 around a boundary holding `child`, with the page it recorded
/// resident, returning how many of the moving frames drew that page instead of painting `child`.
fn ease_past_a_resident_page(child: impl Fn() -> AnyView<App> + 'static) -> usize {
    let controller = ScrollController::new();
    let c = controller.clone();
    let mut h = Harness::new(move |_: &mut App| {
        any(scroll_view(
            column()
                // Below the viewport's top edge: a boundary records only a body wholly in view.
                .child(SizedBox(Some(50.0), Some(100.0)))
                .child(repaint_boundary(child()))
                .child(SizedBox(Some(50.0), Some(2000.0))),
        )
        .controller(c.clone()))
    });
    let mut drawn_moving = 0;
    let mut page = None;
    for i in 0..40 {
        if i == 3 {
            controller.animate_to(
                50.0,
                AnimateTo {
                    duration_ms: 200.0,
                    curve: Curve::Linear,
                },
            );
        }
        let (scene, serial) = h.frame();
        if (3..15).contains(&i) {
            drawn_moving += scene.drawn;
        }
        // The renderer's side: the recorded page is resident for the next frame.
        page = scene.recorded.first().copied().or(page);
        let key = page.expect("the first frame recorded the page");
        h.root.set_retained_ledger(&RetainedLedger::from_entries(
            serial,
            [(key, (50, 40), 1.0)],
        ));
    }
    drawn_moving
}

#[test]
fn a_probe_in_a_moving_repaint_boundary_keeps_up() {
    assert!(
        ease_past_a_resident_page(|| any(Leaf)) > 0,
        "without a probe the page is reused while it moves"
    );
    let probe = BoundsProbe::new();
    let p = probe.clone();
    assert_eq!(
        ease_past_a_resident_page(move || any(bounds_probe(&p, Leaf))),
        0
    );
    assert_eq!(probe.rect().map(|r| r.y0), Some(50.0));
}

#[test]
fn the_first_paint_callback_runs_once_on_the_frame_after_the_paint() {
    let probe = BoundsProbe::new();
    let mut h = Harness::new(move |_: &mut App| any(counted(&probe)));
    h.rebuild_and_layout();
    h.rebuild_and_layout();
    assert_eq!(h.app.first_paints, 0, "built and laid out, not painted");
    h.frame();
    assert_eq!(h.app.first_paints, 0, "owed by the paint");
    h.frame();
    assert_eq!(h.app.first_paints, 1);
    h.frames(5);
    assert_eq!(
        h.app.first_paints, 1,
        "later frames and rebuilds are silent"
    );
    assert!(!frust_core::event::has_pending_result_flush());
}

#[test]
fn a_remounted_widget_reports_its_first_paint_again() {
    let probe = BoundsProbe::new();
    let mut built = 0;
    let mut h = Harness::new(move |_: &mut App| {
        built += 1;
        if (6..9).contains(&built) {
            any(Leaf)
        } else {
            any(counted(&probe))
        }
    });
    h.frames(4);
    assert_eq!(h.app.first_paints, 1);
    h.frames(10);
    assert_eq!(h.app.first_paints, 2);
}

#[test]
fn a_probe_beyond_the_painted_range_waits_until_scrolled_into_view() {
    let (probe, controller) = (BoundsProbe::new(), ScrollController::new());
    let (p, c) = (probe.clone(), controller.clone());
    let mut h = Harness::new(move |_: &mut App| any(scrolled(&p, &c, 1000.0)));
    h.frames(5);
    assert_eq!(h.app.first_paints, 0);
    controller.jump_to(700.0);
    h.frames(3);
    assert_eq!(h.app.first_paints, 1);
    assert_eq!(probe.rect().map(|r| r.y0), Some(300.0));
}

#[test]
fn a_probe_painted_outside_the_visible_rect_waits_too() {
    // No culling container in between: the scroll view paints its one child whole, so the probe
    // is painted while its area is still clipped away.
    let (probe, controller) = (BoundsProbe::new(), ScrollController::new());
    let (p, c) = (probe.clone(), controller.clone());
    let mut h = Harness::new(move |_: &mut App| {
        let insets = EdgeInsets {
            top: 1000.0,
            bottom: 1000.0,
            ..EdgeInsets::all(0.0)
        };
        any(scroll_view(Padding(insets, counted(&p))).controller(c.clone()))
    });
    h.frames(5);
    assert_eq!(probe.rect().map(|r| r.y0), Some(1000.0), "painted");
    assert_eq!(h.app.first_paints, 0, "but not visible");
    controller.jump_to(700.0);
    h.frames(3);
    assert_eq!(h.app.first_paints, 1);
}

#[test]
fn a_collapsed_child_outside_a_scroll_view_waits_until_it_has_an_area() {
    let probe = BoundsProbe::new();
    let height = Rc::new(Cell::new(0.0));
    let (p, view_height) = (probe.clone(), height.clone());
    let mut h = Harness::new(move |_: &mut App| {
        any(
            bounds_probe(&p, SizedBox(Some(50.0), Some(view_height.get())))
                .on_first_paint(|app: &mut App| app.first_paints += 1),
        )
    });
    h.frames(5);
    assert_eq!(
        probe.rect().map(|r| r.size()),
        Some(Size::new(50.0, 0.0)),
        "painted"
    );
    assert_eq!(h.app.first_paints, 0, "but with no area to see");
    height.set(40.0);
    h.frame();
    assert_eq!(h.app.first_paints, 0, "owed by the paint");
    h.frame();
    assert_eq!(h.app.first_paints, 1);
    for next in [0.0, 40.0] {
        height.set(next);
        h.frames(3);
    }
    assert_eq!(
        h.app.first_paints, 1,
        "collapsing and growing again is silent"
    );
}

/// Everything observable from outside about one arrangement of the wrapped or bare child.
fn observe(wrap: bool) -> (Vec<(Point, Size)>, Vec<Point>, Vec<String>) {
    let probe = BoundsProbe::new();
    let mut h = Harness::new(move |_: &mut App| {
        let child = if wrap {
            any(bounds_probe(&probe, Leaf))
        } else {
            any(Leaf)
        };
        any(Padding(
            EdgeInsets::all(20.0),
            column()
                .child(child)
                .child(Leaf)
                .child(button("Go", |_: &mut App| {})),
        ))
    });
    let (scene, _) = h.frame();
    let hits = scene.fills.clone();
    for (origin, size) in hits {
        h.press(origin + size.to_vec2() * 0.5);
        h.press(origin + (size.width + 1.0, 1.0));
    }
    let semantics = h.root.semantics();
    // Node ids follow the pods, one of which is the wrapper's own, so name each node's children by
    // their position in the update instead.
    let position = |id: &NodeId| semantics.nodes.iter().position(|(other, _)| other == id);
    let nodes = semantics
        .nodes
        .iter()
        .map(|(_, node)| {
            let children: Vec<_> = node.children().iter().map(position).collect();
            let mut node = node.clone();
            node.clear_children();
            format!("{node:?} {children:?}")
        })
        .collect();
    (scene.fills, h.app.downs, nodes)
}

#[test]
fn a_wrapped_child_lays_out_hits_and_publishes_like_the_bare_child() {
    let (bare_fills, bare_downs, bare_nodes) = observe(false);
    let (fills, downs, nodes) = observe(true);
    assert_eq!(fills, bare_fills);
    assert!(!bare_downs.is_empty());
    assert_eq!(downs, bare_downs);
    assert_eq!(bare_nodes.len(), 4, "window, two leaves, button");
    assert_eq!(nodes, bare_nodes);
}

/// A child that speaks the sliver protocol.
struct Sliver;

struct SliverLeaf;

impl View<App> for Sliver {
    type Element = SliverLeaf;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> SliverLeaf {
        SliverLeaf
    }

    fn rebuild(&self, _: &Self, _: &mut SliverLeaf, _: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl Widget for SliverLeaf {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.max()
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}

    fn as_sliver(&mut self) -> Option<&mut dyn SliverWidget> {
        Some(self)
    }
}

impl SliverWidget for SliverLeaf {
    fn layout_sliver(&mut self, _ctx: &mut LayoutCtx, _sc: &SliverConstraints) -> SliverGeometry {
        SliverGeometry::ZERO
    }
}

#[test]
fn the_wrapper_is_a_sliver_exactly_when_its_child_is_and_keeps_its_baseline() {
    let probe = BoundsProbe::new();
    let mut counter = 0;
    let mut ctx = BuildCtx::new(&mut counter);
    assert!(
        bounds_probe(&probe, Sliver)
            .build(&mut ctx)
            .as_sliver()
            .is_some()
    );
    assert!(
        bounds_probe(&probe, Leaf)
            .build(&mut ctx)
            .as_sliver()
            .is_none()
    );

    let mut widget = bounds_probe(&probe, with_baseline(12.0, Leaf)).build(&mut ctx);
    let size = widget.layout(&mut LayoutCtx::new(), &BoxConstraints::loose(WINDOW));
    assert_eq!(size, LEAF);
    assert_eq!(widget.baseline(), Some(12.0));
}

#[test]
fn a_tap_handler_reads_the_rect_of_its_own_button() {
    let probe = BoundsProbe::new();
    let mut h = Harness::new(move |_: &mut App| {
        let read = probe.clone();
        any(Padding(
            EdgeInsets::all(20.0),
            bounds_probe(
                &probe,
                button("Share", move |app: &mut App| {
                    let rect: Rect = read.rect().expect("painted before it is tapped");
                    app.downs.push(rect.origin());
                }),
            ),
        ))
    });
    h.frame();
    h.press(Point::new(25.0, 25.0));
    assert_eq!(h.app.downs, vec![Point::new(20.0, 20.0)]);
}
