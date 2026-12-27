//! Integration test: a back-press or menu-event push made before
//! `ReactiveRuntime::init` is dropped with a logged warning, on any thread, and
//! never panics.
//!
//! This test binary runs in a fresh process and nothing in it initialises the
//! process-wide runtime, so every call below is a pre-init call.

use frust_reactive::{push_back_press, push_menu_event};

#[test]
fn back_press_before_init_does_not_panic_on_test_thread() {
    push_back_press();
}

#[test]
fn back_press_before_init_does_not_panic_on_spawned_thread() {
    std::thread::spawn(push_back_press)
        .join()
        .expect("a pre-init back press must not panic on a non-UI thread");
}

#[test]
fn menu_event_before_init_does_not_panic_on_test_thread() {
    push_menu_event("test.early");
}

#[test]
fn menu_event_before_init_does_not_panic_on_spawned_thread() {
    std::thread::spawn(|| {
        push_menu_event("test.early-off-thread");
    })
    .join()
    .expect("a pre-init menu event must not panic on a non-UI thread");
}
