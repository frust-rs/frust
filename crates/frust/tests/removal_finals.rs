//! A custom begin/change/end widget closes its bracket when it is removed mid-drag, through
//! `frust::authoring` alone: its `teardown` queues `BuildCtx::defer_final`, and the end callback
//! runs once, against the state of the boundary that owns the removed widget, on the pump that
//! removed it. The widget's `Cancel` arm only records the debt; it never calls `on_end`.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use frust::authoring::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, ErasedArgCallback, ErasedCallback,
    EventCtx, EventResult, InputEvent, LayoutCtx, PaintCtx, PaintScene, PointerPhase, SemanticsCtx,
    TypedArgCallback, View, Widget, any, build_child, erase_callback, erase_callback_arg,
    rebuild_child, teardown_child,
};
use frust::testing::Tester;
use frust::{Axis, Component, FlexView, colored_box, column, component, either, keyed, text};
use kurbo::{Point, Size, Vec2};

const SIZE: Size = Size::new(300.0, 300.0);
const FRAME: Duration = Duration::from_millis(16);
const IN_FIRST: Point = Point::new(20.0, 20.0);
const IN_SECOND: Point = Point::new(20.0, 70.0);

/// The declarative half: a begin/change/end bracket around a child.
struct ScrubView<State: 'static> {
    child: AnyView<State>,
    on_begin: Rc<dyn Fn(&mut State)>,
    on_change: TypedArgCallback<State, f64>,
    on_end: TypedArgCallback<State, f64>,
}

fn scrub<State: 'static>(
    on_begin: impl Fn(&mut State) + 'static,
    on_change: impl Fn(&mut State, f64) + 'static,
    on_end: impl Fn(&mut State, f64) + 'static,
) -> ScrubView<State> {
    ScrubView {
        child: any(colored_box().size(100.0, 50.0)),
        on_begin: Rc::new(on_begin),
        on_change: Rc::new(on_change),
        on_end: Rc::new(on_end),
    }
}

struct ScrubWidget {
    child: ChildPod,
    /// `on_begin` ran and `on_end` has not: owed on release, and on removal.
    open: bool,
    value: f64,
    on_begin: ErasedCallback,
    on_change: ErasedArgCallback<f64>,
    on_end: Option<ErasedArgCallback<f64>>,
}

impl<State: 'static> View<State> for ScrubView<State> {
    type Element = ScrubWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> ScrubWidget {
        ScrubWidget {
            child: build_child(&self.child, ctx),
            open: false,
            value: 0.0,
            on_begin: erase_callback(&self.on_begin),
            on_change: erase_callback_arg(&self.on_change),
            on_end: Some(erase_callback_arg(&self.on_end)),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut ScrubWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.on_begin = erase_callback(&self.on_begin);
        element.on_change = erase_callback_arg(&self.on_change);
        element.on_end = Some(erase_callback_arg(&self.on_end));
        rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut ScrubWidget, ctx: &mut BuildCtx<'_>) {
        // `open`: on_begin ran and on_end has not (covers a drag and a Cancel-owed end).
        if std::mem::take(&mut element.open)
            && let Some(mut on_end) = element.on_end.take()
        {
            let last = element.value;
            ctx.defer_final::<State>(move |ectx| on_end(ectx, last));
        }
        teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for ScrubWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        bc.constrain(size)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Pointer(pointer) = event else {
            return EventResult::Ignored;
        };
        match pointer.phase {
            PointerPhase::Down => {
                ctx.capture_pointer();
                self.open = true;
                self.value = pointer.position.x;
                (self.on_begin)(ctx);
            }
            PointerPhase::Move if self.open => {
                self.value = pointer.position.x;
                (self.on_change)(ctx, self.value);
            }
            PointerPhase::Up if self.open => {
                self.open = false;
                self.value = pointer.position.x;
                if let Some(on_end) = self.on_end.as_mut() {
                    on_end(ctx, self.value);
                }
            }
            // Only the debt is recorded: `open` stays set, so removal still owes the end. A
            // removal's synthesized Cancel runs over a throwaway state, so nothing is read here.
            PointerPhase::Cancel => {}
            _ => return EventResult::Ignored,
        }
        EventResult::Handled
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    frust::authoring::visit_children!(child);
}

#[derive(Default)]
struct Log {
    shown: bool,
    second_shown: bool,
    ids: Vec<u64>,
    begins: u32,
    ends: u32,
    last_end: f64,
}

fn log_scrub() -> ScrubView<Log> {
    scrub(
        |s: &mut Log| s.begins += 1,
        |_: &mut Log, _| {},
        |s: &mut Log, v| {
            s.ends += 1;
            s.last_end = v;
        },
    )
}

fn drag_then_remove(t: &mut Tester<Log, impl View<Log>>, at: Point) -> frust::testing::Gesture {
    let mut gesture = t.start_gesture(at);
    t.move_by(&mut gesture, Vec2::new(10.0, 0.0));
    assert_eq!((t.state().begins, t.state().ends), (1, 0));
    gesture
}

#[test]
fn removing_a_scrub_mid_drag_delivers_on_end_once() {
    let mut t = Tester::new(
        Log {
            shown: true,
            ..Log::default()
        },
        |log: &mut Log| column().children(log.shown.then(log_scrub)),
        SIZE,
    );
    let gesture = drag_then_remove(&mut t, IN_FIRST);
    t.state_mut().shown = false;
    t.pump(FRAME);
    assert_eq!(t.state().ends, 1, "the removing pump delivers it");
    assert_eq!(t.state().last_end, 30.0, "with the last value the drag had");
    t.pump(FRAME);
    t.pump(FRAME);
    assert_eq!(t.state().ends, 1);
    t.up(gesture);
    t.pump(FRAME);
    assert_eq!((t.state().begins, t.state().ends), (1, 1));
}

#[test]
fn removing_it_inside_a_keyed_list_delivers_on_end_once() {
    let mut t = Tester::new(
        Log {
            ids: vec![1, 2, 3],
            ..Log::default()
        },
        |log: &mut Log| {
            FlexView::new(
                Axis::Vertical,
                log.ids.iter().map(|id| keyed(*id, log_scrub())).collect(),
            )
        },
        SIZE,
    );
    let _gesture = drag_then_remove(&mut t, IN_SECOND);
    t.state_mut().ids = vec![1, 3];
    t.pump(FRAME);
    assert_eq!(t.state().ends, 1);
    t.pump(FRAME);
    t.pump(FRAME);
    assert_eq!(t.state().ends, 1);
}

#[test]
fn swapping_an_either_arm_delivers_on_end_once() {
    let mut t = Tester::new(
        Log {
            shown: true,
            ..Log::default()
        },
        |log: &mut Log| column().child(either(log.shown, log_scrub, || text("other"))),
        SIZE,
    );
    let _gesture = drag_then_remove(&mut t, IN_FIRST);
    t.state_mut().shown = false;
    t.pump(FRAME);
    assert_eq!(t.state().ends, 1);
    t.pump(FRAME);
    t.pump(FRAME);
    assert_eq!(t.state().ends, 1);
}

struct Holder {
    ended: Rc<Cell<u32>>,
}

struct HolderState {
    ended: Rc<Cell<u32>>,
}

impl Component for Holder {
    type State = HolderState;

    fn init(&self) -> HolderState {
        HolderState {
            ended: self.ended.clone(),
        }
    }

    fn build(&self, _state: &mut HolderState) -> impl View<HolderState> {
        scrub(
            |_: &mut HolderState| {},
            |_: &mut HolderState, _| {},
            |s: &mut HolderState, _| s.ended.set(s.ended.get() + 1),
        )
    }
}

#[test]
fn a_scrub_inside_a_removed_component_ends_against_that_components_state() {
    let ended = Rc::new(Cell::new(0));
    let shared = ended.clone();
    let mut t = Tester::new(
        Log {
            shown: true,
            ..Log::default()
        },
        move |log: &mut Log| {
            column().children(log.shown.then(|| {
                component(Holder {
                    ended: shared.clone(),
                })
            }))
        },
        SIZE,
    );
    let _gesture = t.start_gesture(IN_FIRST);
    assert_eq!(ended.get(), 0);
    t.state_mut().shown = false;
    t.pump(FRAME);
    assert_eq!(ended.get(), 1, "the component's own state received it");
    assert_eq!(t.state().ends, 0, "the root's state did not");
    t.pump(FRAME);
    t.pump(FRAME);
    assert_eq!(ended.get(), 1);
}

#[test]
fn an_on_end_that_removes_a_second_scrub_ends_both_once() {
    let mut t = Tester::new(
        Log {
            shown: true,
            second_shown: true,
            ..Log::default()
        },
        |log: &mut Log| {
            // Keyed, so each scrub keeps its identity when the one before it goes.
            let mut rows = Vec::new();
            if log.shown {
                rows.push(keyed(
                    1u64,
                    scrub(
                        |s: &mut Log| s.begins += 1,
                        |_: &mut Log, _| {},
                        |s: &mut Log, _| {
                            s.ends += 1;
                            s.second_shown = false;
                        },
                    ),
                ));
            }
            if log.second_shown {
                rows.push(keyed(2u64, log_scrub()));
            }
            FlexView::new(Axis::Vertical, rows)
        },
        SIZE,
    );
    // The second scrub is cancelled mid-drag: its end is owed, not delivered.
    let second = t.start_gesture(IN_SECOND);
    t.cancel(second);
    assert_eq!((t.state().begins, t.state().ends), (1, 0));
    // The first is held mid-drag; removing it runs its end, which removes the second.
    let _first = t.start_gesture(IN_FIRST);
    assert_eq!(t.state().begins, 2);
    t.state_mut().shown = false;
    t.pump(FRAME);
    assert_eq!(t.state().ends, 2, "each end delivered");
    t.pump(FRAME);
    assert_eq!(t.state().ends, 2, "and only once");
}

#[test]
fn a_released_scrub_removed_later_delivers_nothing_more() {
    let mut t = Tester::new(
        Log {
            shown: true,
            ..Log::default()
        },
        |log: &mut Log| column().children(log.shown.then(log_scrub)),
        SIZE,
    );
    let gesture = drag_then_remove(&mut t, IN_FIRST);
    t.up(gesture);
    assert_eq!(t.state().ends, 1);
    t.state_mut().shown = false;
    t.pump(FRAME);
    t.pump(FRAME);
    assert_eq!((t.state().begins, t.state().ends), (1, 1));
}
