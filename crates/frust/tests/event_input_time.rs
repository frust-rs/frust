//! A custom widget reads `EventCtx::input_time` and sees the Tester's pumped clock.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, InputEvent, LayoutCtx, PaintCtx,
    PaintScene, Point, PointerButton, PointerEvent, PointerPhase, Size, View, Widget,
};
use frust::testing::Tester;
use frust::{Component, FrameTime, component};

const SIZE: Size = Size::new(100.0, 100.0);

type Log = Rc<RefCell<Vec<FrameTime>>>;

struct ProbeWidget(Log);

impl Widget for ProbeWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(SIZE)
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Pointer(pointer) = event else {
            return EventResult::Ignored;
        };
        if pointer.phase != PointerPhase::Down {
            return EventResult::Ignored;
        }
        let now = ctx.input_time();
        self.0.borrow_mut().push(now);
        EventResult::Handled
    }
}

struct Probe(Log);

impl View<()> for Probe {
    type Element = ProbeWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> ProbeWidget {
        ProbeWidget(Rc::clone(&self.0))
    }
    fn rebuild(&self, _prev: &Self, _el: &mut ProbeWidget, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

/// The boundary the probe sits behind: it builds a fresh inner event context mid-pass.
struct Page(Log);

impl Component for Page {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        Probe(Rc::clone(&self.0))
    }
}

fn down() -> InputEvent {
    InputEvent::Pointer(PointerEvent {
        phase: PointerPhase::Down,
        position: Point::new(50.0, 50.0),
        button: PointerButton::Primary,
    })
}

#[test]
fn tester_events_read_the_pumped_clock() {
    let log = Log::default();
    let view_log = Rc::clone(&log);
    let mut tester = Tester::new(
        (),
        move |_: &mut ()| component(Page(Rc::clone(&view_log))),
        SIZE,
    );
    tester.pump(Duration::from_millis(400));
    let first_clock = tester.frame_time();
    tester.send(&down());
    tester.pump(Duration::from_millis(400));
    tester.send(&down());

    let times = log.borrow().clone();
    assert_eq!(times.len(), 2);
    assert_eq!(times[0], first_clock);
    assert_eq!(times[1], tester.frame_time());
    assert_eq!(
        times[1].saturating_sub(times[0]),
        Duration::from_millis(400)
    );
}
