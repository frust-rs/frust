//! Back-request routing, per-page dismiss policy, `back_interest`/reach
//! composition through nested navigators, and the root overlay host's
//! (`overlay_host`) input-reach behavior.

use super::super::*;
use super::support::*;
use crate::nav::transition::{PageTransition, Timing, TransitionSpec};
use crate::test_support::RecordingScene;
use frust_core::Curve;
use frust_core::{FrameTime, RenderRoot, any};
use std::cell::Cell;
use std::time::Duration;

// ---------------------------------------------------------------------
// Back-request routing + per-page dismiss policy.
// ---------------------------------------------------------------------

// --- Pure: a navigator's OWN stack wants a press iff depth>1 OR the top
//     policy is not `Pop`. Tested directly so the depth-1-with-overlay case
//     (which `can_pop` cannot express) is covered without needing a depth-1
//     overlay through the push API. The R23 reach gate is deliberately NOT a
//     parameter here — it is ANDed on at read time by
//     `NavigatorController::back_interest`, which the next test pins. ---
#[test]
fn compute_back_interest_covers_depth_and_policy() {
    // Root only: not poppable, plain Pop policy -> no interest (a root back
    // must bubble to the platform).
    assert!(!compute_back_interest(1, BackPolicy::Pop));
    // Depth 2 (plain pages): poppable -> interest.
    assert!(compute_back_interest(2, BackPolicy::Pop));
    // Root + a Veto overlay: not poppable, but the overlay claims back.
    assert!(compute_back_interest(1, BackPolicy::Veto));
    // Root + a dismissable overlay: same — it wants the press to animate out.
    assert!(compute_back_interest(1, BackPolicy::DismissAnimated));
}

// --- R23: an unreachable host page vetoes that answer, at READ time. A
//     navigator whose hosting page input cannot reach must not claim the
//     press, whatever its own stack looks like — and it must stop claiming
//     it the instant the page goes unreachable, without waiting for a
//     rebuild that (under `cull_covered_builds`) may never come. This is the
//     controller-seam proof; the widget-level ones live further down. ---
#[test]
fn back_interest_is_vetoed_at_read_time_by_an_unreachable_host_page() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(10.0, 10.0))
    };
    let mut state = ();

    // A real, poppable stack at the top level: nothing gates it.
    root.rebuild(&mut app, &mut state);
    controller.push(|| sized_page(20.0, 20.0));
    root.rebuild(&mut app, &mut state);
    assert!(controller.back_interest(), "top level -> back interest");

    // Bind a hosting page input cannot reach. No rebuild in between: the
    // gate is read live, so the veto lands immediately.
    let reach = Rc::new(Cell::new(false));
    controller.bind_host_reach(Some(Rc::clone(&reach)));
    assert!(
        !controller.back_interest(),
        "an unreachable host page vetoes the press"
    );
    assert!(
        controller.back_interest.get(),
        "...while the PUBLISHED cell still reports the stack's own answer — \
         the reach gate is ANDed on at read time, never baked into the cell"
    );

    // Un-vetoes just as live, again with no rebuild — the frozen-page case.
    reach.set(true);
    assert!(controller.back_interest(), "revealed -> interest returns");

    // The gate is an AND over whatever the stack published, so it covers the
    // policy half too, including the depth-1 overlay shape the push API
    // cannot build (hence driving the published cell straight from the pure
    // helper above).
    controller
        .back_interest
        .set(compute_back_interest(1, BackPolicy::Veto));
    assert!(
        controller.back_interest(),
        "a reachable Veto overlay claims"
    );
    reach.set(false);
    assert!(
        !controller.back_interest(),
        "a Veto overlay on an unreachable page claims nothing either"
    );

    // And an unbound host (a top-level navigator) is unconditionally
    // reachable — a single-navigator app is untouched by the gate.
    controller.bind_host_reach(None);
    assert!(controller.back_interest(), "no hosting page -> no gate");
}

// --- The controller publishes back_interest
//     through a real rebuild for the reachable cases. ---
#[test]
fn back_interest_publishes_through_the_controller() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(10.0, 10.0))
    };
    let mut state = ();

    // Root only: false.
    root.rebuild(&mut app, &mut state);
    assert!(!controller.back_interest(), "root only -> no back interest");

    // Depth 2 (a plain page): true (poppable).
    controller.push(|| sized_page(20.0, 20.0));
    root.rebuild(&mut app, &mut state);
    assert!(controller.back_interest(), "depth 2 -> back interest");

    // Root + a Veto overlay (pop back to root, then push a Veto page): still
    // depth 2 here, so this exercises the reachable overlay case.
    controller.pop();
    root.rebuild(&mut app, &mut state);
    controller.push_with_options(
        || sized_page(30.0, 30.0),
        PushOptions::transparent().back(BackPolicy::Veto),
    );
    root.rebuild(&mut app, &mut state);
    assert!(
        controller.back_interest(),
        "a Veto overlay claims back interest"
    );
}

// --- Liveness: only a MOUNTED navigator claims a press. `back_interest()`
//     ANDs `is_mounted()` on at read time, so a navigator whose view never
//     built, or was torn down, claims nothing — immediately, with no rebuild
//     or re-wire in between (teardown writes `mounted` but never republishes
//     the cell, which keeps its last answer). ---

#[test]
fn a_never_built_controller_claims_no_back_press() {
    let controller: NavigatorController<()> = NavigatorController::new();
    assert!(!controller.is_mounted());
    assert!(!controller.back_interest(), "a fresh handle claims nothing");

    // Even a published "claim" (driven straight into the cell, the shape no
    // live navigator would leave behind before its first build) is vetoed
    // while no view renders this controller.
    controller
        .back_interest
        .set(compute_back_interest(2, BackPolicy::Pop));
    assert!(
        !controller.back_interest(),
        "no mounted view: nothing could apply the pop, so nothing claims"
    );
}

#[test]
fn a_torn_down_depth_2_navigator_claims_nothing_immediately() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let view = navigator(&controller, || sized_page(10.0, 10.0));
    let mut next_id = 0u64;
    let mut ctx = frust_core::BuildCtx::new(&mut next_id);
    let mut widget = view.build(&mut ctx);

    controller.push(|| sized_page(20.0, 20.0));
    let next = navigator(&controller, || sized_page(10.0, 10.0));
    next.rebuild(&view, &mut widget, &mut ctx);
    assert_eq!(controller.depth(), 2);
    assert!(controller.back_interest(), "mounted at depth 2: it claims");

    next.teardown(&mut widget, &mut ctx);
    assert!(!controller.is_mounted());
    assert!(
        !controller.back_interest(),
        "torn down: it claims nothing on the very next read"
    );
    assert!(
        controller.back_interest.get(),
        "...while the published cell still holds the stack's last answer — \
         the liveness gate is ANDed on at read time, never baked in"
    );
}

/// The nested shape: a navigator at depth 2 on a page its host navigator pops
/// INSTANTLY (no transition, so the hosting page is torn down in the same
/// rebuild rather than stashed). The press after that rebuild must not go to
/// the dead nested navigator.
#[test]
fn a_nested_depth_2_navigator_whose_page_is_popped_claims_nothing() {
    let outer: NavigatorController<()> = NavigatorController::new();
    let nested: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let outer = outer.clone();
        move |_: &mut ()| navigator(&outer, || sized_page(10.0, 10.0))
    };
    let mut state = ();
    root.rebuild(&mut app, &mut state);

    {
        let nested = nested.clone();
        outer.push(move || {
            let nested = nested.clone();
            any(navigator(&nested, || sized_page(20.0, 20.0)))
        });
    }
    root.rebuild(&mut app, &mut state);
    nested.push(|| sized_page(30.0, 30.0));
    root.rebuild(&mut app, &mut state);
    assert_eq!(nested.depth(), 2);
    assert!(
        nested.back_interest(),
        "on the current page: it claims back"
    );

    outer.pop();
    root.rebuild(&mut app, &mut state);
    assert_eq!(outer.depth(), 1, "the hosting page is gone");
    assert!(!nested.is_mounted(), "its navigator was torn down with it");
    assert!(
        !nested.back_interest(),
        "a torn-down nested navigator claims nothing, before any re-wire"
    );
}

// --- R23 back reach: a nested navigator's back interest is gated on its
//     HOSTING page being input-routed. These are the widget-level proofs;
//     `frust::back_glue`'s tests prove the arbitration consequence (which
//     navigator a real press reaches). ---

/// An outer navigator whose ROOT page hosts a nested navigator, with the
/// outer navigator's covered-build cull set to `cull` — the shape R23 back
/// reach is about (a section stack with a detail page pushed over it).
struct NestedHarness {
    outer: NavigatorController<()>,
    nested: NavigatorController<()>,
    root: RenderRoot<(), NavigatorView<()>>,
    app: AppLogic,
}

impl NestedHarness {
    fn new(cull: bool) -> Self {
        let outer: NavigatorController<()> = NavigatorController::new();
        let nested: NavigatorController<()> = NavigatorController::new();
        let app: AppLogic = {
            let outer = outer.clone();
            let nested = nested.clone();
            Box::new(move |_: &mut ()| {
                let nested = nested.clone();
                navigator(&outer, move || {
                    navigator(&nested, || sized_page(10.0, 10.0))
                })
                .cull_covered_builds(cull)
            })
        };
        Self {
            outer,
            nested,
            root: RenderRoot::new(),
            app,
        }
    }

    fn rebuild(&mut self) {
        self.root.rebuild(&mut self.app, &mut ());
    }
}

#[test]
fn a_nested_navigator_loses_back_interest_when_its_page_is_covered() {
    for cull in [false, true] {
        let mut h = NestedHarness::new(cull);
        let (outer, nested) = (h.outer.clone(), h.nested.clone());
        h.rebuild();

        // Both at their own roots: nobody claims a press.
        assert!(!outer.back_interest(), "outer at its root (cull={cull})");
        assert!(!nested.back_interest(), "nested at its root (cull={cull})");

        // The nested stack becomes poppable while its page is still the
        // outer navigator's top: it claims the press.
        nested.push(|| sized_page(20.0, 20.0));
        h.rebuild();
        assert!(
            nested.back_interest(),
            "a nested navigator on the CURRENT page claims back (cull={cull})"
        );

        // The outer navigator pushes a page OVER the one hosting it. Input
        // can no longer reach the nested navigator, so neither can back.
        outer.push(|| sized_page(30.0, 30.0));
        h.rebuild();
        assert_eq!((outer.depth(), nested.depth()), (2, 2));
        assert!(
            !nested.back_interest(),
            "a nested navigator on a COVERED page claims nothing (cull={cull})"
        );
        assert!(
            outer.back_interest(),
            "the outer navigator claims it instead (cull={cull})"
        );

        // A frozen page must not go stale: with `cull_covered_builds(true)`
        // the nested navigator stops rebuilding entirely here.
        for _ in 0..3 {
            h.rebuild();
        }
        assert!(
            !nested.back_interest(),
            "and keeps claiming nothing while covered (cull={cull})"
        );

        // Revealed again: interest comes straight back, same pass.
        outer.pop();
        h.rebuild();
        assert!(
            nested.back_interest(),
            "revealed: the nested navigator claims back again (cull={cull})"
        );
    }
}

/// The same gate under a *transparent* overlay: the hosting page is still
/// `PageVisibility::Visible` (painted!) but routed no input, so the nested
/// navigator must not claim back either — reach follows input routing
/// exactly, not painting (R23).
#[test]
fn a_nested_navigator_under_a_transparent_overlay_reports_no_back_interest() {
    let mut h = NestedHarness::new(false);
    let (outer, nested) = (h.outer.clone(), h.nested.clone());
    h.rebuild();
    nested.push(|| sized_page(20.0, 20.0));
    h.rebuild();
    assert!(nested.back_interest());

    outer.push_transparent(|| sized_page(30.0, 30.0));
    h.rebuild();
    assert!(
        !nested.back_interest(),
        "painted but not routed input: no back interest either"
    );
}

/// A page *stashed* by an animated pop is out of `pages` entirely, so
/// `publish_reach` can never see it again — it is marked unreachable at the
/// stash instead. Otherwise a nested navigator on the leaving page would
/// keep claiming presses for the whole flight, during which the navigator
/// suppresses input outright.
#[test]
fn a_nested_navigator_on_a_page_leaving_in_a_pop_transition_claims_nothing() {
    let outer: NavigatorController<()> = NavigatorController::new();
    let nested: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let outer = outer.clone();
        // An animated default: the pop below stashes the leaving page
        // instead of tearing it down immediately.
        move |_: &mut ()| {
            navigator(&outer, || sized_page(10.0, 10.0))
                .transition(TransitionSpec::duration(PageTransition::IosPush))
        }
    };
    let mut state = ();
    root.rebuild(&mut app, &mut state);

    // Push the page hosting the nested navigator, then make its stack
    // poppable so it would otherwise claim the press.
    {
        let nested = nested.clone();
        outer.push(move || {
            let nested = nested.clone();
            any(navigator(&nested, || sized_page(20.0, 20.0)))
        });
    }
    root.rebuild(&mut app, &mut state);
    nested.push(|| sized_page(30.0, 30.0));
    root.rebuild(&mut app, &mut state);
    assert!(nested.back_interest(), "current page: it claims back");

    // An ANIMATED pop stashes the hosting page out of the stack.
    outer.pop();
    root.rebuild(&mut app, &mut state);
    assert!(
        !nested.back_interest(),
        "a navigator on the leaving page claims nothing mid-flight"
    );
}

/// Reach composes down an arbitrarily deep chain: with THREE navigators
/// nested one page inside another, covering the outermost page silences
/// both descendants — each level folds its own reachability into what it
/// publishes to its pages, so nobody walks the tree.
#[test]
fn back_reach_composes_through_three_nesting_levels() {
    let outer: NavigatorController<()> = NavigatorController::new();
    let middle: NavigatorController<()> = NavigatorController::new();
    let inner: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let outer = outer.clone();
        let middle = middle.clone();
        let inner = inner.clone();
        move |_: &mut ()| {
            let middle = middle.clone();
            let inner = inner.clone();
            navigator(&outer, move || {
                let inner = inner.clone();
                any(navigator(&middle, move || {
                    navigator(&inner, || sized_page(10.0, 10.0))
                }))
            })
        }
    };
    let mut state = ();
    root.rebuild(&mut app, &mut state);

    inner.push(|| sized_page(20.0, 20.0));
    root.rebuild(&mut app, &mut state);
    assert!(inner.back_interest(), "the innermost navigator claims back");

    // Cover the OUTERMOST navigator's page: two levels below it go quiet.
    outer.push(|| sized_page(30.0, 30.0));
    root.rebuild(&mut app, &mut state);
    assert!(
        !inner.back_interest(),
        "an ancestor two levels up covering its page silences the innermost"
    );
    assert!(!middle.back_interest());
    assert!(outer.back_interest(), "the outermost claims it");
}

// --- request_back on a plain (Pop-policy) stack pops one page,
//     and the pop transition is preserved (routes through the same animated
//     pop path as `pop()`). ---
#[test]
fn request_back_pops_plain_page_preserving_transition() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0))
    };
    let mut state = ();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));

    // Push B with an animated iOS transition, then settle the push.
    controller.push_with(
        || sized_page(100.0, 60.0),
        TransitionSpec::new(
            PageTransition::IosPush,
            Timing::Duration(Duration::from_millis(100), Curve::Linear),
        ),
    );
    for t in [0u64, 50, 150, 300] {
        full_frame(&mut root, &mut app, &mut state, ft(t));
    }
    assert_eq!(controller.depth(), 2, "B pushed");

    // A back request routes through the popped page's own transition: both
    // pages paint during the animated pop (transition preserved).
    controller.request_back();
    let (f0, _) = full_frame(&mut root, &mut app, &mut state, ft(1000));
    assert!(
        f0.iter().any(|(_, s, _)| (s.height - 100.0).abs() < 1e-9),
        "A paints during the pop"
    );
    assert!(
        f0.iter().any(|(_, s, _)| (s.height - 60.0).abs() < 1e-9),
        "B (leaving) still paints during the pop"
    );

    // Drive to completion: only A remains (depth back to 1).
    for t in [1050u64, 1150, 1300] {
        full_frame(&mut root, &mut app, &mut state, ft(t));
    }
    assert_eq!(controller.depth(), 1, "request_back popped one page");
}

// --- request_back at the root (Pop policy, depth 1) is a safe
//     no-op. ---
#[test]
fn request_back_at_root_is_a_noop() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(10.0, 10.0))
    };
    let mut state = ();
    root.rebuild(&mut app, &mut state);
    assert_eq!(controller.depth(), 1);

    controller.request_back();
    root.rebuild(&mut app, &mut state);
    assert_eq!(controller.depth(), 1, "root back does not pop the root");
}

// --- A DismissAnimated top page leaves the stack unchanged and
//     fires its observable dismiss signal exactly once per request. ---
#[test]
fn request_back_dismiss_animated_fires_signal_once_no_pop() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0))
    };
    let mut state = ();
    root.rebuild(&mut app, &mut state);

    // Push a transparent, dismissable overlay carrying a shared dismiss
    // signal (the seam the overlay widget would observe).
    let signal = Rc::new(Cell::new(0u64));
    controller.push_with_options(
        || sized_page(20.0, 20.0),
        PushOptions::transparent()
            .back(BackPolicy::DismissAnimated)
            .dismiss_signal(signal.clone()),
    );
    root.rebuild(&mut app, &mut state);
    assert_eq!(controller.depth(), 2, "overlay pushed");
    assert_eq!(signal.get(), 0, "no back yet");

    // First back request: signal fires once, stack unchanged.
    controller.request_back();
    root.rebuild(&mut app, &mut state);
    assert_eq!(controller.depth(), 2, "DismissAnimated does not pop");
    assert_eq!(signal.get(), 1, "signal fired exactly once");

    // Second back request: fires again (once more), still no pop.
    controller.request_back();
    root.rebuild(&mut app, &mut state);
    assert_eq!(controller.depth(), 2);
    assert_eq!(signal.get(), 2, "signal fired once per request");
}

// --- A Veto top page consumes the press without changing the
//     stack and without firing any signal. ---
#[test]
fn request_back_veto_consumes_without_change() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0))
    };
    let mut state = ();
    root.rebuild(&mut app, &mut state);

    // A non-dismissable overlay: Veto policy, still carrying a signal to prove
    // it is NOT fired.
    let signal = Rc::new(Cell::new(0u64));
    controller.push_with_options(
        || sized_page(20.0, 20.0),
        PushOptions::transparent()
            .back(BackPolicy::Veto)
            .dismiss_signal(signal.clone()),
    );
    root.rebuild(&mut app, &mut state);
    assert_eq!(controller.depth(), 2);

    controller.request_back();
    root.rebuild(&mut app, &mut state);
    assert_eq!(controller.depth(), 2, "Veto leaves the stack unchanged");
    assert_eq!(signal.get(), 0, "Veto fires no dismiss signal");
}

// ---------------------------------------------------------------------
// The root overlay host (`overlay_host`).
// ---------------------------------------------------------------------

/// The host is the ordinary navigator with exactly two defaults changed —
/// asserted on the view, and then behaviourally: a left-edge drag over an
/// open overlay must not dismiss it (an edge swipe is a navigation gesture,
/// never a modal dismissal), and the overlay must appear with no host
/// transition of its own (each overlay stages its own enter/exit).
#[test]
fn overlay_host_is_a_navigator_with_two_defaults_changed() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let view = overlay_host(&controller, || sized_page(10.0, 10.0));
    assert_eq!(
        view.pop_swipe,
        Some(false),
        "the host pins pop_swipe off explicitly, not by default-derivation"
    );
    assert!(!view.resolve_pop_swipe());
    assert_eq!(view.default_transition, TransitionSpec::NONE);

    let (controller, mut root, mut app, ..) = overlay_host_fixture();
    let mut state = ();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));

    controller.push_with_options(|| sized_page(1e4, 1e4), PushOptions::transparent());
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    // No host transition: the overlay is settled on the very frame it is
    // pushed, so it takes input immediately rather than after ≤340ms of
    // mid-transition input suppression.
    assert!(
        !controller.transition().active,
        "TransitionSpec::NONE: the overlay push settles instantly"
    );
    assert_eq!(controller.depth(), 2);

    // A full left-edge drag: arm at x <= EDGE_SWIPE_ZONE_DP, cross the slop,
    // release well past the commit threshold.
    root.event(&mut state, &down(2.0, 50.0));
    root.event(&mut state, &move_to(80.0, 50.0));
    root.event(&mut state, &up(90.0, 50.0));
    root.rebuild(&mut app, &mut state);
    assert_eq!(
        controller.depth(),
        2,
        "pop_swipe(false): an edge swipe never dismisses an overlay"
    );
}

/// The chrome-inertness half of the overlay host, and the reason it must sit
/// *above* the chrome rather than beside it: with an overlay up, a pointer
/// at the chrome's own coordinates reaches the overlay. No new suppression
/// code — `route_top` already routes to `input_routed_pages()` only.
#[test]
fn an_overlay_takes_the_pointer_from_the_chrome_beneath_it() {
    let (controller, mut root, mut app, content_hits, chrome_hits) = overlay_host_fixture();
    let mut state = ();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));

    // Baseline: with no overlay, a press at (50, 50) lands on the chrome.
    root.event(&mut state, &down(50.0, 50.0));
    assert_eq!(chrome_hits.get(), 1, "no overlay: the chrome takes presses");
    assert_eq!(content_hits.get(), 0, "the chrome is above the content");

    let overlay_hits = Rc::new(Cell::new(0u32));
    controller.push_with_options(
        {
            let overlay_hits = overlay_hits.clone();
            move || host_probe("overlay", &overlay_hits)
        },
        PushOptions::transparent(),
    );
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));

    chrome_hits.set(0);
    content_hits.set(0);
    root.event(&mut state, &down(50.0, 50.0));
    assert_eq!(overlay_hits.get(), 1, "the overlay takes the press");
    assert_eq!(
        chrome_hits.get(),
        0,
        "the chrome under a root overlay is inert — the whole point of #44"
    );
    assert_eq!(content_hits.get(), 0, "so is the app content");
}

/// The host owns no scrim, and does not need to: an overlay page already
/// fills `ctx.origin()..ctx.size()`, and at the ROOT that rect is the
/// window. This is what lets `glyph::dialog`/`material::sheet` dim the whole
/// app with no change at all.
#[test]
fn an_overlays_scrim_rect_equals_the_window_rect() {
    let (controller, mut root, mut app, ..) = overlay_host_fixture();
    let mut state = ();
    let window = Size::new(320.0, 640.0);
    root.rebuild(&mut app, &mut state);
    root.layout(window);

    // A page that fills whatever box it is given — the scrim shape every
    // overlay catalog widget paints first.
    controller.push_with_options(|| sized_page(1e4, 1e4), PushOptions::transparent());
    root.rebuild(&mut app, &mut state);
    root.layout(window);
    let mut scene = RecordingScene::default();
    root.paint(&mut scene, FrameTime::ZERO);

    assert!(
        scene.rects.contains(&(Point::ZERO, window)),
        "the overlay's scrim covers the whole window, not a sub-rect \
         (recorded rects: {:?})",
        scene.rects
    );
}

// ---------------------------------------------------------------------
// Barrier taps (`PushOptions::barrier_dismissible`).
// ---------------------------------------------------------------------

/// A half-alpha blue barrier; these tests only tap it.
const TAP_BARRIER: peniko::Color = peniko::Color::new([0.0, 0.0, 1.0, 0.5]);

/// A barrier test's controller, render root and app closure.
type BarrierFixture = (
    NavigatorController<()>,
    RenderRoot<(), NavigatorView<()>>,
    AppLogic,
);

/// A navigator over a 100x100 root page with one page pushed by `options`
/// (built by `page`), rebuilt and laid out so it takes input.
fn barrier_tap_fixture(
    page: impl Fn() -> AnyView<()> + 'static,
    options: PushOptions<()>,
) -> BarrierFixture {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app: AppLogic = {
        let ctrl = controller.clone();
        Box::new(move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)))
    };
    root.rebuild(&mut app, &mut ());
    root.layout(Size::new(100.0, 100.0));
    controller.push_with_options(page, options);
    root.rebuild(&mut app, &mut ());
    root.layout(Size::new(100.0, 100.0));
    assert_eq!(controller.depth(), 2);
    (controller, root, app)
}

/// A 100x40 sheet that handles no pointer event at all.
// erasure: keep the fixture takes every page as one erased builder type
fn ignoring_sheet() -> AnyView<()> {
    any(sized_page(100.0, 40.0))
}

fn dismissible(options: PushOptions<()>) -> PushOptions<()> {
    options.barrier(TAP_BARRIER).barrier_dismissible(true)
}

/// Press and release at `(50, 80)`, below the sheet, then rebuild.
fn tap_barrier(
    root: &mut RenderRoot<(), NavigatorView<()>>,
    app: &mut impl FnMut(&mut ()) -> NavigatorView<()>,
) {
    tap_at(root, app, 50.0, 80.0);
}

/// Press and release at `(x, y)`, then rebuild.
fn tap_at(
    root: &mut RenderRoot<(), NavigatorView<()>>,
    app: &mut impl FnMut(&mut ()) -> NavigatorView<()>,
    x: f64,
    y: f64,
) {
    root.event(&mut (), &down(x, y));
    root.event(&mut (), &up(x, y));
    root.rebuild(app, &mut ());
    root.layout(Size::new(100.0, 100.0));
}

#[test]
fn a_barrier_tap_the_page_ignores_pops_a_pop_policy_page() {
    let (controller, mut root, mut app) =
        barrier_tap_fixture(ignoring_sheet, dismissible(PushOptions::transparent()));
    tap_barrier(&mut root, &mut app);
    assert_eq!(controller.depth(), 1, "the tap popped the barrier page");
}

#[test]
fn a_barrier_tap_pops_with_the_pages_transition_reversed() {
    let spec = TransitionSpec::new(
        PageTransition::SlideUp,
        Timing::Duration(Duration::from_millis(100), Curve::Linear),
    );
    let (controller, mut root, mut app) = barrier_tap_fixture(
        ignoring_sheet,
        dismissible(PushOptions::transparent().transition(spec)),
    );
    run_until_settled(&mut root, &mut app, &mut (), 0);
    assert!(!controller.transition().active, "the push has settled");

    tap_barrier(&mut root, &mut app);
    let pop = controller.transition();
    assert_eq!(controller.depth(), 1);
    assert!(pop.active && pop.is_pop, "an animated pop is running");
    assert_eq!((pop.from_depth, pop.to_depth), (2, 1));
}

#[test]
fn a_barrier_tap_bumps_a_dismiss_animated_pages_signal() {
    let signal = Rc::new(Cell::new(0u64));
    let (controller, mut root, mut app) = barrier_tap_fixture(
        ignoring_sheet,
        dismissible(
            PushOptions::transparent()
                .back(BackPolicy::DismissAnimated)
                .dismiss_signal(signal.clone()),
        ),
    );
    tap_barrier(&mut root, &mut app);
    assert_eq!(signal.get(), 1, "the tap fired the dismiss signal once");
    assert_eq!(controller.depth(), 2, "the page pops itself, not the tap");
}

#[test]
fn a_barrier_tap_on_a_veto_page_does_nothing() {
    let signal = Rc::new(Cell::new(0u64));
    let (controller, mut root, mut app) = barrier_tap_fixture(
        ignoring_sheet,
        dismissible(
            PushOptions::transparent()
                .back(BackPolicy::Veto)
                .dismiss_signal(signal.clone()),
        ),
    );
    tap_barrier(&mut root, &mut app);
    assert_eq!(controller.depth(), 2, "Veto keeps the page");
    assert_eq!(signal.get(), 0, "and fires no signal");
}

#[test]
fn a_press_the_page_handles_never_dismisses() {
    let hits = Rc::new(Cell::new(0u32));
    let page = {
        let hits = hits.clone();
        move || host_probe("sheet", &hits)
    };
    let (controller, mut root, mut app) =
        barrier_tap_fixture(page, dismissible(PushOptions::transparent()));
    tap_barrier(&mut root, &mut app);
    assert_eq!(hits.get(), 1, "the page handled the press");
    assert_eq!(controller.depth(), 2, "so the barrier did not dismiss");
}

#[test]
fn a_non_dismissible_barrier_never_dismisses() {
    let (controller, mut root, mut app) = barrier_tap_fixture(
        ignoring_sheet,
        PushOptions::transparent()
            .barrier(TAP_BARRIER)
            .barrier_dismissible(false),
    );
    tap_barrier(&mut root, &mut app);
    assert_eq!(controller.depth(), 2);
    // Without a barrier the flag alone does nothing either.
    let (controller, mut root, mut app) = barrier_tap_fixture(
        ignoring_sheet,
        PushOptions::transparent().barrier_dismissible(true),
    );
    tap_barrier(&mut root, &mut app);
    assert_eq!(controller.depth(), 2);
}

#[test]
fn a_drag_over_the_barrier_is_not_a_tap() {
    let (controller, mut root, mut app) =
        barrier_tap_fixture(ignoring_sheet, dismissible(PushOptions::transparent()));
    root.event(&mut (), &down(50.0, 80.0));
    root.event(&mut (), &move_to(50.0, 50.0));
    root.event(&mut (), &up(50.0, 50.0));
    root.rebuild(&mut app, &mut ());
    assert_eq!(
        controller.depth(),
        2,
        "a drag past the slop never dismisses"
    );
}

#[test]
fn a_barrier_tap_is_dropped_when_an_op_covers_the_page_first() {
    let (controller, mut root, mut app) =
        barrier_tap_fixture(ignoring_sheet, dismissible(PushOptions::transparent()));
    root.event(&mut (), &down(50.0, 80.0));
    root.event(&mut (), &up(50.0, 80.0));
    // An op queued before the rebuild covers the tapped page.
    controller.push(|| sized_page(100.0, 100.0));
    root.rebuild(&mut app, &mut ());
    assert_eq!(
        controller.depth(),
        3,
        "the tap no longer names the top page"
    );
}

#[test]
fn a_tap_on_an_inert_sheets_body_does_not_dismiss() {
    let (controller, mut root, mut app) =
        barrier_tap_fixture(ignoring_sheet, dismissible(PushOptions::transparent()));
    tap_at(&mut root, &mut app, 50.0, 20.0);
    assert_eq!(
        controller.depth(),
        2,
        "the press landed on the sheet's own box, which ignores it"
    );
    // The same page still dismisses from outside the sheet.
    tap_barrier(&mut root, &mut app);
    assert_eq!(controller.depth(), 1, "a tap below the sheet still pops it");
}

/// A full-area page: a full-size inert scrim under a 60x30 inert panel at
/// the top-left corner.
// erasure: keep the fixture takes every page as one erased builder type
fn scrim_and_panel_page() -> AnyView<()> {
    any(crate::stack()
        .child(sized_page(1e4, 1e4))
        .child(sized_page(60.0, 30.0)))
}

#[test]
fn a_tap_on_a_full_area_scrim_dismisses() {
    let (controller, mut root, mut app) = barrier_tap_fixture(
        scrim_and_panel_page,
        dismissible(PushOptions::transparent()),
    );
    tap_at(&mut root, &mut app, 50.0, 80.0);
    assert_eq!(
        controller.depth(),
        1,
        "only full-area boxes received the press, so it is a barrier tap"
    );
}

#[test]
fn a_tap_on_the_panel_over_a_full_area_scrim_does_not_dismiss() {
    let (controller, mut root, mut app) = barrier_tap_fixture(
        scrim_and_panel_page,
        dismissible(PushOptions::transparent()),
    );
    tap_at(&mut root, &mut app, 30.0, 15.0);
    assert_eq!(
        controller.depth(),
        2,
        "the panel is smaller than the navigator, so the press hit content"
    );
}

/// A painted color for the content boxes below.
const SHEET_FILL: peniko::Color = peniko::Color::new([1.0, 1.0, 1.0, 1.0]);

/// A 100x30 sheet with a fill, aligned to the bottom of a safe area.
// erasure: keep the fixture takes every page as one erased builder type
fn safe_area_bottom_sheet_page() -> AnyView<()> {
    any(crate::safe_area(crate::Align(
        crate::Alignment::new(0.0, 1.0),
        crate::colored_box().size(100.0, 30.0).fill(SHEET_FILL),
    )))
}

#[test]
fn a_tap_beside_a_bottom_sheet_inside_a_safe_area_dismisses() {
    let (controller, mut root, mut app) = barrier_tap_fixture(
        safe_area_bottom_sheet_page,
        dismissible(PushOptions::transparent()),
    );
    // Top and bottom insets of 10 leave the safe area's child 100x80, so the
    // sheet sits at y 60..90 and the wrappers above it are smaller than the
    // navigator.
    root.set_insets(frust_core::WindowInsets::new(
        frust_core::WindowEdgeInsets::new(0.0, 10.0, 0.0, 10.0),
        frust_core::WindowEdgeInsets::ZERO,
    ));
    root.layout(Size::new(100.0, 100.0));
    tap_at(&mut root, &mut app, 50.0, 75.0);
    assert_eq!(controller.depth(), 2, "a tap on the sheet does not dismiss");
    tap_at(&mut root, &mut app, 50.0, 30.0);
    assert_eq!(
        controller.depth(),
        1,
        "a tap on the scrim above the sheet dismisses"
    );
}

/// A 20x20 card with a fill, centered inside a 24-point padding.
// erasure: keep the fixture takes every page as one erased builder type
fn padded_card_page() -> AnyView<()> {
    any(crate::Padding(
        crate::EdgeInsets::all(24.0),
        crate::Align(
            crate::Alignment::CENTER,
            crate::colored_box().size(20.0, 20.0).fill(SHEET_FILL),
        ),
    ))
}

#[test]
fn a_tap_inside_the_padding_but_off_a_centered_card_dismisses() {
    let (controller, mut root, mut app) =
        barrier_tap_fixture(padded_card_page, dismissible(PushOptions::transparent()));
    tap_at(&mut root, &mut app, 50.0, 50.0);
    assert_eq!(controller.depth(), 2, "a tap on the card does not dismiss");
    tap_at(&mut root, &mut app, 30.0, 30.0);
    assert_eq!(
        controller.depth(),
        1,
        "a tap in the padded area off the card dismisses"
    );
}

/// An undecorated 80x80 container centered on the page, holding a 60x20
/// sheet with a fill at its center.
// erasure: keep the fixture takes every page as one erased builder type
fn undecorated_container_page() -> AnyView<()> {
    any(crate::Align(
        crate::Alignment::CENTER,
        crate::container(crate::colored_box().size(60.0, 20.0).fill(SHEET_FILL))
            .size_centered(80.0, 80.0),
    ))
}

#[test]
fn a_tap_inside_an_undecorated_container_but_off_its_sheet_dismisses() {
    let (controller, mut root, mut app) = barrier_tap_fixture(
        undecorated_container_page,
        dismissible(PushOptions::transparent()),
    );
    tap_at(&mut root, &mut app, 50.0, 50.0);
    assert_eq!(controller.depth(), 2, "a tap on the sheet does not dismiss");
    tap_at(&mut root, &mut app, 50.0, 20.0);
    assert_eq!(
        controller.depth(),
        1,
        "the container paints nothing, so a tap beside the sheet dismisses"
    );
}

/// A painted page root inset by one point inside the navigator.
// erasure: keep the fixture takes every page as one erased builder type
fn near_full_painted_page() -> AnyView<()> {
    any(crate::Padding(
        crate::EdgeInsets::all(1.0),
        crate::colored_box().expand().fill(SHEET_FILL),
    ))
}

#[test]
fn a_tap_on_a_near_full_painted_page_does_not_dismiss() {
    let (controller, mut root, mut app) = barrier_tap_fixture(
        near_full_painted_page,
        dismissible(PushOptions::transparent()),
    );
    tap_at(&mut root, &mut app, 50.0, 50.0);
    assert_eq!(
        controller.depth(),
        2,
        "painted content smaller than the navigator is content at any size"
    );
}

#[test]
fn a_cancel_after_a_barrier_press_releases_the_capture_without_dismissing() {
    let (controller, mut root, mut app) =
        barrier_tap_fixture(ignoring_sheet, dismissible(PushOptions::transparent()));
    root.event(&mut (), &down(50.0, 80.0));
    assert!(root.is_pointer_captured(), "the barrier press captured");
    root.event(&mut (), &cancel_ev(50.0, 80.0));
    assert!(!root.is_pointer_captured(), "the cancel released it");
    root.event(&mut (), &up(50.0, 80.0));
    root.rebuild(&mut app, &mut ());
    assert_eq!(controller.depth(), 2, "a cancelled press never dismisses");
}

// ---------------------------------------------------------------------
// `PageReach`: the public, live, read-anywhere handle onto a page's reach.
// ---------------------------------------------------------------------

/// Every `PageReach::capture()` a [`ReachProbe`] made, tagged with the pass
/// (`"build"` / `"rebuild"`) that made it.
type CaptureLog = Rc<RefCell<Vec<(&'static str, Option<PageReach>)>>>;

/// A leaf that captures the ambient page reach in both `build` and `rebuild`,
/// as a widget wanting a reach handle would.
struct ReachProbe {
    log: CaptureLog,
}

impl<S: 'static> View<S> for ReachProbe {
    type Element = SizedLeafWidget;
    fn build(&self, ctx: &mut BuildCtx<'_>) -> SizedLeafWidget {
        self.log.borrow_mut().push(("build", PageReach::capture()));
        View::<S>::build(
            &SizedLeaf {
                size: Size::new(10.0, 10.0),
            },
            ctx,
        )
    }
    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut SizedLeafWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        self.log
            .borrow_mut()
            .push(("rebuild", PageReach::capture()));
        ChangeFlags::NONE
    }
}

fn probe(log: &CaptureLog) -> ReachProbe {
    ReachProbe {
        log: Rc::clone(log),
    }
}

/// The handle the probe captured at its first `build`.
fn built_handle(log: &CaptureLog) -> PageReach {
    let log = log.borrow();
    let (pass, handle) = log.first().expect("the probe was built");
    assert_eq!(*pass, "build");
    handle.clone().expect("built inside a page scope")
}

#[test]
fn a_page_reach_handle_follows_its_page_through_pushes_and_pops() {
    let log: CaptureLog = Rc::default();
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let (ctrl, log) = (controller.clone(), Rc::clone(&log));
        move |_: &mut ()| {
            let log = Rc::clone(&log);
            navigator(&ctrl, move || probe(&log))
        }
    };
    root.rebuild(&mut app, &mut ());
    let handle = built_handle(&log);
    assert!(handle.is_reachable(), "the top page is reachable");

    controller.push(|| sized_page(20.0, 20.0));
    root.rebuild(&mut app, &mut ());
    assert!(!handle.is_reachable(), "an opaque push covers it");
    controller.pop();
    root.rebuild(&mut app, &mut ());
    assert!(handle.is_reachable(), "popped back to it");

    controller.push_transparent(|| sized_page(20.0, 20.0));
    root.rebuild(&mut app, &mut ());
    assert!(
        !handle.is_reachable(),
        "a transparent push leaves it visible but routes it no input"
    );
    controller.pop();
    root.rebuild(&mut app, &mut ());
    assert!(handle.is_reachable(), "popped back to it again");
}

/// Every rebuild is one top-down pass from the root, so a rebuild of a view on
/// a page — whatever asked for it (a signal write requests exactly this pass)
/// — runs inside that page's reach scope, and `PageReach::capture()` in
/// `rebuild` returns `Some`, naming the same page.
#[test]
fn page_reach_capture_in_a_rebuild_inside_a_page_returns_some() {
    let log: CaptureLog = Rc::default();
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let (ctrl, log) = (controller.clone(), Rc::clone(&log));
        move |_: &mut ()| {
            let log = Rc::clone(&log);
            navigator(&ctrl, move || probe(&log))
        }
    };
    root.rebuild(&mut app, &mut ());
    let built = built_handle(&log);

    // No stack change: a plain state-driven pass.
    root.rebuild(&mut app, &mut ());
    let log = log.borrow();
    let (pass, rebuilt) = log.last().expect("the probe rebuilt");
    assert_eq!(*pass, "rebuild");
    let rebuilt = rebuilt.as_ref().expect("a rebuild on a page captures Some");
    assert!(
        Rc::ptr_eq(rebuilt.page_cell(), built.page_cell()),
        "the rebuild-time capture names the same page"
    );
}

#[test]
fn a_nested_page_reach_reads_the_outer_cover_live_before_the_nested_navigator_rebuilds() {
    let log: CaptureLog = Rc::default();
    // What a handle on the nested page reads while the OUTER navigator's page
    // builder runs — after the outer has republished its own page cells but
    // before the nested navigator (built by that builder) rebuilds and
    // republishes its own: `(chain, nested page's own cell)`.
    let mid_pass: Rc<RefCell<Vec<(bool, bool)>>> = Rc::default();
    let outer: NavigatorController<()> = NavigatorController::new();
    let nested: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let (outer, nested) = (outer.clone(), nested.clone());
        let (log, mid_pass) = (Rc::clone(&log), Rc::clone(&mid_pass));
        move |_: &mut ()| {
            let (nested, log, mid_pass) = (nested.clone(), Rc::clone(&log), Rc::clone(&mid_pass));
            navigator(&outer, move || {
                if let Some((_, Some(handle))) = log.borrow().first() {
                    mid_pass
                        .borrow_mut()
                        .push((handle.is_reachable(), handle.page_cell().get()));
                }
                let log = Rc::clone(&log);
                navigator(&nested, move || probe(&log))
            })
        }
    };
    root.rebuild(&mut app, &mut ());
    let handle = built_handle(&log);
    assert!(handle.is_reachable());

    mid_pass.borrow_mut().clear();
    outer.push(|| sized_page(30.0, 30.0));
    root.rebuild(&mut app, &mut ());
    assert_eq!(
        mid_pass.borrow().first(),
        Some(&(false, true)),
        "the nested page's own cell is still stale-true, yet the handle \
         already reads the outer cover through its host chain"
    );
    assert!(!handle.is_reachable(), "covered once the pass completes");

    outer.pop();
    root.rebuild(&mut app, &mut ());
    assert!(handle.is_reachable(), "revealed again");
}

#[test]
fn a_page_reach_handle_composes_through_three_nesting_levels() {
    let log: CaptureLog = Rc::default();
    let mid_pass: Rc<RefCell<Vec<bool>>> = Rc::default();
    let outer: NavigatorController<()> = NavigatorController::new();
    let middle: NavigatorController<()> = NavigatorController::new();
    let inner: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let (outer, middle, inner) = (outer.clone(), middle.clone(), inner.clone());
        let (log, mid_pass) = (Rc::clone(&log), Rc::clone(&mid_pass));
        move |_: &mut ()| {
            let (middle, inner) = (middle.clone(), inner.clone());
            let (log, mid_pass) = (Rc::clone(&log), Rc::clone(&mid_pass));
            navigator(&outer, move || {
                if let Some((_, Some(handle))) = log.borrow().first() {
                    mid_pass.borrow_mut().push(handle.is_reachable());
                }
                let (inner, log) = (inner.clone(), Rc::clone(&log));
                any(navigator(&middle, move || {
                    let log = Rc::clone(&log);
                    navigator(&inner, move || probe(&log))
                }))
            })
        }
    };
    root.rebuild(&mut app, &mut ());
    let handle = built_handle(&log);
    assert!(handle.is_reachable(), "every level routes to it");

    mid_pass.borrow_mut().clear();
    outer.push(|| sized_page(30.0, 30.0));
    root.rebuild(&mut app, &mut ());
    assert_eq!(
        mid_pass.borrow().first(),
        Some(&false),
        "two levels down, the outermost cover is read live"
    );
    assert!(!handle.is_reachable(), "the outermost covers its host");
    outer.pop();
    root.rebuild(&mut app, &mut ());
    assert!(handle.is_reachable());

    middle.push(|| sized_page(30.0, 30.0));
    root.rebuild(&mut app, &mut ());
    assert!(!handle.is_reachable(), "the middle level covers its host");
    middle.pop();
    root.rebuild(&mut app, &mut ());
    assert!(handle.is_reachable());
}

#[test]
fn an_unselected_indexed_stack_child_reads_unreachable() {
    let (first, second): (CaptureLog, CaptureLog) = Default::default();
    let selected = Rc::new(Cell::new(0_usize));
    let mut root: RenderRoot<(), crate::IndexedStackView<()>> = RenderRoot::new();
    let mut app = {
        let (first, second, selected) =
            (Rc::clone(&first), Rc::clone(&second), Rc::clone(&selected));
        move |_: &mut ()| crate::IndexedStack(Some(selected.get()), (probe(&first), probe(&second)))
    };
    root.rebuild(&mut app, &mut ());
    let (first, second) = (built_handle(&first), built_handle(&second));
    assert!(first.is_reachable(), "the selected child");
    assert!(!second.is_reachable(), "the unselected child");

    selected.set(1);
    root.rebuild(&mut app, &mut ());
    assert!(!first.is_reachable());
    assert!(second.is_reachable());
}

#[test]
fn an_indexed_stack_child_handle_follows_the_page_hosting_the_stack() {
    let log: CaptureLog = Rc::default();
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let (ctrl, log) = (controller.clone(), Rc::clone(&log));
        move |_: &mut ()| {
            let log = Rc::clone(&log);
            navigator(&ctrl, move || {
                crate::IndexedStack(Some(0), (probe(&log), sized_page(10.0, 10.0)))
            })
        }
    };
    root.rebuild(&mut app, &mut ());
    let handle = built_handle(&log);
    assert!(handle.is_reachable());

    controller.push(|| sized_page(30.0, 30.0));
    root.rebuild(&mut app, &mut ());
    assert!(
        !handle.is_reachable(),
        "the page hosting the stack is covered"
    );
    controller.pop();
    root.rebuild(&mut app, &mut ());
    assert!(handle.is_reachable());
}

#[test]
fn a_top_level_page_reach_capture_is_none() {
    assert!(PageReach::capture().is_none(), "outside any build pass");

    let log: CaptureLog = Rc::default();
    let mut root: RenderRoot<(), ReachProbe> = RenderRoot::new();
    let mut app = {
        let log = Rc::clone(&log);
        move |_: &mut ()| probe(&log)
    };
    root.rebuild(&mut app, &mut ());
    root.rebuild(&mut app, &mut ());
    let log = log.borrow();
    assert_eq!(log.len(), 2, "built, then rebuilt");
    assert!(
        log.iter().all(|(_, handle)| handle.is_none()),
        "no page above the root view"
    );
}

// ---------------------------------------------------------------------
// `PageReach::is_settled`: a page being revealed by a transition that has
// not finished.
// ---------------------------------------------------------------------

/// A 100 ms linear slide: long enough to span several 16 ms frames.
fn sliding() -> TransitionSpec {
    TransitionSpec::new(
        PageTransition::IosPush,
        Timing::Duration(Duration::from_millis(100), Curve::Linear),
    )
}

/// Whether no page of the root navigator, stacked or stashed, has its
/// revealing flag set.
fn no_page_revealing(root: &RenderRoot<(), NavigatorView<()>>) -> bool {
    let nav = nav_widget(root);
    nav.pages.iter().all(|page| !page.revealing.get())
        && nav
            .transition
            .as_ref()
            .and_then(|t| t.stashed.as_ref())
            .is_none_or(|page| !page.revealing.get())
}

/// Pop on `controller` at `at` ms and drive frames until its transition ends,
/// asserting on every frame while it is live that `handle` reads reachable
/// and not settled. Returns how many frames the transition was live for.
fn pop_and_watch_the_reveal(
    controller: &NavigatorController<()>,
    root: &mut RenderRoot<(), NavigatorView<()>>,
    app: &mut impl FnMut(&mut ()) -> NavigatorView<()>,
    handle: &PageReach,
    mut at: u64,
) -> u32 {
    controller.pop();
    let mut live = 0;
    for _ in 0..200 {
        full_frame(root, app, &mut (), ft(at));
        at += 16;
        if !controller.transition().active {
            return live;
        }
        live += 1;
        assert!(
            handle.is_reachable(),
            "frame {live} of the pop: input-routed from its first frame"
        );
        assert!(
            !handle.is_settled(),
            "frame {live} of the pop: still being revealed"
        );
    }
    panic!("the pop never settled");
}

#[test]
fn a_page_reach_handle_is_unsettled_for_the_whole_pop_that_reveals_it() {
    let log: CaptureLog = Rc::default();
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let (ctrl, log) = (controller.clone(), Rc::clone(&log));
        move |_: &mut ()| {
            let log = Rc::clone(&log);
            navigator(&ctrl, move || probe(&log))
        }
    };
    let mut state = ();
    full_frame(&mut root, &mut app, &mut state, ft(0));
    let handle = built_handle(&log);
    assert!(handle.is_reachable() && handle.is_settled(), "at rest");

    controller.push_with(|| sized_page(100.0, 60.0), sliding());
    full_frame(&mut root, &mut app, &mut state, ft(0));
    assert!(handle.is_settled(), "a push reveals nothing");
    run_until_settled(&mut root, &mut app, &mut state, 16);
    assert!(!handle.is_reachable(), "covered");
    assert!(handle.is_settled());

    let live = pop_and_watch_the_reveal(&controller, &mut root, &mut app, &handle, 1000);
    assert!(live >= 3, "the pop ran over several frames ({live})");
    assert!(
        handle.is_reachable() && handle.is_settled(),
        "settled on the frame the transition finalizes"
    );
    assert!(no_page_revealing(&root));
}

#[test]
fn a_nested_page_reach_handle_is_unsettled_while_its_host_page_is_revealed() {
    let log: CaptureLog = Rc::default();
    let outer: NavigatorController<()> = NavigatorController::new();
    let nested: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let (outer, nested, log) = (outer.clone(), nested.clone(), Rc::clone(&log));
        move |_: &mut ()| {
            let (nested, log) = (nested.clone(), Rc::clone(&log));
            navigator(&outer, move || {
                let log = Rc::clone(&log);
                navigator(&nested, move || probe(&log))
            })
        }
    };
    let mut state = ();
    full_frame(&mut root, &mut app, &mut state, ft(0));
    let handle = built_handle(&log);
    assert!(handle.is_reachable() && handle.is_settled());

    outer.push_with(|| sized_page(100.0, 60.0), sliding());
    run_until_settled(&mut root, &mut app, &mut state, 0);
    assert!(
        !handle.is_reachable(),
        "the outer push covers the host page"
    );

    let live = pop_and_watch_the_reveal(&outer, &mut root, &mut app, &handle, 1000);
    assert!(live >= 3, "the pop ran over several frames ({live})");
    assert!(handle.is_reachable() && handle.is_settled());
    assert!(no_page_revealing(&root));
}

#[test]
fn an_interactive_pop_leaves_no_page_revealing_whichever_way_it_resolves() {
    let log: CaptureLog = Rc::default();
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let (ctrl, log) = (controller.clone(), Rc::clone(&log));
        move |_: &mut ()| {
            let log = Rc::clone(&log);
            navigator(&ctrl, move || probe(&log)).pop_swipe(true)
        }
    };
    let mut state = ();
    controller.push(|| sized_page(100.0, 60.0));
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));
    let handle = built_handle(&log);
    assert!(handle.is_settled() && !handle.is_reachable());

    // A slow, short drag released below the commit point: cancelled.
    root.event(&mut state, &down(5.0, 50.0));
    root.paint(&mut scene, ft(200));
    root.event(&mut state, &move_to(30.0, 50.0));
    assert!(!handle.is_settled(), "the drag is revealing the root page");
    root.paint(&mut scene, ft(400));
    root.event(&mut state, &up(30.0, 50.0));
    assert!(!handle.is_settled(), "and so is the settle");
    run_until_settled(&mut root, &mut app, &mut state, 500);
    assert_eq!(nav_widget(&root).pages.len(), 2, "the pop was cancelled");
    assert!(no_page_revealing(&root), "the cancel left no flag set");
    assert!(handle.is_settled());
    assert!(!handle.is_reachable(), "covered again");

    // A fast flick: completed. The event pass reads the last paint's clock.
    root.paint(&mut scene, ft(1990));
    root.event(&mut state, &down(5.0, 50.0));
    root.paint(&mut scene, ft(2000));
    root.event(&mut state, &move_to(25.0, 50.0));
    assert!(!handle.is_settled());
    root.paint(&mut scene, ft(2010));
    root.event(&mut state, &up(25.0, 50.0));
    run_until_settled(&mut root, &mut app, &mut state, 2100);
    assert_eq!(nav_widget(&root).pages.len(), 1, "the pop completed");
    assert!(no_page_revealing(&root));
    assert!(handle.is_reachable() && handle.is_settled());
}

#[test]
fn a_pop_superseded_mid_flight_by_a_push_leaves_no_page_revealing() {
    let log: CaptureLog = Rc::default();
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let (ctrl, log) = (controller.clone(), Rc::clone(&log));
        move |_: &mut ()| {
            let log = Rc::clone(&log);
            navigator(&ctrl, move || probe(&log))
        }
    };
    let mut state = ();
    full_frame(&mut root, &mut app, &mut state, ft(0));
    let handle = built_handle(&log);
    controller.push_with(|| sized_page(100.0, 60.0), sliding());
    run_until_settled(&mut root, &mut app, &mut state, 0);

    controller.pop();
    full_frame(&mut root, &mut app, &mut state, ft(1000));
    full_frame(&mut root, &mut app, &mut state, ft(1016));
    assert!(controller.transition().active, "the pop is mid-flight");
    assert!(!handle.is_settled(), "the pop is revealing the root page");

    controller.push_with(|| sized_page(100.0, 40.0), sliding());
    full_frame(&mut root, &mut app, &mut state, ft(1032));
    assert!(controller.transition().active, "the push is mid-flight");
    assert!(
        no_page_revealing(&root),
        "the superseded pop left no flag set"
    );
    assert!(handle.is_settled());
    assert!(!handle.is_reachable(), "the push covers the root page");

    run_until_settled(&mut root, &mut app, &mut state, 1048);
    assert!(no_page_revealing(&root));
    assert!(handle.is_settled());
}

#[test]
fn an_indexed_stack_child_handle_is_unsettled_while_its_host_page_is_revealed() {
    let log: CaptureLog = Rc::default();
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let (ctrl, log) = (controller.clone(), Rc::clone(&log));
        move |_: &mut ()| {
            let log = Rc::clone(&log);
            navigator(&ctrl, move || {
                crate::IndexedStack(Some(0), (probe(&log), sized_page(10.0, 10.0)))
            })
        }
    };
    let mut state = ();
    full_frame(&mut root, &mut app, &mut state, ft(0));
    let handle = built_handle(&log);
    assert!(handle.is_reachable() && handle.is_settled());

    controller.push_with(|| sized_page(100.0, 60.0), sliding());
    run_until_settled(&mut root, &mut app, &mut state, 0);
    assert!(!handle.is_reachable());

    let live = pop_and_watch_the_reveal(&controller, &mut root, &mut app, &handle, 1000);
    assert!(live >= 3, "the pop ran over several frames ({live})");
    assert!(handle.is_reachable() && handle.is_settled());
}
