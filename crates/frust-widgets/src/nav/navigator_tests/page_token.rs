//! Page tokens: `PushOptions::token` marking a page, `pop_page`/
//! `pop_page_with_result` removing exactly that page wherever it sits, and
//! `has_page` following the stack.

use super::super::*;
use super::support::*;
use crate::NavChange;
use crate::nav::transition::{PageTransition, Timing, TransitionSpec};
use crate::test_support::RecordingScene;
use frust_core::{Curve, FrameTime, RenderRoot, any};
use std::cell::Cell;
use std::time::Duration;

/// Every result callback delivery, tagged by the page that registered it.
type Log = Rc<RefCell<Vec<(&'static str, Option<i32>)>>>;

type Root = RenderRoot<(), NavigatorView<()>>;

/// A navigator whose root page is 100 tall and routed `/`, built once.
fn rig() -> (
    NavigatorController<()>,
    Root,
    impl FnMut(&mut ()) -> NavigatorView<()>,
) {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).root_route(route("/"))
    };
    let mut root = RenderRoot::new();
    root.rebuild(&mut app, &mut ());
    (controller, root, app)
}

/// Options for an opaque page routed `/name` whose result callback logs into
/// `log` under `name`.
fn options(name: &'static str, log: &Log) -> PushOptions<()> {
    let log = Rc::clone(log);
    PushOptions::opaque()
        .route(route(&format!("/{name}")))
        .on_result(move |_: &mut (), result: PopResult| {
            log.borrow_mut().push((name, result.take::<i32>()));
        })
}

/// Push a page `height` tall with [`options`], marked with `token` if given.
fn push(
    ctrl: &NavigatorController<()>,
    name: &'static str,
    height: f64,
    log: &Log,
    token: Option<&PageToken>,
) {
    let mut opts = options(name, log);
    if let Some(token) = token {
        opts = opts.token(token.clone());
    }
    ctrl.push_with_options(move || sized_page(100.0, height), opts);
}

fn frame(root: &mut Root, app: &mut impl FnMut(&mut ()) -> NavigatorView<()>) {
    root.rebuild(app, &mut ());
    root.layout(Size::new(100.0, 100.0));
}

/// The published route stack as paths, bottom to top.
fn routes(ctrl: &NavigatorController<()>) -> Vec<Option<Location>> {
    ctrl.route_stack().entries().to_vec()
}

fn at(paths: &[&str]) -> Vec<Option<Location>> {
    paths.iter().map(|path| Some(route(path))).collect()
}

/// Linear over 100ms; `M3SharedAxisX` slides the leaving page to
/// `-progress * 30` before its split, so it is still visible at 20ms.
fn slide() -> TransitionSpec {
    TransitionSpec::new(
        PageTransition::M3SharedAxisX,
        Timing::Duration(Duration::from_millis(100), Curve::Linear),
    )
}

// --- Behaviour 1: no page carries the token. ---

#[test]
fn pop_page_with_no_page_carrying_the_token_does_nothing() {
    let (ctrl, mut root, mut app) = rig();
    let log: Log = Rc::default();
    let a = PageToken::new();
    push(&ctrl, "a", 90.0, &log, Some(&a));
    frame(&mut root, &mut app);

    // Never pushed.
    ctrl.pop_page_with_result(&PageToken::new(), PopResult::of(1));
    frame(&mut root, &mut app);
    assert_eq!(ctrl.depth(), 2);
    assert!(log.borrow().is_empty(), "nothing was removed");

    // Already popped: the result is dropped, the callback fired only once.
    ctrl.pop();
    frame(&mut root, &mut app);
    ctrl.pop_page_with_result(&a, PopResult::of(2));
    frame(&mut root, &mut app);
    assert_eq!(ctrl.depth(), 1);
    assert_eq!(*log.borrow(), vec![("a", None)]);

    // Replaced: the replacement does not inherit the token.
    let b = PageToken::new();
    push(&ctrl, "b", 80.0, &log, Some(&b));
    frame(&mut root, &mut app);
    ctrl.replace(|| sized_page(100.0, 60.0));
    frame(&mut root, &mut app);
    assert!(!ctrl.has_page(&b), "a replaced page loses its token");
    ctrl.pop_page(&b);
    frame(&mut root, &mut app);
    assert_eq!(ctrl.depth(), 2, "the replacement stays");
}

#[test]
fn a_page_dropped_by_a_page_list_loses_its_token() {
    let (ctrl, mut root, mut app) = rig();
    let log: Log = Rc::default();
    let a = PageToken::new();
    push(&ctrl, "a", 90.0, &log, Some(&a));
    frame(&mut root, &mut app);
    ctrl.set_pages(vec![PageSpec {
        key: None,
        builder: Rc::new(|| any(sized_page(100.0, 50.0))),
        opaque: true,
        transition: None,
        route: Some(route("/x")),
    }]);
    frame(&mut root, &mut app);
    assert!(!ctrl.has_page(&a));
    assert_eq!(routes(&ctrl), at(&["/x"]));
}

// --- Behaviour 2: the token's page is on top. ---

/// What a top-page removal published on the frame it applied.
struct Published {
    results: Vec<(&'static str, Option<i32>)>,
    routes: Vec<Option<Location>>,
    transition: TransitionState,
    change: NavChange,
}

/// Run the same top-page removal through `pop_with_result` or through
/// `pop_page_with_result`.
fn top_removal(by_token: bool) -> Published {
    let (ctrl, mut root, mut app) = rig();
    let log: Log = Rc::default();
    let a = PageToken::new();
    ctrl.push_with_options(
        || sized_page(100.0, 90.0),
        options("a", &log).transition(slide()).token(a.clone()),
    );
    run_until_settled(&mut root, &mut app, &mut (), 0);
    if by_token {
        ctrl.pop_page_with_result(&a, PopResult::of(7));
    } else {
        ctrl.pop_with_result(PopResult::of(7));
    }
    full_frame(&mut root, &mut app, &mut (), ft(1000));
    let transition = ctrl.transition();
    let change = ctrl.route_stack().change();
    let routes = routes(&ctrl);
    run_until_settled(&mut root, &mut app, &mut (), 1016);
    assert!(!ctrl.has_page(&a));
    let results = log.borrow().clone();
    Published {
        results,
        routes,
        transition,
        change,
    }
}

#[test]
fn pop_page_of_the_top_page_is_a_pop() {
    let popped = top_removal(false);
    let removed = top_removal(true);
    assert_eq!(removed.results, vec![("a", Some(7))]);
    assert_eq!(removed.results, popped.results);
    assert_eq!(removed.routes, at(&["/"]));
    assert_eq!(removed.routes, popped.routes);
    let (t, p) = (removed.transition, popped.transition);
    assert!(t.active && t.is_pop, "the pop transition runs");
    assert_eq!(
        (t.is_pop, t.from_depth, t.to_depth),
        (p.is_pop, p.from_depth, p.to_depth)
    );
    assert_eq!(removed.change, NavChange::Pop);
    assert_eq!(removed.change, popped.change);
}

// --- Behaviour 3: the token's page is covered. ---

#[test]
fn pop_page_of_a_covered_page_removes_only_that_page() {
    let (ctrl, mut root, mut app) = rig();
    let log: Log = Rc::default();
    let seen: Rc<RefCell<Vec<(&'static str, PageVisibility)>>> = Rc::default();
    let a = PageToken::new();
    {
        let seen = Rc::clone(&seen);
        ctrl.push_with_options(
            || sized_page(100.0, 90.0),
            options("a", &log)
                .token(a.clone())
                .on_visibility(move |v| seen.borrow_mut().push(("a", v))),
        );
    }
    let observed = Rc::new(Cell::new(0u32));
    {
        let (seen, obs) = (Rc::clone(&seen), Rc::clone(&observed));
        ctrl.push_with_options(
            move || counter_page(&obs),
            options("b", &log).on_visibility(move |v| seen.borrow_mut().push(("b", v))),
        );
    }
    frame(&mut root, &mut app);
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    root.event(&mut (), &down(5.0, 5.0));
    frame(&mut root, &mut app);
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    assert_eq!(observed.get(), 1, "B's counter counted the tap");
    let generation = ctrl.route_generation();
    let seen_before = seen.borrow().len();

    assert!(ctrl.has_page(&a));
    ctrl.pop_page_with_result(&a, PopResult::of(5));
    frame(&mut root, &mut app);
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);

    assert_eq!(ctrl.depth(), 2);
    assert!(!ctrl.has_page(&a));
    assert_eq!(
        *log.borrow(),
        vec![("a", Some(5))],
        "fires once, with the result"
    );
    assert_eq!(routes(&ctrl), at(&["/", "/b"]));
    assert!(
        ctrl.route_generation() > generation,
        "the route stack republished"
    );
    assert!(
        !ctrl.transition().active,
        "a covered page leaves with no transition"
    );
    assert!(nav_widget(&root).transition.is_none());
    assert_eq!(observed.get(), 1, "B kept its widget state");
    assert_eq!(
        seen.borrow().len(),
        seen_before,
        "neither page is notified, as for a pop"
    );

    // Later frames deliver nothing more.
    frame(&mut root, &mut app);
    assert_eq!(log.borrow().len(), 1);
}

// --- Behaviour 4: the token's page is the root. ---

#[test]
fn pop_page_of_the_root_is_ignored() {
    let (ctrl, mut root, mut app) = rig();
    let log: Log = Rc::default();
    let r = PageToken::new();
    ctrl.replace_with_push_options(
        || sized_page(100.0, 100.0),
        PushOptions::opaque().route(route("/")).token(r.clone()),
    );
    frame(&mut root, &mut app);
    assert!(ctrl.has_page(&r), "a replacement can carry its own token");
    push(&ctrl, "a", 90.0, &log, None);
    frame(&mut root, &mut app);

    ctrl.pop_page(&r);
    frame(&mut root, &mut app);
    assert_eq!(ctrl.depth(), 2);
    assert!(ctrl.has_page(&r));

    // Alone on the stack it is the top, and pop() of the root is ignored too.
    ctrl.pop();
    frame(&mut root, &mut app);
    ctrl.pop_page(&r);
    frame(&mut root, &mut app);
    assert_eq!(ctrl.depth(), 1);
    assert!(ctrl.has_page(&r));
}

// --- Behaviour 5: the immediate-repeat rule of `pop_with_result`. ---

#[test]
fn the_repeat_rule_keeps_working_and_never_swallows_a_pop_page() {
    let (ctrl, mut root, mut app) = rig();
    let log: Log = Rc::default();
    let a = PageToken::new();
    push(&ctrl, "a", 90.0, &log, Some(&a));
    push(&ctrl, "b", 80.0, &log, None);
    push(&ctrl, "c", 70.0, &log, None);
    frame(&mut root, &mut app);

    ctrl.pop_with_result(PopResult::of(1));
    ctrl.pop_with_result(PopResult::of(2));
    ctrl.pop_page_with_result(&a, PopResult::of(3));
    frame(&mut root, &mut app);

    assert_eq!(*log.borrow(), vec![("c", Some(1)), ("a", Some(3))]);
    assert_eq!(routes(&ctrl), at(&["/", "/b"]));

    // A pop_page between two pop_with_result calls ends the repeat: both pop.
    let d = PageToken::new();
    push(&ctrl, "d", 60.0, &log, Some(&d));
    frame(&mut root, &mut app);
    ctrl.pop_with_result(PopResult::of(4));
    ctrl.pop_page(&PageToken::new());
    ctrl.pop_with_result(PopResult::of(5));
    frame(&mut root, &mut app);
    assert_eq!(log.borrow()[2..], [("d", Some(4)), ("b", Some(5))]);
    assert_eq!(routes(&ctrl), at(&["/"]));
}

// --- A covered page removed while a push transition of the top runs. ---

#[test]
fn removing_a_page_under_a_running_push_keeps_the_push_running() {
    let (ctrl, mut root, mut app) = rig();
    let log: Log = Rc::default();
    let a = PageToken::new();
    push(&ctrl, "a", 90.0, &log, Some(&a));
    push(&ctrl, "b", 80.0, &log, None);
    frame(&mut root, &mut app);
    ctrl.push_with_options(
        || sized_page(100.0, 70.0),
        options("c", &log).transition(slide()),
    );
    full_frame(&mut root, &mut app, &mut (), ft(0));
    let generation = ctrl.transition().generation;

    ctrl.pop_page(&a);
    let (fills, _) = full_frame(&mut root, &mut app, &mut (), ft(20));
    let state = ctrl.transition();
    assert!(state.active && !state.is_pop, "the push is still running");
    assert_eq!(state.generation, generation, "no transition was started");
    let b_x = fill_h(&fills, 80.0).0.x;
    assert!((b_x - (-6.0)).abs() < 1e-6, "B still leaves (was {b_x})");
    assert_eq!(*log.borrow(), vec![("a", None)]);

    run_until_settled(&mut root, &mut app, &mut (), 36);
    assert_eq!(routes(&ctrl), at(&["/", "/b", "/c"]));
}

#[test]
fn removing_the_page_a_push_is_covering_lets_it_finish_leaving() {
    let (ctrl, mut root, mut app) = rig();
    let log: Log = Rc::default();
    let b = PageToken::new();
    push(&ctrl, "a", 90.0, &log, None);
    push(&ctrl, "b", 80.0, &log, Some(&b));
    frame(&mut root, &mut app);
    ctrl.push_with_options(
        || sized_page(100.0, 70.0),
        options("c", &log).transition(slide()),
    );
    full_frame(&mut root, &mut app, &mut (), ft(0));
    let generation = ctrl.transition().generation;

    ctrl.pop_page(&b);
    let (fills, _) = full_frame(&mut root, &mut app, &mut (), ft(20));
    assert!(!ctrl.has_page(&b), "B is off the stack at once");
    assert_eq!(ctrl.depth(), 3);
    assert_eq!(routes(&ctrl), at(&["/", "/a", "/c"]));
    assert_eq!(ctrl.transition().generation, generation);
    let b_x = fill_h(&fills, 80.0).0.x;
    assert!(
        (b_x - (-6.0)).abs() < 1e-6,
        "B finishes leaving (was {b_x})"
    );
    assert!(
        fills.iter().all(|(_, size, _)| size.height != 90.0),
        "A does not stand in for B: {fills:?}"
    );
    assert_eq!(*log.borrow(), vec![("b", None)]);

    let fills = run_until_settled(&mut root, &mut app, &mut (), 36);
    assert!(nav_widget(&root).transition.is_none());
    assert_eq!(fills.len(), 1, "only C paints at rest");
    assert_eq!(fills[0].1.height, 70.0);
}

// --- Op ordering and the read seam. ---

#[test]
fn pop_page_then_pop_in_one_frame_removes_two_different_pages() {
    let (ctrl, mut root, mut app) = rig();
    let log: Log = Rc::default();
    let a = PageToken::new();
    push(&ctrl, "a", 90.0, &log, Some(&a));
    push(&ctrl, "b", 80.0, &log, None);
    push(&ctrl, "c", 70.0, &log, None);
    frame(&mut root, &mut app);

    ctrl.pop_page(&a);
    ctrl.pop();
    frame(&mut root, &mut app);
    assert_eq!(routes(&ctrl), at(&["/", "/b"]));
    assert_eq!(*log.borrow(), vec![("a", None), ("c", None)]);
}

#[test]
fn has_page_follows_applied_ops() {
    let (ctrl, mut root, mut app) = rig();
    let log: Log = Rc::default();
    let a = PageToken::new();
    assert!(!ctrl.has_page(&a), "never pushed");
    push(&ctrl, "a", 90.0, &log, Some(&a));
    assert!(!ctrl.has_page(&a), "a queued push is not on the stack yet");
    frame(&mut root, &mut app);
    assert!(ctrl.has_page(&a));
    assert!(ctrl.has_page(&a.clone()), "a clone names the same page");

    let other: NavigatorController<()> = NavigatorController::new();
    assert!(
        !other.has_page(&a),
        "only the navigator holding the page answers"
    );

    ctrl.pop_page(&a);
    assert!(ctrl.has_page(&a), "a queued removal has not applied yet");
    frame(&mut root, &mut app);
    assert!(!ctrl.has_page(&a));
}

#[test]
fn a_reused_token_is_refused_and_keeps_naming_its_first_page() {
    let (ctrl, mut root, mut app) = rig();
    let log: Log = Rc::default();
    let t = PageToken::new();
    push(&ctrl, "a", 90.0, &log, Some(&t));
    push(&ctrl, "b", 80.0, &log, Some(&t));
    frame(&mut root, &mut app);
    assert_eq!(ctrl.depth(), 3, "the second push still lands");

    ctrl.pop_page(&t);
    frame(&mut root, &mut app);
    assert_eq!(routes(&ctrl), at(&["/", "/b"]), "the first page went");
    assert!(!ctrl.has_page(&t));

    // Its page gone, the token still never marks another.
    push(&ctrl, "c", 70.0, &log, Some(&t));
    frame(&mut root, &mut app);
    assert!(!ctrl.has_page(&t));
    ctrl.pop_page(&t);
    frame(&mut root, &mut app);
    assert_eq!(routes(&ctrl), at(&["/", "/b", "/c"]));
}

// --- A page list set over a queued `pop_page`. ---

/// A keyed page spec routed `path`.
fn keyed(path: &str, builder: PageBuilder<()>) -> PageSpec<()> {
    PageSpec {
        key: Some(PageKey::Path(path.to_string())),
        builder,
        opaque: true,
        transition: None,
        route: Some(route(path)),
    }
}

/// The list `[/, /k]`, with `/k` a counter page reporting into `observed`.
fn root_and_k(observed: &Rc<Cell<u32>>) -> Vec<PageSpec<()>> {
    let observed = Rc::clone(observed);
    vec![
        keyed("/", Rc::new(|| any(sized_page(100.0, 100.0)))),
        keyed("/k", Rc::new(move || counter_page(&observed))),
    ]
}

/// A navigator settled on `[/, /k]`, its keyed page `/k` tapped once.
fn rig_with_tapped_k(
    observed: &Rc<Cell<u32>>,
) -> (
    NavigatorController<()>,
    Root,
    impl FnMut(&mut ()) -> NavigatorView<()>,
) {
    let (ctrl, mut root, mut app) = rig();
    ctrl.set_pages(root_and_k(observed));
    run_until_settled(&mut root, &mut app, &mut (), 0);
    root.event(&mut (), &down(5.0, 5.0));
    run_until_settled(&mut root, &mut app, &mut (), 1000);
    assert_eq!(observed.get(), 1, "K's counter counted the tap");
    (ctrl, root, app)
}

#[test]
fn a_pop_after_a_pop_page_of_a_kept_push_is_resolved_against_the_push_below() {
    let observed = Rc::new(Cell::new(0u32));
    let (ctrl, mut root, mut app) = rig_with_tapped_k(&observed);
    let log: Log = Rc::default();
    let b = PageToken::new();

    // A owes no callback, so the list drops it; B owes one, so it lands. The
    // pop_page takes B off, so the pop is A's and goes with it.
    ctrl.push(|| sized_page(100.0, 90.0));
    push(&ctrl, "b", 80.0, &log, Some(&b));
    ctrl.pop_page(&b);
    ctrl.pop();
    ctrl.set_pages(root_and_k(&observed));
    run_until_settled(&mut root, &mut app, &mut (), 2000);

    assert_eq!(routes(&ctrl), at(&["/", "/k"]));
    assert_eq!(observed.get(), 1, "K kept its widget state");
    assert_eq!(*log.borrow(), vec![("b", None)], "B's callback fires once");
    assert!(!ctrl.has_page(&b));
    assert!(!ctrl.has_queued());
}

#[test]
fn a_pop_page_of_a_dropped_push_goes_with_it_and_a_later_pop_finds_the_push_below() {
    let observed = Rc::new(Cell::new(0u32));
    let (ctrl, mut root, mut app) = rig_with_tapped_k(&observed);
    let log: Log = Rc::default();
    let a = PageToken::new();

    // B owes a callback and lands; A owes none, so the list drops it and the
    // pop_page naming it with it. The pop is then B's, and B takes its payload.
    push(&ctrl, "b", 80.0, &log, None);
    ctrl.push_with_options(
        || sized_page(100.0, 90.0),
        PushOptions::opaque().route(route("/a")).token(a.clone()),
    );
    ctrl.pop_page(&a);
    ctrl.pop_with_result(PopResult::of(3));
    ctrl.set_pages(root_and_k(&observed));
    run_until_settled(&mut root, &mut app, &mut (), 2000);

    assert_eq!(routes(&ctrl), at(&["/", "/k"]));
    assert_eq!(observed.get(), 1, "K kept its widget state");
    assert_eq!(
        *log.borrow(),
        vec![("b", Some(3))],
        "the pop reached B with its payload"
    );
    assert!(!ctrl.has_page(&a), "A never landed");
    assert!(!ctrl.has_queued());
}

#[test]
fn a_pop_page_of_a_spent_token_names_no_queued_push() {
    let observed = Rc::new(Cell::new(0u32));
    let (ctrl, mut root, mut app) = rig_with_tapped_k(&observed);
    let t = PageToken::new();

    // T marks a page that then leaves, so it is spent.
    ctrl.push_with_options(
        || sized_page(100.0, 90.0),
        PushOptions::opaque().route(route("/s")).token(t.clone()),
    );
    run_until_settled(&mut root, &mut app, &mut (), 2000);
    ctrl.pop_page(&t);
    run_until_settled(&mut root, &mut app, &mut (), 2000);
    assert_eq!(routes(&ctrl), at(&["/", "/k"]));

    // A lands without T, so the pop_page is kept and does nothing; the pop is
    // A's and is superseded with it, leaving K untouched.
    ctrl.push_with_options(
        || sized_page(100.0, 80.0),
        PushOptions::opaque().route(route("/a")).token(t.clone()),
    );
    ctrl.pop_page(&t);
    ctrl.pop();
    ctrl.set_pages(root_and_k(&observed));
    run_until_settled(&mut root, &mut app, &mut (), 2000);

    assert_eq!(routes(&ctrl), at(&["/", "/k"]));
    assert_eq!(observed.get(), 1, "K kept its widget state");
    assert!(!ctrl.has_page(&t));
    assert!(!ctrl.has_queued());
}

#[test]
fn a_duplicate_token_in_the_queue_resolves_as_applying_the_ops_would() {
    let observed = Rc::new(Cell::new(0u32));
    let (ctrl, mut root, mut app) = rig_with_tapped_k(&observed);
    let log: Log = Rc::default();
    let t = PageToken::new();

    // A takes T; B's copy is refused, so B carries none. Applied one by one,
    // the pop_page removes A and the pop removes B.
    ctrl.push_with_options(
        || sized_page(100.0, 90.0),
        PushOptions::opaque().route(route("/a")).token(t.clone()),
    );
    push(&ctrl, "b", 80.0, &log, Some(&t));
    ctrl.pop_page(&t);
    ctrl.pop();
    ctrl.set_pages(root_and_k(&observed));
    run_until_settled(&mut root, &mut app, &mut (), 2000);

    assert_eq!(routes(&ctrl), at(&["/", "/k"]));
    assert_eq!(observed.get(), 1, "K kept its widget state");
    assert_eq!(*log.borrow(), vec![("b", None)], "B's callback fires once");
    assert!(!ctrl.has_page(&t));
    assert!(!ctrl.has_queued());
}

#[test]
fn a_push_carrying_a_token_held_on_the_stack_is_not_what_a_pop_page_names() {
    let observed = Rc::new(Cell::new(0u32));
    let (ctrl, mut root, mut app) = rig_with_tapped_k(&observed);
    let log: Log = Rc::default();
    let t = PageToken::new();

    // X holds T on the stack. The queued push carries T too, so it is refused;
    // the pop_page is kept and removes X, and the pop is the push's.
    push(&ctrl, "x", 90.0, &log, Some(&t));
    run_until_settled(&mut root, &mut app, &mut (), 2000);
    assert_eq!(routes(&ctrl), at(&["/", "/k", "/x"]));
    assert!(ctrl.has_page(&t));

    ctrl.push_with_options(
        || sized_page(100.0, 80.0),
        PushOptions::opaque().route(route("/a")).token(t.clone()),
    );
    ctrl.pop_page(&t);
    ctrl.pop();
    ctrl.set_pages(root_and_k(&observed));
    run_until_settled(&mut root, &mut app, &mut (), 2000);

    assert_eq!(routes(&ctrl), at(&["/", "/k"]));
    assert_eq!(observed.get(), 1, "K kept its widget state");
    assert_eq!(*log.borrow(), vec![("x", None)], "X was removed once");
    assert!(!ctrl.has_page(&t));
    assert!(!ctrl.has_queued());
}

// --- The page an edge swipe is dragging, and a controller swap. ---

#[test]
fn pop_page_of_the_dragged_page_completes_the_swipe() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| {
            navigator(&ctrl, || sized_page(100.0, 100.0))
                .root_route(route("/"))
                .pop_swipe(true)
        }
    };
    let mut root: Root = RenderRoot::new();
    let log: Log = Rc::default();
    let a = PageToken::new();
    push(&controller, "a", 60.0, &log, Some(&a));
    let mut sink = RecordingScene::default();
    frame(&mut root, &mut app);
    root.paint(&mut sink, FrameTime::ZERO);
    root.event(&mut (), &down(5.0, 50.0));
    root.paint(&mut sink, ft(100));
    root.event(&mut (), &move_to(40.0, 50.0));
    root.paint(&mut sink, ft(200));
    assert!(nav_widget(&root).edge.active, "the swipe is mid-drag");
    assert!(
        controller.has_page(&a),
        "an uncommitted swipe keeps its page"
    );

    controller.pop_page_with_result(&a, PopResult::of(9));
    frame(&mut root, &mut app);
    assert_eq!(*log.borrow(), vec![("a", Some(9))]);
    assert!(!controller.has_page(&a));
    assert_eq!(controller.depth(), 1);
    assert_eq!(routes(&controller), at(&["/"]));
    let widget = nav_widget(&root);
    assert!(widget.transition.is_none() && !widget.edge.active);
}

#[test]
fn has_page_follows_a_controller_swap() {
    let first: NavigatorController<()> = NavigatorController::new();
    let second: NavigatorController<()> = NavigatorController::new();
    let a = PageToken::new();
    let view_first = navigator(&first, || sized_page(10.0, 10.0));
    let mut next_id = 0u64;
    let mut ctx = BuildCtx::new(&mut next_id);
    let mut widget = view_first.build(&mut ctx);
    first.push_with_options(
        || sized_page(20.0, 20.0),
        PushOptions::opaque().token(a.clone()),
    );
    view_first.rebuild(&view_first, &mut widget, &mut ctx);
    assert!(first.has_page(&a));

    let view_second = navigator(&second, || sized_page(10.0, 10.0));
    view_second.rebuild(&view_first, &mut widget, &mut ctx);
    assert!(
        second.has_page(&a),
        "the page now publishes to the new controller"
    );
    assert!(!first.has_page(&a));
    view_second.teardown(&mut widget, &mut ctx);
    assert!(!second.has_page(&a), "a torn-down navigator holds no page");
}
