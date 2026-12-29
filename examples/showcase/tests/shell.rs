//! The shell: the way in, the tab bar and the header. Nothing here reads a
//! screen's own content.

mod common;

use common::{PHONE, enter, launch, on_the_tabs, one_app, select};
use frust::accesskit::Role;
use frust::peniko::Brush;
use frust::testing::find;
use frust::{WindowEdgeInsets, WindowInsets, WindowMetrics};
use frust_scene::Command;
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

/// Off a phone every sheet is a page. The covered shell stays mounted but tells
/// a finder nothing, so this looks for the drawn bar's own widget.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[test]
fn the_tab_bar_goes_away_while_a_page_is_up() {
    let _app = one_app();
    let mut tester = enter();
    let bar = find::by_type_name("frust_native_widgets::chrome::fallback::TabRowWidget");
    select(&mut tester, "Insights");
    assert_eq!(tester.find(&bar).len(), 1);

    tester.tap(find::label(Role::Button, "Add transaction"));
    tester.pump_and_settle();
    assert_eq!(tester.find(&bar).len(), 0);

    tester.tap(find::label(Role::Button, "Close"));
    tester.pump_and_settle();
    assert_eq!(tester.find(&bar).len(), 1);
    let title = find::label(Role::Heading, "Insights");
    assert!(!tester.find(&title).is_empty(), "the tab is still chosen");
}

/// The fade belongs to a bar that floats. The drawn bar stands under the page
/// and takes the bottom inset, as the Android one does.
#[test]
fn a_bar_under_the_page_leaves_no_fade_over_it() {
    let _app = one_app();
    let mut tester = enter();
    let insets = WindowInsets {
        view_padding: WindowEdgeInsets::new(0.0, 47.0, 0.0, 34.0),
        ..WindowInsets::default()
    };
    tester.set_metrics(WindowMetrics::new(PHONE, 1.0, insets));
    tester.pump_and_settle();
    // The washes are gradients too, and start at the top.
    let faded = tester
        .scene()
        .commands()
        .iter()
        .any(|command| match command {
            Command::FillRect {
                rect,
                brush: Brush::Gradient(_),
                transform,
            } => transform.transform_rect_bbox(*rect).y0 > PHONE.height / 2.0,
            _ => false,
        });
    assert!(!faded);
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
