//! A held long press on a child survives a type swap of an EARLIER sibling in an unkeyed child
//! list: only the swapped slot loses its capture, not the pods rebuilt in place after it.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use frust::authoring::Point;
use frust::testing::Tester;
use frust::{Either, GestureDetector, View, colored_box, column, text};
use kurbo::Size;

const SIZE: Size = Size::new(200.0, 200.0);

#[derive(Default)]
struct Page {
    selecting: bool,
    events: Vec<String>,
}

fn page(state: &mut Page) -> impl View<Page> + use<> {
    let header = if state.selecting {
        Either::Left(text("selecting"))
    } else {
        Either::Right(colored_box().size(200.0, 40.0))
    };
    let cell = GestureDetector::<Page, _>(colored_box().size(200.0, 100.0))
        .on_long_press(|s: &mut Page| {
            s.selecting = true;
            s.events.push("long".into());
        })
        .on_long_press_move_update(|s: &mut Page, _| s.events.push("move".into()))
        .on_long_press_end(|s: &mut Page, _| s.events.push("end".into()))
        .on_long_press_cancel(|s: &mut Page| s.events.push("cancel".into()));
    column().child(header).child(cell)
}

#[test]
fn a_header_arm_swap_does_not_cancel_the_held_cell() {
    let mut tester = Tester::new(Page::default(), page, SIZE);
    tester.long_press_then_drag((100.0, 80.0), Point::new(100.0, 160.0));
    let events = &tester.state().events;
    assert!(
        tester.state().selecting,
        "the long press flipped the header"
    );
    assert!(
        events.iter().any(|e| e == "move"),
        "move updates arrive: {events:?}"
    );
    assert!(
        !events.iter().any(|e| e == "cancel"),
        "no cancel for the held cell: {events:?}"
    );
}
