//! `Router::replace_with`: replace the top page by location with `PushOptions`, carrying the
//! outgoing page's result callback over unless the options bring their own.
#![cfg(feature = "test-support")]

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use frust::testing::Tester;
use frust::{
    AnyView, BackPolicy, NavigatorController, PopResult, PushOptions, Route, RouteParams, Router,
    View, any, column, navigator, push_back_press, shell_route, text,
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
