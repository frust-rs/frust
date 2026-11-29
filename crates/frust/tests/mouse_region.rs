//! `mouse_region` reports pointer enter, hover and exit over any child, and asks for a cursor.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use std::time::Duration;

use frust::authoring::Point;
use frust::testing::{Tester, TesterOptions};
use frust::{CursorIcon, View, button, colored_box, column, mouse_region, request_repaint};
use kurbo::Size;

const SIZE: Size = Size::new(200.0, 200.0);
const FRAME: Duration = Duration::from_millis(16);

/// Region A fills `(0,0)..(100,50)`, region B `(0,50)..(100,100)`; outside both is empty window.
const IN_A: Point = Point::new(20.0, 20.0);
const IN_A_2: Point = Point::new(40.0, 30.0);
const IN_B: Point = Point::new(20.0, 70.0);
const OUTSIDE: Point = Point::new(150.0, 150.0);

#[derive(Default)]
struct Log {
    enters: u32,
    exits: u32,
    hovers: Vec<Point>,
    taps: u32,
    b_enters: u32,
    b_exits: u32,
}

fn two_regions(_: &mut Log) -> impl View<Log> + use<> {
    column()
        .child(
            mouse_region(colored_box().size(100.0, 50.0))
                .on_enter(|log: &mut Log| log.enters += 1)
                .on_exit(|log: &mut Log| log.exits += 1)
                .on_hover(|log: &mut Log, at| log.hovers.push(at)),
        )
        .child(
            mouse_region(colored_box().size(100.0, 50.0))
                .on_enter(|log: &mut Log| log.b_enters += 1)
                .on_exit(|log: &mut Log| log.b_exits += 1),
        )
}

fn pump(tester: &mut Tester<Log, impl View<Log>>) {
    for _ in 0..3 {
        tester.pump(FRAME);
    }
}

#[test]
fn enter_fires_once_and_hover_fires_per_move() {
    let mut tester = Tester::new(Log::default(), two_regions, SIZE);
    tester.hover(IN_A);
    pump(&mut tester);
    tester.hover(IN_A_2);
    pump(&mut tester);
    tester.hover(IN_A);
    pump(&mut tester);
    let log = tester.state();
    assert_eq!(log.enters, 1);
    assert_eq!(log.exits, 0);
    assert_eq!(log.hovers, vec![IN_A, IN_A_2, IN_A]);
}

#[test]
fn exit_fires_after_the_pointer_moves_off() {
    let mut tester = Tester::new(Log::default(), two_regions, SIZE);
    tester.hover(IN_A);
    pump(&mut tester);
    tester.hover(OUTSIDE);
    pump(&mut tester);
    assert_eq!((tester.state().enters, tester.state().exits), (1, 1));

    // Onto a sibling region: A exits and B enters.
    tester.hover(IN_A);
    pump(&mut tester);
    tester.hover(IN_B);
    pump(&mut tester);
    let log = tester.state();
    assert_eq!((log.enters, log.exits), (2, 2));
    assert_eq!((log.b_enters, log.b_exits), (1, 0));
}

#[test]
fn exit_fires_on_pointer_leave() {
    let mut tester = Tester::new(Log::default(), two_regions, SIZE);
    tester.hover(IN_A);
    pump(&mut tester);
    assert!(tester.pointer_leave());
    pump(&mut tester);
    assert_eq!((tester.state().enters, tester.state().exits), (1, 1));
    assert!(!tester.pointer_leave(), "nothing left to end");
}

#[test]
fn a_press_on_a_child_button_does_not_exit_until_released() {
    let mut tester = Tester::new(
        Log::default(),
        |_: &mut Log| {
            column().child(
                mouse_region(button("Go", |log: &mut Log| log.taps += 1))
                    .on_enter(|log: &mut Log| log.enters += 1)
                    .on_exit(|log: &mut Log| log.exits += 1),
            )
        },
        SIZE,
    );
    let at = Point::new(10.0, 10.0);
    tester.hover(at);
    pump(&mut tester);
    assert_eq!(tester.state().enters, 1);

    let gesture = tester.start_gesture(at);
    pump(&mut tester);
    assert_eq!(tester.state().exits, 0, "held press keeps the region");
    tester.up(gesture);
    pump(&mut tester);
    assert_eq!(tester.state().taps, 1, "the button's tap still ran");
    assert!(tester.state().exits <= tester.state().enters);
}

#[test]
fn a_nested_claiming_child_keeps_the_region_hovered() {
    let mut tester = Tester::new(
        Log::default(),
        |_: &mut Log| {
            column().child(
                mouse_region(button("Go", |_: &mut Log| {}))
                    .on_enter(|log: &mut Log| log.enters += 1)
                    .on_exit(|log: &mut Log| log.exits += 1),
            )
        },
        SIZE,
    );
    let at = Point::new(10.0, 10.0);
    for _ in 0..4 {
        tester.hover(at);
        pump(&mut tester);
    }
    assert_eq!((tester.state().enters, tester.state().exits), (1, 0));
}

#[test]
fn cursor_applies_inside_and_a_childs_request_wins() {
    let mut tester = Tester::new(
        Log::default(),
        |_: &mut Log| {
            column()
                .child(mouse_region(colored_box().size(100.0, 50.0)).cursor(CursorIcon::Pointer))
                .child(
                    mouse_region(
                        mouse_region(colored_box().size(100.0, 50.0)).cursor(CursorIcon::Text),
                    )
                    .cursor(CursorIcon::Pointer),
                )
        },
        SIZE,
    );
    tester.hover(IN_A);
    assert_eq!(tester.cursor(), CursorIcon::Pointer);
    tester.hover(IN_B);
    assert_eq!(tester.cursor(), CursorIcon::Text, "the inner request wins");
    tester.hover(OUTSIDE);
    assert_eq!(tester.cursor(), CursorIcon::Default);
}

#[test]
fn enter_and_exit_alternate_across_a_click() {
    let mut tester = Tester::new(Log::default(), two_regions, SIZE);
    tester.hover(IN_A);
    pump(&mut tester);
    tester.tap(IN_A);
    pump(&mut tester);
    assert_eq!((tester.state().enters, tester.state().exits), (1, 1));
    tester.hover(IN_A_2);
    pump(&mut tester);
    assert_eq!((tester.state().enters, tester.state().exits), (2, 1));
    tester.hover(OUTSIDE);
    pump(&mut tester);
    assert_eq!((tester.state().enters, tester.state().exits), (2, 2));
}

#[test]
fn a_move_back_in_before_the_owed_exit_is_delivered_fires_neither_exit_nor_a_second_enter() {
    let mut tester = Tester::new(Log::default(), two_regions, SIZE);
    tester.hover(IN_A);
    pump(&mut tester);
    assert_eq!((tester.state().enters, tester.state().exits), (1, 0));

    // A paint-only frame sees the lost link and owes the exit; no rebuild delivers it yet.
    tester.hover(OUTSIDE);
    request_repaint();
    assert!(tester.repaint().is_some(), "the paint-only frame ran");
    assert_eq!(tester.state().exits, 0, "the exit waits for housekeeping");

    tester.hover(IN_A_2);
    pump(&mut tester);
    let log = tester.state();
    assert_eq!((log.enters, log.exits), (1, 0), "the app saw no exit");
    assert_eq!(log.hovers.last(), Some(&IN_A_2), "the move still hovers");

    tester.hover(OUTSIDE);
    pump(&mut tester);
    assert_eq!((tester.state().enters, tester.state().exits), (1, 1));
}

#[test]
fn a_captured_move_does_not_enter() {
    let mut tester = Tester::with_options(
        Log::default(),
        |_: &mut Log| {
            column().child(
                mouse_region(button("Go", |_: &mut Log| {}))
                    .on_enter(|log: &mut Log| log.enters += 1)
                    .on_hover(|log: &mut Log, at| log.hovers.push(at)),
            )
        },
        SIZE,
        &TesterOptions::default(),
    );
    let mut gesture = tester.start_gesture(Point::new(10.0, 10.0));
    tester.move_to(&mut gesture, Point::new(12.0, 12.0));
    pump(&mut tester);
    assert_eq!(tester.state().enters, 0);
    assert!(tester.state().hovers.is_empty());
    tester.up(gesture);
}
