//! The multi-contact forwarding rule a hand-written gesture wrapper relies on,
//! driven through a real `RenderRoot` at the `frust_widgets::authoring` level.
//!
//! - When two widgets on the active path both call `capture_contacts` during
//!   the same capturing `Down`, the outermost one is the captor: it receives
//!   every other contact's real events, and the inner one hears nothing for
//!   them unless the captor forwards.
//! - A captor re-delivers a secondary contact's real event with `event_child`;
//!   the child's handler reads that contact's own `pointer_id`.
//! - `release_captured_child` called from the captor's own handler (on the
//!   claimant's event) cancels and clears the child's active path without
//!   voiding the captor's routing of later contacts.
//! - A captor removed from the tree mid-gesture leaves nothing captured.
//!   (The root's claimant latch persisting until the claimant lifts is a known
//!   limit and is not asserted here.)

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use frust_core::event::{PointerId, ScaleEvent, ScalePhase};
use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, FrameTime, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, PointerButton, PointerEvent, PointerPhase, RenderRoot, View, Widget,
};
use frust_widgets::authoring::{ChildPod, build_child, rebuild_child, teardown_child};
use frust_widgets::{Either, PinchDetectorView, either, pinch_detector};
use kurbo::{Point, Size};

type Log = Rc<RefCell<Vec<(PointerPhase, PointerId)>>>;

const T0: PointerId = PointerId::touch(0);
const T1: PointerId = PointerId::touch(1);
const T2: PointerId = PointerId::touch(2);

#[derive(Default)]
struct St {
    swapped: bool,
    scales: Vec<ScaleEvent>,
}

fn pe(phase: PointerPhase, x: f64, y: f64) -> PointerEvent {
    PointerEvent {
        phase,
        position: Point::new(x, y),
        button: PointerButton::Primary,
    }
}

fn touch(id: PointerId, phase: PointerPhase, x: f64, y: f64) -> InputEvent {
    InputEvent::PointerContact {
        pointer_id: id,
        event: pe(phase, x, y),
    }
}

struct NullScene;
impl PaintScene for NullScene {
    fn fill_rect(&mut self, _o: Point, _s: Size, _c: peniko::Color) {}
    fn draw_text(&mut self, _o: Point, _t: &str) {}
}

// --- INNER: opts in on its own Down and records everything it receives -------

#[derive(Clone)]
struct InnerView {
    log: Log,
}
struct InnerWidget {
    log: Log,
}
impl View<St> for InnerView {
    type Element = InnerWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> InnerWidget {
        InnerWidget {
            log: self.log.clone(),
        }
    }
    fn rebuild(&self, _p: &Self, _e: &mut InnerWidget, _c: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}
impl Widget for InnerWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.max()
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Pointer(p) => {
                self.log.borrow_mut().push((p.phase, ctx.pointer_id()));
                if p.phase == PointerPhase::Down {
                    ctx.capture_pointer();
                    ctx.capture_contacts();
                }
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }
}

// --- OUTER: the gesture wrapper under test ------------------------------------

/// How the outer treats what it receives.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Records secondary contacts; forwards nothing but the claimant.
    Keep,
    /// Also re-delivers each secondary contact's real event to the child.
    Forward,
    /// On the claimant's first `Move`, cancels the child and releases it; the
    /// claimant is not forwarded afterwards.
    Release,
}

#[derive(Clone)]
struct OuterView<V> {
    child: V,
    log: Log,
    mode: Mode,
    /// Set once the outer has run its release.
    released: Rc<Cell<bool>>,
}
struct OuterWidget {
    child: ChildPod,
    log: Log,
    mode: Mode,
    released: Rc<Cell<bool>>,
    claimant: Option<PointerId>,
}
impl<V: View<St>> View<St> for OuterView<V> {
    type Element = OuterWidget;
    fn build(&self, ctx: &mut BuildCtx<'_>) -> OuterWidget {
        OuterWidget {
            child: build_child(&self.child, ctx),
            log: self.log.clone(),
            mode: self.mode,
            released: self.released.clone(),
            claimant: None,
        }
    }
    fn rebuild(&self, prev: &Self, el: &mut OuterWidget, ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        rebuild_child(&prev.child, &self.child, &mut el.child, ctx)
    }
    fn teardown(&self, el: &mut OuterWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child(&self.child, &mut el.child, ctx);
    }
}
impl Widget for OuterWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        bc.constrain(size)
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            self.child.event_child(ctx, event);
            return EventResult::Ignored;
        }
        let InputEvent::Pointer(p) = event else {
            return self.child.event_child(ctx, event);
        };
        let id = ctx.pointer_id();
        if self.claimant.is_none() {
            if p.phase != PointerPhase::Down {
                return self.child.event_child(ctx, event);
            }
            self.claimant = Some(id);
            ctx.capture_pointer();
            ctx.capture_contacts();
            self.log.borrow_mut().push((p.phase, id));
            self.child.event_child(ctx, event);
            return EventResult::Handled;
        }
        self.log.borrow_mut().push((p.phase, id));
        if self.claimant != Some(id) {
            if self.mode == Mode::Forward {
                self.child.event_child(ctx, event);
            }
            return EventResult::Handled;
        }
        // The claimant's own event.
        if matches!(p.phase, PointerPhase::Up | PointerPhase::Cancel) {
            self.claimant = None;
        }
        if self.mode == Mode::Release {
            if !self.released.get() && p.phase == PointerPhase::Move {
                self.released.set(true);
                let cancel =
                    InputEvent::Pointer(pe(PointerPhase::Cancel, p.position.x, p.position.y));
                self.child.event_child(ctx, &cancel);
                ctx.release_captured_child(&mut self.child);
            }
        } else {
            self.child.event_child(ctx, event);
        }
        EventResult::Handled
    }
    frust_widgets::authoring::visit_children!(child);
}

// --- Rigs ---------------------------------------------------------------------

type PlainRoot = RenderRoot<St, OuterView<InnerView>>;

struct Rig {
    root: PlainRoot,
    state: St,
    outer: Log,
    inner: Log,
    released: Rc<Cell<bool>>,
}

fn rig(mode: Mode) -> Rig {
    let outer: Log = Rc::default();
    let inner: Log = Rc::default();
    let released = Rc::new(Cell::new(false));
    let (o, i, r) = (outer.clone(), inner.clone(), released.clone());
    let mut logic = move |_: &mut St| OuterView {
        child: InnerView { log: i.clone() },
        log: o.clone(),
        mode,
        released: r.clone(),
    };
    let mut state = St::default();
    let mut root: PlainRoot = RenderRoot::new();
    root.rebuild(&mut logic, &mut state);
    root.layout(Size::new(400.0, 400.0));
    Rig {
        root,
        state,
        outer,
        inner,
        released,
    }
}

impl Rig {
    fn send(&mut self, id: PointerId, phase: PointerPhase, x: f64, y: f64) {
        self.root.event(&mut self.state, &touch(id, phase, x, y));
    }
}

use PointerPhase::{Cancel, Down, Move, Up};

// (a) Both opt in on one Down: the outermost is the captor.
#[test]
fn outermost_opt_in_is_the_captor_and_the_inner_hears_nothing_unforwarded() {
    let mut r = rig(Mode::Keep);
    r.send(T0, Down, 100.0, 100.0);
    r.send(T1, Down, 200.0, 200.0);
    r.send(T1, Move, 210.0, 200.0);
    r.send(T1, Up, 210.0, 200.0);
    assert_eq!(
        *r.outer.borrow(),
        [(Down, T0), (Down, T1), (Move, T1), (Up, T1),],
        "the outer is handed the second contact's real events, with its id"
    );
    assert_eq!(
        *r.inner.borrow(),
        [(Down, T0)],
        "the inner sees only the first contact unless the outer forwards"
    );
    assert!(
        r.root.is_pointer_captured(),
        "the first finger still holds it"
    );
    r.send(T0, Up, 100.0, 100.0);
    assert!(!r.root.is_pointer_captured());
}

// (b) The captor forwards: the child sees the second contact's own id.
#[test]
fn a_forwarded_secondary_contact_carries_its_own_pointer_id() {
    let mut r = rig(Mode::Forward);
    r.send(T0, Down, 100.0, 100.0);
    r.send(T1, Down, 200.0, 200.0);
    r.send(T1, Move, 210.0, 200.0);
    r.send(T1, Up, 210.0, 200.0);
    assert_eq!(
        *r.inner.borrow(),
        [(Down, T0), (Down, T1), (Move, T1), (Up, T1)],
        "the inner reads the second pointer id, not the first"
    );
}

// (c) The captor takes the gesture over; later contacts still reach it.
#[test]
fn release_captured_child_keeps_the_captors_contact_routing() {
    let mut r = rig(Mode::Release);
    r.send(T0, Down, 100.0, 100.0);
    r.send(T1, Down, 200.0, 200.0);
    r.send(T0, Move, 110.0, 100.0); // the outer cancels the child and releases it
    assert!(r.released.get());
    let after_release = r.inner.borrow().len();
    assert_eq!(
        r.inner.borrow().last().map(|(phase, _)| *phase),
        Some(Cancel),
        "the child was sent the synthesized Cancel"
    );

    r.send(T2, Down, 300.0, 300.0);
    r.send(T2, Move, 310.0, 300.0);
    assert!(
        r.outer.borrow().contains(&(Down, T2)) && r.outer.borrow().contains(&(Move, T2)),
        "a third contact still reaches the captor: {:?}",
        r.outer.borrow()
    );

    r.send(T0, Move, 120.0, 100.0);
    r.send(T0, Move, 130.0, 100.0);
    assert_eq!(
        r.inner.borrow().len(),
        after_release,
        "the released child receives no claimant moves"
    );
    r.send(T0, Up, 130.0, 100.0);
    assert!(!r.root.is_pointer_captured());
}

// (d) The captor leaves the tree mid-drag.
#[test]
fn removing_the_captor_mid_gesture_leaves_nothing_captured() {
    type SwapRoot = RenderRoot<St, Either<OuterView<InnerView>, InnerView>>;
    let outer: Log = Rc::default();
    let inner: Log = Rc::default();
    let after: Log = Rc::default();
    let (o, i, a) = (outer.clone(), inner.clone(), after.clone());
    let mut logic = move |s: &mut St| -> Either<OuterView<InnerView>, InnerView> {
        either(
            !s.swapped,
            || OuterView {
                child: InnerView { log: i.clone() },
                log: o.clone(),
                mode: Mode::Forward,
                released: Rc::default(),
            },
            || InnerView { log: a.clone() },
        )
    };
    let mut state = St::default();
    let mut root: SwapRoot = RenderRoot::new();
    root.rebuild(&mut logic, &mut state);
    root.layout(Size::new(400.0, 400.0));
    let mut scene = NullScene;
    root.paint(&mut scene, FrameTime::from_nanos(0));

    root.event(&mut state, &touch(T0, Down, 100.0, 100.0));
    root.event(&mut state, &touch(T1, Down, 200.0, 200.0));
    root.event(&mut state, &touch(T0, Move, 110.0, 100.0));
    assert!(root.is_pointer_captured());

    state.swapped = true;
    root.rebuild(&mut logic, &mut state);
    root.layout(Size::new(400.0, 400.0));
    root.paint(&mut scene, FrameTime::from_nanos(16_000_000));

    // The claimant latch persists until the claimant lifts (known, not asserted
    // as fixed); everything still must be deliverable without a panic.
    root.event(&mut state, &touch(T0, Move, 120.0, 100.0));
    root.event(&mut state, &touch(T1, Move, 210.0, 200.0));
    root.event(&mut state, &touch(T1, Up, 210.0, 200.0));
    root.event(&mut state, &touch(T0, Up, 120.0, 100.0));
    assert!(!root.is_pointer_captured(), "nothing is left captured");

    let before = after.borrow().len();
    root.event(&mut state, &touch(T0, Down, 50.0, 50.0));
    root.event(&mut state, &touch(T0, Up, 50.0, 50.0));
    let fresh: Vec<_> = after.borrow()[before..].to_vec();
    assert_eq!(
        fresh,
        [(Down, T0), (Up, T0)],
        "a fresh Down reaches what replaced the captor"
    );
}

// (e) A real pinch detector below the forwarding outer still pinches.
#[test]
fn pinch_detector_below_a_forwarding_outer_reports_the_pinch() {
    type PinchRoot = RenderRoot<St, OuterView<PinchDetectorView<St>>>;
    let outer: Log = Rc::default();
    let leaf: Log = Rc::default();
    let (o, l) = (outer.clone(), leaf.clone());
    let mut logic = move |_: &mut St| OuterView {
        child: pinch_detector(InnerView { log: l.clone() })
            .on_scale(|s: &mut St, e| s.scales.push(e)),
        log: o.clone(),
        mode: Mode::Forward,
        released: Rc::default(),
    };
    let mut state = St::default();
    let mut root: PinchRoot = RenderRoot::new();
    root.rebuild(&mut logic, &mut state);
    root.layout(Size::new(400.0, 400.0));
    let mut scene = NullScene;
    root.paint(&mut scene, FrameTime::from_nanos(0));

    root.event(&mut state, &touch(T0, Down, 100.0, 100.0));
    root.event(&mut state, &touch(T1, Down, 120.0, 100.0));
    root.paint(&mut scene, FrameTime::from_nanos(16_000_000));
    root.event(&mut state, &touch(T1, Move, 160.0, 100.0)); // 20 -> 60: Begin
    root.paint(&mut scene, FrameTime::from_nanos(32_000_000));
    root.event(&mut state, &touch(T1, Move, 220.0, 100.0)); // 60 -> 120
    root.event(&mut state, &touch(T1, Up, 220.0, 100.0));

    let phases: Vec<_> = state.scales.iter().map(|e| e.phase).collect();
    assert_eq!(
        phases,
        [ScalePhase::Begin, ScalePhase::Update, ScalePhase::End],
        "outer received {:?}",
        outer.borrow()
    );
    assert!((state.scales[1].scale_delta - 2.0).abs() < 1e-12);
    assert_eq!(state.scales[1].focal, Point::new(160.0, 100.0));
}
