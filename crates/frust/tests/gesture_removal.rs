//! A `GestureDetector` removed from the tree delivers the callbacks a `Cancel` at that moment
//! would have owed, once, against application state, on the pump that removed it.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use std::time::Duration;

use frust::authoring::Point;
use frust::testing::{Tester, find};
use frust::{GestureDetector, View, any, colored_box, column, text};
use kurbo::Size;

const SIZE: Size = Size::new(200.0, 200.0);
const FRAME: Duration = Duration::from_millis(16);
const IN_DETECTOR: Point = Point::new(20.0, 20.0);

#[derive(Default)]
struct Log {
    present: bool,
    events: Vec<&'static str>,
    label: &'static str,
}

fn press_view(log: &mut Log) -> impl View<Log> + use<> {
    let body = if log.present {
        any(GestureDetector::<Log, _>(colored_box().size(100.0, 50.0))
            .on_tap_down(|s: &mut Log, _| s.events.push("down"))
            .on_tap_up(|s: &mut Log, _| s.events.push("up"))
            .on_tap_cancel(|s: &mut Log| {
                s.events.push("cancel");
                s.label = "cancelled";
            }))
    } else {
        any(colored_box().size(100.0, 50.0))
    };
    column().child(body).child(text(log.label))
}

fn tester() -> Tester<Log, impl View<Log>> {
    let state = Log {
        present: true,
        label: "idle",
        ..Log::default()
    };
    Tester::new(state, press_view, SIZE)
}

#[test]
fn tap_down_is_always_followed_by_up_or_cancel_across_removal() {
    let mut t = tester();
    let gesture = t.press(IN_DETECTOR);
    t.state_mut().present = false;
    t.pump(FRAME);
    t.pump(FRAME);
    assert_eq!(t.state().events, ["down", "cancel"]);
    // The pointer release after the removal reaches nothing.
    t.up(gesture);
    t.pump(FRAME);
    assert_eq!(t.state().events, ["down", "cancel"]);

    let mut t = tester();
    t.tap(IN_DETECTOR);
    t.pump(FRAME);
    t.state_mut().present = false;
    t.pump(FRAME);
    assert_eq!(
        t.state().events,
        ["down", "up"],
        "no cancel after a clean tap"
    );
}

#[test]
fn a_cancel_callback_that_changes_state_shows_on_the_same_pump() {
    let mut t = tester();
    let _gesture = t.press(IN_DETECTOR);
    assert_eq!(t.texts(), ["idle"]);
    t.state_mut().present = false;
    t.pump(FRAME);
    assert_eq!(t.state().label, "cancelled");
    assert_eq!(
        t.texts(),
        ["cancelled"],
        "the removing pump already shows it"
    );
    assert!(t.find(&find::text("cancelled")).len() == 1);
}
