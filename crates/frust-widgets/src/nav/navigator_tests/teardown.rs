//! Teardown: a navigator leaving the tree hands the result callbacks it still
//! holds to the enclosing boundary's final-callback queue.

use super::super::*;
use super::support::*;
use frust_core::any;
use std::cell::RefCell;

type Log = Rc<RefCell<Vec<String>>>;

#[derive(Default)]
struct Seen {
    log: Log,
}

fn leaf() -> SizedLeaf {
    SizedLeaf {
        size: Size::new(10.0, 10.0),
    }
}

/// A result callback that logs `name` and the `i32` payload (`-` when empty).
fn logging(log: &Log, name: &'static str) -> impl Fn(&mut Seen, PopResult) + 'static {
    let log = Rc::clone(log);
    move |_: &mut Seen, result: PopResult| {
        let payload = result
            .take::<i32>()
            .map_or("-".to_string(), |v| v.to_string());
        log.borrow_mut().push(format!("{name}:{payload}"));
    }
}

/// Build a navigator widget over `controller` and apply its queued ops.
fn mount(
    controller: &NavigatorController<Seen>,
    next_id: &mut u64,
) -> (NavigatorView<Seen>, NavigatorWidget<Seen>) {
    let view = navigator(controller, leaf);
    let mut ctx = BuildCtx::new(next_id);
    let widget = view.build(&mut ctx);
    (view, widget)
}

fn rebuild(view: &NavigatorView<Seen>, widget: &mut NavigatorWidget<Seen>, next_id: &mut u64) {
    let mut ctx = BuildCtx::new(next_id);
    view.rebuild(view, widget, &mut ctx);
}

#[test]
fn a_torn_down_navigator_fires_each_pages_result_empty_top_to_bottom() {
    let controller: NavigatorController<Seen> = NavigatorController::new();
    let seen = Seen::default();
    let mut next_id = 0u64;
    let (view, mut widget) = mount(&controller, &mut next_id);
    controller.push_for_result(leaf, logging(&seen.log, "a"));
    controller.push_for_result(leaf, logging(&seen.log, "b"));
    controller.push_for_result(leaf, logging(&seen.log, "c"));
    rebuild(&view, &mut widget, &mut next_id);
    assert_eq!(controller.depth(), 4);

    let mut ctx = BuildCtx::new(&mut next_id);
    view.teardown(&mut widget, &mut ctx);
    let finals = ctx.take_finals();
    assert_eq!(finals.len(), 1);
    assert!(seen.log.borrow().is_empty(), "nothing runs inside the diff");

    let mut state = Seen {
        log: Rc::clone(&seen.log),
    };
    let outcome = finals.run(&mut state);
    assert_eq!(outcome.ran, 1);
    assert_eq!(*seen.log.borrow(), vec!["c:-", "b:-", "a:-"]);
}

#[test]
fn a_queued_pop_result_survives_teardown_with_its_payload() {
    let controller: NavigatorController<Seen> = NavigatorController::new();
    let seen = Seen::default();
    let mut next_id = 0u64;
    let (view, mut widget) = mount(&controller, &mut next_id);
    controller.push_for_result(leaf, logging(&seen.log, "a"));
    controller.push_for_result(leaf, logging(&seen.log, "b"));
    rebuild(&view, &mut widget, &mut next_id);
    // The pop applies and queues its result; no event pass has flushed it.
    controller.pop_with_result(PopResult::of(42i32));
    rebuild(&view, &mut widget, &mut next_id);

    let mut ctx = BuildCtx::new(&mut next_id);
    view.teardown(&mut widget, &mut ctx);
    let mut state = Seen {
        log: Rc::clone(&seen.log),
    };
    ctx.take_finals().run(&mut state);
    assert_eq!(
        *seen.log.borrow(),
        vec!["b:42", "a:-"],
        "the queued payload first, then the remaining page empty"
    );
}

#[test]
fn a_nested_navigator_removed_with_its_host_page_delivers_its_results() {
    let outer: NavigatorController<Seen> = NavigatorController::new();
    let inner: NavigatorController<Seen> = NavigatorController::new();
    let seen = Seen::default();
    let mut next_id = 0u64;
    let view = navigator(&outer, || SizedLeaf {
        size: Size::new(10.0, 10.0),
    });
    let mut ctx = BuildCtx::new(&mut next_id);
    let mut widget = view.build(&mut ctx);
    let nested = inner.clone();
    outer.push(move || any(navigator(&nested, leaf)));
    rebuild(&view, &mut widget, &mut next_id);
    inner.push_for_result(leaf, logging(&seen.log, "x"));
    rebuild(&view, &mut widget, &mut next_id);
    assert_eq!(inner.depth(), 2);

    // Popping the host page tears the nested navigator down inside the diff.
    outer.pop();
    let mut ctx = BuildCtx::new(&mut next_id);
    view.rebuild(&view, &mut widget, &mut ctx);
    assert!(!inner.is_mounted());
    let mut state = Seen {
        log: Rc::clone(&seen.log),
    };
    ctx.take_finals().run(&mut state);
    assert_eq!(*seen.log.borrow(), vec!["x:-"]);
}

#[test]
fn teardown_with_no_result_callbacks_defers_nothing() {
    let controller: NavigatorController<Seen> = NavigatorController::new();
    let mut next_id = 0u64;
    let (view, mut widget) = mount(&controller, &mut next_id);
    controller.push(leaf);
    rebuild(&view, &mut widget, &mut next_id);

    let mut ctx = BuildCtx::new(&mut next_id);
    view.teardown(&mut widget, &mut ctx);
    assert!(ctx.take_finals().is_empty());
}

#[test]
fn a_result_callback_that_navigates_after_teardown_does_not_panic() {
    let controller: NavigatorController<Seen> = NavigatorController::new();
    let mut next_id = 0u64;
    let (view, mut widget) = mount(&controller, &mut next_id);
    let again = controller.clone();
    controller.push_for_result(leaf, move |_: &mut Seen, _result: PopResult| {
        again.push(leaf);
        again.pop();
    });
    rebuild(&view, &mut widget, &mut next_id);

    let mut ctx = BuildCtx::new(&mut next_id);
    view.teardown(&mut widget, &mut ctx);
    assert!(!controller.is_mounted());
    let mut state = Seen::default();
    let outcome = ctx.take_finals().run(&mut state);
    assert_eq!(outcome.ran, 1);
}
