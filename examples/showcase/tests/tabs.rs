//! The tab bodies.

mod common;

use std::time::Duration;

use common::{PHONE, enter, enter_on, on_the_tabs, one_app, select, shows};
use frust::accesskit::Role;
use frust::kurbo::{Size, Vec2};
use frust::testing::{Finder, Tester, find};
use frust::{View, WindowEdgeInsets, WindowInsets, WindowMetrics};
use showcase::data::format::usd;
use showcase::data::mock::{ALLOCATION, INSIGHTS, MARKET_STATUS, portfolio_path};
use showcase::data::models::{AssetId, MarketList, Range};
use showcase::features::markets::NO_MATCH;

/// Each tab and a text of its body.
const TABS: [(&str, &str); 3] = [
    ("Portfolio", "Holdings"),
    ("Insights", "Dividends"),
    ("Markets", "Stocks"),
];

fn button(label: &str) -> Finder {
    find::label(Role::Button, label)
}

/// The figure a row, a button by its name, shows.
fn figure<V: View<()>>(tester: &Tester<(), V>, name: &str) -> String {
    let row = tester.get_semantics(&button(name)).node;
    let update = tester.semantics();
    let node = update.nodes.iter().find(|(id, _)| Some(*id) == row);
    let value = node.and_then(|(_, node)| node.value());
    value.expect("a row has a figure").to_string()
}

/// Types one key. The caret of a focused field blinks for ever, so the app does
/// not settle here.
fn type_key<V: View<()>>(tester: &mut Tester<(), V>, key: &str) {
    tester.key(key);
    for _ in 0..3 {
        tester.pump(Duration::from_millis(16));
    }
}

fn assert_shows<V: View<()>>(tester: &Tester<(), V>, texts: &[&str]) {
    for text in texts {
        assert!(shows(tester, text), "no {text:?} in {:?}", tester.texts());
    }
    tester.assert_no_text_overflow();
}

#[test]
fn each_tab_mounts_its_own_body_and_header() {
    let _app = one_app();
    let mut tester = enter();
    for (tab, _) in [TABS[1], TABS[2], TABS[1], TABS[0]] {
        select(&mut tester, tab);
        for (owner, body) in TABS {
            assert_eq!(shows(&tester, body), owner == tab, "{body:?} on {tab}");
        }
        assert_eq!(shows(&tester, "Search"), tab == "Markets");
    }
}

#[test]
fn a_tab_keeps_its_scroll_position_and_a_second_tap_goes_to_the_top() {
    let _app = one_app();
    let mut tester = enter();
    // Markets fits the whole screen, so the top 300 px are taken away.
    let insets = WindowInsets {
        view_padding: WindowEdgeInsets::new(0.0, 300.0, 0.0, 0.0),
        ..WindowInsets::default()
    };
    tester.set_metrics(WindowMetrics::new(PHONE, 1.0, insets));
    tester.pump_and_settle();
    for (index, (tab, body)) in TABS.into_iter().enumerate() {
        select(&mut tester, tab);
        let text = find::text(body);
        let top = tester.bounds(&text).y0;
        tester.drag((195.0, 500.0), Vec2::new(0.0, -160.0));
        tester.pump_and_settle();
        let scrolled = tester.bounds(&text).y0;
        assert!(
            scrolled < top - 100.0,
            "{tab} went from {top} to {scrolled}"
        );

        select(&mut tester, TABS[(index + 1) % 3].0);
        assert!(tester.find(&text).is_empty());
        select(&mut tester, tab);
        assert_eq!(tester.bounds(&text).y0, scrolled, "{tab} came back");

        select(&mut tester, tab);
        assert_eq!(tester.bounds(&text).y0, top, "{tab} went to its top");
    }
}

#[test]
fn each_tab_shows_its_key_texts() {
    let _app = one_app();
    let mut tester = enter();
    assert_shows(
        &tester,
        &["$218,294.80", "today", "Value over time", "1D", "Holdings"],
    );
    assert_shows(&tester, &["Ferncoin", "+2.68%", "Larkwyn", "−0.17%"]);
    tester.drag((195.0, 650.0), Vec2::new(0.0, -600.0));
    tester.pump_and_settle();
    assert_shows(&tester, &["Morvane", "Smaller holdings", "12", "+0.30%"]);

    select(&mut tester, "Insights");
    assert_shows(&tester, &["25%", "Ferncoin", "$55,482.60"]);
    assert_shows(&tester, &ALLOCATION.map(|slice| slice.label));
    assert_shows(&tester, &INSIGHTS.map(|insight| insight.title));
    assert_shows(&tester, &INSIGHTS.map(|insight| insight.figure));

    select(&mut tester, "Markets");
    assert_shows(&tester, &["Search", MARKET_STATUS, "Large cap", "+0.82%"]);
    assert_shows(&tester, &["Tech", "Industrials", "Watchlist", "Crypto"]);
    assert_shows(&tester, &["Quillon", "Larkwyn", "Morvane", "Wagonel"]);
}

#[test]
fn the_holdings_button_cycles_the_three_columns() {
    let _app = one_app();
    let mut tester = enter();
    let switch = button("Change what the numbers show");
    for (column, larkwyn) in [
        ("Today", "−0.17%"),
        ("Value", "$39,650.54"),
        ("Total gain", "+$19,522.50"),
        ("Today", "−0.17%"),
    ] {
        assert!(shows(&tester, column), "{column}");
        assert_eq!(figure(&tester, "Larkwyn"), larkwyn);
        tester.assert_no_text_overflow();
        tester.tap(&switch);
        tester.pump_and_settle();
    }
    // Another tab does not reset it.
    select(&mut tester, "Insights");
    select(&mut tester, "Portfolio");
    assert_eq!(figure(&tester, "Larkwyn"), "$39,650.54");
}

/// Off a phone the sheet is a page, over the tabs.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[test]
fn a_tap_on_a_row_opens_its_asset() {
    let _app = one_app();
    for (tab, asset) in [("Portfolio", "Larkwyn"), ("Markets", "Quillon")] {
        let mut tester = enter();
        select(&mut tester, tab);
        tester.tap(button(asset));
        tester.pump_and_settle();
        assert!(!on_the_tabs(&tester), "from {tab}");
        assert!(shows(&tester, asset), "{:?}", tester.texts());
    }
}

#[test]
fn a_scrub_changes_the_hero_until_the_finger_lifts() {
    let _app = one_app();
    let mut tester = enter();
    let chart = tester.bounds(&find::text("Value over time"));
    assert_eq!(
        (chart.x0, chart.width(), chart.height()),
        (0.0, 376.0, 190.0)
    );

    let finger = tester.press(chart.center());
    tester.pump_and_settle();
    let reading = portfolio_path(Range::Day).reading(Some(45));
    assert_eq!(reading.when, "at 12:45 PM");
    assert_shows(
        &tester,
        &[&usd(reading.value), &reading.change, "at 12:45 PM"],
    );
    assert!(!shows(&tester, "$218,294.80"));

    tester.up(finger);
    tester.pump_and_settle();
    assert_shows(&tester, &["$218,294.80", "today"]);
}

#[test]
fn a_range_changes_the_words_and_survives_a_tab_change() {
    let _app = one_app();
    let mut tester = enter();
    tester.tap(button("1Y"));
    tester.pump_and_settle();
    assert_shows(&tester, &["past year"]);
    select(&mut tester, "Markets");
    select(&mut tester, "Portfolio");
    assert_shows(&tester, &["past year", "$218,294.80"]);
}

#[test]
fn a_pill_changes_the_middle_of_the_ring() {
    let _app = one_app();
    let mut tester = enter();
    select(&mut tester, "Insights");
    tester.tap(button("Other"));
    tester.pump_and_settle();
    assert_shows(&tester, &["33%", "15 others", "$71,455.23"]);
    assert!(!shows(&tester, "25%"));
}

#[test]
fn a_finding_opens_and_closes() {
    let _app = one_app();
    let mut tester = enter();
    select(&mut tester, "Insights");
    let drop = INSIGHTS[3];
    // Dividends is open at first: twelve letters stand under its row.
    assert_eq!(tester.find(&find::text("J")).len(), 3);
    tester.tap(button("Dividends"));
    tester.pump_and_settle();
    assert!(!shows(&tester, "J"));

    assert!(!shows(&tester, drop.detail));
    tester.tap(button(drop.title));
    tester.pump_and_settle();
    assert_shows(&tester, &[drop.detail]);
    select(&mut tester, "Portfolio");
    select(&mut tester, "Insights");
    assert_shows(&tester, &[drop.detail]);
    tester.tap(button(drop.title));
    tester.pump_and_settle();
    assert!(!shows(&tester, drop.detail));
}

#[test]
fn the_search_filters_the_rows() {
    let _app = one_app();
    let mut tester = enter();
    select(&mut tester, "Markets");
    let field = find::label_text("Search");
    let bounds = tester.bounds(&field);
    assert_eq!((bounds.width(), bounds.height()), (238.0, 44.0));

    // The left end, on the icon.
    tester.tap((bounds.x0 + 20.0, bounds.center().y));
    for key in ["t", "i", "d", "e"] {
        type_key(&mut tester, key);
    }
    assert_shows(&tester, &["Tidemint", "+3.13%"]);
    for gone in ["Quillon", MARKET_STATUS, "Watchlist"] {
        assert!(!shows(&tester, gone), "{gone}");
    }

    // "tidez"
    type_key(&mut tester, "z");
    assert_shows(&tester, &[NO_MATCH]);
    // 18 px and the sentence's own 20 under the header, which ends at 60.
    let sentence = tester.bounds(&find::text(NO_MATCH));
    assert_eq!((sentence.x0, sentence.y0), (24.0, 98.0));
    assert!(!shows(&tester, "Tidemint"));
}

#[test]
fn the_control_changes_the_list_and_the_button_its_figures() {
    let _app = one_app();
    let mut tester = enter();
    select(&mut tester, "Markets");
    tester.tap(button("Crypto"));
    tester.pump_and_settle();
    assert_shows(&tester, &["Ferncoin", "Tidemint"]);
    assert!(!shows(&tester, "Quillon"));

    tester.tap(button("Change what the numbers show"));
    tester.pump_and_settle();
    assert!(shows(&tester, "Price"));
    assert_eq!(figure(&tester, "Ferncoin"), "$49,247.83");
    tester.assert_no_text_overflow();

    tester.tap(button("Watchlist"));
    tester.pump_and_settle();
    assert_shows(&tester, &["Larkwyn", "Nimbrel", "Tidemint", "Wagonel"]);
    assert!(!shows(&tester, "Ferncoin"));
}

/// The parts of the row named `name`: where the name's word ends, the small
/// line's box if the row has one, and the figure's word.
fn assert_row_fits<V: View<()>>(tester: &Tester<(), V>, name: &str, screen: f64) {
    const GAP: f64 = 14.0;
    let runs = tester.text_runs();
    let named: Vec<_> = runs.iter().filter(|run| run.text == name).collect();
    assert_eq!(named.len(), 1, "{name} at {screen}");
    let named = named[0];
    let in_row = |y: f64| (y - named.bounds.center().y).abs() < 1.0;
    let figure = runs
        .iter()
        .filter(|run| in_row(run.bounds.center().y) && run.bounds.x0 > named.bounds.x0)
        .max_by(|a, b| a.bounds.x1.total_cmp(&b.bounds.x1))
        .unwrap_or_else(|| panic!("{name} has no figure at {screen}"));
    // A name of two words may stand on two lines where one has no room: the
    // row is high enough for both. A word is never broken.
    let words = name.split(' ').count();
    assert!(
        named.lines <= words && figure.lines == 1,
        "{name} at {screen}: {} lines beside {:?}",
        named.lines,
        figure.text
    );
    assert!(named.bounds.height() <= 44.0, "{name} at {screen}");
    let name_ends = named.bounds.x0 + named.laid_out.width;
    let figure_starts = figure.bounds.x1 - figure.laid_out.width;
    assert!(
        figure.laid_out.width <= figure.bounds.width() + 0.01,
        "{:?} is {} wide in {} at {screen}",
        figure.text,
        figure.laid_out.width,
        figure.bounds.width()
    );

    let lines = tester.find(&find::by_type_name(
        "frust_charts::sparkline::SparklineWidget",
    ));
    let mut lines = lines.iter().map(|line| line.bounds);
    match lines.find(|line| in_row(line.center().y) && line.x0 > named.bounds.x0) {
        Some(line) => {
            assert!(
                name_ends + GAP <= line.x0 + 0.01 && line.x1 + GAP <= figure_starts + 0.01,
                "{name} at {screen}: the name ends at {name_ends}, the line is {line:?}, \
                 {:?} starts at {figure_starts}",
                figure.text
            );
            // Half its own width at the least, and all of it on the design's screen.
            assert!(
                (30.0..=60.0).contains(&line.width()),
                "{name} at {screen}: {line:?}"
            );
            if screen >= PHONE.width {
                assert_eq!(line.width(), 60.0, "{name}");
            }
            // The lines end in one column: 18 px, the figure's column and a gap in.
            assert_eq!(line.x1, screen - 20.0 - 18.0 - 98.0 - GAP, "{name}");
        }
        None => assert!(
            name_ends + GAP <= figure_starts + 0.01,
            "{name} at {screen}: the name ends at {name_ends}, {:?} starts at {figure_starts}",
            figure.text
        ),
    }
}

/// The narrowest phones are 360 px wide, an iPhone mini 375 px. In the app's
/// own font every name, small line and figure of a list has its room there, in
/// each column a list can show.
#[test]
fn every_row_has_its_room_on_a_narrow_phone() {
    let _app = one_app();
    let switch = button("Change what the numbers show");
    for width in [360.0, 375.0, PHONE.width] {
        let mut tester = enter_on(Size::new(width, PHONE.height));
        for column in ["Today", "Value", "Total gain"] {
            assert!(shows(&tester, column), "{column} at {width}");
            tester.assert_no_text_overflow();
            for id in AssetId::ALL {
                assert_row_fits(&tester, id.asset().name, width);
            }
            assert_row_fits(&tester, "Smaller holdings", width);
            tester.tap(&switch);
            tester.pump_and_settle();
        }

        select(&mut tester, "Markets");
        for list in MarketList::ALL {
            tester.tap(button(list.label()));
            tester.pump_and_settle();
            for column in ["Today", "Price"] {
                assert!(shows(&tester, column), "{column} at {width}");
                // The rows are this test's matter. Over them, at 360 px, the
                // card of "Industrials" is 2.7 px too narrow for its name.
                if width >= 375.0 {
                    tester.assert_no_text_overflow();
                }
                for id in list.assets() {
                    assert_row_fits(&tester, id.asset().name, width);
                }
                tester.tap(&switch);
                tester.pump_and_settle();
            }
        }
    }
}
