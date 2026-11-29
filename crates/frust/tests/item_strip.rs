//! The item strip through the facade, headless: tapping a labelled chip selects it and centres
//! it on the viewport, a fling settles with a chip centred, the first chip reaches the centre
//! only when the strip pads its ends, and a vertical drag over the strip scrolls the page
//! around it.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use std::time::Duration;

use frust::testing::{Tester, find};
use frust::{
    ButtonStyle, ItemAlignment, ItemSnap, ItemStrip, ScrollController, SizedBox, button, column,
    item_strip, scroll_view, text,
};
use kurbo::{Point, Size, Vec2};

const W: f64 = 390.0;
const H: f64 = 844.0;
const CHIPS: usize = 14;
const STRIP_Y: f64 = 28.0;

#[derive(Default)]
struct App {
    selected: Option<u64>,
}

fn label(id: usize) -> String {
    // Unequal widths: the label grows with the id modulo a small cycle.
    format!("chip {id}{}", "·".repeat(id % 4 * 3))
}

fn strip(controller: &ScrollController, pad_ends: bool) -> ItemStrip<App> {
    let chips = (0..CHIPS).map(|id| {
        let handle = controller.clone();
        (
            id as u64,
            button(label(id), move |app: &mut App| {
                app.selected = Some(id as u64);
                handle.scroll_to_item(id as u64, ItemAlignment::Center, true);
            })
            .style(ButtonStyle::Secondary),
        )
    });
    item_strip(chips)
        .gap(8.0)
        .snap(ItemSnap::Center)
        .pad_ends(pad_ends)
        .controller(controller.clone())
}

fn strip_page(
    controller: &ScrollController,
    pad_ends: bool,
) -> impl FnMut(&mut App) -> frust::FlexView<App> + 'static {
    let controller = controller.clone();
    move |_: &mut App| {
        column()
            .child(SizedBox(None, Some(56.0)).child(strip(&controller, pad_ends)))
            .child(text("below"))
    }
}

/// The window-space centre x of chip `id`, or `None` while it is scrolled out of view (an
/// off-screen chip has no semantics node).
fn centre_x(tester: &Tester<App, impl frust::View<App>>, id: usize) -> Option<f64> {
    let found = tester.find(&find::text(&label(id)));
    found.first().map(|m| m.bounds.center().x)
}

#[test]
fn tapping_a_chip_centres_it() {
    let controller = ScrollController::new();
    let mut tester = Tester::new(
        App::default(),
        strip_page(&controller, true),
        Size::new(W, H),
    );
    tester.pump_and_settle();
    tester.tap(find::text(&label(2)));
    tester.pump_and_settle();
    assert_eq!(tester.state().selected, Some(2));
    let x = centre_x(&tester, 2).expect("the tapped chip stays visible");
    assert!((x - W / 2.0).abs() < 0.5, "chip 2 centred at {x}");
}

#[test]
fn a_fling_settles_with_a_chip_centred() {
    let controller = ScrollController::new();
    let mut tester = Tester::new(
        App::default(),
        strip_page(&controller, true),
        Size::new(W, H),
    );
    tester.pump_and_settle();
    tester.timed_drag(
        Point::new(W / 2.0, STRIP_Y),
        Vec2::new(-220.0, 0.0),
        Duration::from_millis(80),
    );
    tester.pump_and_settle();
    let offset = controller.offset();
    assert!(offset > 0.0, "the fling moved the strip");
    let at_edge = offset <= 0.5 || (controller.max_offset() - offset).abs() <= 0.5;
    let centred =
        (0..CHIPS).any(|id| centre_x(&tester, id).is_some_and(|x| (x - W / 2.0).abs() <= 0.5));
    assert!(
        centred || at_edge,
        "settled at {offset} of {} with no chip centred",
        controller.max_offset()
    );
}

#[test]
fn the_first_chip_centres_only_with_pad_ends() {
    for (pad_ends, expect_centred) in [(false, false), (true, true)] {
        let controller = ScrollController::new();
        let mut tester = Tester::new(
            App::default(),
            strip_page(&controller, pad_ends),
            Size::new(W, H),
        );
        tester.pump_and_settle();
        tester.tap(find::text(&label(1)));
        tester.pump_and_settle();
        tester.tap(find::text(&label(0)));
        tester.pump_and_settle();
        let centred = centre_x(&tester, 0).is_some_and(|x| (x - W / 2.0).abs() <= 0.5);
        assert_eq!(centred, expect_centred, "pad_ends {pad_ends}");
    }
}

#[test]
fn a_vertical_drag_over_the_strip_scrolls_the_page() {
    let strip_controller = ScrollController::new();
    let page_controller = ScrollController::new();
    let page_handle = page_controller.clone();
    let strip_handle = strip_controller.clone();
    let mut tester = Tester::new(
        App::default(),
        move |_: &mut App| {
            scroll_view(
                column()
                    .child(SizedBox(None, Some(56.0)).child(strip(&strip_handle, true)))
                    .child(SizedBox(None, Some(1600.0))),
            )
            .controller(page_handle.clone())
        },
        Size::new(W, H),
    );
    tester.pump_and_settle();
    tester.drag(Point::new(W / 2.0, STRIP_Y), Vec2::new(0.0, -200.0));
    tester.pump_and_settle();
    assert!(page_controller.offset() > 0.0, "the page scrolled");
    assert_eq!(strip_controller.offset(), 0.0, "the strip held still");
}
