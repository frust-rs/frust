//! An all-keyed child list whose children only change order is laid out again, so each child
//! is drawn at its new place.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use frust::testing::{Tester, find};
use frust::{GestureDetector, View, colored_box, column, text};
use kurbo::Size;
use std::time::Duration;

const SIZE: Size = Size::new(200.0, 300.0);

#[derive(Default)]
struct Page {
    reversed: bool,
}

fn page(state: &mut Page) -> impl View<Page> + use<> {
    let toggle = GestureDetector::<Page, _>(colored_box().size(200.0, 40.0))
        .on_tap(|s: &mut Page| s.reversed = !s.reversed);
    let rows = if state.reversed {
        column().keyed(2, text("second")).keyed(1, text("first"))
    } else {
        column().keyed(1, text("first")).keyed(2, text("second"))
    };
    column().child(toggle).child(rows)
}

#[test]
fn an_all_keyed_reorder_moves_the_children_on_screen() {
    let mut tester = Tester::new(Page::default(), page, SIZE);
    tester.pump(Duration::from_millis(16));
    let first_before = tester.bounds(&find::text("first"));
    let second_before = tester.bounds(&find::text("second"));
    assert!(first_before.y0 < second_before.y0, "built in order");

    tester.tap((100.0, 20.0));
    tester.pump(Duration::from_millis(16));
    assert!(tester.state().reversed, "the tap reversed the list");

    let first_after = tester.bounds(&find::text("first"));
    let second_after = tester.bounds(&find::text("second"));
    assert!(
        second_after.y0 < first_after.y0,
        "the reordered rows swapped places: first {first_after:?}, second {second_after:?}"
    );
}
