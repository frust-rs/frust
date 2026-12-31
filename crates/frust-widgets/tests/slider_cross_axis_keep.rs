//! A horizontal slider inside a vertical scroll surface. Once the slider's drag
//! has travelled past the touch slop sideways the surface stays out until the
//! press ends, however far the finger drifts up or down. Before that the
//! surface arbitrates as ever: a drag that goes vertical first scrolls it, and
//! a `Move` that crosses both slops is the surface's.
//!
//! Every frame is a full rebuild, layout and paint on a `RenderRoot`.

use frust_core::event::PointerId;
use frust_core::{
    AnyView, FrameTime, InputEvent, PaintScene, PointerButton, PointerEvent, PointerPhase,
    RenderRoot, View, any,
};
use frust_widgets::{Clamping, ScrollController, SizedBox, column, list_view, scroll_view, slider};
use kurbo::{Point, Size, Vec2};

const WINDOW: Size = Size::new(400.0, 400.0);
/// The row above the slider, so the finger has room to move up.
const ABOVE: f64 = 150.0;
/// The blank content's extent below: every surface has plenty to scroll.
const BLANK: f64 = 2000.0;
/// The thumb of a slider at `0.5`, `ABOVE` px down.
const ON_THUMB: Point = Point::new(200.0, ABOVE + 12.0);
/// A press on the blank content below the slider.
const ON_BLANK: Point = Point::new(200.0, 350.0);

#[derive(Clone, Copy, Debug)]
enum Surface {
    ScrollView,
    ListView,
}

struct Log {
    value: f64,
    changes: u32,
    slider_shown: bool,
}

struct NullScene;

impl PaintScene for NullScene {
    fn fill_rect(&mut self, _origin: Point, _size: Size, _color: peniko::Color) {}
    fn draw_text(&mut self, _origin: Point, _text: &str) {}
}

fn blank(height: f64) -> impl View<Log> {
    SizedBox::<Log>(Some(WINDOW.width), Some(height))
}

/// The slider, or a blank row once it left the tree.
fn row(value: f64, shown: bool) -> AnyView<Log> {
    if shown {
        any(slider(value, |log: &mut Log, value| {
            log.value = value;
            log.changes += 1;
        }))
    } else {
        any(blank(24.0))
    }
}

fn tree(surface: Surface, log: &Log, scroll: &ScrollController) -> AnyView<Log> {
    let (value, shown) = (log.value, log.slider_shown);
    match surface {
        Surface::ScrollView => any(scroll_view(
            column()
                .child(blank(ABOVE))
                .child(row(value, shown))
                .child(blank(BLANK)),
        )
        .physics(Clamping::new())
        .controller(scroll.clone())),
        Surface::ListView => any(list_view(20, ABOVE, move |index| {
            if index == 1 {
                // The second row starts `ABOVE` px down, as the column's does.
                any(column().child(row(value, shown)))
            } else {
                any(blank(ABOVE))
            }
        })
        .physics(Clamping::new())
        .controller(scroll.clone())),
    }
}

struct Harness {
    surface: Surface,
    scroll: ScrollController,
    root: RenderRoot<Log, AnyView<Log>>,
    log: Log,
    clock_ms: f64,
    at: Point,
}

impl Harness {
    fn new(surface: Surface) -> Self {
        let mut harness = Self {
            surface,
            scroll: ScrollController::new(),
            root: RenderRoot::new(),
            log: Log {
                value: 0.5,
                changes: 0,
                slider_shown: true,
            },
            clock_ms: 0.0,
            at: Point::ZERO,
        };
        harness.frame();
        harness.frame();
        assert!(harness.scroll.max_offset() > 0.0, "{surface:?} can scroll");
        harness
    }

    fn frame(&mut self) {
        let surface = self.surface;
        let scroll = self.scroll.clone();
        let mut logic = move |log: &mut Log| tree(surface, log, &scroll);
        self.root.rebuild(&mut logic, &mut self.log);
        self.root.layout(WINDOW);
        self.root.paint(
            &mut NullScene,
            FrameTime::from_nanos((self.clock_ms * 1_000_000.0) as u64),
        );
        self.clock_ms += 16.0;
    }

    fn pointer(&mut self, phase: PointerPhase, at: Point) {
        let event = InputEvent::PointerContact {
            pointer_id: PointerId::touch(0),
            event: PointerEvent {
                phase,
                position: at,
                button: PointerButton::Primary,
            },
        };
        self.root.event(&mut self.log, &event);
        self.at = at;
        self.frame();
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

    /// A new press on the blank content, dragged up, scrolls the surface.
    fn assert_next_press_scrolls(&mut self, what: &str) {
        let before = self.scroll.offset();
        self.down(ON_BLANK);
        self.drag(Vec2::new(0.0, -80.0), 8);
        self.up();
        assert!(
            self.scroll.offset() > before,
            "{what}: the surface scrolls ({:?})",
            self.surface
        );
    }
}

const SURFACES: [Surface; 2] = [Surface::ScrollView, Surface::ListView];

#[test]
fn a_started_slider_drag_survives_vertical_drift() {
    for surface in SURFACES {
        let mut h = Harness::new(surface);
        h.down(ON_THUMB);
        h.drag(Vec2::new(40.0, 0.0), 4);
        assert!((h.log.value - 0.6).abs() < 1e-9, "{surface:?}");
        let changes = h.log.changes;
        h.drag(Vec2::new(80.0, -120.0), 8);
        assert_eq!(h.log.changes, changes + 8, "{surface:?}: every Move");
        assert!((h.log.value - 0.8).abs() < 1e-9, "{surface:?}");
        // A cancelled slider reports nothing for a later Move.
        h.drag(Vec2::new(40.0, 0.0), 1);
        assert!((h.log.value - 0.9).abs() < 1e-9, "{surface:?}");
        h.up();
        assert_eq!(h.scroll.offset(), 0.0, "{surface:?}");
        h.assert_next_press_scrolls("after Up");
    }
}

#[test]
fn a_vertical_drag_from_the_slider_still_scrolls() {
    for surface in SURFACES {
        let mut h = Harness::new(surface);
        h.down(ON_THUMB);
        h.drag(Vec2::new(0.0, -40.0), 4);
        let changes = h.log.changes;
        h.drag(Vec2::new(80.0, -40.0), 4);
        h.up();
        assert!(h.scroll.offset() > 0.0, "{surface:?}");
        assert_eq!(h.log.changes, changes, "{surface:?}: the slider let go");
    }
}

/// The surface sees each Move before the slider does.
#[test]
fn one_move_across_both_slops_is_the_surfaces() {
    let mut h = Harness::new(Surface::ScrollView);
    h.down(ON_THUMB);
    h.drag(Vec2::new(30.0, -60.0), 1);
    h.drag(Vec2::new(40.0, -40.0), 4);
    h.up();
    assert!(h.scroll.offset() > 0.0);
}

#[test]
fn the_surface_scrolls_again_after_a_cancel() {
    let mut h = Harness::new(Surface::ScrollView);
    h.down(ON_THUMB);
    h.drag(Vec2::new(40.0, 0.0), 4);
    h.pointer(PointerPhase::Cancel, h.at);
    h.assert_next_press_scrolls("after Cancel");
}

#[test]
fn the_surface_takes_the_press_back_once_the_slider_is_removed_mid_drag() {
    let mut h = Harness::new(Surface::ScrollView);
    h.down(ON_THUMB);
    h.drag(Vec2::new(40.0, 0.0), 4);
    h.log.slider_shown = false;
    h.frame();
    h.drag(Vec2::new(0.0, -80.0), 8);
    h.up();
    assert!(h.scroll.offset() > 0.0);
}
