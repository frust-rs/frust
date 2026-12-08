//! `animated_size`: a box that animates its own width or height between fixed
//! extents while its child stays mounted.
//!
//! Every frame is a full rebuild → layout → paint on a `RenderRoot` at an
//! explicit `FrameTime`, 16 ms apart, so the layout skip, the paint-side
//! `request_layout` and the Housekeeping flush that delivers `on_end` all run
//! as a shell drives them. The animated child and its flexible sibling are
//! panels that log every layout they run.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, Curve, EventCtx, EventResult, FrameTime, InputEvent,
    LayoutCtx, PaintCtx, PaintOutcome, PaintScene, PointerButton, PointerEvent, PointerPhase,
    RenderRoot, SemanticsCtx, View, Widget,
};
use frust_theme::Theme;
use frust_widgets::motion::{AnimatedSizeView, animated_size};
use frust_widgets::{FlexView, Timing, column, row};
use kurbo::{Point, Size};
use peniko::Color;

const WINDOW: Size = Size::new(400.0, 400.0);
const FRAME_MS: f64 = 16.0;
const OPEN: f64 = 328.0;
const RAIL: f64 = 56.0;

/// A 100 ms linear ramp: every frame's extent is predictable.
fn linear() -> Timing {
    Timing::Duration(Duration::from_millis(100), Curve::Linear)
}

/// What one panel saw: the size of every layout it ran, its builds, and the
/// taps it took (also kept in the widget, so a rebuilt panel would read 0).
#[derive(Clone, Default)]
struct PanelLog {
    layouts: Rc<RefCell<Vec<Size>>>,
    builds: Rc<Cell<u32>>,
}

impl PanelLog {
    fn layout_count(&self) -> usize {
        self.layouts.borrow().len()
    }

    fn last(&self) -> Size {
        *self
            .layouts
            .borrow()
            .last()
            .expect("the panel was laid out")
    }
}

/// A leaf filling whatever it is given that counts its own taps and publishes
/// them as its semantics label.
struct Panel {
    name: &'static str,
    log: PanelLog,
}

/// A leaf that takes `size` whatever it is offered, so it overflows a box
/// that collapses around it.
struct Stubborn {
    size: Size,
}

struct StubbornWidget {
    size: Size,
    taps: Rc<Cell<u32>>,
}

impl<S: 'static> View<S> for Stubborn {
    type Element = StubbornWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> StubbornWidget {
        StubbornWidget {
            size: self.size,
            taps: Rc::default(),
        }
    }

    fn rebuild(&self, _: &Self, _: &mut StubbornWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl Widget for StubbornWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, _bc: &BoxConstraints) -> Size {
        self.size
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}

    fn event(&mut self, _ctx: &mut EventCtx, _event: &InputEvent) -> EventResult {
        self.taps.set(self.taps.get() + 1);
        EventResult::Handled
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        ctx.push_node(frust_core::accesskit::Role::Button, |node| {
            node.set_label("stubborn")
        });
    }
}

struct PanelWidget {
    name: &'static str,
    log: PanelLog,
    taps: u32,
}

impl<S: 'static> View<S> for Panel {
    type Element = PanelWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> PanelWidget {
        self.log.builds.set(self.log.builds.get() + 1);
        PanelWidget {
            name: self.name,
            log: self.log.clone(),
            taps: 0,
        }
    }

    fn rebuild(&self, _: &Self, _: &mut PanelWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl Widget for PanelWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = bc.constrain(Size::new(f64::INFINITY, f64::INFINITY));
        let size = Size::new(
            if size.width.is_finite() {
                size.width
            } else {
                0.0
            },
            if size.height.is_finite() {
                size.height
            } else {
                0.0
            },
        );
        self.log.layouts.borrow_mut().push(size);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        scene.fill_rect(ctx.origin(), ctx.size(), Color::BLACK);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if let InputEvent::Pointer(p) = event
            && p.phase == PointerPhase::Down
        {
            self.taps += 1;
            ctx.capture_pointer();
            ctx.request_redraw();
            return EventResult::Handled;
        }
        EventResult::Ignored
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let label = format!("{} {}", self.name, self.taps);
        ctx.push_node(frust_core::accesskit::Role::Button, |node| {
            node.set_label(label)
        });
    }
}

/// The app: the animated axis's target, and how many transitions landed.
struct App {
    target: f64,
    ends: u32,
    /// Whether the width is animated (`Axis::Both` and `Axis::Width`); a
    /// rebuild with it cleared drops that axis.
    animated: bool,
    /// The outer box's target in the nested fixture.
    outer: f64,
}

/// Which axis the fixture animates.
#[derive(Clone, Copy, PartialEq)]
enum Axis {
    Width,
    Height,
    /// Both axes animate to the same target; only the width can be dropped.
    Both,
}

type Logic = Box<dyn FnMut(&mut App) -> FlexView<App>>;

struct Harness {
    root: RenderRoot<App, FlexView<App>>,
    logic: Logic,
    app: App,
    content: PanelLog,
    sibling: PanelLog,
    axis: Axis,
    now: f64,
    last: PaintOutcome,
}

impl Harness {
    fn new(axis: Axis, timing: Option<Timing>) -> Self {
        Self::build(axis, timing, None)
    }

    fn build(axis: Axis, timing: Option<Timing>, theme: Option<Theme>) -> Self {
        let content = PanelLog::default();
        let sibling = PanelLog::default();
        let (c, s) = (content.clone(), sibling.clone());
        let logic: Logic = Box::new(move |app: &mut App| {
            let panel = Panel {
                name: "content",
                log: c.clone(),
            };
            let sized: AnimatedSizeView<App, Panel> = match axis {
                Axis::Width if app.animated => animated_size(panel).width(app.target),
                Axis::Width => animated_size(panel),
                Axis::Height => animated_size(panel).height(app.target),
                Axis::Both if app.animated => {
                    animated_size(panel).width(app.target).height(app.target)
                }
                Axis::Both => animated_size(panel).height(app.target),
            };
            let sized = match timing {
                Some(timing) => sized.timing(timing),
                None => sized,
            }
            .on_end(|app: &mut App| app.ends += 1);
            let rest = Panel {
                name: "sibling",
                log: s.clone(),
            };
            let flex = match axis {
                Axis::Width | Axis::Both => row(),
                Axis::Height => column(),
            };
            flex.child(sized).flex(1, rest)
        });
        let mut root = RenderRoot::new();
        if let Some(theme) = theme {
            root.set_theme(Box::new(theme));
        }
        let mut harness = Harness {
            root,
            logic,
            app: App {
                target: OPEN,
                ends: 0,
                animated: true,
                outer: OPEN,
            },
            content,
            sibling,
            axis,
            now: 0.0,
            last: PaintOutcome::default(),
        };
        harness.frame();
        harness
    }

    /// One shell frame: rebuild, layout, paint 16 ms after the last.
    fn frame(&mut self) -> PaintOutcome {
        self.root.rebuild(&mut self.logic, &mut self.app);
        self.root.layout(WINDOW);
        self.now += FRAME_MS;
        let ft = FrameTime::from_nanos((self.now * 1_000_000.0) as u64);
        self.last = self.root.paint(&mut NullScene, ft);
        self.last
    }

    /// The animated box's extent, read off the child laid out tight to it.
    fn extent(&self) -> f64 {
        self.main(self.content.last())
    }

    fn main(&self, size: Size) -> f64 {
        match self.axis {
            Axis::Width | Axis::Both => size.width,
            Axis::Height => size.height,
        }
    }

    /// Run frames until a paint asks for nothing more, returning the extent
    /// after each one.
    fn run_to_rest(&mut self) -> Vec<f64> {
        let mut extents = Vec::new();
        for _ in 0..400 {
            let outcome = self.frame();
            extents.push(self.extent());
            if !outcome.needs_frame {
                return extents;
            }
        }
        panic!("the transition never came to rest: {extents:?}");
    }

    fn tap(&mut self, at: Point) -> bool {
        let down = InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Down,
            position: at,
            button: PointerButton::Primary,
        });
        let handled = self.root.event(&mut self.app, &down).handled;
        let up = InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Up,
            position: at,
            button: PointerButton::Primary,
        });
        self.root.event(&mut self.app, &up);
        handled
    }

    fn labels(&self) -> Vec<String> {
        self.root
            .semantics()
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label().map(str::to_string))
            .collect()
    }
}

struct NullScene;

impl PaintScene for NullScene {
    fn fill_rect(&mut self, _: Point, _: Size, _: Color) {}
    fn draw_text(&mut self, _: Point, _: &str) {}
}

#[test]
fn mounts_at_its_target_with_no_animation() {
    let mut h = Harness::new(Axis::Width, Some(linear()));
    assert_eq!(h.extent(), OPEN);
    assert_eq!(h.sibling.last().width, WINDOW.width - OPEN);
    assert!(!h.last.needs_frame, "the first mount animates nothing");
    assert!(!h.last.needs_layout);
    h.frame();
    assert_eq!(h.extent(), OPEN);
    assert_eq!(h.app.ends, 0, "nothing landed");
}

#[test]
fn a_width_change_passes_through_intermediate_widths_and_lands_exactly() {
    let mut h = Harness::new(Axis::Width, Some(linear()));
    h.app.target = RAIL;
    let extents = h.run_to_rest();

    assert!(
        extents.iter().any(|w| *w > RAIL && *w < OPEN),
        "no intermediate width: {extents:?}"
    );
    assert!(
        extents.windows(2).all(|pair| pair[1] <= pair[0]),
        "a linear collapse never grows: {extents:?}"
    );
    assert_eq!(h.extent(), RAIL, "lands exactly on the target");
    assert_eq!(h.app.ends, 1, "on_end fires once the transition lands");
    for _ in 0..5 {
        h.frame();
    }
    assert_eq!(h.app.ends, 1, "and only once");
    assert_eq!(h.extent(), RAIL);
}

#[test]
fn the_sibling_fills_the_freed_space_on_every_frame_including_the_landing_one() {
    let mut h = Harness::new(Axis::Width, Some(linear()));
    h.app.target = RAIL;
    let mut sibling_widths = Vec::new();
    for _ in 0..400 {
        let outcome = h.frame();
        let (content, sibling) = (h.content.last().width, h.sibling.last().width);
        assert_eq!(
            content + sibling,
            WINDOW.width,
            "the row relayouts around the box: {content} + {sibling}"
        );
        sibling_widths.push(sibling);
        if !outcome.needs_frame {
            break;
        }
    }
    assert_eq!(
        *sibling_widths.last().unwrap(),
        WINDOW.width - RAIL,
        "the landing frame is laid out too: {sibling_widths:?}"
    );
    assert!(
        sibling_widths
            .iter()
            .filter(|w| **w > WINDOW.width - OPEN)
            .count()
            > 2,
        "the sibling grows frame by frame: {sibling_widths:?}"
    );
}

#[test]
fn the_layout_skip_agrees_with_a_forced_layout_throughout_a_transition() {
    let mut h = Harness::new(Axis::Width, Some(linear()));
    h.root.set_layout_audit(true);
    h.app.target = RAIL;
    h.run_to_rest();
    h.app.target = OPEN;
    h.run_to_rest();
    assert_eq!(
        h.root.layout_audit_mismatches(),
        0,
        "a skipped layout must never report a stale extent"
    );
    assert_eq!(h.extent(), OPEN);
}

#[test]
fn a_retarget_mid_flight_continues_from_the_current_width() {
    let mut h = Harness::new(Axis::Width, Some(linear()));
    h.app.target = RAIL;
    for _ in 0..4 {
        h.frame();
    }
    let laid = h.extent();
    assert!(laid > RAIL && laid < OPEN, "not mid-flight: {laid}");

    // Layout trails paint by one frame, so the box had already reached one
    // more 16 ms step (16% of the 272 px run) when the target flipped back.
    let step = (OPEN - RAIL) * 0.16;
    h.app.target = OPEN;
    let extents = h.run_to_rest();
    let from = extents[0];
    assert!(
        (laid - from - step).abs() < 1e-6,
        "the reversal starts where the collapse had got to: {laid} then {extents:?}"
    );
    assert!(
        extents.iter().all(|w| *w >= from),
        "the reversal never dips below its start: {extents:?}"
    );
    assert!(
        extents.windows(2).all(|pair| pair[1] >= pair[0]),
        "the reversal grows monotonically: {extents:?}"
    );
    // Linear 100 ms from `from`: one 16 ms frame covers 16% of the way back.
    let first_step = extents.iter().copied().find(|w| *w != from).unwrap();
    assert!(
        (first_step - from - (OPEN - from) * 0.16).abs() < 1e-6,
        "the first step jumped: {from} -> {first_step}"
    );
    assert_eq!(h.extent(), OPEN);
}

#[test]
fn reduce_motion_snaps_in_one_relayout_and_requests_no_further_frames() {
    let mut theme = Theme::neutral();
    theme.motion.reduce_motion = true;
    let mut h = Harness::build(Axis::Width, None, Some(theme));
    h.frame();
    let before = h.content.layout_count();

    h.app.target = RAIL;
    let outcome = h.frame();
    assert!(outcome.needs_layout, "the snap owes one relayout");
    assert_eq!(h.extent(), OPEN, "the snap is published by the next layout");

    let outcome = h.frame();
    assert_eq!(h.extent(), RAIL, "snapped in one layout");
    assert_eq!(h.content.layout_count() - before, 1, "exactly one relayout");
    assert!(!outcome.needs_frame, "and no frame after it");
    assert_eq!(h.app.ends, 1, "a snapped transition still lands once");

    let outcome = h.frame();
    assert!(!outcome.needs_frame && !outcome.needs_layout);
    assert_eq!(h.content.layout_count() - before, 1);
}

#[test]
fn a_zero_width_keeps_the_child_mounted_but_unreachable() {
    let mut h = Harness::new(Axis::Width, Some(linear()));
    let inside = Point::new(10.0, 10.0);
    assert!(h.tap(inside), "the open child takes a tap");
    h.frame();
    assert!(h.labels().contains(&"content 1".to_string()));

    h.app.target = 0.0;
    h.run_to_rest();
    assert_eq!(h.extent(), 0.0, "laid out at 0 on the animated axis");
    let labels = h.labels();
    assert!(
        !labels.iter().any(|l| l.starts_with("content")),
        "hidden from semantics at zero area: {labels:?}"
    );
    h.tap(inside);
    h.frame();
    assert!(
        h.labels().contains(&"sibling 1".to_string()),
        "the tap reached the sibling, not the hidden child: {:?}",
        h.labels()
    );

    h.app.target = OPEN;
    h.run_to_rest();
    assert_eq!(h.extent(), OPEN);
    assert!(
        h.labels().contains(&"content 1".to_string()),
        "the child kept its state across 328 -> 0 -> 328: {:?}",
        h.labels()
    );
    assert_eq!(h.content.builds.get(), 1, "never torn down and rebuilt");
    assert_eq!(h.app.ends, 2);
}

#[test]
fn the_height_axis_animates_the_same_way() {
    let mut h = Harness::new(Axis::Height, Some(linear()));
    assert_eq!(h.extent(), OPEN);
    h.app.target = RAIL;
    let extents = h.run_to_rest();
    assert!(
        extents.iter().any(|v| *v > RAIL && *v < OPEN),
        "no intermediate height: {extents:?}"
    );
    assert_eq!(h.extent(), RAIL);
    assert_eq!(h.sibling.last().height, WINDOW.height - RAIL);
    assert_eq!(
        h.content.last().width,
        WINDOW.width,
        "the unanimated width is the child's own"
    );
    assert_eq!(h.app.ends, 1);
}

#[test]
fn the_extent_is_clamped_into_the_incoming_constraints() {
    let layout = |target: f64, bc: BoxConstraints| {
        let view: AnimatedSizeView<(), Panel> = animated_size(Panel {
            name: "content",
            log: PanelLog::default(),
        })
        .width(target);
        let mut counter = 0u64;
        let mut widget = view.build(&mut BuildCtx::new(&mut counter));
        widget.layout(&mut LayoutCtx::new(), &bc).width
    };
    let loose = BoxConstraints::loose(Size::new(200.0, 100.0));
    assert_eq!(layout(OPEN, loose), 200.0, "capped at the incoming max");
    assert_eq!(layout(RAIL, loose), RAIL);
    let floor = BoxConstraints::new(Size::new(100.0, 0.0), Size::new(400.0, 100.0));
    assert_eq!(layout(RAIL, floor), 100.0, "raised to the incoming min");
}

#[test]
fn no_frames_are_requested_at_rest_under_the_default_spring() {
    let mut h = Harness::new(Axis::Width, None);
    for _ in 0..3 {
        let outcome = h.frame();
        assert!(!outcome.needs_frame && !outcome.needs_layout, "idle");
    }
    h.app.target = RAIL;
    let extents = h.run_to_rest();
    assert!(extents.len() > 3, "the spring took frames: {extents:?}");
    assert_eq!(h.extent(), RAIL, "the spring lands exactly");
    assert_eq!(h.app.ends, 1);
    let layouts = h.content.layout_count();
    for _ in 0..5 {
        let outcome = h.frame();
        assert!(!outcome.needs_frame && !outcome.needs_layout, "idle again");
    }
    assert_eq!(h.content.layout_count(), layouts, "no layout at rest");
}

/// The cost record: how many child layouts one 328 -> 56 transition runs.
/// The child is laid out once per frame whose extent moved and never twice in
/// one frame.
#[test]
fn a_transition_lays_the_child_out_at_most_once_per_frame() {
    for (name, timing) in [("linear 100 ms", Some(linear())), ("theme spring", None)] {
        let mut h = Harness::new(Axis::Width, timing);
        let before = h.content.layout_count();
        h.app.target = RAIL;
        let mut frames = 0usize;
        let mut moved = 0usize;
        let mut last = h.extent();
        for _ in 0..400 {
            let outcome = h.frame();
            frames += 1;
            if h.extent() != last {
                moved += 1;
                last = h.extent();
            }
            if !outcome.needs_frame {
                break;
            }
        }
        let layouts = h.content.layout_count() - before;
        println!("animated_size 328 -> 56 ({name}): {layouts} child layouts over {frames} frames");
        assert!(
            layouts <= frames,
            "{name}: {layouts} layouts in {frames} frames"
        );
        assert_eq!(
            layouts, moved,
            "{name}: one layout per frame whose extent moved"
        );
        assert_eq!(h.extent(), RAIL);
    }
}

/// A child that overflows a zero-area box is still unreachable: the box, not
/// the child's own bounds, decides.
#[test]
fn a_zero_area_box_routes_no_pointer_even_to_an_overflowing_child() {
    let build = |width: f64| {
        let view: AnimatedSizeView<(), Stubborn> = animated_size(Stubborn {
            size: Size::new(100.0, 100.0),
        })
        .width(width)
        .clip(false);
        let mut counter = 0u64;
        let mut widget = view.build(&mut BuildCtx::new(&mut counter));
        let size = widget.layout(
            &mut LayoutCtx::new(),
            &BoxConstraints::loose(Size::new(200.0, 200.0)),
        );
        (widget, size)
    };
    let down = InputEvent::Pointer(PointerEvent {
        phase: PointerPhase::Down,
        position: Point::new(10.0, 10.0),
        button: PointerButton::Primary,
    });
    let mut focus_children = 0;

    let (mut open, size) = build(50.0);
    let mut state = ();
    let result = open.event(&mut EventCtx::new(&mut state, Point::ZERO, size), &down);
    assert_eq!(result, EventResult::Handled, "an open box routes the press");
    open.visit_focus_children(&mut |_| focus_children += 1);
    assert_eq!(focus_children, 1);

    let (mut shut, size) = build(0.0);
    assert_eq!(size.width, 0.0);
    let result = shut.event(&mut EventCtx::new(&mut state, Point::ZERO, size), &down);
    assert_eq!(
        result,
        EventResult::Ignored,
        "a zero-area box routes nothing"
    );
    focus_children = 0;
    shut.visit_focus_children(&mut |_| focus_children += 1);
    assert_eq!(focus_children, 0, "and offers no focus traversal");
}

/// A pointer event at `at` (a bare root event, as a shell delivers it).
fn pointer(phase: PointerPhase, at: Point) -> InputEvent {
    InputEvent::Pointer(PointerEvent {
        phase,
        position: at,
        button: PointerButton::Primary,
    })
}

/// Frames until `on_end` has been paid once, returning how many ran: the
/// transition landed on the paint of the frame before the last.
fn frames_until_paid(h: &mut Harness) -> usize {
    for n in 1..400 {
        h.frame();
        if h.app.ends > 0 {
            return n;
        }
    }
    panic!("on_end never fired");
}

/// The nested fixture: an outer box over the animated one, both at `OPEN`,
/// then both collapsing (the inner to the rail, the outer to nothing) with a
/// contact held on the inner box's panel.
fn nested_collapse() -> Harness {
    let mut h = Harness::new(Axis::Width, Some(linear()));
    let content = PanelLog::default();
    let c = content.clone();
    h.logic = Box::new(move |app: &mut App| {
        let inner: AnimatedSizeView<App, Panel> = animated_size(Panel {
            name: "content",
            log: c.clone(),
        })
        .width(app.target)
        .timing(linear())
        .on_end(|app: &mut App| app.ends += 1);
        let outer = animated_size(inner).width(app.outer).timing(linear());
        row().child(outer)
    });
    h.content = content;
    h.root = RenderRoot::new();
    h.frame();
    assert_eq!(h.app.ends, 0);
    let down = pointer(PointerPhase::Down, Point::new(10.0, 10.0));
    assert!(
        h.root.event(&mut h.app, &down).handled,
        "the contact lands on the panel"
    );
    h.app.target = RAIL;
    h.app.outer = 0.0;
    h
}

/// A structural `Cancel` over `()` state (what `cancel_pod` delivers) must not
/// reach `on_end`: the owed callback waits for a pass that carries state.
#[test]
fn an_owed_on_end_survives_a_structural_cancel_and_fires_once_later() {
    // Both boxes land on the same paint: find which frame it is.
    let mut control = nested_collapse();
    let landing = frames_until_paid(&mut control) - 1;

    let mut h = nested_collapse();
    for _ in 0..landing {
        h.frame();
    }
    assert_eq!(h.app.ends, 0, "the landing paint only owes on_end");
    // Lay out the collapsed outer without a rebuild (no Housekeeping flush has
    // run), then move the contact: the collapsed outer cancels its captured
    // child over `()` state.
    h.root.layout(WINDOW);
    h.root.event(
        &mut h.app,
        &pointer(PointerPhase::Move, Point::new(12.0, 12.0)),
    );
    assert_eq!(h.app.ends, 0, "the Cancel pass paid nothing");

    // A later pass carries state: it fires exactly once.
    for _ in 0..5 {
        h.frame();
    }
    assert_eq!(h.app.ends, 1, "paid once, later");
}

/// The ordinary landing case pays exactly one `on_end`.
#[test]
fn on_end_fires_exactly_once_for_an_ordinary_landing() {
    let mut h = Harness::new(Axis::Width, Some(linear()));
    h.app.target = RAIL;
    h.run_to_rest();
    for _ in 0..10 {
        h.frame();
    }
    assert_eq!(h.app.ends, 1);
}

/// Removing an animated axis mid-flight ends it silently.
#[test]
fn dropping_an_axis_mid_flight_reports_no_landing() {
    let mut h = Harness::new(Axis::Width, Some(linear()));
    h.app.target = RAIL;
    for _ in 0..3 {
        h.frame();
    }
    h.app.animated = false;
    for _ in 0..30 {
        h.frame();
    }
    assert_eq!(h.app.ends, 0, "the abandoned transition did not land");
    assert!(!h.last.needs_frame, "and nothing is left animating");
}

/// With the other axis still animating, its `on_end` is unaffected.
#[test]
fn dropping_one_axis_leaves_the_other_axes_on_end_alone() {
    let mut h = Harness::new(Axis::Both, Some(linear()));
    h.app.target = RAIL;
    for _ in 0..3 {
        h.frame();
    }
    h.app.animated = false;
    for _ in 0..40 {
        h.frame();
    }
    assert_eq!(h.app.ends, 1, "the height landed once");
    assert_eq!(h.content.last().height, RAIL);
}

/// A retarget before an owed `on_end` is paid does not cancel it.
#[test]
fn a_retarget_while_on_end_is_owed_keeps_the_owed_one() {
    let mut control = Harness::new(Axis::Width, Some(linear()));
    control.app.target = RAIL;
    let paid_at = frames_until_paid(&mut control);
    let landing = paid_at - 1;

    let mut h = Harness::new(Axis::Width, Some(linear()));
    h.app.target = RAIL;
    for _ in 0..landing {
        h.frame();
    }
    assert_eq!(h.app.ends, 0, "the landing paint only owes it");
    h.app.target = OPEN;
    h.run_to_rest();
    for _ in 0..10 {
        h.frame();
    }
    assert_eq!(h.app.ends, 2, "one for each landed transition");
}
