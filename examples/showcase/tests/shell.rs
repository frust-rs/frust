//! The shell: the way in, the tab bar and the header. Nothing here reads a
//! screen's own content.

mod common;

use common::{PHONE, enter, launch, on_the_tabs, one_app, select};
use frust::accesskit::Role;
use frust::testing::find;
use showcase::tabs::Tab;
use showcase::theme;

#[test]
fn the_launch_screen_gives_way_to_the_tabs() {
    let _app = one_app();
    assert!(!on_the_tabs(&launch()));
    assert!(on_the_tabs(&enter()));
}

#[test]
fn the_header_and_the_tab_bar_are_inside_the_screen() {
    let _app = one_app();
    let tester = enter();
    let add = tester.bounds(&find::label(Role::Button, "Add transaction"));
    assert_eq!(
        (add.x1, add.y0),
        (PHONE.width - theme::GUTTER, theme::HEADER_TOP)
    );
    assert_eq!(add.width(), theme::CONTROL_SIZE);
    for tab in Tab::ALL {
        let named = tester.find(&find::text(tab.title()));
        let bounds = named.last().expect("the tab is in the bar").bounds;
        assert!(bounds.x0 >= 0.0 && bounds.x1 <= PHONE.width);
        assert!(bounds.y0 > PHONE.height - 100.0 && bounds.y1 <= PHONE.height);
    }
}

#[test]
fn the_header_names_the_insights_tab_only() {
    let _app = one_app();
    let mut tester = enter();
    // Forwards through the bar, then back: both directions of the change.
    for tab in ["Insights", "Markets", "Insights", "Portfolio"] {
        select(&mut tester, tab);
        let titled = !tester
            .find(&find::label(Role::Heading, "Insights"))
            .is_empty();
        assert_eq!(titled, tab == "Insights", "on {tab}");
        assert!(on_the_tabs(&tester));
    }
}
