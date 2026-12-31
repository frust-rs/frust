//! Reconciling a child list that mixes keyed and unkeyed children: a keyed
//! child matches by key, an unkeyed child by its ordinal among the unkeyed
//! children of its list. Covers `column()`, `grid()` and `wrap()`.
//!
//! [`Probe`]'s widget takes a serial number when it is built and keeps it across
//! rebuilds, so a serial names one widget instance; the integer the view carries
//! is the content that instance currently shows.

use std::any::Any;
use std::cell::{Cell, RefCell};

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, InputEvent, LayoutCtx, PaintCtx,
    PaintScene, PointerButton, PointerEvent, PointerPhase, RenderRoot, View, Widget,
};
use frust_widgets::{Either, FlexView, GridView, WrapView, column, grid, wrap};
use kurbo::{Point, Size};
use peniko::Color;

/// Application state: the contents whose captured press completed.
type Log = Vec<i32>;

const ROW_H: f64 = 10.0;

thread_local! {
    static NEXT_SERIAL: Cell<u32> = const { Cell::new(0) };
    /// `(serial, content, y)` per probe, in paint order.
    static PAINTED: RefCell<Vec<(u32, i32, f64)>> = const { RefCell::new(Vec::new()) };
    /// Serials of torn-down probes.
    static TORN_DOWN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// A leaf showing `content`. Each `KIND` is a distinct view and widget type.
struct Probe<const KIND: u8>(i32);

/// The kinds of the shift cases: a list row (what [`probe`] builds), a banner of
/// another type, and a field, which also takes focus when pressed.
const ROW: u8 = 0;
const BANNER: u8 = 1;
const FIELD: u8 = 2;

fn probe(content: i32) -> Probe<0> {
    Probe(content)
}

struct ProbeWidget<const KIND: u8> {
    serial: u32,
    content: i32,
    armed: bool,
}

impl<const KIND: u8> View<Log> for Probe<KIND> {
    type Element = ProbeWidget<KIND>;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> ProbeWidget<KIND> {
        ProbeWidget {
            serial: NEXT_SERIAL.replace(NEXT_SERIAL.get() + 1),
            content: self.0,
            armed: false,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut ProbeWidget<KIND>,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.content = self.0;
        if prev.0 == self.0 {
            ChangeFlags::NONE
        } else {
            ChangeFlags::PAINT
        }
    }

    fn teardown(&self, element: &mut ProbeWidget<KIND>, _ctx: &mut BuildCtx<'_>) {
        TORN_DOWN.with_borrow_mut(|torn| torn.push(element.serial));
    }
}

impl<const KIND: u8> Widget for ProbeWidget<KIND> {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(100.0, ROW_H))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        PAINTED.with_borrow_mut(|p| p.push((self.serial, self.content, ctx.origin().y)));
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Pointer(pointer) = event else {
            return EventResult::Ignored;
        };
        match pointer.phase {
            PointerPhase::Down => {
                self.armed = true;
                ctx.capture_pointer();
                if KIND == FIELD {
                    ctx.request_focus();
                }
            }
            PointerPhase::Move => {}
            PointerPhase::Up => {
                if std::mem::take(&mut self.armed) {
                    ctx.state_mut::<Log>().push(self.content);
                }
            }
            PointerPhase::Cancel => self.armed = false,
        }
        EventResult::Handled
    }
}

/// The builder calls the shared cases need, for each container.
trait List: View<Log> + Sized {
    fn empty() -> Self;
    fn plain<const KIND: u8>(self, view: Probe<KIND>) -> Self;
    fn key(self, key: u64, content: i32) -> Self;
}

macro_rules! impl_list {
    ($($view:ident, $builder:ident;)*) => {$(
        impl List for $view<Log> {
            fn empty() -> Self {
                $builder()
            }
            fn plain<const KIND: u8>(self, view: Probe<KIND>) -> Self {
                self.child(view)
            }
            fn key(self, key: u64, content: i32) -> Self {
                self.keyed(key, probe(content))
            }
        }
    )*};
}

impl_list! {
    FlexView, column;
    GridView, grid;
    WrapView, wrap;
}

struct NoScene;

impl PaintScene for NoScene {
    fn fill_rect(&mut self, _origin: Point, _size: Size, _color: Color) {}
    fn draw_text(&mut self, _origin: Point, _text: &str) {}
}

/// A retained tree together with the view it was last built from.
struct Live<V: View<Log>> {
    view: V,
    element: V::Element,
    counter: u64,
}

impl<V: View<Log>> Live<V> {
    fn build(view: V) -> Self {
        TORN_DOWN.take();
        let mut counter = 0u64;
        let element = view.build(&mut BuildCtx::new(&mut counter));
        Self {
            view,
            element,
            counter,
        }
    }

    fn rebuild(&mut self, next: V) -> ChangeFlags {
        let flags = next.rebuild(
            &self.view,
            &mut self.element,
            &mut BuildCtx::new(&mut self.counter),
        );
        self.view = next;
        flags
    }

    /// Lay out and paint, returning `(serial, content, y)` per child in order.
    fn painted(&mut self) -> Vec<(u32, i32, f64)> {
        PAINTED.take();
        let size = self.element.layout(
            &mut LayoutCtx::new(),
            &BoxConstraints::loose(Size::new(100.0, 400.0)),
        );
        self.element
            .paint(&mut PaintCtx::new(Point::ZERO, size), &mut NoScene);
        PAINTED.take()
    }

    fn serials(&mut self) -> Vec<u32> {
        self.painted().iter().map(|child| child.0).collect()
    }

    fn contents(&mut self) -> Vec<i32> {
        self.painted().iter().map(|child| child.1).collect()
    }

    /// Build `view`, then press and hold its child at `index`.
    fn held(view: V, index: usize) -> (Self, Log) {
        let mut live = Self::build(view);
        live.painted();
        let mut log = Log::new();
        let mut centres = Vec::new();
        live.element
            .visit_children(&mut |pod| centres.push(pod.origin() + pod.size().to_vec2() * 0.5));
        live.pointer_at(&mut log, PointerPhase::Down, centres[index]);
        assert_eq!(live.active(), [index], "the press is held");
        (live, log)
    }

    /// The indices of the children holding a captured press.
    fn active(&self) -> Vec<usize> {
        let mut active = Vec::new();
        self.element
            .visit_children(&mut |pod| active.push(pod.is_active()));
        (0..active.len()).filter(|&i| active[i]).collect()
    }

    /// Release over the first child: a captured press completes wherever the
    /// release lands, and an unarmed probe ignores one.
    fn release(&mut self, log: &mut Log) {
        self.painted();
        self.pointer(log, PointerPhase::Up, ROW_H * 0.5);
    }

    fn pointer(&mut self, log: &mut Log, phase: PointerPhase, y: f64) {
        self.pointer_at(log, phase, Point::new(5.0, y));
    }

    fn pointer_at(&mut self, log: &mut Log, phase: PointerPhase, position: Point) {
        let state: &mut dyn Any = log;
        let mut ctx = EventCtx::new(state, Point::ZERO, Size::new(100.0, 400.0));
        let event = InputEvent::Pointer(PointerEvent {
            phase,
            position,
            button: PointerButton::Primary,
        });
        self.element.event(&mut ctx, &event);
    }
}

fn torn_down() -> Vec<u32> {
    TORN_DOWN.take()
}

// --- Unmixed lists ---------------------------------------------------------

#[test]
fn all_keyed_reorder_keeps_instances_and_reports_layout_and_paint() {
    let mut live = Live::build(
        column()
            .keyed(1, probe(1))
            .keyed(2, probe(2))
            .keyed(3, probe(3)),
    );
    let s = live.serials();

    let flags = live.rebuild(
        column()
            .keyed(3, probe(3))
            .keyed(1, probe(1))
            .keyed(2, probe(2)),
    );
    assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
    assert_eq!(live.serials(), [s[2], s[0], s[1]]);

    let flags = live.rebuild(
        column()
            .keyed(3, probe(3))
            .keyed(1, probe(1))
            .keyed(2, probe(2)),
    );
    assert_eq!(
        flags,
        ChangeFlags::NONE,
        "the same order again moves nothing"
    );

    let flags = live.rebuild(
        column()
            .keyed(1, probe(1))
            .keyed(2, probe(2))
            .keyed(3, probe(3)),
    );
    assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);

    let flags = live.rebuild(
        column()
            .keyed(1, probe(9))
            .keyed(2, probe(2))
            .keyed(3, probe(3)),
    );
    assert_eq!(flags, ChangeFlags::PAINT);
    assert_eq!(live.serials(), s);
    assert_eq!(live.contents(), [9, 2, 3]);
    assert!(torn_down().is_empty());
}

#[test]
fn all_unkeyed_tail_growth_keeps_instances_and_reports_layout_and_paint() {
    let mut live = Live::build(column().child(probe(1)).child(probe(2)));
    let s = live.serials();

    let flags = live.rebuild(column().child(probe(1)).child(probe(2)).child(probe(3)));
    assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
    let after = live.serials();
    assert_eq!(after[..2], s);
    assert!(!s.contains(&after[2]));
    assert_eq!(live.contents(), [1, 2, 3]);
    assert!(torn_down().is_empty());
}

// --- Mixed lists, every container ----------------------------------------

fn same_shape_keeps_every_instance<L: List>() {
    let list = |a, b, c| L::empty().plain(probe(a)).plain(probe(b)).key(1, c);
    let mut live = Live::build(list(1, 2, 3));
    let s = live.serials();

    assert_eq!(live.rebuild(list(1, 2, 3)), ChangeFlags::NONE);
    assert_eq!(live.serials(), s);

    assert_eq!(live.rebuild(list(4, 5, 6)), ChangeFlags::PAINT);
    assert_eq!(live.serials(), s);
    assert_eq!(live.contents(), [4, 5, 6]);
    assert!(torn_down().is_empty());
}

fn a_new_key_in_the_same_position_is_a_new_instance<L: List>() {
    let mut live = Live::build(L::empty().plain(probe(1)).key(1, 10));
    let s = live.serials();

    let flags = live.rebuild(L::empty().plain(probe(1)).key(2, 20));
    assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
    let after = live.serials();
    assert_eq!(after[0], s[0], "the unkeyed child keeps its widget");
    assert!(
        !s.contains(&after[1]),
        "another key at the same position and type must not inherit the widget"
    );
    assert_eq!(torn_down(), [s[1]], "the old key's widget is torn down");
    assert_eq!(live.contents(), [1, 20]);
}

fn keyed_children_swap_around_an_unkeyed_one<L: List>() {
    let mut live = Live::build(L::empty().key(1, 10).plain(probe(1)).key(2, 20));
    let s = live.serials();

    let flags = live.rebuild(L::empty().key(2, 20).plain(probe(1)).key(1, 10));
    assert!(
        flags.needs_layout(),
        "the pods moved, so they need new origins even with unchanged content"
    );
    assert_eq!(live.serials(), [s[2], s[1], s[0]]);
    assert_eq!(live.contents(), [20, 1, 10]);
    assert!(torn_down().is_empty());
}

/// Removing the banner hands each row's widget the next row's content, so a press
/// held on row 1 must not complete as row 2.
fn an_unkeyed_removal_cancels_a_press_on_a_shifted_child<L: List>() {
    let rows = |list: L| list.plain(Probe::<ROW>(1)).plain(Probe::<ROW>(2));
    let banner = L::empty().plain(Probe::<BANNER>(0));
    let (mut live, mut log) = Live::held(rows(banner).key(1, 10), 1);

    live.rebuild(rows(L::empty()).key(1, 10));
    assert_eq!(live.contents(), [1, 2, 10]);
    let active = live.active();
    live.release(&mut log);
    assert_eq!((active, log), (vec![], vec![]), "(active children, fired)");
}

fn an_unkeyed_insertion_cancels_a_press_on_a_shifted_child<L: List>() {
    let rows = |list: L| list.plain(Probe::<ROW>(1)).plain(Probe::<ROW>(2));
    let (mut live, mut log) = Live::held(rows(L::empty().key(1, 10)), 2);

    live.rebuild(rows(L::empty().key(1, 10).plain(Probe::<BANNER>(0))));
    assert_eq!(live.contents(), [10, 0, 1, 2]);
    let active = live.active();
    live.release(&mut log);
    assert_eq!((active, log), (vec![], vec![]), "(active children, fired)");
}

macro_rules! for_every_container {
    ($($case:ident),* $(,)?) => {
        mod column_cases {
            $(#[test] fn $case() { super::$case::<super::FlexView<super::Log>>(); })*
        }
        mod grid_cases {
            $(#[test] fn $case() { super::$case::<super::GridView<super::Log>>(); })*
        }
        mod wrap_cases {
            $(#[test] fn $case() { super::$case::<super::WrapView<super::Log>>(); })*
        }
    };
}

for_every_container!(
    same_shape_keeps_every_instance,
    a_new_key_in_the_same_position_is_a_new_instance,
    keyed_children_swap_around_an_unkeyed_one,
    an_unkeyed_removal_cancels_a_press_on_a_shifted_child,
    an_unkeyed_insertion_cancels_a_press_on_a_shifted_child,
);

// --- Mixed lists, column only --------------------------------------------

#[test]
fn a_keyed_child_moving_to_the_front_leaves_the_unkeyed_ordinals_alone() {
    let mut live = Live::build(column().child(probe(1)).keyed(1, probe(10)).child(probe(2)));
    let s = live.serials();

    live.rebuild(column().keyed(1, probe(10)).child(probe(1)).child(probe(2)));
    assert_eq!(live.serials(), [s[1], s[0], s[2]]);
    assert_eq!(live.contents(), [10, 1, 2]);
    assert!(torn_down().is_empty());
}

#[test]
fn inserting_and_removing_a_keyed_child_touches_only_that_child() {
    let mut live = Live::build(column().child(probe(1)).keyed(1, probe(10)).child(probe(2)));
    let s = live.serials();

    let flags = live.rebuild(
        column()
            .keyed(2, probe(20))
            .child(probe(1))
            .keyed(1, probe(10))
            .child(probe(2)),
    );
    assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
    let grown = live.serials();
    assert_eq!(grown[1..], s);
    assert!(!s.contains(&grown[0]));
    assert!(torn_down().is_empty());

    let flags = live.rebuild(column().keyed(2, probe(20)).child(probe(1)).child(probe(2)));
    assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
    assert_eq!(live.serials(), [grown[0], s[0], s[2]]);
    assert_eq!(torn_down(), [s[1]]);
}

/// The documented limit of an unkeyed child: it has no identity but its ordinal,
/// so an unkeyed insert hands each later unkeyed child its predecessor's widget.
#[test]
fn inserting_an_unkeyed_child_shifts_the_later_unkeyed_children() {
    let mut live = Live::build(column().child(probe(1)).keyed(1, probe(10)).child(probe(2)));
    let s = live.serials();

    live.rebuild(
        column()
            .child(probe(7))
            .child(probe(1))
            .keyed(1, probe(10))
            .child(probe(2)),
    );
    let after = live.painted();
    let instance_and_content: Vec<_> = after.iter().map(|c| (c.0, c.1)).collect();
    assert_eq!(
        instance_and_content[..3],
        [(s[0], 7), (s[2], 1), (s[1], 10)]
    );
    assert!(!s.contains(&after[3].0), "the last ordinal is the new one");
    assert_eq!(after[3].1, 2);
    assert!(torn_down().is_empty());
}

#[test]
fn an_unkeyed_child_of_another_type_is_replaced_alone() {
    let mut live = Live::build(
        column()
            .keyed(1, probe(10))
            .child(probe(1))
            .keyed(2, probe(20)),
    );
    let s = live.serials();

    let flags = live.rebuild(
        column()
            .keyed(1, probe(10))
            .child(Probe::<1>(1))
            .keyed(2, probe(20)),
    );
    assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
    let after = live.serials();
    assert_eq!([after[0], after[2]], [s[0], s[2]]);
    assert!(!s.contains(&after[1]));
    assert_eq!(torn_down(), [s[1]]);
}

#[test]
fn unkeyed_children_survive_the_list_becoming_mixed_and_back() {
    let plain = || column().child(probe(1)).child(probe(2));
    let mut live = Live::build(plain());
    let s = live.serials();

    live.rebuild(plain().keyed(1, probe(10)));
    let mixed = live.serials();
    assert_eq!(mixed[..2], s);
    assert!(torn_down().is_empty());

    live.rebuild(plain());
    assert_eq!(live.serials(), s);
    assert_eq!(torn_down(), [mixed[2]]);
}

/// Keys that hash like small integers must not meet the unkeyed ordinals.
#[test]
fn an_integer_key_never_matches_an_unkeyed_ordinal() {
    let mut live = Live::build(column().child(probe(1)).keyed(0, probe(10)));
    let s = live.serials();

    live.rebuild(column().keyed(0, probe(10)).child(probe(1)));
    assert_eq!(live.serials(), [s[1], s[0]]);
    assert!(torn_down().is_empty());
}

#[test]
fn a_captured_press_survives_a_keyed_sibling_moving_around_it() {
    let mut live = Live::build(column().child(probe(1)).keyed(1, probe(10)).child(probe(2)));
    live.painted();
    let mut log = Log::new();
    // Press the first child, unkeyed content 1.
    live.pointer(&mut log, PointerPhase::Down, ROW_H * 0.5);

    // The keyed sibling moves above it: the pressed widget is now at index 1.
    live.rebuild(column().keyed(1, probe(10)).child(probe(1)).child(probe(2)));
    assert_eq!(live.contents(), [10, 1, 2]);
    // Released over the third child: only a kept capture routes this to index 1.
    live.pointer(&mut log, PointerPhase::Up, ROW_H * 2.5);
    assert_eq!(log, [1]);
}

#[test]
fn a_keyed_child_keeps_its_press_while_unkeyed_children_shift() {
    let rows = |list: FlexView<Log>| list.child(probe(1)).child(probe(2));

    let banner = column().child(Probe::<BANNER>(0));
    let (mut live, mut log) = Live::held(rows(banner).keyed(1, probe(10)), 3);
    live.rebuild(rows(column()).keyed(1, probe(10)));
    assert_eq!(live.active(), [2]);
    live.release(&mut log);
    assert_eq!(log, [10], "after a removal");

    let (mut live, mut log) = Live::held(rows(column().keyed(1, probe(10))), 0);
    live.rebuild(rows(column().keyed(1, probe(10)).child(Probe::<BANNER>(0))));
    assert_eq!(live.active(), [0]);
    live.release(&mut log);
    assert_eq!(log, [10], "after an insertion");
}

/// `[banner, a, ..]` to `[a, b, ..]` keeps the count, so a type change alone may
/// be a removal that pulled the later unkeyed children up.
#[test]
fn an_unkeyed_type_change_at_an_equal_count_cancels_a_later_press() {
    let (mut live, mut log) = Live::held(
        column()
            .child(Probe::<BANNER>(0))
            .child(probe(1))
            .keyed(1, probe(10)),
        1,
    );
    live.rebuild(column().child(probe(1)).child(probe(2)).keyed(1, probe(10)));
    assert_eq!(live.active(), [0usize; 0]);
    live.release(&mut log);
    assert!(log.is_empty());
}

/// `[either, row 1, .., keyed]`, the first child on its right or left arm.
fn arm_list(right: bool, rows: i32) -> FlexView<Log> {
    let first: Either<Probe<ROW>, Probe<BANNER>> = if right {
        Either::Right(Probe(0))
    } else {
        Either::Left(Probe(0))
    };
    (1..=rows)
        .fold(column().child(first), |list, row| list.child(probe(row)))
        .keyed(1, probe(10))
}

#[test]
fn an_unkeyed_arm_swap_at_an_equal_count_clears_only_its_own_slot() {
    let (mut live, mut log) = Live::held(arm_list(false, 1), 1);
    live.rebuild(arm_list(true, 1));
    assert_eq!(live.active(), [1], "a later sibling keeps its press");
    live.release(&mut log);
    assert_eq!(log, [1]);

    let (mut live, mut log) = Live::held(arm_list(false, 1), 0);
    live.rebuild(arm_list(true, 1));
    assert_eq!(
        live.active(),
        [0usize; 0],
        "the swapped slot drops its press"
    );
    live.release(&mut log);
    assert!(log.is_empty());
}

#[test]
fn an_unkeyed_arm_swap_with_a_count_change_cancels_a_later_press() {
    let (mut live, mut log) = Live::held(arm_list(false, 2), 1);
    live.rebuild(arm_list(true, 1));
    assert_eq!(live.active(), [0usize; 0]);
    live.release(&mut log);
    assert!(log.is_empty());
}

#[test]
fn an_unkeyed_tail_growing_or_shrinking_keeps_an_earlier_press() {
    let list = |rows: i32| {
        (1..=rows)
            .fold(column(), |list, row| list.child(probe(row)))
            .keyed(1, probe(10))
    };
    let (mut live, mut log) = Live::held(list(2), 0);
    live.rebuild(list(3));
    assert_eq!(live.active(), [0], "after growing");
    live.rebuild(list(1));
    assert_eq!(live.active(), [0], "after shrinking");
    live.release(&mut log);
    assert_eq!(log, [1]);
}

/// The focus half of the removal case, through a real root so the session's
/// release is visible.
#[test]
fn an_unkeyed_removal_releases_the_focus_of_a_shifted_child() {
    fn focused(root: &RenderRoot<Log, FlexView<Log>>) -> Vec<bool> {
        let id = root.root_id().expect("root built");
        let mut focused = Vec::new();
        root.tree()
            .pod(id)
            .expect("root pod")
            .widget()
            .visit_children(&mut |pod| focused.push(pod.is_focused()));
        focused
    }
    let fields = |list: FlexView<Log>| {
        list.child(Probe::<FIELD>(1))
            .child(Probe::<FIELD>(2))
            .keyed(1, probe(10))
    };
    let mut log = Log::new();
    let mut root = RenderRoot::new();
    root.rebuild(
        &mut |_: &mut Log| fields(column().child(Probe::<BANNER>(0))),
        &mut log,
    );
    root.layout(Size::new(100.0, 400.0));
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        let tap = InputEvent::Pointer(PointerEvent {
            phase,
            position: Point::new(5.0, ROW_H * 1.5),
            button: PointerButton::Primary,
        });
        root.event(&mut log, &tap);
    }
    assert_eq!(focused(&root), [false, true, false, false]);
    assert!(root.is_focus_active());

    root.rebuild(&mut |_: &mut Log| fields(column()), &mut log);
    assert_eq!(focused(&root), [false; 3]);
    assert!(!root.is_focus_active(), "the session dies with its owner");
}

fn rebuild_with_a_repeated_key() -> Vec<i32> {
    let list = || {
        column()
            .child(probe(1))
            .keyed(1, probe(10))
            .keyed(1, probe(11))
    };
    let mut live = Live::build(list());
    live.rebuild(list());
    live.contents()
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "duplicate keys")]
fn a_repeated_key_in_a_mixed_list_asserts_in_debug() {
    rebuild_with_a_repeated_key();
}

#[cfg(not(debug_assertions))]
#[test]
fn a_repeated_key_in_a_mixed_list_falls_back_in_release() {
    assert_eq!(rebuild_with_a_repeated_key(), [1, 10, 11]);
}
