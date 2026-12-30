//! The sheets, as the pages they are off a phone. The OS segmented control and
//! date picker of the Add screen take no tap here: what they are asked to show is
//! tested in `src/features/add_transaction/tests.rs`.
#![cfg(not(any(target_os = "android", target_os = "ios")))]

mod common;

use std::time::Duration;

use common::{PHONE, enter, on_the_tabs, one_app, shows};
use frust::accesskit::{Action, Role};
use frust::kurbo::{BezPath, Rect, Shape, Vec2};
use frust::peniko::Brush;
use frust::testing::{Finder, Tester, find};
use frust::{Color, View, push_back_press};
use frust_scene::Command;
use showcase::data::format::split_usd;
use showcase::data::mock::{EARNINGS, RATING_PARTS};
use showcase::data::models::{AssetId, PricePath, Range};
use showcase::theme;

fn button(label: &str) -> Finder {
    find::label(Role::Button, label)
}

fn press<V: View<()>>(tester: &mut Tester<(), V>, label: &str) {
    tester.tap(button(label));
    tester.pump_and_settle();
}

/// Opens `asset` from the Portfolio tab. Through the row's own action, not a
/// tap: the lower rows of the list lie under the tab bar until it is scrolled.
fn open<V: View<()>>(tester: &mut Tester<(), V>, asset: AssetId) {
    tester.perform_action(button(asset.asset().name), Action::Click);
    tester.pump_and_settle();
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

/// Where everything filled or stroked with `color` stands.
fn drawn_in<V: View<()>>(tester: &mut Tester<(), V>, color: Color) -> Vec<Rect> {
    let ours = |brush: &Brush| matches!(brush, Brush::Solid(solid) if *solid == color);
    let scene = tester.scene();
    let commands = scene.commands().iter();
    commands
        .filter_map(|command| match command {
            Command::RoundedRect {
                rect,
                brush,
                transform,
                ..
            } if ours(brush) => Some(transform.transform_rect_bbox(*rect)),
            Command::Path {
                path,
                brush,
                transform,
                ..
            } if ours(brush) => Some(transform.transform_rect_bbox(path.bounding_box())),
            _ => None,
        })
        .collect()
}

/// Whether a card is filled with a gradient that starts with `color`.
fn glows<V: View<()>>(tester: &mut Tester<(), V>, color: Color) -> bool {
    tester.scene().commands().iter().any(|command| {
        matches!(command, Command::RoundedRect { brush: Brush::Gradient(gradient), .. }
            if gradient.stops[0].color.to_alpha_color::<frust::peniko::color::Srgb>() == color)
    })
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
    assert!(shows(&tester, "−$1,562.80"), "{:?}", tester.texts());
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
fn the_detail_stands_as_it_was_after_the_earnings() {
    let _app = one_app();
    let mut tester = enter();
    open(&mut tester, AssetId::Larkwyn);
    press(&mut tester, "Stop watching");
    press(&mut tester, "Market cap");
    press(&mut tester, "Rating");
    let top = tester.bounds(&button("Earnings")).y0;
    tester.drag((195.0, 500.0), Vec2::new(0.0, -120.0));
    tester.pump_and_settle();
    let scrolled = tester.bounds(&button("Earnings")).y0;
    assert!(scrolled < top - 50.0, "{top} to {scrolled}");

    press(&mut tester, "Earnings");
    assert!(shows(&tester, "Larkwyn earnings"));
    press(&mut tester, "Close");
    assert_eq!(tester.bounds(&button("Earnings")).y0, scrolled);
    assert!(!tester.find(&button("Watch")).is_empty());
    assert!(shows(&tester, "Health") && shows(&tester, "$20,128.04"));
}

#[test]
fn back_leaves_the_earnings_and_then_the_asset() {
    let _app = one_app();
    let mut tester = enter();
    open(&mut tester, AssetId::Larkwyn);
    for _ in 0..2 {
        press(&mut tester, "Earnings");
        assert!(shows(&tester, "Larkwyn earnings"));
        push_back_press();
        tester.pump_and_settle();
        assert!(!shows(&tester, "Larkwyn earnings"));
        assert!(shows(&tester, "You own 137 shares"));
    }
    push_back_press();
    tester.pump_and_settle();
    assert!(on_the_tabs(&tester));
}

#[test]
fn the_earnings_open_on_the_latest_report() {
    let _app = one_app();
    let mut tester = enter();
    open(&mut tester, AssetId::Larkwyn);
    press(&mut tester, "Earnings");
    let chosen = tester.find(&find::value("Selected"));
    assert_eq!(chosen.len(), 1);
    assert_eq!(chosen[0].bounds, tester.bounds(&button("Q4 2026")));
    assert!(shows(&tester, "$3.48"));
}

/// $3.70 stands 29 px down its column, and 65 cents less 205 px lower.
#[test]
fn every_mark_stands_at_its_figure() {
    let _app = one_app();
    let mut tester = enter();
    open(&mut tester, AssetId::Larkwyn);
    press(&mut tester, "Earnings");
    // Not the small ones beside the two figures' names.
    let large = |marks: Vec<Rect>| -> Vec<Rect> {
        marks
            .into_iter()
            .filter(|mark| mark.width() > 15.0)
            .collect()
    };
    let expected = large(drawn_in(&mut tester, theme::EXPECTED));
    let actual = large(drawn_in(&mut tester, theme::GAIN));
    let reported = EARNINGS.iter().filter(|quarter| quarter.actual.is_some());
    assert_eq!((expected.len(), actual.len()), (5, reported.count()));
    for quarter in &EARNINGS {
        let column = tester.bounds(&button(quarter.name));
        let stands = |marks: &[Rect], dollars: f64| {
            let y = column.y0 + 29.0 + (3.70 - dollars) / 0.65 * 205.0;
            marks.iter().any(|mark| {
                let off = mark.center() - column.center();
                off.x.abs() < 0.1 && (mark.center().y - y).abs() < 0.1
            })
        };
        assert!(stands(&expected, quarter.expected), "{}", quarter.name);
        if let Some(dollars) = quarter.actual {
            assert!(stands(&actual, dollars), "{}", quarter.name);
        }
    }
}

#[test]
fn a_rating_bar_is_as_long_as_its_points() {
    let _app = one_app();
    let mut tester = enter();
    open(&mut tester, AssetId::Larkwyn);
    press(&mut tester, "Rating");
    let bars = |tester: &mut Tester<(), _>, color| -> Vec<Rect> {
        let all = drawn_in(tester, color).into_iter();
        all.filter(|bar| bar.height() == 6.0).collect()
    };
    let (tracks, bars) = (
        bars(&mut tester, theme::TRACK),
        bars(&mut tester, theme::GAIN),
    );
    assert_eq!((tracks.len(), bars.len()), (3, 3));
    for ((track, bar), (name, points)) in tracks.iter().zip(&bars).zip(RATING_PARTS) {
        assert_eq!((bar.x0, bar.y0), (track.x0, track.y0));
        let share = bar.width() / track.width();
        assert!(
            (share - f64::from(points) / 100.0).abs() < 0.005,
            "{name}: {share}"
        );
    }
}

#[test]
fn the_summary_glows_with_the_gain_or_the_loss() {
    let _app = one_app();
    let mut tester = enter();
    for (asset, on, off) in [
        (AssetId::Larkwyn, theme::GLOW_GAIN, theme::GLOW_LOSS),
        (AssetId::Tidemint, theme::GLOW_LOSS, theme::GLOW_GAIN),
    ] {
        open(&mut tester, asset);
        assert!(glows(&mut tester, on) && !glows(&mut tester, off));
        press(&mut tester, "Back");
    }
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

    // Back changes nothing: the button, and the system's.
    for system in [false, true] {
        press(&mut tester, "Asset");
        assert!(shows(&tester, "Choose an asset") && !shows(&tester, "$2,400"));
        for id in AssetId::ALL {
            assert!(!tester.find(&button(id.asset().name)).is_empty());
        }
        if system {
            push_back_press();
            tester.pump_and_settle();
        } else {
            press(&mut tester, "Back");
        }
        assert!(shows(&tester, "$2,400") && shows(&tester, "No asset chosen"));
    }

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
        // AppKit writes the date 14.5 px down: on the row's middle, 308.
        assert_eq!((date.y0, date.height()), (293.5, 24.0));
    }
    #[cfg(not(target_os = "macos"))]
    assert!(shows(&tester, "Dec 29, 2026"), "no OS date picker here");
}
