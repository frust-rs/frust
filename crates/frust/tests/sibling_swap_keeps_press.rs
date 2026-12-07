//! A held long press on a child survives an `Either` arm swap of an EARLIER sibling in an
//! unkeyed child list that kept its length: only the swapped slot loses its capture, not the
//! pods rebuilt in place after it. A swap that comes with a length change, or an earlier slot
//! whose concrete widget type changed, may have shifted the held pod onto another child's
//! content, so that press is cancelled instead.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use frust::authoring::Point;
use frust::testing::Tester;
use frust::{AnyView, Column, Either, GestureDetector, View, any, colored_box, column, text};
use kurbo::Size;
use std::time::Duration;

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

#[derive(Default)]
struct Rows {
    banner: bool,
    events: Vec<String>,
}

/// Two rows of one concrete type under an optional banner. A long press on either row raises
/// the banner, which drops into the child list above the rows and shifts them down one slot.
fn rows(state: &mut Rows) -> impl View<Rows> + use<> {
    let row = |i: usize| {
        GestureDetector::<Rows, _>(colored_box().size(200.0, 50.0))
            .on_tap(move |s: &mut Rows| s.events.push(format!("tap{i}")))
            .on_tap_cancel(move |s: &mut Rows| s.events.push(format!("tap-cancel{i}")))
            .on_long_press(move |s: &mut Rows| {
                s.banner = true;
                s.events.push(format!("long{i}"));
            })
            .on_long_press_end(move |s: &mut Rows, _| s.events.push(format!("end{i}")))
            .on_long_press_cancel(move |s: &mut Rows| s.events.push(format!("cancel{i}")))
    };
    Column((state.banner.then(|| text("offline")), row(0), row(1)))
}

/// A banner inserted above the held row swaps slot 0 and grows the list, so the held pod is
/// rebuilt with the other row's view. Its capture must be cancelled, not handed to that row.
/// The cancel runs after the rebuild, through the callbacks the held pod carries by then.
#[test]
fn a_banner_inserted_above_the_held_row_cancels_it() {
    let mut tester = Tester::new(Rows::default(), rows, SIZE);
    tester.long_press((100.0, 75.0));
    tester.pump(Duration::from_millis(16));
    let events = &tester.state().events;
    assert!(tester.state().banner, "the long press raised the banner");
    assert!(
        events.iter().any(|e| e == "long1"),
        "row 1 fired: {events:?}"
    );
    let released = |e: &String| e == "tap0" || e == "tap1" || e.starts_with("end");
    assert!(
        !events.iter().any(released),
        "no row's tap or long-press end fires for the release: {events:?}"
    );
    assert_eq!(
        events.iter().filter(|e| e.starts_with("cancel")).count(),
        1,
        "the held row's long press is cancelled once: {events:?}"
    );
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

#[derive(Default)]
struct Shifting {
    shifted: bool,
    events: Vec<String>,
}

/// Three slots that keep their count: a spacer above two rows, then (once a row is long
/// pressed) the two rows above a spacer. The spacer was removed from the top and one appended
/// at the bottom, so every row moved up one slot while the list length stayed the same.
fn shifting(state: &mut Shifting) -> impl View<Shifting> + use<> {
    let row = |i: usize| -> AnyView<Shifting> {
        any(
            GestureDetector::<Shifting, _>(colored_box().size(200.0, 50.0))
                .on_tap(move |s: &mut Shifting| s.events.push(format!("tap{i}")))
                .on_long_press(move |s: &mut Shifting| {
                    s.shifted = true;
                    s.events.push(format!("long{i}"));
                })
                .on_long_press_end(move |s: &mut Shifting, _| s.events.push(format!("end{i}")))
                .on_long_press_cancel(move |s: &mut Shifting| s.events.push(format!("cancel{i}"))),
        )
    };
    let spacer = || -> AnyView<Shifting> { any(colored_box().size(200.0, 50.0)) };
    let children = if state.shifted {
        vec![row(0), row(1), spacer()]
    } else {
        vec![spacer(), row(0), row(1)]
    };
    Column(children)
}

/// Removing the first child and appending another keeps the list length, but the held pod
/// (slot 1, row 0) is rebuilt with row 1's view. The type change at slot 0 is the only sign of
/// the shift, so it must cancel the press on the slots after it, not hand it to row 1.
#[test]
fn a_same_length_shift_cancels_the_held_row() {
    let mut tester = Tester::new(Shifting::default(), shifting, SIZE);
    tester.long_press((100.0, 75.0));
    tester.pump(Duration::from_millis(16));
    let events = &tester.state().events;
    assert!(tester.state().shifted, "the long press shifted the rows");
    assert!(
        events.iter().any(|e| e == "long0"),
        "row 0 fired: {events:?}"
    );
    let released = |e: &String| e.starts_with("tap") || e.starts_with("end");
    assert!(
        !events.iter().any(released),
        "no row's tap or long-press end fires for the release: {events:?}"
    );
    assert_eq!(
        events.iter().filter(|e| e.starts_with("cancel")).count(),
        1,
        "the held row's long press is cancelled once: {events:?}"
    );
}
