//! The tab bodies. Card b8-02c owns this file and changes the texts it looks
//! for as it fills the bodies in.

mod common;

use common::{enter, one_app, select, shows};
use frust::kurbo::Vec2;
use frust::testing::find;

/// Each tab and a text near the top of its body.
const TABS: [(&str, &str); 3] = [
    ("Portfolio", "Value, chart and holdings"),
    ("Insights", "Allocation and findings"),
    ("Markets", "Indices, lists and search"),
];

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
