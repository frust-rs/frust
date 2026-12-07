//! A detent-driven sheet's content is published to the accessibility tree at
//! its painted position once the sheet stops moving. The sheet moves in paint,
//! where nothing else moves the semantics generation, so the controller asks
//! for a refresh as it comes to rest or jumps. The test publishes the way a
//! shell does (after each paint, only when the generation moved) and compares
//! the last publication with a live walk.
//!
//! This file holds one test: the refresh request is a process-wide counter, so
//! a second test running beside it would move the generation it counts.

use std::cell::RefCell;
use std::rc::Rc;

use frust_core::accesskit::{Rect, Role};
use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, DiscardScene, EventCtx, EventResult, FrameTime,
    InputEvent, LayoutCtx, PaintCtx, PaintScene, RenderRoot, SemanticsCtx, SemanticsUpdate,
    SpringDesc, View, Widget,
};
use frust_widgets::motion::{DetentController, Detents};
use kurbo::Size;

const WINDOW: Size = Size::new(400.0, 600.0);
const LABEL: &str = "sheet child";
const CHILD_HEIGHT: f64 = 40.0;
const SPRING: SpringDesc = SpringDesc {
    mass: 1.0,
    stiffness: 400.0,
    damping_ratio: 1.0,
};

type Shared = Rc<RefCell<DetentController>>;

struct Sheet {
    controller: Shared,
}

struct SheetWidget {
    controller: Shared,
}

impl View<()> for Sheet {
    type Element = SheetWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> SheetWidget {
        SheetWidget {
            controller: Rc::clone(&self.controller),
        }
    }
    fn rebuild(
        &self,
        _prev: &Self,
        element: &mut SheetWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.controller = Rc::clone(&self.controller);
        ChangeFlags::NONE
    }
}

impl Widget for SheetWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = bc.max();
        self.controller.borrow_mut().set_extent(size.height);
        size
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let mut controller = self.controller.borrow_mut();
        if controller.is_settling() && controller.advance(ctx.frame_time()) {
            ctx.request_frame();
        }
        scene.fill_rect(ctx.origin(), ctx.size(), peniko::Color::BLACK);
    }
    fn event(&mut self, _ctx: &mut EventCtx, _event: &InputEvent) -> EventResult {
        EventResult::Ignored
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let controller = self.controller.borrow();
        let origin = ctx.origin();
        let top = origin.y + ctx.size().height * (1.0 - controller.progress());
        let width = ctx.size().width;
        ctx.push_node(Role::Button, |node| {
            node.set_label(LABEL);
            node.set_bounds(Rect {
                x0: origin.x,
                y0: top,
                x1: origin.x + width,
                y1: top + CHILD_HEIGHT,
            });
        });
    }
}

fn child_bounds(update: &SemanticsUpdate) -> Rect {
    update
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(LABEL))
        .and_then(|(_, node)| node.bounds())
        .expect("the sheet publishes its child")
}

/// A shell's view of the tree: the last publication, kept while the semantics
/// generation stays put.
struct Rig {
    root: RenderRoot<(), Sheet>,
    app: Box<dyn FnMut(&mut ()) -> Sheet>,
    controller: Shared,
    seen: u64,
    published: Rect,
    now_ms: u64,
    /// How many times the generation moved since the count was last reset.
    moves: u32,
}

impl Rig {
    fn new() -> Self {
        let controller: Shared = Rc::new(RefCell::new(DetentController::new(
            Detents::new(&[200.0]),
            WINDOW.height,
        )));
        let app = {
            let controller = Rc::clone(&controller);
            move |_: &mut ()| Sheet {
                controller: Rc::clone(&controller),
            }
        };
        let mut rig = Rig {
            root: RenderRoot::new(),
            app: Box::new(app),
            controller,
            seen: 0,
            published: Rect::default(),
            now_ms: 0,
            moves: 0,
        };
        rig.frame();
        rig.controller.borrow_mut().jump_to(200.0 / WINDOW.height);
        rig.frame();
        rig.moves = 0;
        rig
    }

    /// Rebuild, lay out and paint one frame, then publish if the generation
    /// moved; whether the paint asked for another frame.
    fn frame(&mut self) -> bool {
        self.now_ms += 16;
        self.root.rebuild(&mut self.app, &mut ());
        self.root.layout(WINDOW);
        let outcome = self.root.paint(
            &mut DiscardScene,
            FrameTime::from_nanos(self.now_ms * 1_000_000),
        );
        if let Some(update) = self.root.semantics_if_changed(self.seen) {
            self.seen = self.root.semantics_generation();
            self.published = child_bounds(&update);
            self.moves += 1;
        }
        outcome.needs_frame
    }

    fn settle(&mut self) {
        for _ in 0..240 {
            if !self.frame() {
                return;
            }
        }
        panic!("the sheet never came to rest");
    }

    fn live(&self) -> Rect {
        child_bounds(&self.root.semantics())
    }
}

#[test]
fn the_child_is_published_where_the_sheet_rests() {
    let mut rig = Rig::new();
    assert_eq!(rig.published, rig.live(), "mounted at rest");
    let before = rig.published;

    // A taller resting detent: the sheet springs up to it.
    rig.moves = 0;
    rig.controller
        .borrow_mut()
        .set_detents(Detents::new(&[380.0]), SPRING);
    rig.settle();
    let live = rig.live();
    assert_ne!(live, before, "the sheet moved");
    assert_eq!(rig.published, live, "published position after the settle");
    assert!(
        rig.moves <= 2,
        "no per-frame refresh while moving: the generation moved {} times",
        rig.moves
    );

    // A programmatic jump publishes on the next paint.
    rig.controller.borrow_mut().jump_to(0.25);
    rig.frame();
    assert_eq!(rig.published, rig.live(), "published position after a jump");
    assert_ne!(rig.published, live, "the jump moved the sheet");

    // A clamped drag to the top, released under reduce motion: the release moves
    // nothing, yet it ends the drag, so the final positions are published.
    rig.controller.borrow_mut().jump_to(0.1);
    rig.frame();
    assert_eq!(rig.published, rig.live(), "published before the drag");
    let before = rig.published;
    {
        let mut controller = rig.controller.borrow_mut();
        controller.set_reduce_motion(true);
        controller.begin_drag();
        controller.drag_by(-WINDOW.height, 1.0);
    }
    rig.frame();
    assert_ne!(rig.live(), before, "the drag moved the sheet");
    assert_eq!(rig.published, before, "nothing publishes while dragging");
    let release = rig.controller.borrow_mut().release(
        0.0,
        1.0,
        frust_widgets::motion::DismissPolicy::SpringBack,
        SPRING,
    );
    assert!(matches!(
        release,
        frust_widgets::motion::DetentRelease::SnapTo(_)
    ));
    rig.frame();
    assert_eq!(
        rig.published,
        rig.live(),
        "published position after a clamped release"
    );
}
