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
    Component, GestureDetector, IndexedStack, NavigatorController, PaneChoice, View, any, button,
    colored_box, component, navigator, pinch_detector, safe_area, text, text_input, two_pane,
};
use frust_core::{ImeEvent, InputEvent, WindowEdgeInsets};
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

/// An ancestor switching content sends its Cancel outside any pointer's pass, so not with the id
/// of the finger that pressed the pane. The press is over all the same.
#[test]
fn a_cancel_from_an_ancestor_ends_the_hidden_panes_press() {
    let build = |s: &mut (usize, Log)| {
        let pane = |name: &'static str| {
            GestureDetector::<(usize, Log), _>(colored_box().size(2000.0, 2000.0))
                .on_tap(move |s: &mut (usize, Log)| s.1.push(format!("{name} tap")))
                .on_tap_down(move |s: &mut (usize, Log), _| s.1.push(format!("{name} down")))
        };
        IndexedStack(
            Some(s.0),
            (two_pane(pane("first"), pane("second")), text("other")),
        )
    };
    let mut tester = Tester::new((0, Log::new()), build, WIDE);
    let held = tester.start_touch(0, IN_SECOND);
    tester.resize(NARROW);
    tester.pump(FRAME);
    tester.state_mut().0 = 1;
    tester.pump(FRAME);
    tester.up(held);
    tester.state_mut().0 = 0;
    tester.pump_and_settle();
    assert_eq!(tester.state().1, ["second down"]);

    // The mouse did not hold the cancelled press; no pointer is refused.
    tester.tap((100.0, 100.0));
    tester.pump_and_settle();
    assert_eq!(tester.state().1[1..], ["first down", "first tap"]);
}

/// The other finger's events, its Cancel included, are not the end of the first one's press.
#[test]
fn a_second_finger_moving_or_cancelled_after_the_hide_ends_nothing() {
    let build = |_: &mut Log| two_pane(detector("first"), pinch_detector(detector("second")));
    let mut tester = Tester::new(Log::new(), build, WIDE);
    let held = tester.start_touch(0, IN_SECOND);
    let mut other = tester.start_touch(1, (100.0, 100.0));
    tester.pump(Duration::from_millis(200));
    tester.resize(NARROW);
    tester.pump(FRAME);
    tester.move_to(&mut other, (150.0, 100.0));
    tester.pump(FRAME);
    tester.cancel(other);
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
    // A finger: a mouse press focuses the button, which would keep its pane shown.
    let finger = tester.start_touch(0, IN_SECOND);
    tester.up(finger);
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

// -- Keyboard focus ------------------------------------------------------------

/// A button in the first pane and a text field in the second.
#[derive(Default)]
struct Form {
    value: String,
    single: PaneChoice,
    pressed: u32,
}

fn form(s: &mut Form) -> impl View<Form> + use<> {
    let field = text_input(s.value.clone(), |s: &mut Form, v| s.value = v);
    safe_area(two_pane(button("list", |s: &mut Form| s.pressed += 1), field).single(s.single))
        .keyboard(true)
}

/// A [`form`] in a window of `size`, its field focused by a tap at `field_at`.
fn focused_form(
    size: Size,
    insets: WindowInsets,
    field_at: (f64, f64),
) -> Tester<Form, impl View<Form>> {
    let options = TesterOptions::default().insets(insets);
    let mut tester = Tester::with_options(Form::default(), form, size, &options);
    tester.tap(field_at);
    frames(&mut tester);
    assert!(tester.focus_info().is_some(), "the field has focus");
    tester
}

/// A focused caret blinks for ever, so these cases count frames. Three cover a layout, the paint
/// that reads its outcome and the layout that paint asks for.
fn frames<V: View<Form>>(tester: &mut Tester<Form, V>) {
    for _ in 0..3 {
        tester.pump(FRAME);
    }
}

fn field_rect<V: View<Form>>(tester: &Tester<Form, V>) -> Rect {
    let nodes = tester.inspect();
    let mut fields = nodes
        .iter()
        .filter(|n| n.type_name.ends_with("TextInputWidget"));
    fields.next().expect("the form holds a field").bounds
}

fn list_shows<V: View<Form>>(tester: &Tester<Form, V>) -> bool {
    tester.texts().contains(&"list".to_owned())
}

/// Resize to `metrics`, checking after every frame that the session never ended (an inactive IME
/// state would end it), then that the field alone fills `alone` and still takes text.
fn assert_field_kept<V: View<Form>>(
    tester: &mut Tester<Form, V>,
    metrics: WindowMetrics,
    alone: Rect,
) {
    tester.set_metrics(metrics);
    for frame in 0..4 {
        tester.pump(FRAME);
        assert!(tester.focus_info().is_some(), "blurred on frame {frame}");
    }
    assert!(!list_shows(tester), "only one pane fits");
    assert_eq!(field_rect(tester), alone);
    tester.send(&InputEvent::Ime(ImeEvent::Commit("a".to_owned())));
    tester.pump(FRAME);
    assert_eq!(tester.state().value, "a", "typing still lands in the field");
}

fn assert_split_again<V: View<Form>>(tester: &mut Tester<Form, V>, wide: WindowMetrics) {
    let single = field_rect(tester);
    tester.set_metrics(wide);
    frames(tester);
    assert!(list_shows(tester), "both panes show again");
    assert_ne!(field_rect(tester), single);
    assert!(tester.focus_info().is_some());
}

#[test]
fn the_keyboard_never_hides_the_field_below_a_horizontal_fold() {
    let fold = Rect::new(0.0, 290.0, 400.0, 310.0);
    let open = WindowMetrics::new(NARROW, 1.0, half_open(fold));
    let mut tester = focused_form(NARROW, half_open(fold), (200.0, 450.0));
    assert_eq!(field_rect(&tester), Rect::new(0.0, 310.0, 400.0, 600.0));

    // 260 px of keyboard leave 30 px below the fold.
    let keyboard = WindowInsets::new(
        WindowEdgeInsets::ZERO,
        WindowEdgeInsets::new(0.0, 0.0, 0.0, 260.0),
    )
    .with_display_features(half_open(fold).display_features);
    let covered = WindowMetrics::new(NARROW, 1.0, keyboard);
    assert_field_kept(&mut tester, covered, Rect::new(0.0, 0.0, 400.0, 340.0));
    assert_split_again(&mut tester, open);
}

#[test]
fn a_narrower_window_never_hides_the_field_beside_a_vertical_fold() {
    let insets = half_open(Rect::new(290.0, 0.0, 310.0, 600.0));
    let size = Size::new(600.0, 600.0);
    let mut tester = focused_form(size, insets, (450.0, 300.0));
    let narrow = WindowMetrics::new(Size::new(330.0, 600.0), 1.0, insets);
    assert_field_kept(&mut tester, narrow, Rect::new(0.0, 0.0, 330.0, 600.0));
    assert_split_again(&mut tester, WindowMetrics::new(size, 1.0, insets));
}

#[test]
fn narrowing_below_the_breakpoint_shows_the_pane_with_focus() {
    let insets = WindowInsets::default();
    let mut tester = focused_form(WIDE, insets, IN_SECOND);
    let narrow = WindowMetrics::new(NARROW, 1.0, insets);
    assert_field_kept(&mut tester, narrow, NARROW.to_rect());
    assert_split_again(&mut tester, WindowMetrics::new(WIDE, 1.0, insets));
}

#[test]
fn a_new_single_pane_wins_over_the_pane_with_focus() {
    let mut tester = focused_form(WIDE, WindowInsets::default(), IN_SECOND);
    tester.resize(NARROW);
    frames(&mut tester);
    assert!(!list_shows(&tester), "kept for its focus");

    // Choosing the pane already kept changes nothing on screen.
    tester.state_mut().single = PaneChoice::Second;
    frames(&mut tester);
    assert!(!list_shows(&tester));
    assert!(tester.focus_info().is_some());

    tester.state_mut().single = PaneChoice::First;
    frames(&mut tester);
    assert!(list_shows(&tester), "the app's choice shows");
    assert!(tester.focus_info().is_none(), "released, not moved");
    tester.resize(WIDE);
    frames(&mut tester);
    assert!(tester.focus_info().is_none(), "and not taken back");
}

#[test]
fn the_single_pane_returns_when_focus_leaves_the_kept_one() {
    let mut tester = focused_form(WIDE, WindowInsets::default(), IN_SECOND);
    tester.resize(NARROW);
    frames(&mut tester);
    assert!(!list_shows(&tester));
    // A bare Escape blurs a text field.
    tester.key("Escape");
    assert!(tester.focus_info().is_none());
    frames(&mut tester);
    assert!(list_shows(&tester));
    assert_eq!(field_rect(&tester).size(), NARROW, "not laid out again");
}

#[test]
fn a_hidden_pane_is_no_focus_stop() {
    let build = |_: &mut Log| {
        let stop = |name: &'static str| button(name, move |s: &mut Log| s.push(name.to_owned()));
        two_pane(stop("first"), stop("second"))
    };
    let mut tester = Tester::new(Log::new(), build, WIDE);
    let walk = |tester: &mut Tester<Log, _>| {
        for _ in 0..3 {
            tester.key("Tab");
            tester.key("Enter");
            tester.pump(FRAME);
        }
        std::mem::take(tester.state_mut())
    };
    assert_eq!(walk(&mut tester), ["first", "second", "first"]);
    let mut tester = Tester::new(Log::new(), build, NARROW);
    assert_eq!(walk(&mut tester), ["first", "first", "first"]);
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
