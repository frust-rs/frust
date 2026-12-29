//! The sheets, as the pages they are off a phone. Card b8-02d owns this file
//! and changes the texts it looks for as it fills the bodies in.
#![cfg(not(any(target_os = "android", target_os = "ios")))]

mod common;

use common::{enter, on_the_tabs, one_app, shows};
use frust::accesskit::Role;
use frust::testing::find;

#[test]
fn two_quick_taps_on_add_open_one_sheet_that_closes() {
    let _app = one_app();
    let mut tester = enter();
    let add = find::label(Role::Button, "Add transaction");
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
