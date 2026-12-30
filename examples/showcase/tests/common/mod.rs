//! What every app test starts from: the real root component in
//! `frust::testing::Tester` (no GPU, no window) on the design's 390x844 screen.
//! On every machine that runs these tests the tab bar is the drawn one, so a
//! tap reaches it; the OS bars and sheets are a check on a phone.

// Each test file uses its own part of this module.
#![allow(dead_code)]

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use frust::accesskit::Role;
use frust::kurbo::Size;
use frust::testing::{Tester, TesterOptions, find};
use frust::{View, component};
use showcase::app::ShowcaseApp;
use showcase::features::launch::ENTER_LABEL;
use showcase::theme;

/// The design's screen.
pub const PHONE: Size = Size::new(390.0, 844.0);

/// Holds the app's process-wide bars for one test at a time. Take it first.
pub fn one_app() -> MutexGuard<'static, ()> {
    static APP: Mutex<()> = Mutex::new(());
    APP.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes the bundled face the one these tests shape text in. A test harness has
/// no shell to hand it the font the app installs; without this it shapes in
/// whatever the host finds under the family's name, which differs per machine.
pub fn bundled_font() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        frust::authoring::text::TextContext::new()
            .register_fonts(include_bytes!("../../assets/fonts/InterVariable.ttf").to_vec())
            .expect("the bundled font registers");
    });
}

/// The app on its launch screen, past its 1.95 s entrance. It does not settle:
/// the launch background animates for ever.
pub fn launch() -> Tester<(), impl View<()>> {
    launch_on(PHONE)
}

/// [`launch`] on a screen of another size.
pub fn launch_on(screen: Size) -> Tester<(), impl View<()>> {
    bundled_font();
    let options = TesterOptions::default().theme(theme::theme());
    let mut tester = Tester::new_with(screen, &options, || {
        ((), |_: &mut ()| component(ShowcaseApp))
    });
    for _ in 0..200 {
        tester.pump(Duration::from_millis(16));
    }
    tester
}

/// The app on its first tab. Settling works again here: the launch screen has
/// been torn down.
pub fn enter() -> Tester<(), impl View<()>> {
    enter_on(PHONE)
}

/// [`enter`] on a screen of another size.
pub fn enter_on(screen: Size) -> Tester<(), impl View<()>> {
    let mut tester = launch_on(screen);
    tester.tap(find::label(Role::Button, ENTER_LABEL));
    tester.pump_and_settle();
    tester
}

/// Taps `tab` in the tab bar, the last place its name stands on the screen.
pub fn select<V: View<()>>(tester: &mut Tester<(), V>, tab: &str) {
    let named = tester.find(&find::text(tab));
    let bounds = named.last().unwrap_or_else(|| panic!("no {tab}")).bounds;
    assert!(bounds.y0 > PHONE.height - 100.0, "{tab} is at {bounds:?}");
    tester.tap(bounds.center());
    tester.pump_and_settle();
}

/// Whether `text` stands on the screen.
pub fn shows<V: View<()>>(tester: &Tester<(), V>, text: &str) -> bool {
    tester.texts().iter().any(|shown| shown == text)
}

/// Whether the tabs are the page on top: their header's add button is there.
pub fn on_the_tabs<V: View<()>>(tester: &Tester<(), V>) -> bool {
    !tester
        .find(&find::label(Role::Button, "Add transaction"))
        .is_empty()
        && shows(tester, "Markets")
}
