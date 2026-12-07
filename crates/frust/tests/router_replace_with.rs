//! `Router::replace_with`: replace the top page by location with `PushOptions`, carrying the
//! outgoing page's result callback over unless the options bring their own.
#![cfg(feature = "test-support")]

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use frust::testing::Tester;
use frust::{
    AnyView, BackPolicy, NavigatorController, PageTransition, PopResult, PushOptions, Route,
    RouteParams, Router, TransitionSpec, View, any, column, navigator, push_back_press,
    shell_route, text,
};
use kurbo::Size;

const FRAME: Duration = Duration::from_millis(16);
const SIZE: Size = Size::new(300.0, 200.0);

struct App {
    nav: NavigatorController<App>,
    inner: NavigatorController<App>,
    router: Router<App>,
    can_pop: Rc<Cell<bool>>,
    dismiss: Rc<Cell<u64>>,
    /// One entry per fired callback: `<tag>:<payload>`.
    log: Vec<String>,
}

fn leaf(label: &'static str) -> impl Fn(&RouteParams) -> AnyView<App> + 'static {
    move |_| any(text(label))
}

impl App {
    fn new() -> Self {
        let nav = NavigatorController::new();
        let inner = NavigatorController::new();
        let shell_page = {
            let inner = inner.clone();
            move |_: &RouteParams| {
                let inner = inner.clone();
                any(column().child(navigator(&inner, || text("inner-root"))))
            }
        };
        let router = Router::with_controller(
            &nav,
            vec![
                Route::new("/", leaf("home")),
                Route::new("/a", leaf("page-a")),
                Route::new("/b", leaf("page-b")),
                shell_route(
                    &inner,
                    shell_page,
                    vec![
                        Route::new("/sessions", leaf("sessions")),
                        Route::new("/terminal", leaf("terminal")),
                    ],
                ),
            ],
        );
        Self {
            nav,
            inner,
            router,
            can_pop: Rc::new(Cell::new(true)),
            dismiss: Rc::new(Cell::new(0)),
            log: Vec::new(),
        }
    }

    fn paths(controller: &NavigatorController<App>) -> Vec<String> {
        controller
            .route_stack()
            .entries()
            .iter()
            .map(|entry| entry.as_ref().map_or("-".into(), |l| l.path.clone()))
            .collect()
    }
}

/// A callback logging `<tag>:<u32 payload or none>`.
fn logging(tag: &'static str) -> impl Fn(&mut App, PopResult) + 'static {
    move |state, result| {
        let payload = result
            .take::<u32>()
            .map_or("none".to_string(), |v| v.to_string());
        state.log.push(format!("{tag}:{payload}"));
    }
}

fn tester() -> Tester<App, impl View<App>> {
    let mut tester = Tester::new(
        App::new(),
        |s: &mut App| navigator(&s.nav, || text("root")),
        SIZE,
    );
    tester.pump(FRAME);
    tester.state().router.go("/");
    tester.pump(FRAME);
    tester.pump_and_settle();
    tester
}

fn settle<V: View<App>>(tester: &mut Tester<App, V>) {
    tester.pump(FRAME);
    tester.pump_and_settle();
}

fn back<V: View<App>>(tester: &mut Tester<App, V>) {
    push_back_press();
    settle(tester);
}

fn pop_with<V: View<App>>(tester: &mut Tester<App, V>, value: u32) {
    tester.state().nav.pop_with_result(PopResult::of(value));
    settle(tester);
}

#[test]
fn a_replacement_takes_the_back_policy_and_dismiss_signal() {
    let mut t = tester();
    t.state().router.push("/a");
    settle(&mut t);
    let options = PushOptions::opaque()
        .back(BackPolicy::DismissAnimated)
        .dismiss_signal(Rc::clone(&t.state().dismiss));
    t.state().router.replace_with("/b", options);
    settle(&mut t);
    assert_eq!(App::paths(&t.state().nav), vec!["/", "/b"]);

    back(&mut t);
    assert_eq!(t.state().nav.depth(), 2, "Back did not pop");
    assert_eq!(t.state().dismiss.get(), 1, "Back bumped the signal once");
}

#[test]
fn depth_is_unchanged_and_back_returns_to_the_page_below() {
    let mut t = tester();
    t.state().router.push("/a");
    settle(&mut t);
    assert_eq!(t.state().nav.depth(), 2);
    t.state().router.replace_with("/b", PushOptions::opaque());
    settle(&mut t);
    assert_eq!(t.state().nav.depth(), 2, "a replace keeps the depth");
    assert_eq!(App::paths(&t.state().nav), vec!["/", "/b"]);

    back(&mut t);
    assert_eq!(t.state().nav.depth(), 1);
    assert_eq!(App::paths(&t.state().nav), vec!["/"]);
}

#[test]
fn the_outgoing_callback_moves_to_the_replacement() {
    let mut t = tester();
    t.state()
        .router
        .push_with("/a", PushOptions::opaque().on_result(logging("a")));
    settle(&mut t);
    t.state().router.replace_with("/b", PushOptions::opaque());
    settle(&mut t);
    assert!(t.state().log.is_empty(), "nothing fires at the replace");

    pop_with(&mut t, 7);
    assert_eq!(
        t.state().log,
        vec!["a:7"],
        "fired once, with the pop result"
    );
    assert_eq!(t.state().nav.depth(), 1);
    settle(&mut t);
    assert_eq!(t.state().log.len(), 1, "and never again");
}

#[test]
fn a_replacement_with_its_own_callback_overrides_the_carried_one() {
    let mut t = tester();
    t.state()
        .router
        .push_with("/a", PushOptions::opaque().on_result(logging("a")));
    settle(&mut t);
    t.state()
        .router
        .replace_with("/b", PushOptions::opaque().on_result(logging("b")));
    settle(&mut t);
    assert!(t.state().log.is_empty());

    pop_with(&mut t, 3);
    assert_eq!(t.state().log, vec!["b:3"], "only the replacement's fires");
}

#[test]
fn nothing_fires_at_the_replace_itself() {
    let mut t = tester();
    t.state()
        .router
        .push_with("/a", PushOptions::opaque().on_result(logging("a")));
    settle(&mut t);
    t.state()
        .router
        .replace_with("/b", PushOptions::opaque().on_result(logging("b")));
    settle(&mut t);
    settle(&mut t);
    assert!(
        t.state().log.is_empty(),
        "the dropped callback never ran, the new one waits for its pop"
    );
}

#[test]
fn a_plain_replace_still_drops_the_callback() {
    let mut t = tester();
    t.state()
        .router
        .push_with("/a", PushOptions::opaque().on_result(logging("a")));
    settle(&mut t);
    t.state().router.replace("/b");
    settle(&mut t);
    pop_with(&mut t, 9);
    assert_eq!(t.state().nav.depth(), 1);
    assert!(t.state().log.is_empty(), "replace drops the callback");
}

/// An inner page at depth 1 that is given a non-Pop back policy keeps Back by
/// design: it owns the press, and the press does not fall through to the shell.
#[test]
fn replace_with_on_a_shell_route_resolves_the_navigator_replace_does() {
    let mut t = tester();
    t.state().router.push("/sessions");
    settle(&mut t);
    assert_eq!(App::paths(&t.state().nav), vec!["/", "/sessions"]);
    assert_eq!(App::paths(&t.state().inner), vec!["/sessions"]);

    let options = PushOptions::opaque()
        .back(BackPolicy::DismissAnimated)
        .dismiss_signal(Rc::clone(&t.state().dismiss));
    t.state().router.replace_with("/terminal", options);
    settle(&mut t);
    assert_eq!(
        App::paths(&t.state().inner),
        vec!["/terminal"],
        "the shell's inner top was replaced"
    );
    assert_eq!(t.state().inner.depth(), 1);
    assert_eq!(
        App::paths(&t.state().nav),
        vec!["/", "/sessions"],
        "the outer stack is untouched"
    );

    back(&mut t);
    assert_eq!(t.state().dismiss.get(), 1, "the inner page took the press");
    assert_eq!(t.state().nav.depth(), 2);
}

#[test]
fn a_false_can_pop_cell_keeps_back_on_the_replacement() {
    let mut t = tester();
    t.state().router.push("/a");
    settle(&mut t);
    t.state().can_pop.set(false);
    let options = PushOptions::opaque()
        .can_pop(Rc::clone(&t.state().can_pop))
        .dismiss_signal(Rc::clone(&t.state().dismiss));
    t.state().router.replace_with("/b", options);
    settle(&mut t);
    assert_eq!(t.state().nav.depth(), 2);

    back(&mut t);
    assert_eq!(t.state().nav.depth(), 2, "Back did not pop");
    assert_eq!(t.state().dismiss.get(), 1, "one press, one bump");

    t.state().can_pop.set(true);
    back(&mut t);
    assert_eq!(t.state().nav.depth(), 1, "a true cell pops again");
}

fn pop_inner<V: View<App>>(tester: &mut Tester<App, V>, value: u32) {
    tester.state().inner.pop_with_result(PopResult::of(value));
    settle(tester);
}

#[test]
fn an_unplaced_shell_carries_the_callback_to_the_shell_page() {
    let mut t = tester();
    t.state()
        .router
        .push_with("/a", PushOptions::opaque().on_result(logging("a")));
    settle(&mut t);
    t.state()
        .router
        .replace_with("/sessions", PushOptions::opaque());
    settle(&mut t);
    assert_eq!(t.state().nav.depth(), 2, "the outer depth is unchanged");
    assert_eq!(t.state().inner.depth(), 2, "inner root plus the leaf");
    assert!(t.state().log.is_empty(), "nothing fires at the replace");

    pop_inner(&mut t, 1);
    assert_eq!(t.state().inner.depth(), 1);
    assert!(t.state().log.is_empty(), "the leaf's pop does not fire it");

    pop_with(&mut t, 5);
    assert_eq!(t.state().nav.depth(), 1);
    assert_eq!(t.state().log, vec!["a:5"], "once, at the shell's pop");
    settle(&mut t);
    assert_eq!(t.state().log.len(), 1);
}

#[test]
fn an_unplaced_shell_gives_own_options_to_the_leaf_and_still_carries() {
    let mut t = tester();
    t.state()
        .router
        .push_with("/a", PushOptions::opaque().on_result(logging("a")));
    settle(&mut t);
    t.state().router.replace_with(
        "/sessions",
        PushOptions::opaque().on_result(logging("leaf")),
    );
    settle(&mut t);
    assert!(t.state().log.is_empty());

    pop_inner(&mut t, 1);
    assert_eq!(t.state().log, vec!["leaf:1"], "the leaf's fires at its pop");

    pop_with(&mut t, 2);
    assert_eq!(
        t.state().log,
        vec!["leaf:1", "a:2"],
        "the carried one fires at the shell's pop"
    );
}

#[test]
fn the_error_page_takes_the_outgoing_callback() {
    let mut t = tester();
    t.state()
        .router
        .push_with("/a", PushOptions::opaque().on_result(logging("a")));
    settle(&mut t);
    t.state()
        .router
        .replace_with("/no/such/place", PushOptions::opaque());
    settle(&mut t);
    assert_eq!(t.state().nav.depth(), 2);
    assert!(t.state().log.is_empty(), "nothing fires at the replace");

    pop_with(&mut t, 4);
    assert_eq!(t.state().log, vec!["a:4"], "fired when the error page pops");
}

#[test]
fn a_depth_one_replacement_keeps_its_back_policy() {
    let mut t = tester();
    assert_eq!(t.state().nav.depth(), 1);
    let options = PushOptions::opaque()
        .back(BackPolicy::DismissAnimated)
        .dismiss_signal(Rc::clone(&t.state().dismiss));
    t.state().router.replace_with("/b", options);
    settle(&mut t);
    assert_eq!(App::paths(&t.state().nav), vec!["/b"]);

    back(&mut t);
    assert_eq!(t.state().dismiss.get(), 1, "the depth-1 page owns Back");
    assert_eq!(t.state().nav.depth(), 1, "and Back did not pop it");
    assert_eq!(App::paths(&t.state().nav), vec!["/b"]);
}

#[test]
fn a_pop_queued_with_the_replace_fires_the_carried_callback_once() {
    let mut t = tester();
    t.state()
        .router
        .push_with("/a", PushOptions::opaque().on_result(logging("a")));
    settle(&mut t);
    t.state().router.replace_with("/b", PushOptions::opaque());
    t.state().nav.pop_with_result(PopResult::of(8u32));
    settle(&mut t);
    assert_eq!(t.state().nav.depth(), 1);
    assert_eq!(t.state().log, vec!["a:8"], "once, with that pop");
}

#[test]
fn an_animated_replace_with_a_can_pop_cell_still_carries() {
    let mut t = tester();
    t.state()
        .router
        .push_with("/a", PushOptions::opaque().on_result(logging("a")));
    settle(&mut t);
    let options = PushOptions::opaque()
        .transition(TransitionSpec::duration(PageTransition::SlideUp))
        .can_pop(Rc::clone(&t.state().can_pop));
    t.state().router.replace_with("/b", options);
    settle(&mut t);
    assert!(t.state().log.is_empty());
    assert_eq!(t.state().nav.depth(), 2);

    pop_with(&mut t, 6);
    assert_eq!(t.state().log, vec!["a:6"]);
    assert_eq!(t.state().nav.depth(), 1);
}
