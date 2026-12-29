//! The launch screen. Card b8-02b owns this file.

mod common;

use common::{launch, one_app};
use frust::accesskit::Role;
use frust::testing::find;
use showcase::launch::ENTER_LABEL;

#[test]
fn one_control_enters_the_app() {
    let _app = one_app();
    let tester = launch();
    let enter = tester.find(&find::label(Role::Button, ENTER_LABEL));
    assert_eq!(enter.len(), 1);
}
