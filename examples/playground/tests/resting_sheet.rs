//! Headless tests of the Sheet section's resting sheet: `sheet::demo` mounted
//! on a `RenderRoot` at phone size, driven by pointer events on the raw input
//! clock, and read back through the grab handle's accessibility node, whose
//! bounds follow the sheet's top edge.

use std::any::Any;
use std::sync::Arc;

use frust::{Brightness, MotionScheme, Theme, View, provide_context};
use frust_core::accesskit::{Action, NodeId, Role};
use frust_core::{
    DiscardScene, FrameTime, InputEvent, PaintOutcome, PointerButton, PointerEvent, PointerPhase,
    RenderRoot,
};
use frust_reactive::ReactiveRuntime;
use frust_text::TextContext;
use kurbo::{Point, Rect, Size};
use reactive_graph::owner::Owner;

use playground::PlaygroundState;
use playground::pages::sheet::{self, TOP_GAP};

const PHONE: Size = Size::new(390.0, 844.0);
const FRAME_MS: u64 = 16;
const LOW: f64 = 0.25;
const MID: f64 = 0.6;
const FULL: f64 = 1.0;
const HANDLE_LABEL: &str = "Sheet handle";

/// The demo route mounted alone, with its own clock in milliseconds: input
/// and frame time both read it, as on a shell.
struct Harness<V: View<PlaygroundState>> {
    _owner: Owner,
    build: fn(&mut PlaygroundState) -> V,
    root: RenderRoot<PlaygroundState, V>,
    state: PlaygroundState,
    tcx: TextContext,
    now_ms: u64,
}

fn logic(state: &mut PlaygroundState) -> impl View<PlaygroundState> + use<> {
    sheet::demo(state.nav.clone())
}

fn at(ms: u64) -> FrameTime {
    FrameTime::from_nanos(ms * 1_000_000)
}

/// Mount the route under a theme with `reduce_motion`, and paint once at 0 ms.
fn mount(reduce_motion: bool) -> Harness<impl View<PlaygroundState>> {
    let _ = ReactiveRuntime::init(Arc::new(|| {}));
    let owner = Owner::new();
    owner.set();
    let theme = Theme::builder(frust_material::baseline())
        .brightness(Brightness::Light)
        .map_motion(move |m: MotionScheme| MotionScheme { reduce_motion, ..m })
        .build();
    provide_context(theme.clone());
    let mut root = RenderRoot::new();
    root.set_theme(Box::new(theme));
    let mut harness = Harness::new(logic, owner, root);
    harness.paint();
    harness
}

impl<V: View<PlaygroundState>> Harness<V> {
    fn new(
        build: fn(&mut PlaygroundState) -> V,
        owner: Owner,
        root: RenderRoot<PlaygroundState, V>,
    ) -> Self {
        Self {
            _owner: owner,
            build,
            root,
            state: PlaygroundState::new(),
            tcx: TextContext::new(),
            now_ms: 0,
        }
    }

    /// Rebuild, lay out and paint at the current clock.
    fn paint(&mut self) -> PaintOutcome {
        let mut build = self.build;
        self.root.rebuild(&mut build, &mut self.state);
        let tcx: &mut dyn Any = &mut self.tcx;
        self.root.layout_with_text(PHONE, tcx);
        self.root.paint(&mut DiscardScene, at(self.now_ms))
    }

    /// Advance the clock one frame and paint.
    fn frame(&mut self) -> PaintOutcome {
        self.now_ms += FRAME_MS;
        self.paint()
    }

    /// Advance the clock without painting.
    fn wait(&mut self, ms: u64) {
        self.now_ms += ms;
    }

    /// Paint frames until nothing asks for another; the progress at rest, and
    /// the lowest progress any of those frames showed.
    fn settle(&mut self) -> (f64, f64) {
        let mut lowest = self.progress();
        for _ in 0..240 {
            let outcome = self.frame();
            lowest = lowest.min(self.progress());
            if !outcome.needs_frame {
                return (self.progress(), lowest);
            }
        }
        panic!("the sheet never came to rest");
    }

    fn pointer(&mut self, phase: PointerPhase, position: Point) {
        self.root.advance_input_time(at(self.now_ms));
        self.root.event(
            &mut self.state,
            &InputEvent::Pointer(PointerEvent {
                phase,
                position,
                button: PointerButton::Primary,
            }),
        );
    }

    /// Press the middle of the handle; the press point.
    fn press(&mut self) -> Point {
        let grab = self.handle().1.center();
        self.pointer(PointerPhase::Down, grab);
        grab
    }

    /// From `from`, move `steps` times by `dy` each, a frame apart, painting
    /// after each move; the last position.
    fn drag(&mut self, from: Point, dy: f64, steps: u32) -> Point {
        let mut position = from;
        for _ in 0..steps {
            self.now_ms += FRAME_MS;
            position.y += dy;
            self.pointer(PointerPhase::Move, position);
            self.paint();
        }
        position
    }

    fn lift(&mut self, position: Point) {
        self.pointer(PointerPhase::Up, position);
    }

    fn sheet_bounds(&self) -> Rect {
        self.root
            .inspect()
            .iter()
            .find(|node| node.type_name.contains("RestingSheetWidget"))
            .map(|node| node.bounds)
            .expect("the sheet is laid out")
    }

    /// The handle's node id and bounds.
    fn handle(&self) -> (NodeId, Rect) {
        let update = self.root.semantics();
        let (id, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Slider && n.label() == Some(HANDLE_LABEL))
            .expect("the handle publishes a node");
        let b = node.bounds().expect("the handle node has bounds");
        (*id, Rect::new(b.x0, b.y0, b.x1, b.y1))
    }

    fn handle_value(&self) -> Option<String> {
        let update = self.root.semantics();
        let id = self.handle().0;
        update
            .nodes
            .iter()
            .find(|(node_id, _)| *node_id == id)
            .and_then(|(_, n)| n.value().map(str::to_string))
    }

    /// The sheet's extent: its height less the band above Full.
    fn extent(&self) -> f64 {
        self.sheet_bounds().height() - TOP_GAP
    }

    /// The sheet's visible height, from its top edge to the bottom.
    fn height(&self) -> f64 {
        self.sheet_bounds().y1 - self.handle().1.y0
    }

    fn progress(&self) -> f64 {
        self.height() / self.extent()
    }

    /// Perform an accessibility action on the control of `role` labelled `label`.
    fn act(&mut self, role: Role, label: &str, action: Action) {
        let update = self.root.semantics();
        let id = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == role && n.label() == Some(label))
            .map(|(id, _)| *id)
            .unwrap_or_else(|| panic!("no {role:?} labelled {label:?}"));
        self.root.advance_input_time(at(self.now_ms));
        self.root
            .perform_accessibility_action(&mut self.state, id, action);
    }

    /// Toggle the control strip's checkbox labelled `label`, then paint.
    fn toggle(&mut self, label: &str) {
        self.act(Role::CheckBox, label, Action::Click);
        self.frame();
    }
}

fn assert_near(actual: f64, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: expected {expected}, got {actual}"
    );
}

#[test]
fn the_sheet_rests_at_its_lowest_detent_on_first_paint() {
    let mut sheet = mount(false);
    assert!(sheet.extent() > 300.0, "the sheet fills the route");
    assert_near(sheet.progress(), LOW, 1e-9, "first paint");
    assert_eq!(sheet.handle_value().as_deref(), Some("Low"));
    let handle = sheet.handle().1;
    assert!(handle.height() >= 44.0, "a 44 px grab target at least");
    assert!(
        !sheet.frame().needs_frame,
        "a sheet at rest asks for no frame"
    );
}

#[test]
fn dragging_the_handle_up_past_full_is_resisted() {
    let mut sheet = mount(false);
    let extent = sheet.extent();
    // 0.75 of the extent reaches Full; 80 px more is the pull past it.
    let travel = (FULL - LOW) * extent + 80.0;
    let grab = sheet.press();
    let last = sheet.drag(grab, -travel / 8.0, 8);
    assert_near(
        sheet.height(),
        extent + 40.0,
        0.5,
        "a pull past Full shows at half",
    );
    sheet.wait(200);
    sheet.lift(last);
    let (rest, _) = sheet.settle();
    assert_near(rest, FULL, 1e-3, "released, it springs back to Full");
}

#[test]
fn dragging_the_handle_down_at_the_lowest_is_resisted_and_never_closes() {
    let mut sheet = mount(false);
    let low_height = sheet.height();
    let grab = sheet.press();
    let last = sheet.drag(grab, 30.0, 5);
    let released = sheet.progress();
    assert_near(
        sheet.height(),
        low_height - 75.0,
        0.5,
        "a pull under Low shows at half",
    );
    assert!(released > 0.0, "the sheet never reaches closed");
    // Let go mid-fling, straight down.
    sheet.lift(last);
    let (rest, lowest) = sheet.settle();
    assert!(
        lowest >= released - 1e-9,
        "the settle never dips under the release height: {lowest} < {released}"
    );
    assert_near(rest, LOW, 1e-3, "it returns to Low");
}

#[test]
fn with_the_floor_off_a_drag_to_closed_springs_back_to_the_lowest() {
    let mut sheet = mount(false);
    sheet.toggle("Floor at Low");
    let low_height = sheet.height();
    let grab = sheet.press();
    let last = sheet.drag(grab, (low_height + 40.0) / 4.0, 4);
    assert_near(sheet.progress(), 0.0, 1e-9, "the sheet follows to closed");
    sheet.wait(200);
    sheet.lift(last);
    let (rest, _) = sheet.settle();
    assert_near(rest, LOW, 1e-3, "a closed landing springs back to Low");
}

/// Three 30 px moves a frame apart, released on the last: about 1875 px/s up.
fn fast_upward_fling(sheet: &mut Harness<impl View<PlaygroundState>>) {
    let grab = sheet.press();
    let last = sheet.drag(grab, -30.0, 3);
    sheet.lift(last);
}

#[test]
fn a_fast_upward_fling_from_the_lowest_goes_to_the_highest() {
    let mut sheet = mount(false);
    fast_upward_fling(&mut sheet);
    let (rest, _) = sheet.settle();
    assert_near(rest, FULL, 1e-3, "a projected fling passes Mid");
}

#[test]
fn an_adjacent_fling_from_the_lowest_stops_at_mid() {
    let mut sheet = mount(false);
    sheet.toggle("Projected release");
    fast_upward_fling(&mut sheet);
    let (rest, _) = sheet.settle();
    assert_near(rest, MID, 1e-3, "an adjacent fling takes the next detent");
}

#[test]
fn a_release_settles_without_advancing_at_rest() {
    let mut sheet = mount(false);
    // No paint for a minute: an at-rest sheet's spring clock must not age.
    sheet.wait(60_000);
    let grab = sheet.press();
    let last = sheet.drag(grab, -30.0, 5);
    let released = sheet.height();
    sheet.wait(200);
    sheet.lift(last);
    sheet.frame();
    assert_near(
        sheet.height(),
        released,
        1e-6,
        "the first paint after the release",
    );
    sheet.frame();
    assert!(sheet.height() > released, "the next paint moves toward Mid");
    let (rest, _) = sheet.settle();
    assert_near(rest, MID, 1e-3, "it settles on Mid");
}

#[test]
fn reduce_motion_lands_the_release_in_one_paint() {
    let mut sheet = mount(true);
    let grab = sheet.press();
    let last = sheet.drag(grab, -30.0, 5);
    assert!(sheet.progress() < MID - 0.05, "released short of Mid");
    sheet.wait(200);
    sheet.lift(last);
    sheet.frame();
    assert_near(sheet.progress(), MID, 1e-9, "one paint after the release");
    sheet.frame();
    assert_near(sheet.progress(), MID, 1e-9, "and it stays");
}

#[test]
fn a_detent_button_animates_the_sheet() {
    let mut sheet = mount(false);
    sheet.act(Role::Button, "Mid", Action::Click);
    sheet.frame();
    assert_near(
        sheet.progress(),
        LOW,
        1e-9,
        "the first paint shows the start",
    );
    sheet.frame();
    let moving = sheet.progress();
    assert!(moving > LOW && moving < MID, "it animates, got {moving}");
    let (rest, _) = sheet.settle();
    assert_near(rest, MID, 1e-3, "it lands on Mid");
    assert_eq!(sheet.handle_value().as_deref(), Some("Mid"));
}

/// The handle's bounds in the last publication a shell would have made: after
/// each paint, a new tree only when the semantics generation moved.
#[test]
fn the_handle_is_published_where_the_sheet_comes_to_rest() {
    let mut sheet = mount(false);
    let mut seen = 0;
    let mut published = sheet.handle().1;
    let start = published;
    sheet.act(Role::Button, "Mid", Action::Click);
    let mut rested = false;
    for _ in 0..240 {
        let outcome = sheet.frame();
        if let Some(update) = sheet.root.semantics_if_changed(seen) {
            seen = sheet.root.semantics_generation();
            let (_, node) = update
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Slider && n.label() == Some(HANDLE_LABEL))
                .expect("the handle publishes a node");
            let b = node.bounds().expect("the handle node has bounds");
            published = Rect::new(b.x0, b.y0, b.x1, b.y1);
        }
        if !outcome.needs_frame {
            rested = true;
            break;
        }
    }
    assert!(rested, "the sheet never came to rest");
    let live = sheet.handle().1;
    assert!(live.y0 < start.y0, "the sheet rose to Mid");
    assert_eq!(published, live, "the published handle is where it rests");
}

#[test]
fn the_handle_steps_between_detents_by_accessibility_action() {
    let mut sheet = mount(false);
    sheet.act(Role::Slider, HANDLE_LABEL, Action::Increment);
    let (rest, _) = sheet.settle();
    assert_near(rest, MID, 1e-3, "Increment goes up one detent");
    sheet.act(Role::Slider, HANDLE_LABEL, Action::Increment);
    let (rest, _) = sheet.settle();
    assert_near(rest, FULL, 1e-3, "and again");
    sheet.act(Role::Slider, HANDLE_LABEL, Action::Decrement);
    let (rest, _) = sheet.settle();
    assert_near(rest, MID, 1e-3, "Decrement goes down one");
}

#[test]
fn swapping_detents_mid_drag_keeps_the_sheet_under_the_finger() {
    let mut sheet = mount(false);
    sheet.toggle("Swap detent set while dragging");
    let extent = sheet.extent();
    let grab = sheet.press();
    let last = sheet.drag(grab, -(0.9 - LOW) * extent / 10.0, 10);
    let held = sheet.height();
    assert_near(held / extent, 0.9, 1e-6, "dragged above Mid");
    // Two seconds into the drag the set loses Full.
    sheet.wait(2_100);
    sheet.paint();
    assert_near(
        sheet.height(),
        held,
        1e-6,
        "the swap does not move the sheet",
    );
    let last = sheet.drag(last, 20.0, 1);
    let moved = held - sheet.height();
    assert!(
        moved > 0.0 && moved < 20.0,
        "the sheet follows the finger down, resisted above the short set's Mid: {moved}"
    );
    sheet.wait(200);
    sheet.lift(last);
    let (rest, _) = sheet.settle();
    assert_near(
        rest,
        MID,
        1e-3,
        "the release lands on a detent of the short set",
    );
}
