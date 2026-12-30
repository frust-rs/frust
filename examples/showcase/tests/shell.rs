//! The shell: the way in, the tab bar and the header. Nothing here reads a
//! screen's own content.

mod common;

use std::time::Duration;

use common::{PHONE, enter, launch, on_the_tabs, one_app, select};
use frust::accesskit::Role;
use frust::kurbo::{Rect, Vec2};
use frust::peniko::Brush;
use frust::peniko::color::Srgb;
use frust::testing::{Tester, find};
use frust::{View, WindowEdgeInsets, WindowInsets, WindowMetrics};
use frust_scene::Command;
use showcase::shell::Tab;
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

/// The top fade's height, as `shell.rs` has it.
const TOP_FADE: f64 = 12.0;

/// A status bar's height for the tests of the top fade.
const STATUS: f64 = 47.0;

/// A colour and how solid it is.
type Rgba = [f32; 4];

/// The strips [`TOP_FADE`] high that are filled with a gradient: where each
/// stands, and its stops.
fn strips<V: View<()>>(tester: &mut Tester<(), V>) -> Vec<(Rect, Vec<(f32, Rgba)>)> {
    tester
        .scene()
        .commands()
        .iter()
        .filter_map(|command| match command {
            Command::FillRect {
                rect,
                brush: Brush::Gradient(gradient),
                transform,
            } if rect.height() == TOP_FADE => {
                let stops = gradient.stops.iter().map(|stop| {
                    let colour = stop.color.to_alpha_color::<Srgb>().components;
                    (stop.offset, colour)
                });
                Some((transform.transform_rect_bbox(*rect), stops.collect()))
            }
            _ => None,
        })
        .collect()
}

/// The colour of `tab`'s own wash `y` below the screen's top, read from the
/// gradient the theme gives the wash.
fn tint_at(tab: Tab, y: f64) -> Rgba {
    let gradient = tab.tint().gradient();
    let part = (y / theme::Tint::END_Y).min(1.0) as f32;
    let stops: Vec<(f32, Rgba)> = gradient
        .stops
        .iter()
        .map(|stop| {
            let colour = stop.color.to_alpha_color::<Srgb>().components;
            (stop.offset, colour)
        })
        .collect();
    let next = stops.iter().position(|(at, _)| *at >= part).unwrap().max(1);
    let ((from, a), (to, b)) = (stops[next - 1], stops[next]);
    let along = (part - from) / (to - from);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * along)
}

/// How solid each tab's wash layer is, from the three screen-sized layers the
/// washes paint first.
fn wash_layers<V: View<()>>(tester: &mut Tester<(), V>) -> [f32; 3] {
    let alphas: Vec<f32> = tester
        .scene()
        .commands()
        .iter()
        .filter_map(|command| match command {
            Command::PushLayer { rect, alpha, .. } if rect.size() == PHONE => Some(*alpha),
            _ => None,
        })
        .take(3)
        .collect();
    alphas.try_into().expect("three washes")
}

/// Asserts that the one strip stands at the body's top in the colour the wash
/// layers make there.
fn assert_top_fade<V: View<()>>(tester: &mut Tester<(), V>, top: f64, state: &str) {
    let layers = wash_layers(tester);
    let found = strips(tester);
    assert_eq!(found.len(), 1, "{state}");
    let (rect, stops) = &found[0];
    assert_eq!(
        *rect,
        Rect::new(0.0, top, PHONE.width, top + TOP_FADE),
        "{state}"
    );
    assert_eq!(stops.first().map(|(at, c)| (*at, c[3])), Some((0.0, 1.0)));
    assert_eq!(stops.last().map(|(at, c)| (*at, c[3])), Some((1.0, 0.0)));
    for (at, colour) in stops {
        let y = top + TOP_FADE * f64::from(*at);
        let ground = theme::GROUND.components;
        let wash = Tab::ALL
            .into_iter()
            .zip(layers)
            .fold(ground, |under, (tab, alpha)| {
                let tint = tint_at(tab, y);
                std::array::from_fn(|i| under[i] + (tint[i] - under[i]) * alpha)
            });
        for i in 0..3 {
            assert!(
                (colour[i] - wash[i]).abs() < 0.5 / 255.0,
                "{state}: {colour:?} at {y}, the wash is {wash:?}"
            );
        }
    }
}

/// The app on its first tab under a status bar, and where the body then begins:
/// under the header, whose last control is the add button.
fn enter_under_a_status_bar() -> (Tester<(), impl View<()>>, f64) {
    let mut tester = enter();
    let insets = WindowInsets {
        view_padding: WindowEdgeInsets::new(0.0, STATUS, 0.0, 0.0),
        ..WindowInsets::default()
    };
    tester.set_metrics(WindowMetrics::new(PHONE, 1.0, insets));
    tester.pump_and_settle();
    let add = tester.bounds(&find::label(Role::Button, "Add transaction"));
    let top = add.y1 + theme::HEADER_BOTTOM;
    (tester, top)
}

#[test]
fn every_tab_fades_its_body_in_under_the_header() {
    let _app = one_app();
    let (mut tester, top) = enter_under_a_status_bar();
    assert_eq!(
        top,
        STATUS + theme::HEADER_TOP + theme::CONTROL_SIZE + theme::HEADER_BOTTOM
    );
    // The one strip begins at the body's top, so none lies over the header.
    for tab in ["Portfolio", "Insights", "Markets", "Portfolio"] {
        select(&mut tester, tab);
        assert_top_fade(&mut tester, top, tab);
    }
}

#[test]
fn the_top_fade_changes_colour_with_the_wash() {
    let _app = one_app();
    let (mut tester, top) = enter_under_a_status_bar();
    // A second change starts while the first is under way.
    for tab in ["Insights", "Markets"] {
        let named = tester.find(&find::text(tab));
        tester.tap(named.last().expect("the tab is in the bar").bounds.center());
        let mut between = 0;
        for _ in 0..8 {
            tester.pump(Duration::from_millis(16));
            let layers = wash_layers(&mut tester);
            between += usize::from(layers.iter().any(|a| *a > 0.05 && *a < 0.95));
            assert_top_fade(&mut tester, top, tab);
        }
        assert!(between > 3, "{tab}: the washes were between two tabs");
    }
    tester.pump_and_settle();
    assert_eq!(wash_layers(&mut tester), [0.0, 0.0, 1.0]);
    assert_top_fade(&mut tester, top, "settled");
}

#[test]
fn a_finger_on_the_top_fade_reaches_the_body() {
    let _app = one_app();
    let (mut tester, top) = enter_under_a_status_bar();
    let heading = find::text("Holdings");
    let before = tester.bounds(&heading).y0;
    tester.drag((195.0, top + TOP_FADE / 2.0), Vec2::new(0.0, -160.0));
    tester.pump_and_settle();
    assert!(tester.bounds(&heading).y0 < before);
}
