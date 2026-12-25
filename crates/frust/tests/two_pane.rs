//! `two_pane` with input and state: what a hidden pane receives, keeps and gives up. The layout
//! rules are in `crates/frust-widgets/tests/two_pane.rs`.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use std::time::Duration;

use frust::authoring::{
    DisplayFeature, DisplayFeatureKind, DisplayFeatures, WindowInsets, WindowMetrics,
};
use frust::testing::{Tester, TesterOptions, find};
use frust::{
    Component, GestureDetector, NavigatorController, PaneChoice, View, any, button, colored_box,
    component, navigator, pinch_detector, text, text_input, two_pane,
};
use kurbo::{Rect, Size};

const FRAME: Duration = Duration::from_millis(16);
const WIDE: Size = Size::new(1000.0, 600.0);
const NARROW: Size = Size::new(400.0, 600.0);
/// Inside the second pane when both show, and outside a narrow window.
const IN_SECOND: (f64, f64) = (750.0, 300.0);

fn half_open(bounds: Rect) -> WindowInsets {
    let fold = DisplayFeature::new(bounds, DisplayFeatureKind::Fold);
    WindowInsets::default().with_display_features(DisplayFeatures::from_slice(&[fold]))
}

type Log = Vec<String>;

fn detector(name: &'static str) -> impl View<Log> {
    GestureDetector::<Log, _>(colored_box().size(2000.0, 2000.0))
        .on_tap(move |s: &mut Log| s.push(format!("{name} tap")))
        .on_tap_down(move |s: &mut Log, _| s.push(format!("{name} down")))
        .on_tap_cancel(move |s: &mut Log| s.push(format!("{name} cancel")))
}

fn detectors(_: &mut Log) -> impl View<Log> + use<> {
    two_pane(detector("first"), detector("second"))
}

#[test]
fn each_side_of_the_fold_taps_its_own_pane_and_the_fold_taps_none() {
    let insets = half_open(Rect::new(0.0, 280.0, 400.0, 320.0));
    let options = TesterOptions::default().insets(insets);
    let mut tester = Tester::with_options(Log::new(), detectors, NARROW, &options);
    tester.tap((200.0, 100.0));
    tester.tap((200.0, 300.0));
    tester.tap((200.0, 500.0));
    tester.pump_and_settle();
    assert_eq!(
        *tester.state(),
        ["first down", "first tap", "second down", "second tap"]
    );
}

#[test]
fn a_hidden_pane_receives_no_pointer_events() {
    let mut tester = Tester::new(Log::new(), detectors, WIDE);
    tester.resize(NARROW);
    tester.pump_and_settle();
    tester.tap((300.0, 300.0));
    tester.pump_and_settle();
    assert_eq!(*tester.state(), ["first down", "first tap"]);
}

#[test]
fn a_pane_hidden_mid_press_is_cancelled_once_and_does_not_tap() {
    let mut tester = Tester::new(Log::new(), detectors, WIDE);
    let gesture = tester.press(IN_SECOND);
    tester.resize(NARROW);
    tester.pump(FRAME);
    tester.pump(FRAME);
    tester.up(gesture);
    tester.pump_and_settle();
    assert_eq!(*tester.state(), ["second down", "second cancel"]);

    // The next press is an ordinary one.
    tester.tap((100.0, 100.0));
    tester.pump_and_settle();
    assert_eq!(tester.state()[2..], ["first down", "first tap"]);
}

/// Hidden and shown again before any event could deliver the Cancel: the press is still over.
#[test]
fn a_pane_hidden_and_shown_again_mid_press_is_still_cancelled() {
    let mut tester = Tester::new(Log::new(), detectors, WIDE);
    let gesture = tester.press(IN_SECOND);
    tester.resize(NARROW);
    tester.pump(FRAME);
    tester.resize(WIDE);
    tester.pump(FRAME);
    tester.up(gesture);
    tester.pump_and_settle();
    assert_eq!(*tester.state(), ["second down", "second cancel"]);
}

/// A second finger landing before the first one's next event presses nothing in either pane; the
/// first one's release then delivers the Cancel, once, through a contact-tracking wrapper.
#[test]
fn a_second_finger_after_the_hide_reaches_no_pane() {
    let build = |_: &mut Log| two_pane(detector("first"), pinch_detector(detector("second")));
    let mut tester = Tester::new(Log::new(), build, WIDE);
    let held = tester.start_touch(0, IN_SECOND);
    tester.pump(Duration::from_millis(200));
    tester.resize(NARROW);
    tester.pump(FRAME);
    let other = tester.start_touch(1, (100.0, 100.0));
    tester.up(other);
    tester.pump(FRAME);
    assert_eq!(*tester.state(), ["second down"]);
    tester.up(held);
    tester.pump_and_settle();
    assert_eq!(*tester.state(), ["second down", "second cancel"]);
    tester.tap((100.0, 100.0));
    tester.pump_and_settle();
    assert_eq!(tester.state()[2..], ["first down", "first tap"]);
}

/// The fold closing flat hides the pane as a resize does.
#[test]
fn a_fold_going_flat_cancels_the_press_in_the_pane_it_hides() {
    let insets = half_open(Rect::new(0.0, 280.0, 400.0, 320.0));
    let options = TesterOptions::default().insets(insets);
    let mut tester = Tester::with_options(Log::new(), detectors, NARROW, &options);
    let gesture = tester.press((200.0, 500.0));
    tester.set_metrics(WindowMetrics::new(NARROW, 1.0, WindowInsets::default()));
    tester.pump(FRAME);
    tester.up(gesture);
    tester.pump_and_settle();
    assert_eq!(*tester.state(), ["second down", "second cancel"]);
}

struct Counter;

impl Component for Counter {
    type State = u32;
    fn init(&self) -> u32 {
        0
    }
    fn build(&self, count: &mut u32) -> impl View<u32> {
        button(format!("count {count}"), |n: &mut u32| *n += 1)
    }
}

#[test]
fn the_hidden_panes_state_survives_a_hide_and_show() {
    let build = |_: &mut ()| two_pane(text("list"), component(Counter));
    let mut tester = Tester::new((), build, WIDE);
    tester.tap(IN_SECOND);
    tester.pump_and_settle();
    assert!(tester.texts().contains(&"count 1".to_owned()));

    tester.resize(NARROW);
    tester.pump_and_settle();
    let shown = tester.texts();
    assert!(shown.contains(&"list".to_owned()), "{shown:?}");
    assert!(
        !shown.contains(&"count 1".to_owned()),
        "a hidden pane publishes no semantics: {shown:?}"
    );

    tester.resize(WIDE);
    tester.pump_and_settle();
    assert!(tester.texts().contains(&"count 1".to_owned()));
}

#[test]
fn switching_the_single_pane_keeps_both_states() {
    let build = |second: &mut bool| {
        let pane = if *second {
            PaneChoice::Second
        } else {
            PaneChoice::First
        };
        two_pane(component(Counter), text("detail")).single(pane)
    };
    let mut tester = Tester::new(false, build, NARROW);
    tester.tap((200.0, 300.0));
    tester.pump_and_settle();
    *tester.state_mut() = true;
    tester.pump_and_settle();
    assert_eq!(tester.texts(), ["detail"]);
    *tester.state_mut() = false;
    tester.pump_and_settle();
    assert_eq!(tester.texts(), ["count 1"]);
}

#[test]
fn focus_in_a_pane_that_hides_is_released() {
    let build = |s: &mut String| {
        let field = text_input(s.clone(), |s: &mut String, v| *s = v);
        two_pane(button("list", |_: &mut String| {}), field)
    };
    let mut tester = Tester::new(String::new(), build, WIDE);
    tester.tap(IN_SECOND);
    tester.pump(FRAME);
    tester.pump(FRAME);
    assert!(tester.focus_info().is_some(), "the field has focus");

    tester.resize(NARROW);
    tester.pump(FRAME);
    tester.pump(FRAME);
    assert!(tester.focus_info().is_none(), "released, not moved");
    tester.resize(WIDE);
    tester.pump(FRAME);
    tester.pump(FRAME);
    assert!(tester.focus_info().is_none(), "and not taken back");
}

/// A navigator answers back only while its pane shows, one nested in its page included.
#[test]
fn a_navigator_in_a_hidden_pane_claims_no_back_press() {
    struct Nav {
        outer: NavigatorController<Nav>,
        inner: NavigatorController<Nav>,
    }
    let state = Nav {
        outer: NavigatorController::new(),
        inner: NavigatorController::new(),
    };
    let inner = state.inner.clone();
    let build = move |s: &mut Nav| {
        let inner = inner.clone();
        let page = move || any(navigator(&inner, || any(text("root"))));
        two_pane(text("list"), navigator(&s.outer, page))
    };
    let mut tester = Tester::new(state, build, WIDE);
    tester.state().inner.push(|| any(text("detail")));
    tester.pump_and_settle();
    assert!(tester.state().inner.back_interest());

    tester.resize(NARROW);
    tester.pump_and_settle();
    assert!(!tester.state().inner.back_interest(), "hidden");

    tester.resize(WIDE);
    tester.pump_and_settle();
    assert!(tester.state().inner.back_interest(), "shown again");
    assert_eq!(tester.find(&find::text("detail")).len(), 1);
}
