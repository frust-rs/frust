//! `PushOptions::can_pop`: a live per-page cell that decides, at each system Back press and at
//! each edge-swipe arm and steal, whether a `Pop` page is popped or keeps the press. The cell is
//! flipped from event handlers here, and no rebuild runs between the flip and the decision.
#![cfg(feature = "test-support")]

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use frust::testing::{Tester, find};
use frust::{
    AnyView, BackPolicy, Color, NavigatorController, PushOptions, ReplaceOptions, View, any,
    button, column, handles_back, navigator, push_back_press, text,
};
use kurbo::Size;

const FRAME: Duration = Duration::from_millis(16);
const SIZE: Size = Size::new(300.0, 200.0);
/// Below the page's buttons, so a swipe from the edge lands on no control.
const SWIPE_Y: f64 = 180.0;

struct Editor {
    nav: NavigatorController<Editor>,
    /// `false` while a tool is open.
    can_pop: Rc<Cell<bool>>,
    /// Bumped once for every Back press the page keeps.
    back: Rc<Cell<u64>>,
}

impl Editor {
    fn new(can_pop: bool) -> Self {
        Self {
            nav: NavigatorController::new(),
            can_pop: Rc::new(Cell::new(can_pop)),
            back: Rc::new(Cell::new(0)),
        }
    }
}

fn home() -> AnyView<Editor> {
    any(text("home"))
}

fn editor_page() -> AnyView<Editor> {
    any(column()
        .child(text("editor"))
        .child(button("Open tool", |s: &mut Editor| s.can_pop.set(false)))
        .child(button("Close tool", |s: &mut Editor| s.can_pop.set(true))))
}

fn tester(state: Editor) -> Tester<Editor, impl View<Editor>> {
    Tester::new(
        state,
        |s: &mut Editor| navigator(&s.nav, home).pop_swipe(true),
        SIZE,
    )
}

/// A navigator with the editor pushed over `home` with `back` as its policy and a `can_pop`
/// cell starting at `can_pop`.
fn pushed(can_pop: bool, back: BackPolicy) -> Tester<Editor, impl View<Editor>> {
    let state = Editor::new(can_pop);
    let options = PushOptions::opaque()
        .back(back)
        .can_pop(Rc::clone(&state.can_pop))
        .dismiss_signal(Rc::clone(&state.back));
    state.nav.push_with_options(editor_page, options);
    let mut tester = tester(state);
    tester.pump(FRAME);
    assert_eq!(tester.state().nav.depth(), 2, "the editor is pushed");
    tester
}

/// Press at the left edge, drag right past the steal slop, on to the far side, and release.
/// Reports whether the steal started an interactive pop.
fn swipe<V: View<Editor>>(tester: &mut Tester<Editor, V>) -> bool {
    let mut gesture = tester.start_gesture((4.0, SWIPE_Y));
    tester.pump(FRAME);
    tester.move_to(&mut gesture, (40.0, SWIPE_Y));
    let started = tester.state().nav.transition().interactive;
    tester.pump(FRAME);
    tester.move_to(&mut gesture, (260.0, SWIPE_Y));
    tester.pump(FRAME);
    tester.up(gesture);
    tester.pump_and_settle();
    started
}

/// One system Back press, applied by the next frames.
fn back<V: View<Editor>>(tester: &mut Tester<Editor, V>) {
    push_back_press();
    tester.pump(FRAME);
    tester.pump_and_settle();
}

#[test]
fn a_true_cell_pops_on_back() {
    let mut tester = pushed(true, BackPolicy::Pop);
    back(&mut tester);
    assert_eq!(tester.state().nav.depth(), 1, "Back popped the editor");
    assert_eq!(tester.state().back.get(), 0, "a pop bumps no signal");
}

#[test]
fn a_true_cell_pops_on_an_edge_swipe() {
    let mut tester = pushed(true, BackPolicy::Pop);
    assert!(swipe(&mut tester), "the swipe started an interactive pop");
    assert_eq!(tester.state().nav.depth(), 1, "the swipe popped the editor");
}

#[test]
fn a_false_cell_keeps_the_page_and_bumps_the_signal_once() {
    let mut tester = pushed(false, BackPolicy::Pop);
    back(&mut tester);
    tester.pump(FRAME);
    assert_eq!(tester.state().nav.depth(), 2, "Back did not pop");
    assert_eq!(tester.state().back.get(), 1, "one press, one bump");
    assert_eq!(
        tester.find(&find::text("editor")).len(),
        1,
        "the editor stays"
    );

    back(&mut tester);
    assert_eq!(
        tester.state().back.get(),
        2,
        "the next press bumps once more"
    );
    assert_eq!(tester.state().nav.depth(), 2);
}

#[test]
fn a_false_cell_refuses_the_edge_swipe() {
    let mut tester = pushed(false, BackPolicy::Pop);
    assert!(!swipe(&mut tester), "no interactive pop started");
    assert_eq!(tester.state().nav.depth(), 2, "the swipe did not pop");
    assert_eq!(
        tester.state().back.get(),
        0,
        "a refused swipe bumps no signal"
    );
}

#[test]
fn a_flip_in_a_handler_changes_the_next_swipe_and_press_without_a_rebuild() {
    let mut tester = pushed(true, BackPolicy::Pop);

    // No pump between the tap and the swipe: nothing is rebuilt in between.
    tester.tap(find::text("Open tool"));
    assert!(!tester.state().can_pop.get(), "the handler closed the gate");
    assert!(!swipe(&mut tester), "the next swipe is refused");
    assert_eq!(tester.state().nav.depth(), 2);

    back(&mut tester);
    assert_eq!(tester.state().nav.depth(), 2, "the next press is kept");
    assert_eq!(tester.state().back.get(), 1);

    tester.tap(find::text("Close tool"));
    assert!(
        swipe(&mut tester),
        "reopened: the next swipe arms and steals"
    );
    assert_eq!(tester.state().nav.depth(), 1, "and pops");
}

#[test]
fn a_flip_in_a_handler_lets_the_next_press_pop() {
    let mut tester = pushed(false, BackPolicy::Pop);
    tester.tap(find::text("Close tool"));
    back(&mut tester);
    assert_eq!(
        tester.state().nav.depth(),
        1,
        "the press after the flip pops"
    );
    assert_eq!(tester.state().back.get(), 0);
}

#[test]
fn a_depth_one_navigator_claims_back_only_while_the_cell_is_false() {
    let state = Editor::new(true);
    let options = ReplaceOptions::opaque()
        .can_pop(Rc::clone(&state.can_pop))
        .dismiss_signal(Rc::clone(&state.back));
    state.nav.replace_with_options(editor_page, options);
    let mut tester = tester(state);
    tester.pump(FRAME);
    assert_eq!(tester.state().nav.depth(), 1, "the editor is the root");
    assert!(
        !tester.state().nav.back_interest(),
        "a true cell claims nothing"
    );
    assert!(!handles_back(), "so Back leaves the app");

    // Read live: the handler's flip claims Back before any rebuild republishes.
    tester.tap(find::text("Open tool"));
    assert!(
        tester.state().nav.back_interest(),
        "a false cell claims Back"
    );
    assert!(handles_back(), "so the shell consumes the press");

    back(&mut tester);
    assert_eq!(tester.state().nav.depth(), 1);
    assert_eq!(
        tester.state().back.get(),
        1,
        "the root page learned of the press"
    );

    tester.tap(find::text("Close tool"));
    assert!(
        !tester.state().nav.back_interest(),
        "a true cell again claims nothing"
    );
    assert!(!handles_back());
}

#[test]
fn a_cell_on_a_dismiss_animated_page_changes_nothing() {
    for can_pop in [true, false] {
        let mut tester = pushed(can_pop, BackPolicy::DismissAnimated);
        assert!(
            tester.state().nav.back_interest(),
            "the overlay claims Back"
        );
        back(&mut tester);
        assert_eq!(
            tester.state().nav.depth(),
            2,
            "Back never pops a DismissAnimated page (cell {can_pop})"
        );
        assert_eq!(
            tester.state().back.get(),
            1,
            "it bumps the signal once, as without a cell (cell {can_pop})"
        );
        assert!(!swipe(&mut tester), "the swipe never arms (cell {can_pop})");
        assert_eq!(tester.state().nav.depth(), 2);
        assert_eq!(tester.state().back.get(), 1);
    }
}

#[test]
fn a_swipe_armed_at_down_is_refused_at_the_steal_after_a_flip() {
    let mut tester = pushed(true, BackPolicy::Pop);
    let mut gesture = tester.start_gesture((4.0, SWIPE_Y));
    tester.pump(FRAME);
    // The gate closes between the arming Down and the decisive Move, with no rebuild.
    tester.state().can_pop.set(false);
    tester.move_to(&mut gesture, (40.0, SWIPE_Y));
    assert!(
        !tester.state().nav.transition().interactive,
        "the steal re-reads the cell and refuses"
    );
    tester.move_to(&mut gesture, (260.0, SWIPE_Y));
    tester.up(gesture);
    tester.pump_and_settle();
    assert_eq!(tester.state().nav.depth(), 2, "the editor stays");
    assert_eq!(tester.state().back.get(), 0);
}

#[test]
fn a_barrier_tap_follows_the_cell_like_a_back_press() {
    let state = Editor::new(false);
    let options = PushOptions::transparent()
        .barrier(Color::new([0.0, 0.0, 1.0, 0.5]))
        .barrier_dismissible(true)
        .can_pop(Rc::clone(&state.can_pop))
        .dismiss_signal(Rc::clone(&state.back));
    state.nav.push_with_options(editor_page, options);
    let mut tester = tester(state);
    tester.pump(FRAME);
    assert_eq!(tester.state().nav.depth(), 2, "the editor is pushed");

    // Below the page's buttons: the page ignores the press, so it lands on the barrier.
    let barrier = (150.0, SWIPE_Y);
    tester.tap(barrier);
    tester.pump_and_settle();
    assert_eq!(
        tester.state().nav.depth(),
        2,
        "a closed gate keeps the page"
    );
    assert_eq!(
        tester.state().back.get(),
        1,
        "the tap bumped the signal once"
    );

    tester.state().can_pop.set(true);
    tester.tap(barrier);
    tester.pump_and_settle();
    assert_eq!(tester.state().nav.depth(), 1, "an open gate pops");
    assert_eq!(tester.state().back.get(), 1, "a pop bumps no signal");
}
