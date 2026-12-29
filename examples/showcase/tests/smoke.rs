//! Headless app tests: the real root component runs through
//! `frust::testing::Tester` (no GPU, no window) on the design's 390x844
//! screen. The host platform decides who draws the tab bar, and on every
//! machine that runs these tests it is the drawn one, so a tap reaches it;
//! what the OS bars and sheets look like is a check on a phone.

use std::sync::{Mutex, MutexGuard, PoisonError};

use frust::kurbo::Size;
use frust::testing::{Tester, TesterOptions, find};
use frust::{View, component};
use showcase::{ShowcaseApp, theme};

/// The design's screen.
const PHONE: Size = Size::new(390.0, 844.0);

/// What each tab's body says until its own card fills it.
const BODIES: [&str; 3] = [
    "Value, chart and holdings",
    "Allocation and findings",
    "Indices, lists and search",
];

/// The app's bars are one process-wide slot, so one app runs at a time.
fn one_app() -> MutexGuard<'static, ()> {
    static APP: Mutex<()> = Mutex::new(());
    APP.lock().unwrap_or_else(PoisonError::into_inner)
}

fn launch() -> Tester<(), impl View<()>> {
    let options = TesterOptions::default().theme(theme::theme());
    let mut tester = Tester::new_with(PHONE, &options, || {
        ((), |_: &mut ()| component(ShowcaseApp))
    });
    tester.pump_and_settle();
    tester
}

/// The app, past the launch screen.
fn enter() -> Tester<(), impl View<()>> {
    let mut tester = launch();
    tester.tap(find::text("Continue"));
    tester.pump_and_settle();
    tester
}

/// Taps `tab` in the tab bar, the last place its name stands on the screen.
fn select<V: View<()>>(tester: &mut Tester<(), V>, tab: &str) {
    let named = tester.find(&find::text(tab));
    let bounds = named.last().unwrap_or_else(|| panic!("no {tab}")).bounds;
    assert!(bounds.y0 > PHONE.height - 100.0, "{tab} is at {bounds:?}");
    tester.tap(bounds.center());
}

fn shows<V: View<()>>(tester: &Tester<(), V>, text: &str) -> bool {
    tester.texts().iter().any(|shown| shown == text)
}

#[test]
fn the_launch_screen_gives_way_to_the_tabs() {
    let _app = one_app();
    let mut tester = launch();
    assert!(shows(&tester, "Continue"));
    tester.tap(find::text("Continue"));
    tester.pump_and_settle();
    assert!(!shows(&tester, "Continue"));
    assert!(shows(&tester, BODIES[0]), "{:?}", tester.texts());
}

#[test]
fn the_shell_lays_out_inside_the_screen() {
    let _app = one_app();
    let tester = enter();
    for text in ["Portfolio", "Insights", "Markets", BODIES[0]] {
        let found = tester.find(&find::text(text));
        let bounds = found.first().unwrap_or_else(|| panic!("no {text}")).bounds;
        assert!(
            bounds.x0 >= 0.0 && bounds.y0 >= 0.0,
            "{text} is at {bounds:?}"
        );
        assert!(
            bounds.x1 <= PHONE.width && bounds.y1 <= PHONE.height,
            "{text} is at {bounds:?}"
        );
    }
}

#[test]
fn each_tab_mounts_its_own_body_and_header() {
    let _app = one_app();
    let mut tester = enter();
    // Forwards through the bar, then back: both directions of the change.
    for (tab, body) in [
        ("Insights", BODIES[1]),
        ("Markets", BODIES[2]),
        ("Insights", BODIES[1]),
        ("Portfolio", BODIES[0]),
    ] {
        select(&mut tester, tab);
        tester.pump_and_settle();
        for candidate in BODIES {
            assert_eq!(
                shows(&tester, candidate),
                candidate == body,
                "{candidate:?} on {tab}: {:?}",
                tester.texts()
            );
        }
        assert_eq!(shows(&tester, "Search"), tab == "Markets");
    }
}

/// Off a phone there is no OS sheet with a Frust body, so the sheet is a page.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[test]
fn the_add_button_opens_a_sheet_that_closes() {
    let _app = one_app();
    let mut tester = enter();
    tester.tap(find::label(
        frust::accesskit::Role::Button,
        "Add transaction",
    ));
    tester.pump_and_settle();
    assert!(shows(&tester, "Close"), "{:?}", tester.texts());
    assert!(!shows(&tester, BODIES[0]), "the page covers the tab");
    tester.tap(find::text("Close"));
    tester.pump_and_settle();
    assert!(!shows(&tester, "Close"));
    assert!(shows(&tester, BODIES[0]));
}
