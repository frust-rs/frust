//! Integration test: a deep-link push made before `ReactiveRuntime::init` is
//! dropped with a logged warning, on any thread, and never panics.
//!
//! This test binary runs in a fresh process and nothing in it initialises the
//! process-wide runtime, so every call below is a pre-init call.

use frust_reactive::push_deep_link;

#[test]
fn push_before_init_does_not_panic_on_test_thread() {
    push_deep_link("frust-test://early");
}

#[test]
fn push_before_init_does_not_panic_on_spawned_thread() {
    std::thread::spawn(|| {
        push_deep_link("frust-test://early-off-thread");
    })
    .join()
    .expect("a pre-init push must not panic on a non-UI thread");
}
