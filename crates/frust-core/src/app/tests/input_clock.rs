//! The raw input clock an event dispatch reads: `EventCtx::input_time`.

use super::*;
use crate::anim::with_thread_animation_time_scale;

const MS: u64 = 1_000_000;

type Seen = Rc<RefCell<Vec<(&'static str, FrameTime)>>>;

/// A leaf recording `ctx.input_time()` per event, optionally driving an inner root mid-event.
struct Probe {
    seen: Seen,
    inner: Option<Rc<RefCell<RenderRoot<(), ProbeView>>>>,
}

impl crate::widget::Widget for Probe {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(100.0, 100.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let tag = match event {
            InputEvent::Pointer(_) => "down",
            InputEvent::Housekeeping => "housekeeping",
            _ => return EventResult::Ignored,
        };
        self.seen.borrow_mut().push((tag, ctx.input_time()));
        if let Some(inner) = &self.inner {
            inner.borrow_mut().event(&mut (), event);
            self.seen.borrow_mut().push(("after", ctx.input_time()));
        }
        EventResult::Handled
    }
}

#[derive(Clone)]
struct ProbeView {
    seen: Seen,
    inner: Option<Rc<RefCell<RenderRoot<(), ProbeView>>>>,
}

impl View<()> for ProbeView {
    type Element = Probe;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> Probe {
        Probe {
            seen: Rc::clone(&self.seen),
            inner: self.inner.clone(),
        }
    }
    fn rebuild(&self, _p: &Self, _e: &mut Probe, _c: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

fn root_with(view: ProbeView) -> RenderRoot<(), ProbeView> {
    let mut root: RenderRoot<(), ProbeView> = RenderRoot::new();
    root.rebuild(&mut move |_: &mut ()| view.clone(), &mut ());
    root.layout(Size::new(100.0, 100.0));
    root
}

fn harness() -> (RenderRoot<(), ProbeView>, Seen) {
    let seen: Seen = Rc::default();
    let root = root_with(ProbeView {
        seen: Rc::clone(&seen),
        inner: None,
    });
    (root, seen)
}

fn paint_at(root: &mut RenderRoot<(), ProbeView>, nanos: u64) {
    root.paint(&mut RecordingScene::default(), FrameTime::from_nanos(nanos));
}

fn down() -> InputEvent {
    InputEvent::Pointer(PointerEvent {
        phase: PointerPhase::Down,
        position: Point::new(50.0, 50.0),
        button: PointerButton::Primary,
    })
}

fn last(seen: &Seen) -> FrameTime {
    seen.borrow().last().expect("the probe saw an event").1
}

#[test]
fn the_event_clock_is_zero_before_the_first_paint() {
    let (mut root, seen) = harness();
    root.event(&mut (), &down());
    assert_eq!(last(&seen), FrameTime::ZERO);
    assert_eq!(root.input_time(), FrameTime::ZERO);
}

#[test]
fn an_event_reads_the_last_paints_raw_clock() {
    let (mut root, seen) = harness();
    paint_at(&mut root, 250 * MS);
    root.event(&mut (), &down());
    assert_eq!(last(&seen), FrameTime::from_nanos(250 * MS));
}

#[test]
fn the_event_clock_is_raw_under_an_animation_time_scale() {
    let (mut root, seen) = harness();
    with_thread_animation_time_scale(0.5, || paint_at(&mut root, 400 * MS));
    root.event(&mut (), &down());
    assert_eq!(last(&seen), FrameTime::from_nanos(400 * MS));
}

#[test]
fn advance_input_time_moves_the_event_clock_forward() {
    let (mut root, seen) = harness();
    paint_at(&mut root, 100 * MS);
    root.advance_input_time(FrameTime::from_nanos(130 * MS));
    root.event(&mut (), &down());
    assert_eq!(last(&seen), FrameTime::from_nanos(130 * MS));
}

#[test]
fn advance_input_time_ignores_an_earlier_time() {
    let (mut root, seen) = harness();
    paint_at(&mut root, 100 * MS);
    root.advance_input_time(FrameTime::from_nanos(40 * MS));
    root.event(&mut (), &down());
    assert_eq!(last(&seen), FrameTime::from_nanos(100 * MS));
}

#[test]
fn a_paint_sets_the_event_clock_to_its_frame_time() {
    let (mut root, seen) = harness();
    root.advance_input_time(FrameTime::from_nanos(500 * MS));
    paint_at(&mut root, 200 * MS);
    root.event(&mut (), &down());
    assert_eq!(last(&seen), FrameTime::from_nanos(200 * MS));
}

#[test]
fn the_housekeeping_broadcast_reads_the_clock() {
    let (mut root, seen) = harness();
    paint_at(&mut root, 90 * MS);
    root.event(&mut (), &InputEvent::Housekeeping);
    let seen = seen.borrow();
    assert_eq!(
        seen.last().copied(),
        Some(("housekeeping", FrameTime::from_nanos(90 * MS)))
    );
}

#[test]
fn a_nested_root_dispatch_restores_the_outer_clock() {
    let inner_seen: Seen = Rc::default();
    let mut inner = root_with(ProbeView {
        seen: Rc::clone(&inner_seen),
        inner: None,
    });
    paint_at(&mut inner, 10 * MS);
    let outer_seen: Seen = Rc::default();
    let mut outer = root_with(ProbeView {
        seen: Rc::clone(&outer_seen),
        inner: Some(Rc::new(RefCell::new(inner))),
    });
    paint_at(&mut outer, 300 * MS);
    outer.event(&mut (), &down());
    assert_eq!(last(&inner_seen), FrameTime::from_nanos(10 * MS));
    let times: Vec<_> = outer_seen.borrow().iter().map(|(_, t)| *t).collect();
    assert_eq!(times, vec![FrameTime::from_nanos(300 * MS); 2]);
}

#[test]
fn a_bare_event_ctx_outside_a_root_reads_zero() {
    let mut count = 0u32;
    let ctx = EventCtx::new(&mut count, Point::ZERO, Size::ZERO);
    assert_eq!(ctx.input_time(), FrameTime::ZERO);
}
