//! A scroll surface that comes to rest leaves the published accessibility tree at the content's
//! new position: a shell publishes only when the semantics generation moves, so the scroll's
//! rest edge must move it. Each case publishes exactly as a shell does and compares the last
//! published bounds of a row against the live tree.
//!
//! The semantics refresh generation is process-global, so this file holds exactly one test.

use frust_core::accesskit::Role;
use frust_core::{
    AnyView, DiscardScene, FrameTime, InputEvent, PointerButton, PointerEvent, PointerPhase,
    RenderRoot, SemanticsUpdate, any, semantics_refresh_generation,
};
use frust_text::TextContext;
use frust_widgets::{Column, SizedBox, scroll_view, semantics};
use kurbo::{Point, Size};

const WINDOW: Size = Size::new(300.0, 200.0);
const ROWS: usize = 20;
const ROW: f64 = 50.0;
const TARGET: &str = "row 3";

struct Rig {
    root: RenderRoot<(), AnyView<()>>,
    tcx: TextContext,
    logic: fn(&mut ()) -> AnyView<()>,
    clock_ms: u64,
    seen: u64,
    published: Option<SemanticsUpdate>,
}

impl Rig {
    fn new() -> Self {
        let logic = |_: &mut ()| -> AnyView<()> {
            any(scroll_view(Column(
                (0..ROWS)
                    .map(|i| {
                        any(semantics(SizedBox::<()>(None, Some(ROW)))
                            .label(format!("row {i}"))
                            .role(Role::Label))
                    })
                    .collect::<Vec<_>>(),
            )))
        };
        Rig {
            root: RenderRoot::new(),
            tcx: TextContext::new(),
            logic,
            clock_ms: 0,
            seen: u64::MAX,
            published: None,
        }
    }

    fn publish(&mut self) {
        if let Some(update) = self.root.semantics_if_changed(self.seen) {
            self.seen = self.root.semantics_generation();
            self.published = Some(update);
        }
    }

    /// One frame, publishing after layout and again after a paint that moved the generation.
    fn frame(&mut self) {
        self.root.rebuild(&mut self.logic, &mut ());
        self.root.layout_with_text(WINDOW, &mut self.tcx);
        self.publish();
        self.clock_ms += 16;
        self.root.paint(
            &mut DiscardScene,
            FrameTime::from_nanos(self.clock_ms * 1_000_000),
        );
        self.publish();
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

    fn y_of(update: &SemanticsUpdate) -> Option<f64> {
        update
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(TARGET))
            .and_then(|(_, node)| node.bounds())
            .map(|rect| rect.y0)
    }

    fn live_y(&self) -> Option<f64> {
        Self::y_of(&self.root.semantics())
    }

    fn published_y(&self) -> Option<f64> {
        self.published.as_ref().and_then(Self::y_of)
    }

    /// Drag the content up by `distance`, in steps a frame apart; `pause` frames before release.
    fn drag(&mut self, distance: f64, pause: usize) {
        let x = 150.0;
        let mut y = 150.0;
        self.pointer(PointerPhase::Down, Point::new(x, y));
        let steps = 8;
        for _ in 0..steps {
            y -= distance / f64::from(steps);
            self.pointer(PointerPhase::Move, Point::new(x, y));
            self.frame();
        }
        for _ in 0..pause {
            // Held still: the estimator's window empties, so the release is no fling.
            self.pointer(PointerPhase::Move, Point::new(x, y));
            self.frame();
        }
        self.pointer(PointerPhase::Up, Point::new(x, y));
    }

    fn settle(&mut self) {
        for _ in 0..600 {
            self.frame();
        }
    }
}

#[test]
fn a_scroll_coming_to_rest_republishes_the_tree() {
    // A drag held still, then released: no fling.
    let mut rig = Rig::new();
    for _ in 0..3 {
        rig.frame();
    }
    let start = rig.live_y().expect("the target row is live");
    assert_eq!(rig.published_y(), Some(start));
    let refreshes = semantics_refresh_generation();
    rig.drag(80.0, 60);
    rig.settle();
    let live = rig.live_y().expect("live");
    // The drag's own travel less the slop it spends taking the gesture over.
    assert!(
        (40.0..=80.0).contains(&(start - live)),
        "the drag moved {start} -> {live}"
    );
    assert_eq!(
        rig.published_y(),
        Some(live),
        "no-fling drag published at rest"
    );
    let used = semantics_refresh_generation() - refreshes;
    assert!(used <= 2, "one drag-and-settle raised {used} refreshes");

    // A drag released at speed: a fling that settles.
    let mut rig = Rig::new();
    for _ in 0..3 {
        rig.frame();
    }
    let start = rig.live_y().expect("live");
    let refreshes = semantics_refresh_generation();
    rig.drag(120.0, 0);
    rig.settle();
    let live = rig.live_y().expect("live");
    assert!(live < start - 100.0, "the fling moved {start} -> {live}");
    assert_eq!(rig.published_y(), Some(live), "fling published at rest");
    let used = semantics_refresh_generation() - refreshes;
    assert!(used <= 2, "one drag-and-fling raised {used} refreshes");
}
