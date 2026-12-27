//! A semantics wrapper turns a tappable child into one labelled accessibility element, and an
//! accessibility click on it reaches the child's tap handler. Wrapped as a slider, a canvas is
//! stepped by a screen reader and speaks the value text the app derives from its state.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use frust::accesskit::{Action, ActionData, Role};
use frust::authoring::{PaintCtx, PaintScene, SemanticsUpdate};
use frust::testing::{Tester, find};
use frust::{GestureDetector, SizedBox, button, canvas, semantics};
use kurbo::Size;

#[derive(Default)]
struct Taps {
    count: u32,
}

#[test]
fn clicking_a_button_wrapper_runs_the_childs_tap_handler_once() {
    let seen = Rc::new(Cell::new(0u32));
    let probe = seen.clone();
    let mut tester = Tester::new(
        Taps::default(),
        move |_: &mut Taps| {
            let probe = probe.clone();
            semantics(
                GestureDetector::<Taps, _>(SizedBox(Some(120.0), Some(48.0))).on_tap(
                    move |s: &mut Taps| {
                        s.count += 1;
                        probe.set(probe.get() + 1);
                    },
                ),
            )
            .button()
            .label("Open")
        },
        Size::new(400.0, 300.0),
    );

    tester.perform_action(find::label(Role::Button, "Open"), Action::Click);
    assert_eq!(seen.get(), 1, "the tap handler runs exactly once");
}

#[derive(Default)]
struct Counts {
    taps: u32,
    clicks: u32,
}

fn key(_: &mut Counts) -> frust::SemanticsView<Counts> {
    semantics(
        GestureDetector::<Counts, _>(SizedBox(Some(120.0), Some(48.0)))
            .on_tap(|s: &mut Counts| s.taps += 1),
    )
    .label("Key")
}

#[test]
fn an_accessibility_click_runs_on_click_and_never_taps_the_child() {
    let mut tester = Tester::new(
        Counts::default(),
        |c: &mut Counts| key(c).on_click(|s: &mut Counts| s.clicks += 1),
        Size::new(400.0, 300.0),
    );
    let node = find::label(Role::Button, "Key");
    tester.perform_action(&node, Action::Click);
    assert_eq!(tester.state().taps, 0, "the child never sees a tap");
    assert_eq!(tester.state().clicks, 1);

    tester.tap(&node);
    assert_eq!(tester.state().taps, 1, "a real tap still reaches the child");
    assert_eq!(tester.state().clicks, 1);
}

#[test]
fn button_with_on_click_answers_directly() {
    let mut tester = Tester::new(
        Counts::default(),
        |c: &mut Counts| key(c).button().on_click(|s: &mut Counts| s.clicks += 1),
        Size::new(400.0, 300.0),
    );
    tester.perform_action(find::label(Role::Button, "Key"), Action::Click);
    assert_eq!(tester.state().taps, 0);
    assert_eq!(tester.state().clicks, 1);
}

#[test]
fn on_click_in_container_form_leaves_child_nodes_tappable() {
    let mut tester = Tester::new(
        Counts::default(),
        |_: &mut Counts| {
            semantics(button("go", |s: &mut Counts| s.taps += 1))
                .role(Role::Group)
                .on_click(|s: &mut Counts| s.clicks += 1)
        },
        Size::new(400.0, 300.0),
    );
    tester.perform_action(find::role(Role::Group), Action::Click);
    assert_eq!((tester.state().taps, tester.state().clicks), (0, 1));
    tester.perform_action(find::label(Role::Button, "go"), Action::Click);
    assert_eq!((tester.state().taps, tester.state().clicks), (1, 1));
}

struct Hue {
    degrees: u32,
}

#[test]
fn a_canvas_wrapped_as_a_slider_steps_and_speaks_its_value() {
    let mut tester = Tester::new(
        Hue { degrees: 40 },
        |hue: &mut Hue| {
            semantics(
                canvas(|_: &mut dyn PaintScene, _: Size, _: &PaintCtx| {})
                    .size(Size::new(200.0, 40.0)),
            )
            .label("Hue")
            .value(format!("{} degrees", hue.degrees))
            .numeric_value(f64::from(hue.degrees), 0.0, 360.0)
            .step(10.0)
            .on_increment(|hue: &mut Hue| hue.degrees = (hue.degrees + 10).min(360))
            .on_decrement(|hue: &mut Hue| hue.degrees = hue.degrees.saturating_sub(10))
        },
        Size::new(400.0, 300.0),
    );
    let slider = find::label(Role::Slider, "Hue");
    assert_eq!(tester.find(&find::value("40 degrees")).len(), 1);

    let outcome = tester.perform_action(&slider, Action::Increment);
    assert!(outcome.handled && outcome.needs_redraw, "{outcome:?}");
    assert_eq!(tester.state().degrees, 50);
    tester.pump(Duration::from_millis(16));
    assert_eq!(
        tester.find(&find::value("50 degrees")).len(),
        1,
        "the spoken value follows the state: {:?}",
        tester.texts()
    );

    tester.perform_action(&slider, Action::Decrement);
    tester.perform_action(&slider, Action::Decrement);
    tester.pump(Duration::from_millis(16));
    assert_eq!(tester.state().degrees, 30);
    assert_eq!(tester.find(&find::value("30 degrees")).len(), 1);
}

fn two_actions(_: &mut Counts) -> frust::SemanticsView<Counts> {
    semantics(SizedBox::<Counts>(Some(120.0), Some(48.0)))
        .label("Row")
        .custom_action(1, "Archive", |s: &mut Counts| s.taps += 1)
        .custom_action(2, "Delete", |s: &mut Counts| s.clicks += 1)
}

#[test]
fn a_custom_action_runs_its_own_handler() {
    let mut tester = Tester::new(Counts::default(), two_actions, Size::new(400.0, 300.0));
    let node = find::label(Role::Group, "Row");
    let outcome =
        tester.perform_action_with(&node, Action::CustomAction, ActionData::CustomAction(2));
    assert!(outcome.handled);
    assert_eq!((tester.state().taps, tester.state().clicks), (0, 1));
    tester.perform_action_with(&node, Action::CustomAction, ActionData::CustomAction(1));
    assert_eq!((tester.state().taps, tester.state().clicks), (1, 1));
}

#[test]
fn an_unknown_custom_action_id_is_not_handled() {
    let mut tester = Tester::new(Counts::default(), two_actions, Size::new(400.0, 300.0));
    let outcome = tester.perform_action_with(
        find::label(Role::Group, "Row"),
        Action::CustomAction,
        ActionData::CustomAction(99),
    );
    assert!(!outcome.handled);
    assert_eq!((tester.state().taps, tester.state().clicks), (0, 0));
}

#[test]
fn custom_action_without_data_is_ignored() {
    let mut tester = Tester::new(Counts::default(), two_actions, Size::new(400.0, 300.0));
    let outcome = tester.perform_action(find::label(Role::Group, "Row"), Action::CustomAction);
    assert!(!outcome.handled);
    assert_eq!((tester.state().taps, tester.state().clicks), (0, 0));
}

/// The expanded state of the node a labelled button wrapper publishes, after `configure`.
fn published_expanded(
    configure: fn(frust::SemanticsView<Taps>) -> frust::SemanticsView<Taps>,
) -> Option<bool> {
    let tester = Tester::new(
        Taps::default(),
        move |_: &mut Taps| {
            configure(
                semantics(SizedBox::<Taps>(Some(120.0), Some(48.0)))
                    .button()
                    .label("Details"),
            )
        },
        Size::new(400.0, 300.0),
    );
    details_expanded(&tester.semantics())
}

/// The expanded state of the node labelled "Details".
fn details_expanded(update: &SemanticsUpdate) -> Option<bool> {
    let (_, node) = update
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Details"))
        .expect("the wrapper's node");
    node.is_expanded()
}

#[test]
fn expanded_publishes_the_state() {
    assert_eq!(published_expanded(|v| v.expanded(true)), Some(true));
    assert_eq!(published_expanded(|v| v.expanded(false)), Some(false));
    assert_eq!(published_expanded(|v| v.expanded(Some(true))), Some(true));
}

#[test]
fn a_wrapper_is_not_a_disclosure_unless_told() {
    assert_eq!(published_expanded(|v| v), None);
    assert_eq!(published_expanded(|v| v.expanded(None)), None);
    assert_eq!(
        published_expanded(|v| v.expanded(true).expanded(None)),
        None
    );
}

#[test]
fn a_changed_expanded_value_updates_the_published_node() {
    struct Section {
        open: Option<bool>,
    }
    let mut tester = Tester::new(
        Section { open: Some(false) },
        |s: &mut Section| {
            semantics(SizedBox::<Section>(Some(120.0), Some(48.0)))
                .button()
                .label("Details")
                .expanded(s.open)
                .on_click(|s: &mut Section| s.open = s.open.map(|open| !open))
        },
        Size::new(400.0, 300.0),
    );
    let row = find::label(Role::Button, "Details");
    assert_eq!(details_expanded(&tester.semantics()), Some(false));

    for open in [Some(true), Some(false)] {
        tester.perform_action(&row, Action::Click);
        tester.pump(Duration::from_millis(16));
        assert_eq!(details_expanded(&tester.semantics()), open);
    }
}
