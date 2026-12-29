//! The sheets, as the pages they are off a phone. The OS segmented control and
//! date picker of the Add screen take no tap here: what they do is tested beside
//! them, in `src/sheets/add.rs`.
#![cfg(not(any(target_os = "android", target_os = "ios")))]

mod common;

use std::time::Duration;

use common::{PHONE, enter, on_the_tabs, one_app, shows};
use frust::View;
use frust::accesskit::Role;
use frust::kurbo::{BezPath, Shape, Vec2};
use frust::peniko::Brush;
use frust::testing::{Finder, Tester, find};
use frust_scene::Command;
use showcase::data::{AssetId, PricePath, Range, split_usd};
use showcase::theme;

fn button(label: &str) -> Finder {
    find::label(Role::Button, label)
}

fn press<V: View<()>>(tester: &mut Tester<(), V>, label: &str) {
    tester.tap(button(label));
    tester.pump_and_settle();
}

/// Opens `asset` from the Portfolio tab.
fn open<V: View<()>>(tester: &mut Tester<(), V>, asset: AssetId) {
    press(tester, asset.asset().name);
}

/// The price that stands over the chart, for one sample or for the whole range.
fn assert_price<V: View<()>>(tester: &Tester<(), V>, path: &PricePath, scrubbed: Option<usize>) {
    let reading = path.reading(scrubbed);
    let (whole, cents) = split_usd(reading.value);
    let price = find::label(Role::Heading, &format!("{whole}{cents}"));
    assert!(!tester.find(&price).is_empty(), "{:?}", tester.texts());
    assert!(shows(tester, &reading.change) && shows(tester, &reading.when));
}

/// The outline of the chart's area: the one path filled with a gradient.
fn chart_area<V: View<()>>(tester: &mut Tester<(), V>) -> BezPath {
    tester
        .scene()
        .commands()
        .iter()
        .find_map(|command| match command {
            Command::Path {
                path,
                brush: Brush::Gradient(_),
                ..
            } => Some(path.to_path(0.1)),
            _ => None,
        })
        .expect("a chart")
}

/// Whether the Add page's own button is out of use.
fn add_is_disabled<V: View<()>>(tester: &Tester<(), V>) -> bool {
    let add = tester.get_semantics(&button("Add transaction")).node;
    let tree = tester.semantics();
    let mut nodes = tree.nodes.iter();
    nodes.any(|(id, node)| Some(*id) == add && node.is_disabled())
}

#[test]
fn two_quick_taps_on_add_open_one_sheet_that_closes() {
    let _app = one_app();
    let mut tester = enter();
    let add = button("Add transaction");
    tester.tap(&add);
    tester.tap(&add);
    tester.pump_and_settle();
    assert!(shows(&tester, "Close"), "{:?}", tester.texts());
    assert!(!on_the_tabs(&tester));
    tester.tap(find::text("Close"));
    tester.pump_and_settle();
    assert!(on_the_tabs(&tester));

    tester.tap(&add);
    tester.pump_and_settle();
    assert!(shows(&tester, "Close"), "it opens again");
}

#[test]
fn a_holding_opens_with_its_name_its_price_and_its_figures() {
    let _app = one_app();
    let mut tester = enter();
    open(&mut tester, AssetId::Larkwyn);
    assert!(!on_the_tabs(&tester));
    let asset = AssetId::Larkwyn.asset();
    assert_price(&tester, &asset.path(Range::Year), None);
    for text in [
        "Larkwyn",
        "You own 137 shares",
        "$39,650.54",
        "+$19,522.50",
        "Beat by $0.05",
        "Buy, 74 of 100",
        "$3.56T",
    ] {
        assert!(shows(&tester, text), "{text}: {:?}", tester.texts());
    }
    tester.assert_no_text_overflow();

    // The rows unfold in place.
    press(&mut tester, "Market cap");
    assert!(shows(&tester, "$20,128.04"));
    press(&mut tester, "Rating");
    assert!(shows(&tester, "Health"));
    tester.assert_no_text_overflow();

    press(&mut tester, "Back");
    assert!(on_the_tabs(&tester));
}

#[test]
fn a_coin_has_no_earnings_and_no_rating() {
    let _app = one_app();
    let mut tester = enter();
    open(&mut tester, AssetId::Tidemint);
    assert!(shows(&tester, "−$1,562.80"));
    assert!(shows(&tester, "Market cap"));
    assert!(!shows(&tester, "Earnings") && !shows(&tester, "Rating"));
}

#[test]
fn the_star_says_what_a_tap_would_do() {
    let _app = one_app();
    let mut tester = enter();
    // Larkwyn is on the watchlist, Quillon is not.
    open(&mut tester, AssetId::Larkwyn);
    press(&mut tester, "Stop watching");
    assert!(tester.find(&button("Stop watching")).is_empty());
    press(&mut tester, "Watch");
    assert!(!tester.find(&button("Stop watching")).is_empty());
    press(&mut tester, "Back");
    open(&mut tester, AssetId::Quillon);
    assert!(!tester.find(&button("Watch")).is_empty());
}

#[test]
fn a_finger_on_the_chart_changes_the_price_until_it_lifts() {
    let _app = one_app();
    let mut tester = enter();
    open(&mut tester, AssetId::Larkwyn);
    let path = AssetId::Larkwyn.asset().path(Range::Year);
    let chart = tester.bounds(&find::text("Value over time"));

    // The line ends 14 px before the edge, so its middle is at 188.
    let mut finger = tester.press((188.0, chart.center().y));
    tester.pump_and_settle();
    assert_price(&tester, &path, Some(45));
    tester.move_by(&mut finger, Vec2::new(-100.0, 0.0));
    tester.pump_and_settle();
    assert_price(&tester, &path, Some(21));
    tester.up(finger);
    tester.pump_and_settle();
    assert_price(&tester, &path, None);
}

#[test]
fn a_range_draws_its_own_path() {
    let _app = one_app();
    let mut tester = enter();
    open(&mut tester, AssetId::Larkwyn);
    let year = chart_area(&mut tester);
    press(&mut tester, "1W");
    let week = AssetId::Larkwyn.asset().path(Range::Week);
    assert_price(&tester, &week, None);
    assert_ne!(chart_area(&mut tester), year);
    press(&mut tester, "1Y");
    assert_eq!(chart_area(&mut tester), year);
}

#[test]
fn the_earnings_take_the_sheets_place_and_give_it_back() {
    let _app = one_app();
    let mut tester = enter();
    open(&mut tester, AssetId::Larkwyn);
    press(&mut tester, "1M");
    press(&mut tester, "Earnings");
    assert!(shows(&tester, "Larkwyn earnings"));
    assert!(tester.find(&button("Add transaction")).is_empty());
    tester.assert_no_text_overflow();

    for (quarter, headline, caption, expected, actual) in [
        (
            "Q4 2026",
            "Beat by $0.05",
            "Q4 2026, reported Oct 27",
            "$3.43",
            "$3.48",
        ),
        (
            "Q1 2026",
            "Beat by $0.03",
            "Q1 2026, reported Jan 29",
            "$3.14",
            "$3.17",
        ),
        (
            "Q1 2027",
            "Not out yet",
            "Q1 2027, next report",
            "$3.64",
            "Not yet",
        ),
    ] {
        press(&mut tester, quarter);
        for text in [headline, caption, expected, actual] {
            assert!(shows(&tester, text), "{text}: {:?}", tester.texts());
        }
        let chosen = tester.find(&find::value("Selected"));
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].bounds, tester.bounds(&button(quarter)));
    }

    press(&mut tester, "Close");
    assert!(!on_the_tabs(&tester), "still in the sheet");
    let month = AssetId::Larkwyn.asset().path(Range::Month);
    assert_price(&tester, &month, None);
}

#[test]
fn the_details_button_gives_way_to_add_for_that_asset() {
    let _app = one_app();
    let mut tester = enter();
    let bar = find::by_type_name("frust_native_widgets::chrome::fallback::TabRowWidget");
    open(&mut tester, AssetId::Nimbrel);
    tester.tap(button("Add transaction"));
    // The tab bar does not show between the two pages.
    let mut frames = 0;
    while tester.pump(Duration::from_millis(16)).needs_frame {
        frames += 1;
        assert_eq!(tester.find(&bar).len(), 0, "in frame {frames}");
    }
    assert!(frames > 10, "both pages move");
    tester.pump_and_settle();
    assert!(shows(&tester, "0.00 shares at $140.81"));
    assert!(!tester.find(&find::value("Nimbrel")).is_empty());
    assert_eq!(tester.find(&bar).len(), 0);

    press(&mut tester, "Close");
    assert!(on_the_tabs(&tester));
    assert_eq!(tester.find(&bar).len(), 1);
}

#[test]
fn the_keypad_types_an_amount_by_its_rules() {
    let _app = one_app();
    let mut tester = enter();
    open(&mut tester, AssetId::Larkwyn);
    press(&mut tester, "Add transaction");
    let mut after = |key: &str, amount: &str| {
        press(&mut tester, key);
        assert!(shows(&tester, amount), "{key}: {:?}", tester.texts());
    };
    // No leading zero.
    after("0", "$0");
    after("2", "$2");
    for (key, amount) in [("4", "$24"), ("0", "$240"), ("0", "$2,400")] {
        after(key, amount);
    }
    // One point, two decimals.
    after("Point", "$2,400.");
    after("Point", "$2,400.");
    after("5", "$2,400.5");
    after("Point", "$2,400.5");
    after("7", "$2,400.57");
    after("9", "$2,400.57");
    for amount in ["$2,400.5", "$2,400.", "$2,400"] {
        after("Delete", amount);
    }
    // Six digits at most.
    after("1", "$24,001");
    after("1", "$240,011");
    after("1", "$240,011");
    for _ in 0..7 {
        press(&mut tester, "Delete");
    }
    assert!(shows(&tester, "$0"));
}

#[test]
fn the_asset_is_chosen_in_the_forms_place_and_the_form_keeps_its_amount() {
    let _app = one_app();
    let mut tester = enter();
    press(&mut tester, "Add transaction");
    assert!(shows(&tester, "No asset chosen"));
    for key in ["2", "4", "0", "0"] {
        press(&mut tester, key);
    }
    assert!(add_is_disabled(&tester), "no asset");

    // Back changes nothing.
    press(&mut tester, "Asset");
    assert!(shows(&tester, "Choose an asset") && !shows(&tester, "$2,400"));
    for id in AssetId::ALL {
        assert!(!tester.find(&button(id.asset().name)).is_empty());
    }
    press(&mut tester, "Back");
    assert!(shows(&tester, "$2,400") && shows(&tester, "No asset chosen"));

    press(&mut tester, "Asset");
    press(&mut tester, "Larkwyn");
    assert!(shows(&tester, "$2,400"));
    assert!(shows(&tester, "8.29 shares at $289.42"));
    assert!(!add_is_disabled(&tester));

    for _ in 0..4 {
        press(&mut tester, "Delete");
    }
    assert!(add_is_disabled(&tester), "no amount");
    press(&mut tester, "5");
    press(&mut tester, "Add transaction");
    assert!(on_the_tabs(&tester));
}

/// The Add page on the design's screen, without its 44 px status bar: every part
/// is in sight at once.
#[test]
fn the_add_page_has_the_designs_places() {
    let _app = one_app();
    let mut tester = enter();
    open(&mut tester, AssetId::Larkwyn);
    press(&mut tester, "Add transaction");
    let y0 = |finder: &Finder| tester.bounds(finder).y0;
    assert_eq!(y0(&button("Close")), theme::HEADER_TOP);
    assert_eq!(y0(&find::text("$0")), 92.0);
    assert_eq!(y0(&button("Asset")), 224.0);
    // Off Android, where the date takes one row.
    assert_eq!(y0(&button("1")), 364.0);
    let last = tester.bounds(&button("Delete"));
    assert_eq!(last.y1, 628.0);
    let add = tester.bounds(&button("Add transaction"));
    assert_eq!((add.y0, add.y1), (PHONE.height - 82.0, PHONE.height - 28.0));

    #[cfg(target_os = "macos")]
    {
        let sides = tester.bounds(&find::text("Bought or sold"));
        assert_eq!((sides.width(), sides.height()), (200.0, 44.0));
        assert_eq!(sides.center().x, PHONE.width / 2.0);
        let date = tester.bounds(&find::text("Date of the transaction"));
        assert_eq!(date.x1, PHONE.width - theme::GUTTER - 18.0);
        assert!(date.y0 > 280.0 && date.y1 < 336.0);
    }
    #[cfg(not(target_os = "macos"))]
    assert!(shows(&tester, "Dec 29, 2026"), "no OS date picker here");
}
