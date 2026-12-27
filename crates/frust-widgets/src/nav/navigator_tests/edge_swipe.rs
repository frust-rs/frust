//! Interactive edge-swipe back gesture: arm/steal/drive/settle, gesture
//! policy (`BackPolicy` arm gate, per-route/platform `pop_swipe` resolution),
//! and R-B3-inner (innermost-first swipe claiming).

use super::super::*;
use super::support::*;
use crate::nav::edge_swipe::EDGE_SWIPE_COMMIT_PROGRESS;
use crate::nav::transition::{PageTransition, Timing, TransitionSpec};
use crate::test_support::RecordingScene;
use frust_core::Curve;
use frust_core::{FrameTime, PointerButton, PointerEvent, PointerPhase, RenderRoot, any};
use frust_theme::Theme;
use std::any::Any;
use std::cell::Cell;
use std::time::Duration;

// ---------------------------------------------------------------------
// Interactive edge-swipe back gesture.
// ---------------------------------------------------------------------

/// A page leaf that captures the pointer on `Down`, counts the `Move`s it
/// receives, and records whether it got a synthetic `Cancel` — so a test can
/// tell a steal (child gets Cancel, no more moves) from a yield (child keeps
/// receiving moves). Its `Cancel` arm touches no application state (the `()`
/// tripwire contract).
struct DragProbe {
    moves: Rc<Cell<u32>>,
    cancelled: Rc<Cell<bool>>,
}
struct DragProbeWidget {
    moves: Rc<Cell<u32>>,
    cancelled: Rc<Cell<bool>>,
}
impl View<()> for DragProbe {
    type Element = DragProbeWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> DragProbeWidget {
        DragProbeWidget {
            moves: self.moves.clone(),
            cancelled: self.cancelled.clone(),
        }
    }
    fn rebuild(
        &self,
        _prev: &Self,
        element: &mut DragProbeWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.moves = self.moves.clone();
        element.cancelled = self.cancelled.clone();
        ChangeFlags::NONE
    }
}
impl Widget for DragProbeWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.max()
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if let InputEvent::Pointer(p) = event {
            match p.phase {
                PointerPhase::Down => {
                    ctx.capture_pointer();
                    return EventResult::Handled;
                }
                PointerPhase::Move => {
                    self.moves.set(self.moves.get() + 1);
                    return EventResult::Handled;
                }
                PointerPhase::Cancel => {
                    self.cancelled.set(true);
                    return EventResult::Handled;
                }
                PointerPhase::Up => return EventResult::Handled,
            }
        }
        EventResult::Ignored
    }
}

// erasure: keep borrow escapes the fn (callers pass it through a 'static page-builder closure)
fn drag_probe_page(moves: &Rc<Cell<u32>>, cancelled: &Rc<Cell<bool>>) -> AnyView<()> {
    any(DragProbe {
        moves: moves.clone(),
        cancelled: cancelled.clone(),
    })
}

// --- An edge drag past slop steals from a capturing child. ---

#[test]
fn edge_drag_steals_from_capturing_child() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let moves = Rc::new(Cell::new(0u32));
    let cancelled = Rc::new(Cell::new(false));
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();

    // Push a capturing page B on top (instant — default transition is NONE).
    {
        let m = moves.clone();
        let c = cancelled.clone();
        controller.push(move || drag_probe_page(&m, &c));
    }
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    // Down at the left edge: B captures (mid-press); nothing cancelled yet.
    root.event(&mut state, &down(5.0, 50.0));
    assert!(!cancelled.get(), "no cancel before the steal");

    // A rightward drag past the slop steals: B receives a synthetic Cancel and
    // no further moves; the navigator now drives an interactive pop.
    root.paint(&mut scene, ft(16));
    root.event(&mut state, &move_to(40.0, 50.0));
    assert!(
        cancelled.get(),
        "the mid-press child got a synthetic Cancel"
    );
    let moves_at_steal = moves.get();
    assert!(
        nav_widget(&root).transition.is_some(),
        "an interactive pop began"
    );
    assert!(
        nav_widget(&root).edge.active,
        "the navigator drives the swipe"
    );

    // Subsequent drag moves drive the pop and never reach B.
    root.paint(&mut scene, ft(32));
    root.event(&mut state, &move_to(60.0, 50.0));
    assert_eq!(
        moves.get(),
        moves_at_steal,
        "B receives no moves after the steal"
    );
}

// --- The held progress starts at 0 at the steal and then follows the finger
//     one to one. ---

/// The held progress of the interactive pop, read off the transition driver.
fn held_progress(root: &RenderRoot<(), NavigatorView<()>>) -> f64 {
    nav_widget(root)
        .transition
        .as_ref()
        .expect("an interactive pop is held")
        .driver
        .value()
}

#[test]
fn held_progress_is_zero_at_the_steal_and_measured_from_it() {
    let (_controller, mut root, _app, _) = swipe_rig(1);

    root.event(&mut (), &down(5.0, 50.0));
    root.paint(&mut TransitionScene::default(), ft(100));
    root.event(&mut (), &move_to(10.0, 50.0));
    assert!(!nav_widget(&root).edge.active, "still within the slop");
    root.event(&mut (), &move_to(30.0, 50.0));
    assert!(nav_widget(&root).edge.active, "the swipe stole the gesture");
    assert_eq!(held_progress(&root), 0.0, "the page starts from rest");

    // The width is 100.
    for k in [1.0, 25.0, 60.0] {
        root.event(&mut (), &move_to(30.0 + k, 50.0));
        let held = held_progress(&root);
        assert!(
            (held - k / 100.0).abs() < 1e-9,
            "{k} points past the steal held {held}"
        );
    }

    // Back past the steal point, and past the far edge: both clamp.
    root.event(&mut (), &move_to(20.0, 50.0));
    assert_eq!(held_progress(&root), 0.0);
    root.event(&mut (), &move_to(200.0, 50.0));
    assert_eq!(held_progress(&root), 1.0);
}

#[test]
fn a_later_swipe_is_measured_from_its_own_steal_point() {
    let (_controller, mut root, mut app, _) = swipe_rig(1);
    hold_swipe(&mut root, &mut app);
    root.event(&mut (), &up(40.0, 50.0));
    run_until_settled(&mut root, &mut app, &mut (), 200);

    root.event(&mut (), &down(5.0, 50.0));
    root.event(&mut (), &move_to(60.0, 50.0));
    assert_eq!(
        held_progress(&root),
        0.0,
        "no origin left from the last drag"
    );
}

// --- Drag moves pages, origins tracking progress. ---

#[test]
fn edge_drag_moves_pages_tracking_progress() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    controller.push(|| sized_page(100.0, 60.0)); // B, instant
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    // Down at the edge, steal at x=30, then drag to x=65: B (leaving, iOS-pop)
    // sits at dx = progress * width. Progress is measured from the steal, not
    // the Down, so it is (65-30)/100 and not (65-5)/100.
    root.event(&mut state, &down(5.0, 50.0));
    root.paint(&mut scene, ft(16));
    root.event(&mut state, &move_to(30.0, 50.0)); // steal, progress 0
    root.event(&mut state, &move_to(65.0, 50.0)); // progress 0.35
    let (f1, _) = full_frame(&mut root, &mut app, &mut state, ft(24));
    let b1 = fill_h(&f1, 60.0).0.x;
    assert!(
        (b1 - 35.0).abs() < 1e-6,
        "B tracks drag progress (x was {b1})"
    );

    // Drag further right → B's origin advances with progress.
    root.event(&mut state, &move_to(95.0, 50.0)); // progress (95-30)/100 = 0.65
    let (f2, _) = full_frame(&mut root, &mut app, &mut state, ft(40));
    let b2 = fill_h(&f2, 60.0).0.x;
    assert!(
        (b2 - 65.0).abs() < 1e-6,
        "B follows the finger (x was {b2})"
    );
    assert!(
        b2 > b1,
        "the popped page moves right as the drag progresses"
    );
}

// --- Release past the halfway point completes the pop. ---

#[test]
fn release_past_half_completes_pop() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    controller.push(|| sized_page(100.0, 60.0)); // B, instant
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    // Drag past the halfway commit point, the last two Moves more than the
    // 100 ms velocity window apart, so the release is no flick and the halfway
    // point alone decides it. The rig is 100 wide, so anything from 100 px/s
    // would be a flick.
    root.event(&mut state, &down(5.0, 50.0));
    root.paint(&mut scene, ft(100));
    // The steal Move itself holds progress 0 (it is measured from there, not
    // from the Down), so a further Move carries the page past the half.
    root.event(&mut state, &move_to(25.0, 50.0)); // steal
    root.paint(&mut scene, ft(200));
    root.paint(&mut scene, ft(300));
    root.event(&mut state, &move_to(90.0, 50.0)); // progress 0.65, velocity 0
    root.event(&mut state, &up(90.0, 50.0)); // >0.5 → complete

    // After settle the pop completed: only page A (height 100) remains.
    let fills = run_until_settled(&mut root, &mut app, &mut state, 300);
    assert_eq!(
        fills.len(),
        1,
        "the pop completed — stack shrank to one page"
    );
    assert!(
        (fills[0].1.height - 100.0).abs() < 1e-9,
        "the surviving page is A"
    );
    assert_eq!(
        nav_widget(&root).pages.len(),
        1,
        "the retained stack shrank"
    );
    assert!(
        nav_widget(&root).transition.is_none(),
        "the transition finalized"
    );
}

// --- An interactive edge-swipe pop honours `reduce_motion`: on its first
//     paint the popped page's preset collapses to `ReducedCrossfade`, so a
//     `Custom` fn is never called, while without `reduce_motion` the page's
//     own preset still runs. These live here (not in `transition.rs`'s test
//     module) because driving an interactive pop needs this module's
//     private test harness. See `PageTransition::Custom`'s doc comment and
//     `transition.rs`'s `custom_preset_collapses_under_reduce_motion_on_the_resolve_spec_path`
//     for the programmatic-path case. ---

fn reduced_theme() -> Box<Theme> {
    let mut reduced = Theme::neutral();
    reduced.motion.reduce_motion = true;
    Box::new(reduced)
}

#[test]
fn interactive_pop_collapses_to_crossfade_under_reduce_motion() {
    // A plain `fn` pointer can't capture, so invocation is recorded
    // through a process-static flag — fine here since this exact
    // function is only ever installed/read by this one test.
    static CALLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    fn recording_custom(_p: f64, _is_pop: bool, _size: Size) -> (Layer, Layer) {
        CALLED.store(true, std::sync::atomic::Ordering::SeqCst);
        (Layer::IDENTITY, Layer::IDENTITY)
    }

    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    root.set_theme(reduced_theme());
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));

    // Push B with a `Custom` transition (explicit duration, so the
    // collapse is attributable to `reduce_motion` alone). The push itself
    // collapses through `resolve_spec`, so the fn must not run for it.
    controller.push_with(
        || sized_page(100.0, 80.0),
        TransitionSpec::new(
            PageTransition::Custom(recording_custom),
            Timing::Duration(Duration::from_millis(80), Curve::Linear),
        ),
    );
    run_until_settled(&mut root, &mut app, &mut state, 0);
    assert!(
        !CALLED.load(std::sync::atomic::Ordering::SeqCst),
        "the programmatic push collapsed to ReducedCrossfade — Custom's fn must not run"
    );
    assert!(
        nav_widget(&root).transition.is_none(),
        "the push transition finalized before the swipe begins"
    );

    let mut scene = TransitionScene::default();
    root.event(&mut state, &down(5.0, 50.0));
    root.paint(&mut scene, ft(1000));
    root.event(&mut state, &move_to(40.0, 50.0)); // past slop -> steals
    assert!(
        nav_widget(&root).transition.is_some(),
        "an interactive pop began"
    );

    full_frame(&mut root, &mut app, &mut state, ft(1016));
    assert!(
        !CALLED.load(std::sync::atomic::Ordering::SeqCst),
        "the interactive pop collapsed to ReducedCrossfade — Custom's fn must not run"
    );
    assert_eq!(
        nav_widget(&root).transition.as_ref().map(|t| t.preset),
        Some(PageTransition::ReducedCrossfade),
        "the popped page's preset collapsed on the first paint"
    );
}

#[test]
fn interactive_pop_runs_custom_fn_without_reduce_motion() {
    static CALLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    fn recording_custom(_p: f64, _is_pop: bool, _size: Size) -> (Layer, Layer) {
        CALLED.store(true, std::sync::atomic::Ordering::SeqCst);
        (Layer::IDENTITY, Layer::IDENTITY)
    }

    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    root.set_theme(Box::new(Theme::neutral()));
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));

    controller.push_with(
        || sized_page(100.0, 80.0),
        TransitionSpec::new(
            PageTransition::Custom(recording_custom),
            Timing::Duration(Duration::from_millis(80), Curve::Linear),
        ),
    );
    run_until_settled(&mut root, &mut app, &mut state, 0);
    // The push ran the fn too; reset so only the swipe is observed.
    CALLED.store(false, std::sync::atomic::Ordering::SeqCst);

    let mut scene = TransitionScene::default();
    root.event(&mut state, &down(5.0, 50.0));
    root.paint(&mut scene, ft(1000));
    root.event(&mut state, &move_to(40.0, 50.0));
    full_frame(&mut root, &mut app, &mut state, ft(1016));
    assert!(
        CALLED.load(std::sync::atomic::Ordering::SeqCst),
        "without reduce_motion the interactive pop drives the page's own Custom preset"
    );
    assert_eq!(
        nav_widget(&root).transition.as_ref().map(|t| t.preset),
        Some(PageTransition::Custom(recording_custom)),
        "the preset is left unchanged"
    );
}

/// Push a plain page B (height 80) over A (height 100) with the swipe armed,
/// under `reduce_motion`, and return the pieces a swipe test drives.
#[allow(clippy::type_complexity)]
fn reduced_swipe_rig() -> (
    NavigatorController<SwipeResultState>,
    RenderRoot<SwipeResultState, NavigatorView<SwipeResultState>>,
    impl FnMut(&mut SwipeResultState) -> NavigatorView<SwipeResultState>,
    SwipeResultState,
) {
    let controller: NavigatorController<SwipeResultState> = NavigatorController::new();
    let mut root: RenderRoot<SwipeResultState, NavigatorView<SwipeResultState>> = RenderRoot::new();
    root.set_theme(reduced_theme());
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut SwipeResultState| {
            navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
        }
    };
    let mut state = SwipeResultState::default();
    controller.push_for_result(
        || sized_page(100.0, 80.0),
        |state: &mut SwipeResultState, _result: PopResult| {
            state.popped = true;
        },
    );
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    let mut sink = TransitionScene::default();
    root.paint(&mut sink, ft(0));
    (controller, root, app, state)
}

#[test]
fn reduced_interactive_pop_crossfade_tracks_drag() {
    let (_controller, mut root, mut app, mut state) = reduced_swipe_rig();
    let mut scene = TransitionScene::default();
    root.event(&mut state, &down(5.0, 50.0));
    root.paint(&mut scene, ft(100));

    let mut frame_at = |x: f64, t: u64| {
        root.event(&mut state, &move_to(x, 50.0));
        let mut scene = TransitionScene::default();
        root.rebuild(&mut app, &mut state);
        root.layout(Size::new(100.0, 100.0));
        root.paint(&mut scene, ft(t));
        scene.fills
    };
    // The first Move steals and holds progress 0; the drag is measured from it.
    frame_at(25.0, 108);
    let early = frame_at(45.0, 116); // progress 0.2
    let late = frame_at(85.0, 132); // progress 0.6

    for fills in [&early, &late] {
        for h in [100.0, 80.0] {
            let (origin, _, _) = fill_h(fills, h);
            assert!(
                origin.x.abs() < 1e-9 && origin.y.abs() < 1e-9,
                "a crossfade moves no page (height {h} at {origin:?})"
            );
        }
    }
    let (_, _, leaving_early) = fill_h(&early, 80.0);
    let (_, _, leaving_late) = fill_h(&late, 80.0);
    assert!(
        (leaving_early - leaving_late).abs() > 1e-3,
        "the popped page's alpha follows the drag ({leaving_early} vs {leaving_late})"
    );
}

#[test]
fn reduced_interactive_pop_commit_and_cancel_still_finalize() {
    // Commit: release past the threshold completes the pop and delivers its result.
    {
        let (_controller, mut root, mut app, mut state) = reduced_swipe_rig();
        let mut scene = TransitionScene::default();
        root.event(&mut state, &down(5.0, 50.0));
        root.paint(&mut scene, ft(100));
        // Progress is measured from the steal at x=25, so x=80 is 0.55. The
        // Moves are over 100 ms apart, so the release is no flick.
        root.event(&mut state, &move_to(25.0, 50.0));
        root.paint(&mut scene, ft(250));
        root.event(&mut state, &move_to(80.0, 50.0));
        root.paint(&mut scene, ft(260));
        root.event(&mut state, &up(80.0, 50.0));
        assert!(!state.popped, "not delivered before the swipe settles");
        for t in [300u64, 316, 332, 348, 400, 500, 800, 1200, 2000] {
            root.rebuild(&mut app, &mut state);
            root.layout(Size::new(100.0, 100.0));
            root.paint(&mut scene, ft(t));
        }
        assert!(state.popped, "the committed pop delivered its result");
        assert_eq!(nav_widget(&root).pages.len(), 1, "the stack shrank");
        assert!(nav_widget(&root).transition.is_none());
    }
    // Cancel: release below the threshold restores the page; no result.
    {
        let (_controller, mut root, mut app, mut state) = reduced_swipe_rig();
        let mut scene = TransitionScene::default();
        root.event(&mut state, &down(5.0, 50.0));
        root.paint(&mut scene, ft(200));
        root.event(&mut state, &move_to(25.0, 50.0)); // steal, progress 0
        root.event(&mut state, &move_to(50.0, 50.0)); // progress 0.25
        root.paint(&mut scene, ft(400));
        root.event(&mut state, &up(50.0, 50.0));
        for t in [500u64, 516, 532, 548, 600, 800, 1200, 2000] {
            root.rebuild(&mut app, &mut state);
            root.layout(Size::new(100.0, 100.0));
            root.paint(&mut scene, ft(t));
        }
        assert!(!state.popped, "a cancelled pop delivers no result");
        assert_eq!(nav_widget(&root).pages.len(), 2, "the page was restored");
        assert!(nav_widget(&root).transition.is_none());
    }
}

// --- The release settle of a reduced-motion interactive pop runs on the
//     reduce-motion duration, like the programmatic collapse. The default
//     settle is unchanged: `release_past_half_completes_pop` and
//     `low_progress_high_velocity_release_completes` drive it without a theme,
//     and the contrast below shows it outlasting the reduced bound. ---

/// Swipe a plain page B (height 80) to mid progress under `theme`, release,
/// and return how many ms after the first post-release frame the transition
/// finalized.
fn mid_release_finalize_ms(theme: Theme) -> u64 {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    root.set_theme(Box::new(theme));
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    controller.push(|| sized_page(100.0, 80.0));
    let _ = full_frame(&mut root, &mut app, &mut state, ft(0));
    let mut scene = TransitionScene::default();
    root.event(&mut state, &down(5.0, 50.0));
    root.paint(&mut scene, ft(100));
    // Progress is measured from the steal at x=25, so x=80 is mid drag (0.55).
    root.event(&mut state, &move_to(25.0, 50.0));
    root.event(&mut state, &move_to(80.0, 50.0));
    root.paint(&mut scene, ft(200));
    root.event(&mut state, &up(80.0, 50.0));
    let released = 216u64;
    for frame in 0..200u64 {
        let now = released + frame * 16;
        let _ = full_frame(&mut root, &mut app, &mut state, ft(now));
        let settled = nav_widget(&root)
            .transition
            .as_ref()
            .is_none_or(|t| t.settled);
        if settled {
            root.rebuild(&mut app, &mut state);
            assert!(
                nav_widget(&root).transition.is_none(),
                "a settled transition finalizes"
            );
            return now - released;
        }
    }
    panic!("the released swipe never settled");
}

#[test]
fn reduced_interactive_pop_settles_within_the_reduce_motion_duration() {
    let frame_ms = 16;
    let bound = crate::nav::transition::REDUCE_MOTION_DURATION.as_millis() as u64 + frame_ms;
    let reduced = mid_release_finalize_ms(*reduced_theme());
    assert!(
        reduced <= bound,
        "a reduced-motion release took {reduced} ms, over {bound} ms"
    );
    let animated = mid_release_finalize_ms(Theme::neutral());
    assert!(
        animated > bound,
        "the default settle spring is unchanged ({animated} ms)"
    );
}

/// A reduce-motion theme whose collapse runs for `reduced_fade` ms.
fn reduced_theme_with_fade(reduced_fade: f64) -> Theme {
    Theme::builder(*reduced_theme())
        .extension(frust_theme::MotionExtras {
            reduced_fade,
            ..frust_theme::MotionExtras::neutral()
        })
        .build()
}

#[test]
fn reduced_interactive_pop_settles_within_the_theme_reduced_fade() {
    let frame_ms = 16;
    let bound = 40 + frame_ms;
    let tuned = mid_release_finalize_ms(reduced_theme_with_fade(40.0));
    assert!(
        tuned <= bound,
        "a release under a 40 ms reduced fade took {tuned} ms, over {bound} ms"
    );
    let default = mid_release_finalize_ms(*reduced_theme());
    assert!(
        default > bound,
        "the default reduced fade is slower than the tuned one ({default} ms)"
    );
}

#[test]
fn zero_reduced_fade_settles_the_interactive_pop_without_dividing_by_zero() {
    let snapped = mid_release_finalize_ms(reduced_theme_with_fade(0.0));
    assert!(snapped <= 32, "a zero reduced fade took {snapped} ms");
}

// --- A completed swipe delivers the pop result. ---

#[test]
fn swipe_complete_delivers_result_to_callback() {
    let controller: NavigatorController<SwipeResultState> = NavigatorController::new();
    let mut root: RenderRoot<SwipeResultState, NavigatorView<SwipeResultState>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut SwipeResultState| {
            navigator(&ctrl, || SizedLeaf {
                size: Size::new(100.0, 100.0),
            })
            .pop_swipe(true)
        }
    };
    let mut state = SwipeResultState::default();

    // Push B (instant) registering a result callback fired on its pop.
    controller.push_for_result(
        || SizedLeaf {
            size: Size::new(100.0, 60.0),
        },
        |state: &mut SwipeResultState, _result: PopResult| {
            state.popped = true;
        },
    );
    let mut sink = RecordingScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut sink, FrameTime::ZERO);

    // Swipe across and release past the commit point → complete.
    root.event(&mut state, &down(5.0, 50.0));
    root.paint(&mut sink, ft(100));
    // Progress is measured from the steal at x=25, so x=80 is 0.55. The Moves
    // are over 100 ms apart, so the release is no flick.
    root.event(&mut state, &move_to(25.0, 50.0));
    root.paint(&mut sink, ft(250));
    root.event(&mut state, &move_to(80.0, 50.0));
    root.paint(&mut sink, ft(260));
    root.event(&mut state, &up(80.0, 50.0));

    // Drive to settle/finalize. The callback is queued at finalize (a
    // `BuildCtx` pass) and flushed by that same rebuild's housekeeping
    // broadcast, so it lands on the settle frame with no further input.
    assert!(!state.popped, "not delivered before the swipe settles");
    for t in [300u64, 316, 332, 348, 400, 500, 800, 1200, 2000] {
        root.rebuild(&mut app, &mut state);
        root.layout(Size::new(100.0, 100.0));
        root.paint(&mut sink, ft(t));
    }
    assert!(
        state.popped,
        "the completed swipe delivered its pop result on the settle frame's \
         rebuild, with no input event"
    );
}

// --- Release below threshold cancels; page restored exactly. ---

#[test]
fn release_below_threshold_cancels_and_restores() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    controller.push(|| sized_page(100.0, 60.0)); // B, instant
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    // Small, slow drag (well under half, low velocity) then release → cancel.
    root.event(&mut state, &down(5.0, 50.0));
    root.paint(&mut scene, ft(200));
    // Progress is measured from the steal at x=25, not from the Down.
    root.event(&mut state, &move_to(25.0, 50.0)); // steal, progress 0
    root.paint(&mut scene, ft(400));
    root.event(&mut state, &move_to(50.0, 50.0)); // progress 0.25 (< 0.5)
    root.paint(&mut scene, ft(600));
    root.event(&mut state, &up(50.0, 50.0)); // cancel

    // After settle the pop was cancelled: page B (height 60) is restored on top
    // at exact resting geometry (origin ZERO), the stack is unchanged (depth 2).
    let fills = run_until_settled(&mut root, &mut app, &mut state, 500);
    assert_eq!(
        fills.len(),
        1,
        "cancelled pop: only the opaque top page paints"
    );
    assert!(
        (fills[0].1.height - 60.0).abs() < 1e-9,
        "page B was restored on top"
    );
    assert_eq!(
        fills[0].0,
        Point::ZERO,
        "restored page sits at exact resting origin"
    );
    assert_eq!(nav_widget(&root).pages.len(), 2, "the stack is unchanged");
    assert!(
        nav_widget(&root).transition.is_none(),
        "the transition finalized"
    );
}

// --- A low-progress high-velocity release completes the pop. ---

#[test]
fn low_progress_high_velocity_release_completes() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    controller.push(|| sized_page(100.0, 60.0)); // B, instant
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    // Fast flick: x 5→45 in 20 ms ≈ 2000 px/s, 20 widths/s here, but progress
    // only 0.20 (< 0.5), measured from the steal at x=25.
    root.event(&mut state, &down(5.0, 50.0));
    root.paint(&mut scene, ft(10));
    root.event(&mut state, &move_to(25.0, 50.0)); // steal, progress 0
    root.paint(&mut scene, ft(20));
    root.event(&mut state, &move_to(45.0, 50.0)); // progress 0.20
    assert!(
        nav_widget(&root)
            .transition
            .as_ref()
            .map(|t| t.driver.value() < EDGE_SWIPE_COMMIT_PROGRESS)
            .unwrap_or(false),
        "progress is below the commit threshold at release"
    );
    root.event(&mut state, &up(45.0, 50.0)); // low progress, high velocity → complete

    let fills = run_until_settled(&mut root, &mut app, &mut state, 100);
    assert_eq!(fills.len(), 1, "the fast flick completed the pop");
    assert!(
        (fills[0].1.height - 100.0).abs() < 1e-9,
        "the surviving page is A"
    );
    assert_eq!(
        nav_widget(&root).pages.len(),
        1,
        "the stack shrank to one page"
    );
}

// --- The release rule: a flick (one width/s or more) decides by its
//     direction, otherwise the halfway point decides. ---

/// Steal a swipe, drag so the last 100 ms run from `from_x` to `to_x`, and
/// release at `to_x`. Returns the held progress and the velocity in widths/s at
/// the release, and the stack depth once settled. The rig is 100 wide and the
/// steal is at x=25, so the progress is `(to_x - 25) / 100` and the velocity
/// `(to_x - from_x) / 10`.
fn release_moving(from_x: f64, to_x: f64) -> (f64, f64, usize) {
    release_after_rest(from_x, to_x, 0)
}

/// [`release_moving`], with the finger then held at `to_x` for `rest_ms` (no
/// `Move` delivered, nothing painted) before the `Up`. The velocity returned is
/// the one the drag had before the rest.
fn release_after_rest(from_x: f64, to_x: f64, rest_ms: u64) -> (f64, f64, usize) {
    let (_controller, mut root, mut app, _) = swipe_rig(1);
    let mut scene = TransitionScene::default();
    root.event(&mut (), &down(5.0, 50.0));
    root.paint(&mut scene, ft(100));
    root.event(&mut (), &move_to(25.0, 50.0)); // steal, progress 0
    // Past the velocity window, so the two Moves below are the only samples.
    root.paint(&mut scene, ft(300));
    root.event(&mut (), &move_to(from_x, 50.0));
    root.paint(&mut scene, ft(400));
    root.event(&mut (), &move_to(to_x, 50.0));
    let progress = held_progress(&root);
    let velocity = nav_widget(&root).edge.tracker.velocity() / 100.0;
    // The finger rests: no `Move` is delivered and nothing is painted. The
    // shell dates the `Up` by moving the input clock forward as it arrives.
    if rest_ms > 0 {
        root.advance_input_time(ft(400 + rest_ms));
    }
    root.event(&mut (), &up(to_x, 50.0));
    run_until_settled(&mut root, &mut app, &mut (), 500);
    assert!(nav_widget(&root).transition.is_none(), "finalized");
    (progress, velocity, nav_widget(&root).pages.len())
}

/// Assert [`release_moving`] released at `progress` and `velocity` and left
/// `depth` pages.
fn assert_release(from_x: f64, to_x: f64, progress: f64, velocity: f64, depth: usize) {
    let (held, v, pages) = release_moving(from_x, to_x);
    assert!((held - progress).abs() < 1e-9, "released at {held}");
    assert!((v - velocity).abs() < 1e-9, "released at {v} widths/s");
    assert_eq!(pages, depth, "pages left after the release");
}

#[test]
fn a_rightward_flick_below_half_completes_the_pop() {
    assert_release(43.0, 55.0, 0.3, 1.2, 1);
}

#[test]
fn a_slow_rightward_release_below_half_cancels() {
    assert_release(50.0, 55.0, 0.3, 0.5, 2);
}

#[test]
fn a_release_at_exactly_one_width_per_second_is_a_flick() {
    assert_release(45.0, 55.0, 0.3, 1.0, 1);
}

#[test]
fn a_leftward_flick_past_half_cancels() {
    assert_release(107.0, 95.0, 0.7, -1.2, 2);
}

#[test]
fn a_nearly_still_release_past_half_completes_the_pop() {
    assert_release(94.5, 95.0, 0.7, 0.05, 1);
}

// --- A finger that rests before lifting is no flick: the halfway point
//     decides, not the speed it had before the rest. ---

#[test]
fn a_rightward_drag_held_still_below_half_cancels() {
    let (held, v, pages) = release_after_rest(43.0, 55.0, 160);
    assert!((held - 0.3).abs() < 1e-9, "released at {held}");
    assert!(v >= 1.0, "the drag was at flick speed before the rest: {v}");
    assert_eq!(pages, 2, "the rest ended the flick, so the pop cancels");
}

#[test]
fn a_leftward_nudge_held_still_past_half_completes() {
    let (held, v, pages) = release_after_rest(107.0, 95.0, 160);
    assert!((held - 0.7).abs() < 1e-9, "released at {held}");
    assert!(
        v <= -1.0,
        "the nudge was at flick speed before the rest: {v}"
    );
    assert_eq!(pages, 1, "the rest ended the flick, so the pop completes");
}

/// A held swipe paints only when something changes: its samples are dated by
/// the event pass's input clock, so a resting finger needs no frames.
#[test]
fn a_held_swipe_requests_no_frame_while_the_finger_rests() {
    let (_controller, mut root, mut app, _) = swipe_rig(1);
    let (_, at_rest) = full_frame(&mut root, &mut app, &mut (), ft(16));
    assert!(!at_rest, "a resting navigator requests no frame");

    hold_swipe(&mut root, &mut app);
    assert!(nav_widget(&root).edge.active, "the swipe is driving");
    for t in [144, 160, 400, 2_000] {
        let (_, needs_frame) = full_frame(&mut root, &mut app, &mut (), ft(t));
        assert!(!needs_frame, "the held swipe requested a frame at {t} ms");
    }

    root.event(&mut (), &up(40.0, 50.0));
    run_until_settled(&mut root, &mut app, &mut (), 2_016);
    assert!(nav_widget(&root).transition.is_none(), "finalized");
    let (_, after) = full_frame(&mut root, &mut app, &mut (), ft(10_000));
    assert!(!after, "the settled navigator requests no frame");
}

// --- A system Cancel mid-drag takes the cancel path (page restored). ---

#[test]
fn system_cancel_mid_drag_cancels_pop() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    controller.push(|| sized_page(100.0, 60.0)); // B, instant
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    // Steal an interactive pop, then a system Cancel arrives mid-drag: the pop
    // cancels and the page is restored (no application-state access — a Cancel
    // arm must never touch state).
    root.event(&mut state, &down(5.0, 50.0));
    root.paint(&mut scene, ft(100));
    root.event(&mut state, &move_to(25.0, 50.0)); // steal, progress 0
    root.event(&mut state, &move_to(90.0, 50.0)); // progress 0.65
    assert!(nav_widget(&root).edge.active, "the swipe is driving");
    root.paint(&mut scene, ft(200));
    root.event(&mut state, &cancel_ev(90.0, 50.0)); // system gesture steal
    assert!(
        !nav_widget(&root).edge.active,
        "the cancel released the drive"
    );

    // After settle the pop was cancelled: page B is restored on top (depth 2).
    let fills = run_until_settled(&mut root, &mut app, &mut state, 300);
    assert_eq!(
        fills.len(),
        1,
        "cancelled pop leaves the opaque top painting"
    );
    assert!(
        (fills[0].1.height - 60.0).abs() < 1e-9,
        "page B was restored"
    );
    assert_eq!(nav_widget(&root).pages.len(), 2, "the stack is unchanged");
}

// --- A non-edge drag never arms the gesture. ---

#[test]
fn non_edge_down_never_arms() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    controller.push(|| sized_page(100.0, 60.0));
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    // A Down well inside the page (x=50, past the ~20px edge zone) never arms.
    root.event(&mut state, &down(50.0, 50.0));
    assert!(
        !nav_widget(&root).edge.armed,
        "a non-edge Down does not arm"
    );
    root.paint(&mut scene, ft(16));
    root.event(&mut state, &move_to(90.0, 50.0)); // large rightward drag
    assert!(
        !nav_widget(&root).edge.active,
        "no steal from a non-edge drag"
    );
    assert!(
        nav_widget(&root).transition.is_none(),
        "no interactive pop began"
    );
}

// --- A vertical drag starting in the edge zone stays with the
//     page (a ScrollView child scrolls normally). ---

#[test]
fn vertical_drag_in_edge_zone_stays_with_page() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let moves = Rc::new(Cell::new(0u32));
    let cancelled = Rc::new(Cell::new(false));
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    {
        let m = moves.clone();
        let c = cancelled.clone();
        controller.push(move || drag_probe_page(&m, &c));
    }
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    // Down in the edge zone (arms), then a vertical drag: the arm releases and
    // the page keeps the gesture — the child keeps receiving moves, no Cancel.
    root.event(&mut state, &down(5.0, 30.0));
    assert!(nav_widget(&root).edge.armed, "edge-zone Down arms");
    root.paint(&mut scene, ft(16));
    root.event(&mut state, &move_to(5.0, 70.0)); // vertical → disarm, yield
    root.paint(&mut scene, ft(32));
    root.event(&mut state, &move_to(5.0, 100.0)); // stays with the page

    assert!(
        !cancelled.get(),
        "a vertical drag never steals from the page"
    );
    assert!(moves.get() >= 1, "the page keeps receiving the drag moves");
    assert!(
        !nav_widget(&root).edge.active,
        "no interactive pop for a vertical drag"
    );
    assert!(nav_widget(&root).transition.is_none());
}

// --- Once the navigator has taken the swipe, a vertical wander of the finger
//     must not hand the gesture to a scroll surface around the navigator. ---

/// A navigator taller than the viewport inside a vertical scroll view, one
/// page pushed. Returns the controller, the scroll controller and the root.
type ScrollApp = Box<dyn FnMut(&mut ()) -> crate::ScrollView<()>>;
type ScrollRoot = RenderRoot<(), crate::ScrollView<()>>;

fn swipe_in_scroll_rig() -> (
    NavigatorController<()>,
    crate::ScrollController,
    ScrollRoot,
    ScrollApp,
) {
    let controller: NavigatorController<()> = NavigatorController::new();
    let scroll = crate::ScrollController::new();
    let mut app: ScrollApp = {
        let (ctrl, scroll) = (controller.clone(), scroll.clone());
        Box::new(move |_: &mut ()| {
            crate::scroll_view(
                crate::SizedBox::<()>(None, Some(300.0))
                    .child(navigator(&ctrl, || sized_page(100.0, 300.0)).pop_swipe(true)),
            )
            .controller(scroll.clone())
        })
    };
    controller.push(|| sized_page(100.0, 280.0));
    let mut root = RenderRoot::new();
    root.rebuild(&mut app, &mut ());
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut TransitionScene::default(), ft(0));
    (controller, scroll, root, app)
}

#[test]
fn a_swipe_that_curves_vertically_stays_with_the_navigator() {
    let (controller, scroll, mut root, mut app) = swipe_in_scroll_rig();
    let mut scene = TransitionScene::default();
    assert_eq!(controller.depth(), 2);

    root.event(&mut (), &down(5.0, 20.0));
    root.paint(&mut scene, ft(100));
    root.event(&mut (), &move_to(25.0, 22.0)); // steal: rightward past the slop
    root.paint(&mut scene, ft(300));
    // The finger keeps going right but drifts well past the slop vertically,
    // both ways, as a hand does.
    root.event(&mut (), &move_to(50.0, 60.0));
    root.paint(&mut scene, ft(316));
    root.event(&mut (), &move_to(70.0, 95.0));
    root.paint(&mut scene, ft(332));
    root.event(&mut (), &move_to(90.0, 30.0)); // progress 0.65
    assert_eq!(scroll.offset(), 0.0, "the scroll surface took the drag");

    // Rest past the velocity window, then lift: past half way, so it pops.
    root.paint(&mut scene, ft(600));
    root.event(&mut (), &up(90.0, 30.0));
    for t in (616..1_600).step_by(16) {
        root.rebuild(&mut app, &mut ());
        root.layout(Size::new(100.0, 100.0));
        root.paint(&mut scene, ft(t));
    }
    assert_eq!(
        controller.depth(),
        1,
        "the swipe was taken from the navigator"
    );
    assert_eq!(scroll.offset(), 0.0, "the scroll surface moved");
}

/// After a swipe ends, the scroll surface around the navigator scrolls again.
#[test]
fn the_scroll_surface_scrolls_again_after_a_swipe() {
    let (_controller, scroll, mut root, mut app) = swipe_in_scroll_rig();
    let mut scene = TransitionScene::default();
    root.event(&mut (), &down(5.0, 20.0));
    root.paint(&mut scene, ft(100));
    root.event(&mut (), &move_to(25.0, 22.0));
    root.paint(&mut scene, ft(300));
    root.event(&mut (), &move_to(40.0, 22.0));
    root.paint(&mut scene, ft(600));
    root.event(&mut (), &up(40.0, 22.0)); // below half, slow: cancels
    for t in (616..1_600).step_by(16) {
        root.rebuild(&mut app, &mut ());
        root.layout(Size::new(100.0, 100.0));
        root.paint(&mut scene, ft(t));
    }

    root.event(&mut (), &down(50.0, 90.0));
    root.paint(&mut scene, ft(1_700));
    root.event(&mut (), &move_to(50.0, 40.0));
    root.paint(&mut scene, ft(1_716));
    root.event(&mut (), &move_to(50.0, 20.0));
    assert!(
        scroll.offset() > 0.0,
        "a later vertical drag did not scroll"
    );
}

// --- A depth-1 stack disables the gesture. ---

#[test]
fn depth_one_stack_disables_gesture() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    // A single-page stack: an edge Down never arms (nothing to pop back to).
    root.event(&mut state, &down(5.0, 50.0));
    assert!(!nav_widget(&root).edge.armed, "depth-1 stack: no arm");
    root.paint(&mut scene, ft(16));
    root.event(&mut state, &move_to(60.0, 50.0));
    assert!(
        nav_widget(&root).transition.is_none(),
        "no interactive pop at depth 1"
    );
}

// --- Regression: a programmatic instant pop between an edge-swipe arm
//     and its steal must not empty the page stack. The arm is captured at
//     depth 2; a default (non-animated) pop applied at the next rebuild
//     shrinks the stack to the root page and never runs a transition (so the
//     `finalize_transition` arm-clearing never fires); a decisive rightward
//     Move must then NOT steal an interactive pop against the now-depth-1
//     stack — which, in a release build (where `begin_interactive_pop`'s only
//     depth guard is a compiled-out `debug_assert!`), would pop the root page
//     and leave zero pages. ---

#[test]
fn programmatic_pop_between_arm_and_steal_does_not_empty_stack() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    controller.push(|| sized_page(100.0, 60.0)); // B, instant → depth 2
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    // Arm the gesture on an edge Down at depth 2.
    root.event(&mut state, &down(5.0, 50.0));
    assert!(
        nav_widget(&root).edge.armed,
        "an edge-zone Down arms at depth 2"
    );

    // A programmatic instant (default non-animated) pop lands at the next
    // rebuild, shrinking the stack to the root page — and disarming the stale
    // edge gesture as a structural mutation, with no transition to clear it.
    controller.pop();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(16));
    assert_eq!(
        nav_widget(&root).pages.len(),
        1,
        "the pop shrank the stack to the root page"
    );
    assert!(
        !nav_widget(&root).edge.armed,
        "the structural pop disarmed the stale edge gesture"
    );

    // A decisive rightward Move past the slop must NOT steal an interactive
    // pop on the now-depth-1 stack (which would empty it).
    root.event(&mut state, &move_to(60.0, 50.0));
    assert!(
        nav_widget(&root).transition.is_none(),
        "no interactive pop was stolen on the depth-1 stack"
    );
    assert_eq!(
        nav_widget(&root).pages.len(),
        1,
        "the root page is intact — the stack was never emptied"
    );
    assert!(
        !nav_widget(&root).edge.armed,
        "the stale arm did not survive"
    );
}

// --- Pop-swipe defaults on for the iOS-push preset. ---

#[test]
fn pop_swipe_defaults_on_for_ios_preset() {
    // Default transition IosPush → gesture enabled without an explicit flag.
    let ios = NavigatorController::<()>::new();
    let mut root_ios: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app_ios = {
        let ctrl = ios.clone();
        move |_: &mut ()| {
            navigator(&ctrl, || sized_page(10.0, 10.0))
                .transition(TransitionSpec::duration(PageTransition::IosPush))
        }
    };
    let mut s = ();
    root_ios.rebuild(&mut app_ios, &mut s);
    assert!(
        nav_widget(&root_ios).pop_swipe_enabled,
        "iOS-push default enables the pop-swipe"
    );

    // Default transition NONE → gesture off unless explicitly enabled.
    let plain = NavigatorController::<()>::new();
    let mut root_plain: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app_plain = {
        let ctrl = plain.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(10.0, 10.0))
    };
    let mut s2 = ();
    root_plain.rebuild(&mut app_plain, &mut s2);
    assert!(
        !nav_widget(&root_plain).pop_swipe_enabled,
        "the default (instant) preset leaves the pop-swipe off"
    );
}

// ---------------------------------------------------------------------
// Gesture policy: BackPolicy arm gate, per-route/platform pop_swipe
// resolution, and R-B3-inner (innermost-first swipe claiming).
// ---------------------------------------------------------------------

/// Downcast a page's own `ChildPod` widget to `&NavigatorWidget<S>` — the
/// nested-navigator analog of [`nav_widget`], for R-B3-inner tests that
/// must inspect an INNER navigator's private edge state directly (its
/// `NavigatorController` exposes `depth`/`transition`/`back_interest`,
/// none of which distinguish "armed" from "never tried"). `AnyView`'s
/// erasure keeps the concrete widget type reachable through
/// `ChildPod::widget` with no extra unwrap layer (see `AnyView::Element`'s
/// doc), so this holds whenever a page's view is a bare
/// `navigator(...)`/`overlay_host(...)` call with no wrapping container.
/// Panics otherwise.
///
/// `authoring::build_child`'s `ChildPod` stores an `AnyView`'s element
/// **double-boxed** (its own doc comment: "so a later `rebuild_child` can
/// recover it as `&mut Box<dyn Widget>`"), so `pod.widget()`'s concrete
/// runtime type is `Box<dyn Widget>` wrapping the real widget, not the
/// real widget directly — one extra downcast layer versus `nav_widget`'s
/// root pod, which the tree's own `insert_root` stores single-boxed.
fn inner_nav_widget<S: 'static>(outer: &NavigatorWidget<S>) -> &NavigatorWidget<S> {
    let top = outer.pages.last().expect("outer has a top page");
    let boxed = (top.pod.widget() as &dyn Any)
        .downcast_ref::<Box<dyn Widget>>()
        .expect("AnyView-erased page: double-boxed ChildPod element");
    (boxed.as_ref() as &dyn Any)
        .downcast_ref::<NavigatorWidget<S>>()
        .expect("outer's top page hosts a nested NavigatorWidget directly")
}

// --- §4.1: BackPolicy gates the arm — Pop arms, DismissAnimated/Veto
//     refuse (arm-refusal, not a dismiss-signal bump). ---

#[test]
fn pop_policy_top_arms_the_gesture() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    controller.push(|| sized_page(100.0, 60.0)); // default BackPolicy::Pop
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    root.event(&mut state, &down(5.0, 50.0));
    assert!(
        nav_widget(&root).edge.armed,
        "the ordinary Pop policy still arms"
    );
}

#[test]
fn dismiss_animated_top_never_arms_the_gesture() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    let dismiss_signal = Rc::new(Cell::new(0u64));
    {
        let signal = dismiss_signal.clone();
        controller.push_with_options(
            || sized_page(100.0, 60.0),
            PushOptions::opaque()
                .back(BackPolicy::DismissAnimated)
                .dismiss_signal(signal),
        );
    }
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    // A left-edge Down over a poppable stack whose top is DismissAnimated
    // must not arm — a swipe scrubs a real pop in reverse, and this page
    // does not pop on back.
    root.event(&mut state, &down(5.0, 50.0));
    assert!(
        !nav_widget(&root).edge.armed,
        "a DismissAnimated top refuses to arm"
    );
    root.paint(&mut scene, ft(16));
    root.event(&mut state, &move_to(60.0, 50.0));
    assert!(
        nav_widget(&root).transition.is_none(),
        "no interactive pop began"
    );
    assert_eq!(
        dismiss_signal.get(),
        0,
        "arm-refusal, not a dismiss-signal bump — refusing to arm leaves the \
         whole pointer stream with the page instead of stealing and staging \
         a lying scrub"
    );
}

#[test]
fn veto_top_never_arms_the_gesture() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    controller.push_with_options(
        || sized_page(100.0, 60.0),
        PushOptions::opaque().back(BackPolicy::Veto),
    );
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    root.event(&mut state, &down(5.0, 50.0));
    assert!(!nav_widget(&root).edge.armed, "a Veto top refuses to arm");
}

// --- Steal-site re-check (§4.1): mirrors the existing depth-recheck
//     regression above — a DismissAnimated push landing between the arm's
//     Down and the decisive Move must retract the arm end-to-end. ---

#[test]
fn dismiss_animated_push_between_arm_and_move_disarms_at_the_steal_site() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    controller.push(|| sized_page(100.0, 60.0)); // B, Pop — depth 2
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    // Arm against B's Pop policy.
    root.event(&mut state, &down(5.0, 50.0));
    assert!(nav_widget(&root).edge.armed, "arms against B's Pop policy");

    // A DismissAnimated page lands on top before the decisive Move — the
    // stack stays poppable (now depth 3), but the CURRENT top's policy
    // changed underneath the stale arm.
    let dismiss_signal = Rc::new(Cell::new(0u64));
    {
        let signal = dismiss_signal.clone();
        controller.push_with_options(
            || sized_page(100.0, 40.0),
            PushOptions::opaque()
                .back(BackPolicy::DismissAnimated)
                .dismiss_signal(signal),
        );
    }
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    assert_eq!(
        nav_widget(&root).pages.len(),
        3,
        "now poppable to a DismissAnimated top"
    );

    // The decisive rightward Move must NOT steal.
    root.paint(&mut scene, ft(16));
    root.event(&mut state, &move_to(60.0, 50.0));
    assert!(
        nav_widget(&root).transition.is_none(),
        "the stale arm did not steal against the new DismissAnimated top"
    );
    assert_eq!(
        nav_widget(&root).pages.len(),
        3,
        "the stack is untouched — no steal, no pop"
    );
    assert_eq!(dismiss_signal.get(), 0);
}

// --- §4.3: platform_pop_swipe's second slot resolves navigator explicit
//     > platform > preset. ---

#[test]
fn platform_pop_swipe_resolution_order() {
    // Platform slot set, no explicit override → platform beats the
    // preset-derived default.
    let platform_on: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = platform_on.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(10.0, 10.0)).platform_pop_swipe(true)
    };
    root.rebuild(&mut app, &mut ());
    assert!(
        nav_widget(&root).pop_swipe_enabled,
        "the platform slot beats the (off) preset-derived default"
    );

    // An explicit navigator override beats a contradicting platform slot.
    let explicit_wins: NavigatorController<()> = NavigatorController::new();
    let mut root2: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app2 = {
        let ctrl = explicit_wins.clone();
        move |_: &mut ()| {
            navigator(&ctrl, || sized_page(10.0, 10.0))
                .platform_pop_swipe(true)
                .pop_swipe(false)
        }
    };
    root2.rebuild(&mut app2, &mut ());
    assert!(
        !nav_widget(&root2).pop_swipe_enabled,
        "an explicit navigator override outranks the platform slot"
    );

    // `overlay_host`'s explicit `pop_swipe(false)` outranks the platform
    // slot the same way, unconditionally — an edge swipe must never
    // dismiss an overlay, on any platform.
    let host: NavigatorController<()> = NavigatorController::new();
    let host_view = overlay_host(&host, || sized_page(10.0, 10.0)).platform_pop_swipe(true);
    assert!(
        !host_view.resolve_pop_swipe(),
        "overlay_host still refuses even with the platform slot set"
    );
}

// --- §4.4: PushOptions::pop_swipe rides the options as a per-route
//     override, outranking everything else. ---

#[test]
fn push_options_pop_swipe_overrides_the_navigators_resolved_default() {
    // Navigator resolves OFF (no platform slot, NONE preset), but the
    // pushed page opts in explicitly — the highest-ranked slot.
    let opt_in: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = opt_in.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0))
    };
    let mut state = ();
    opt_in.push_with_options(
        || sized_page(100.0, 60.0),
        PushOptions::opaque().pop_swipe(true),
    );
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));
    assert!(
        !nav_widget(&root).pop_swipe_enabled,
        "the navigator's own resolved default is off"
    );
    root.event(&mut state, &down(5.0, 50.0));
    assert!(
        nav_widget(&root).edge.armed,
        "the page's own pop_swipe(true) override wins"
    );

    // The opposite: navigator resolves ON, page opts out.
    let opt_out: NavigatorController<()> = NavigatorController::new();
    let mut root2: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app2 = {
        let ctrl = opt_out.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state2 = ();
    opt_out.push_with_options(
        || sized_page(100.0, 60.0),
        PushOptions::opaque().pop_swipe(false),
    );
    let mut scene2 = TransitionScene::default();
    root2.rebuild(&mut app2, &mut state2);
    root2.layout(Size::new(100.0, 100.0));
    root2.paint(&mut scene2, ft(0));
    assert!(
        nav_widget(&root2).pop_swipe_enabled,
        "navigator resolves on"
    );
    root2.event(&mut state2, &down(5.0, 50.0));
    assert!(
        !nav_widget(&root2).edge.armed,
        "the page's own pop_swipe(false) override wins"
    );
}

// --- §4.2, R-B3-inner: innermost-first swipe claiming. ---

#[test]
fn r_b3_inner_single_navigator_is_unaffected_and_still_steals() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app = {
        let ctrl = controller.clone();
        move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true)
    };
    let mut state = ();
    controller.push(|| sized_page(100.0, 60.0));
    let mut scene = TransitionScene::default();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(0));

    root.event(&mut state, &down(2.0, 50.0));
    assert!(nav_widget(&root).edge.armed, "arms as before R-B3-inner");
    assert!(
        !nav_widget(&root).edge.inner_claimed,
        "no navigator below it, so nothing claims — the degenerate \
         single-navigator case `inner_claimed == false` always holds"
    );

    root.paint(&mut scene, ft(16));
    root.event(&mut state, &move_to(60.0, 50.0));
    assert!(
        nav_widget(&root).transition.is_some(),
        "with no claim, the navigator steals exactly as before R-B3-inner"
    );
}

#[test]
fn r_b3_inner_both_arm_on_down_and_the_outer_defers_at_move() {
    let outer: NavigatorController<()> = NavigatorController::new();
    let inner: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app: AppLogic = {
        let outer_c = outer.clone();
        Box::new(move |_: &mut ()| navigator(&outer_c, || sized_page(100.0, 100.0)).pop_swipe(true))
    };
    let mut state = ();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));

    // The outer's root is a plain leaf; push a page that hosts the inner
    // navigator DIRECTLY (no wrapping container) — the outer becomes
    // poppable while that page stays current.
    {
        let inner_c = inner.clone();
        outer.push(move || navigator(&inner_c, || sized_page(100.0, 100.0)).pop_swipe(true));
    }
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    assert_eq!(outer.depth(), 2, "outer is now poppable");

    // The inner navigator must ALSO be poppable to legitimately arm.
    inner.push(|| sized_page(100.0, 100.0));
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    assert_eq!(inner.depth(), 2, "inner is now poppable too");

    let mut scene = TransitionScene::default();
    root.paint(&mut scene, ft(0));

    // A single left-edge Down: BOTH navigators arm — mechanism, not a bug
    // (the outer forwards it through `route_top`, so the inner's own
    // `event_at` runs underneath and arms independently).
    root.event(&mut state, &down(2.0, 50.0));
    assert!(nav_widget(&root).edge.armed, "outer arms on Down");
    assert!(
        inner_nav_widget(nav_widget(&root)).edge.armed,
        "inner ALSO arms on the same Down"
    );
    assert!(
        nav_widget(&root).edge.inner_claimed,
        "the outer recorded the inner's claim"
    );

    // The decisive Move: the outer's steal branch defers to the claim; the
    // inner's steals instead.
    root.paint(&mut scene, ft(16));
    root.event(&mut state, &move_to(60.0, 50.0));
    assert!(
        nav_widget(&root).transition.is_none(),
        "the outer did NOT steal — it deferred to the inner"
    );
    assert!(
        !nav_widget(&root).edge.armed,
        "the outer's own arm was dropped at the defer"
    );
    assert!(
        inner_nav_widget(nav_widget(&root)).transition.is_some(),
        "the inner DID steal and began its own interactive pop"
    );
}

#[test]
fn r_b3_inner_three_level_chain_defers_to_the_innermost() {
    let outer: NavigatorController<()> = NavigatorController::new();
    let middle: NavigatorController<()> = NavigatorController::new();
    let inner: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app: AppLogic = {
        let outer_c = outer.clone();
        Box::new(move |_: &mut ()| navigator(&outer_c, || sized_page(100.0, 100.0)).pop_swipe(true))
    };
    let mut state = ();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));

    // outer → middle: middle hosted directly on outer's pushed top page.
    {
        let middle_c = middle.clone();
        outer.push(move || navigator(&middle_c, || sized_page(100.0, 100.0)).pop_swipe(true));
    }
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    assert_eq!(outer.depth(), 2);

    // middle → inner: inner hosted directly on middle's pushed top page.
    {
        let inner_c = inner.clone();
        middle.push(move || navigator(&inner_c, || sized_page(100.0, 100.0)).pop_swipe(true));
    }
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    assert_eq!(middle.depth(), 2);

    // inner needs its own depth 2 to legitimately arm.
    inner.push(|| sized_page(100.0, 100.0));
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    assert_eq!(inner.depth(), 2);

    let mut scene = TransitionScene::default();
    root.paint(&mut scene, ft(0));

    root.event(&mut state, &down(2.0, 50.0));
    {
        let outer_w = nav_widget(&root);
        assert!(outer_w.edge.armed, "outer arms");
        let middle_w = inner_nav_widget(outer_w);
        assert!(middle_w.edge.armed, "middle arms");
        let inner_w = inner_nav_widget(middle_w);
        assert!(inner_w.edge.armed, "inner arms");
        assert!(
            outer_w.edge.inner_claimed,
            "outer's claim propagated up from below"
        );
        assert!(
            middle_w.edge.inner_claimed,
            "middle's own claim recorded from inner, one level at a time"
        );
    }

    root.paint(&mut scene, ft(16));
    root.event(&mut state, &move_to(60.0, 50.0));
    {
        let outer_w = nav_widget(&root);
        assert!(outer_w.transition.is_none(), "outer deferred");
        let middle_w = inner_nav_widget(outer_w);
        assert!(middle_w.transition.is_none(), "middle deferred too");
        let inner_w = inner_nav_widget(middle_w);
        assert!(inner_w.transition.is_some(), "only the innermost stole");
    }
}

#[test]
fn r_b3_inner_claim_clears_on_cancel_so_a_later_swipe_works() {
    let outer: NavigatorController<()> = NavigatorController::new();
    let inner: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    let mut app: AppLogic = {
        let outer_c = outer.clone();
        Box::new(move |_: &mut ()| navigator(&outer_c, || sized_page(100.0, 100.0)).pop_swipe(true))
    };
    let mut state = ();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));

    {
        let inner_c = inner.clone();
        outer.push(move || navigator(&inner_c, || sized_page(100.0, 100.0)).pop_swipe(true));
    }
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));

    inner.push(|| sized_page(100.0, 100.0));
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));

    let mut scene = TransitionScene::default();
    root.paint(&mut scene, ft(0));

    // Arm both, then a system Cancel arrives before any decisive Move —
    // e.g. a platform gesture stole the whole pointer stream.
    root.event(&mut state, &down(2.0, 50.0));
    assert!(
        nav_widget(&root).edge.inner_claimed,
        "the outer recorded the inner's claim"
    );
    root.event(&mut state, &cancel_ev(2.0, 50.0));
    assert!(
        !nav_widget(&root).edge.armed,
        "Cancel releases the outer's own arm"
    );
    assert!(
        !nav_widget(&root).edge.inner_claimed,
        "and clears the R-B3-inner claim with the rest of the edge state — \
         not left stale for whatever swipe comes next"
    );

    // A LATER, independent swipe — the inner popped back to depth 1, so it
    // no longer arms — must steal normally at the outer.
    inner.pop();
    root.rebuild(&mut app, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut scene, ft(32));

    root.event(&mut state, &down(2.0, 50.0));
    assert!(nav_widget(&root).edge.armed, "outer re-arms");
    assert!(
        !nav_widget(&root).edge.inner_claimed,
        "the inner (now depth 1) does not arm, so nothing claims this time"
    );
    root.paint(&mut scene, ft(48));
    root.event(&mut state, &move_to(60.0, 50.0));
    assert!(
        nav_widget(&root).transition.is_some(),
        "the later swipe steals normally — not blocked by a stale claim"
    );
}

// ---------------------------------------------------------------------
// Headless reproduction of the playground Tabs page's navigator: the edge
// swipe in a full-width navigator and in one inset from the screen's left
// edge. The fixture mirrors the page: the facade's `navigator` (a plain
// navigator with `platform_pop_swipe(cfg!(target_os = "ios"))`, no explicit
// `pop_swipe`, no default transition) with pages pushed through the plain
// `push` (default options: instant transition, `BackPolicy::Pop`), three
// levels deep, optionally under `Padding(16)`.
// ---------------------------------------------------------------------

/// The logical screen size the tabs fixtures lay out against.
const TABS_SCREEN: Size = Size::new(390.0, 600.0);
/// The padding the Tabs page puts around its navigators, in points.
const TABS_INSET: f64 = 16.0;

type TabsRoot = RenderRoot<(), crate::PaddingView<()>>;
type TabsApp = Box<dyn FnMut(&mut ()) -> crate::PaddingView<()>>;

/// A page shaped like the playground's: content inset by 12 points, so a press
/// near the page's left edge lands on no hit-testing widget.
fn tabs_page() -> impl View<()> {
    crate::Padding(
        crate::EdgeInsets::all(12.0),
        sized_page(TABS_SCREEN.width, TABS_SCREEN.height),
    )
}

/// A navigator at depth 3, inside `Padding(inset)`, with the platform slot set
/// to `platform_pop_swipe` (`true` is what the facade sets on iOS) and the
/// back-swipe left otherwise unconfigured.
fn tabs_fixture(
    inset: f64,
    platform_pop_swipe: bool,
) -> (NavigatorController<()>, TabsRoot, TabsApp) {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: TabsRoot = RenderRoot::new();
    let mut app: TabsApp = {
        let ctrl = controller.clone();
        Box::new(move |_: &mut ()| {
            crate::Padding(
                crate::EdgeInsets::all(inset),
                navigator(&ctrl, tabs_page).platform_pop_swipe(platform_pop_swipe),
            )
        })
    };
    controller.push(tabs_page);
    controller.push(tabs_page);
    tabs_frame(&mut root, &mut app, 0);
    assert_eq!(controller.depth(), 3, "fixture starts at depth 3");
    (controller, root, app)
}

/// One rebuild/layout/paint frame at `ms`; returns whether another is wanted.
fn tabs_frame(root: &mut TabsRoot, app: &mut TabsApp, ms: u64) -> bool {
    root.rebuild(app, &mut ());
    root.layout(TABS_SCREEN);
    root.paint(&mut TransitionScene::default(), ft(ms))
        .needs_frame
}

/// Run `f` on the navigator nested under the root padding.
fn with_tabs_nav<R>(root: &TabsRoot, f: impl FnOnce(&NavigatorWidget<()>) -> R) -> R {
    let id = root.root_id().expect("root built");
    let mut out = None;
    let mut f = Some(f);
    root.tree()
        .pod(id)
        .expect("root pod")
        .widget()
        .visit_children(&mut |child| {
            let boxed = (child.widget() as &dyn Any)
                .downcast_ref::<Box<dyn Widget>>()
                .expect("AnyView-erased child: double-boxed ChildPod element");
            let nav = (boxed.as_ref() as &dyn Any)
                .downcast_ref::<NavigatorWidget<()>>()
                .expect("the padding hosts the navigator directly");
            out = Some((f.take().expect("one child"))(nav));
        });
    out.expect("padding has a child")
}

/// A finger drag along `y = 300`: Down at `x0`, `STEPS` Moves to `x1` spread
/// over ~200 ms (a paint before each event so the navigator sees the frame
/// time), Up at `x1`, then frames until the tree stops asking for more.
/// Returns the stack depth after it settles.
fn tabs_drag(root: &mut TabsRoot, app: &mut TabsApp, x0: f64, x1: f64) -> usize {
    const STEPS: u64 = 12;
    let mut state = ();
    let mut now = 1000;
    tabs_frame(root, app, now);
    root.event(&mut state, &down(x0, 300.0));
    for i in 1..=STEPS {
        now += 200 / STEPS;
        tabs_frame(root, app, now);
        let x = x0 + (x1 - x0) * i as f64 / STEPS as f64;
        root.event(&mut state, &move_to(x, 300.0));
    }
    now += 16;
    tabs_frame(root, app, now);
    root.event(&mut state, &up(x1, 300.0));
    for _ in 0..500 {
        now += 16;
        if !tabs_frame(root, app, now) {
            break;
        }
    }
    with_tabs_nav(root, |nav| nav.pages.len())
}

// --- (1) Full-width navigator: a drag from x = 5 pops one level. ---

#[test]
fn tabs_full_width_edge_drag_pops_one_level() {
    let (controller, mut root, mut app) = tabs_fixture(0.0, true);
    assert!(with_tabs_nav(&root, |nav| nav.swipe_armable()));
    let depth = tabs_drag(&mut root, &mut app, 5.0, 300.0);
    assert_eq!(depth, 2, "the swipe popped one level");
    assert_eq!(controller.depth(), 2);
}

// --- (2) Navigator inset 16 points: drags that start at parent x = 18 and
//     24 land 2 and 8 points inside the navigator, in its zone. ---

#[test]
fn tabs_inset_navigator_pops_from_inside_the_zone() {
    for start in [18.0, 24.0] {
        let (controller, mut root, mut app) = tabs_fixture(TABS_INSET, true);
        let depth = tabs_drag(&mut root, &mut app, start, 300.0);
        assert_eq!(depth, 2, "a drag from parent x = {start} popped one level");
        assert_eq!(controller.depth(), 2);
    }
}

// --- (3) The same drag from parent x = 1, outside the inset navigator. ---

#[test]
fn tabs_inset_navigator_ignores_a_drag_starting_outside_it() {
    let (controller, mut root, mut app) = tabs_fixture(TABS_INSET, true);
    let depth = tabs_drag(&mut root, &mut app, 1.0, 300.0);
    assert_eq!(
        depth, 3,
        "a drag from parent x = 1 never reaches the navigator"
    );
    assert_eq!(controller.depth(), 3);
}

// --- (4) The Tabs page's options only arm on a platform whose facade sets the
//     platform slot (iOS). Everywhere else the resolved default is off. ---

#[test]
fn tabs_options_do_not_arm_when_the_platform_slot_is_off() {
    let (controller, mut root, mut app) = tabs_fixture(0.0, false);
    assert!(
        !with_tabs_nav(&root, |nav| nav.pop_swipe_enabled),
        "no explicit pop_swipe, platform slot off, instant preset: resolved off"
    );
    assert!(
        !with_tabs_nav(&root, |nav| nav.swipe_armable()),
        "swipe_armable is false because the top page has no pop_swipe override \
         and the navigator's resolved default is off"
    );
    let depth = tabs_drag(&mut root, &mut app, 5.0, 300.0);
    assert_eq!(depth, 3, "no level popped off iOS");
    assert_eq!(controller.depth(), 3);
}

// ---------------------------------------------------------------------
// Published depth, can_pop and back interest across an undecided swipe:
// the page the swipe drags still counts until the swipe commits.
// ---------------------------------------------------------------------

/// `(depth, can_pop, back_interest)` as the controller publishes them.
fn published<S: 'static>(controller: &NavigatorController<S>) -> (usize, bool, bool) {
    (
        controller.depth(),
        controller.can_pop(),
        controller.back_interest(),
    )
}

/// [`swipe_rig`]'s controller, root, app closure and route-change call count.
type SwipeRig = (
    NavigatorController<()>,
    RenderRoot<(), NavigatorView<()>>,
    AppLogic,
    Rc<Cell<u32>>,
);

/// A swipe-enabled navigator with `pushed` instant pages over its root,
/// counting route-change observer calls, built, laid out and painted once.
fn swipe_rig(pushed: usize) -> SwipeRig {
    let controller: NavigatorController<()> = NavigatorController::new();
    let changes = Rc::new(Cell::new(0u32));
    let mut app: AppLogic = {
        let (ctrl, changes) = (controller.clone(), Rc::clone(&changes));
        Box::new(move |_: &mut ()| {
            let changes = Rc::clone(&changes);
            navigator(&ctrl, || sized_page(100.0, 100.0))
                .pop_swipe(true)
                .on_route_change(move |_| changes.set(changes.get() + 1))
        })
    };
    for _ in 0..pushed {
        controller.push(|| sized_page(100.0, 60.0));
    }
    let mut root = RenderRoot::new();
    full_frame(&mut root, &mut app, &mut (), ft(0));
    (controller, root, app, changes)
}

/// Steal an edge swipe at x=25 and drag to x=40, progress 0.15, then run a full
/// frame, so a rebuild lands while the finger holds. The two Moves are more than
/// the 100 ms velocity window apart, so a release there is no flick and cancels
/// (15 px in 100 ms would be 1.5 widths/s on this 100-wide rig). Progress is
/// measured from the steal, not the `Down`, so a later Move to `x` holds
/// `(x - 25) / 100`.
fn hold_swipe(root: &mut RenderRoot<(), NavigatorView<()>>, app: &mut AppLogic) {
    root.event(&mut (), &down(5.0, 50.0));
    root.paint(&mut TransitionScene::default(), ft(20));
    root.event(&mut (), &move_to(25.0, 50.0));
    assert!(nav_widget(root).edge.active, "the swipe stole the gesture");
    // Late enough to drop both earlier samples, whether the `Down` was stamped
    // at the first frame or at a second one 16 ms after it.
    root.paint(&mut TransitionScene::default(), ft(124));
    root.event(&mut (), &move_to(40.0, 50.0));
    full_frame(root, app, &mut (), ft(128));
}

/// Run frames until none is requested, handing `watch` the published state
/// after each one.
fn settle_watching(
    root: &mut RenderRoot<(), NavigatorView<()>>,
    app: &mut AppLogic,
    controller: &NavigatorController<()>,
    mut watch: impl FnMut((usize, bool, bool)),
) {
    for frame in 0..10_000u64 {
        let (_, needs_frame) = full_frame(root, app, &mut (), ft(200 + frame * 16));
        watch(published(controller));
        if !needs_frame {
            return;
        }
    }
    panic!("the swipe never settled");
}

#[test]
fn a_rebuild_mid_drag_keeps_the_pre_swipe_depth_can_pop_and_back_interest() {
    let (controller, mut root, mut app, _) = swipe_rig(1);
    assert_eq!(published(&controller), (2, true, true));

    hold_swipe(&mut root, &mut app);
    assert_eq!(
        nav_widget(&root).pages.len(),
        1,
        "the steal took the page out of the stack"
    );
    assert_eq!(
        published(&controller),
        (2, true, true),
        "the dragged page still counts, so a Back press is claimed"
    );

    root.event(&mut (), &move_to(60.0, 50.0));
    full_frame(&mut root, &mut app, &mut (), ft(132));
    assert_eq!(published(&controller), (2, true, true), "every drag frame");
}

#[test]
fn a_cancelled_swipe_never_moves_the_published_state() {
    let (controller, mut root, mut app, changes) = swipe_rig(1);
    let generation = controller.route_generation();
    let calls = changes.get();

    hold_swipe(&mut root, &mut app);
    root.event(&mut (), &up(40.0, 50.0));
    settle_watching(&mut root, &mut app, &controller, |state| {
        assert_eq!(state, (2, true, true), "held through the cancel's settle");
    });

    assert!(nav_widget(&root).transition.is_none(), "finalized");
    assert_eq!(nav_widget(&root).pages.len(), 2, "the page was restored");
    assert_eq!(controller.route_generation(), generation, "no publish");
    assert_eq!(changes.get(), calls, "no route-change call");
}

#[test]
fn a_committed_swipe_moves_the_published_state_once_at_finalize() {
    let (controller, mut root, mut app, changes) = swipe_rig(1);
    let calls = changes.get();

    hold_swipe(&mut root, &mut app);
    root.event(&mut (), &move_to(80.0, 50.0));
    root.paint(&mut TransitionScene::default(), ft(150));
    root.event(&mut (), &up(80.0, 50.0));
    let mut seen = Vec::new();
    settle_watching(&mut root, &mut app, &controller, |state| {
        if seen.last() != Some(&state) {
            seen.push(state);
        }
    });

    assert_eq!(
        seen,
        [(2, true, true), (1, false, false)],
        "pre-swipe values through the settle, then the new stack"
    );
    assert_eq!(changes.get(), calls + 1, "one route-change call");
}

#[test]
fn a_back_press_mid_drag_is_claimed_and_pops_only_the_dragged_page() {
    for pushed in [1, 2] {
        let (controller, mut root, mut app, _) = swipe_rig(pushed);
        let before = pushed + 1;
        hold_swipe(&mut root, &mut app);
        assert_eq!(published(&controller), (before, true, true));

        // What the facade does with a claimed press.
        controller.request_back();
        full_frame(&mut root, &mut app, &mut (), ft(132));
        assert_eq!(
            controller.depth(),
            before - 1,
            "the press completed the swipe and popped nothing beneath it"
        );
        let widget = nav_widget(&root);
        assert!(widget.transition.is_none() && !widget.edge.active);

        // The finger finishing its drag pops nothing more.
        root.event(&mut (), &move_to(90.0, 50.0));
        root.event(&mut (), &up(90.0, 50.0));
        run_until_settled(&mut root, &mut app, &mut (), 148);
        assert_eq!(controller.depth(), before - 1, "one page in total");
        assert_eq!(nav_widget(&root).pages.len(), before - 1);
    }
}

#[test]
fn a_pop_mid_drag_completes_the_swipe_and_nothing_else() {
    let (controller, mut root, mut app, _) = swipe_rig(2);
    hold_swipe(&mut root, &mut app);
    controller.pop();
    full_frame(&mut root, &mut app, &mut (), ft(132));
    assert_eq!(
        controller.depth(),
        2,
        "can_pop said a pop would land; it did"
    );
    assert!(nav_widget(&root).transition.is_none());
}

#[test]
fn a_back_press_mid_drag_on_a_page_that_refuses_keeps_the_swipe() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut app: AppLogic = {
        let ctrl = controller.clone();
        Box::new(move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true))
    };
    let can_pop = Rc::new(Cell::new(true));
    let refused = Rc::new(Cell::new(0u64));
    controller.push_with_options(
        || sized_page(100.0, 60.0),
        PushOptions::opaque()
            .can_pop(Rc::clone(&can_pop))
            .dismiss_signal(Rc::clone(&refused)),
    );
    let mut root = RenderRoot::new();
    full_frame(&mut root, &mut app, &mut (), ft(0));
    hold_swipe(&mut root, &mut app);

    can_pop.set(false);
    assert!(
        controller.back_interest(),
        "the dragged page's cell is live"
    );
    controller.request_back();
    full_frame(&mut root, &mut app, &mut (), ft(132));
    assert_eq!(refused.get(), 1, "the page kept the press");
    assert!(
        nav_widget(&root).edge.active,
        "the swipe's own outcome stands"
    );
    assert_eq!(published(&controller), (2, true, true));
}

/// A two-level rig: `outer` with page B pushed over its root, and `inner`
/// (no edge swipe of its own) at depth 2 on B when `on_leaving`, else on the
/// root page under B.
fn nested_swipe_rig(
    on_leaving: bool,
) -> (
    NavigatorController<()>,
    NavigatorController<()>,
    RenderRoot<(), NavigatorView<()>>,
    AppLogic,
) {
    let outer: NavigatorController<()> = NavigatorController::new();
    let inner: NavigatorController<()> = NavigatorController::new();
    let inner_page = {
        let inner = inner.clone();
        move || navigator(&inner, || sized_page(100.0, 100.0)).pop_swipe(false)
    };
    let ctrl = outer.clone();
    let mut app: AppLogic = if on_leaving {
        outer.push(inner_page);
        Box::new(move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true))
    } else {
        outer.push(|| sized_page(100.0, 60.0));
        Box::new(move |_: &mut ()| navigator(&ctrl, inner_page.clone()).pop_swipe(true))
    };
    inner.push(|| sized_page(100.0, 100.0));
    let mut root = RenderRoot::new();
    full_frame(&mut root, &mut app, &mut (), ft(0));
    full_frame(&mut root, &mut app, &mut (), ft(16));
    (outer, inner, root, app)
}

#[test]
fn a_nested_navigator_inside_the_dragged_page_hands_the_press_to_the_swipe() {
    let (outer, inner, mut root, mut app) = nested_swipe_rig(true);
    assert_eq!(inner.depth(), 2);
    assert!(inner.back_interest(), "before the swipe the inner claims");

    hold_swipe(&mut root, &mut app);
    assert_eq!(published(&outer), (2, true, true));
    assert!(
        !inner.back_interest(),
        "the dragged page takes no input, so the outer is the one claimant"
    );

    outer.request_back();
    full_frame(&mut root, &mut app, &mut (), ft(132));
    assert_eq!(outer.depth(), 1, "the swipe completed");
    assert!(!inner.is_mounted(), "the inner left with its page");
    assert_eq!(inner.depth(), 2, "and popped nothing of its own");
}

#[test]
fn a_nested_navigator_on_the_revealed_page_claims_nothing_until_commit() {
    for commit in [false, true] {
        let (outer, inner, mut root, mut app) = nested_swipe_rig(false);
        assert!(!inner.back_interest(), "covered before the swipe");

        hold_swipe(&mut root, &mut app);
        assert_eq!(published(&outer), (2, true, true));
        assert!(
            !inner.back_interest(),
            "the revealed page is not reachable while the swipe is undecided"
        );

        let x = if commit { 90.0 } else { 40.0 };
        root.event(&mut (), &move_to(x, 50.0));
        root.event(&mut (), &up(x, 50.0));
        settle_watching(&mut root, &mut app, &outer, |(depth, ..)| {
            assert!(
                !inner.back_interest() || depth == 1,
                "nor through the settle, until the commit lands"
            );
        });
        assert_eq!(outer.depth(), if commit { 1 } else { 2 });
        assert_eq!(inner.back_interest(), commit, "reachable once revealed");
    }
}

// ---------------------------------------------------------------------
// Every way an undecided swipe ends leaves depth, can_pop and back interest
// matching the pages really present.
// ---------------------------------------------------------------------

/// The stack is at rest with `depth` pages and every published read agrees.
fn assert_at_rest(
    controller: &NavigatorController<()>,
    root: &RenderRoot<(), NavigatorView<()>>,
    depth: usize,
) {
    let widget = nav_widget(root);
    assert!(widget.transition.is_none(), "the transition finalized");
    assert!(!widget.edge.active && !widget.edge.armed, "no drive left");
    assert_eq!(widget.pages.len(), depth, "pages really present");
    assert_eq!(published(controller), (depth, depth > 1, depth > 1));
}

#[test]
fn a_pointer_cancel_mid_drag_restores_the_page_and_the_published_state() {
    for x in [40.0, 90.0] {
        let (controller, mut root, mut app, changes) = swipe_rig(1);
        let calls = changes.get();
        hold_swipe(&mut root, &mut app);
        root.event(&mut (), &move_to(x, 50.0));
        root.event(&mut (), &cancel_ev(x, 50.0));
        settle_watching(&mut root, &mut app, &controller, |state| {
            assert_eq!(state, (2, true, true), "held through the cancel's settle");
        });
        assert_at_rest(&controller, &root, 2);
        assert_eq!(changes.get(), calls, "a cancel publishes nothing");
    }
}

#[test]
fn a_gesture_that_never_ends_settles_as_a_cancel_on_the_next_press() {
    // A shell that sends neither `Up` nor `Cancel` when the app is backgrounded
    // mid-drag: the next primary press ends the old gesture.
    let (controller, mut root, mut app, changes) = swipe_rig(1);
    let calls = changes.get();
    hold_swipe(&mut root, &mut app);
    root.event(&mut (), &move_to(90.0, 50.0));

    root.event(&mut (), &down(60.0, 50.0));
    assert!(!nav_widget(&root).edge.active, "the old drive released");
    settle_watching(&mut root, &mut app, &controller, |state| {
        assert_eq!(state, (2, true, true));
    });
    assert_at_rest(&controller, &root, 2);
    assert_eq!(changes.get(), calls);

    // The swallowed press left the navigator ready for a real swipe.
    root.event(&mut (), &up(60.0, 50.0));
    hold_swipe(&mut root, &mut app);
    root.event(&mut (), &move_to(90.0, 50.0));
    root.event(&mut (), &up(90.0, 50.0));
    settle_watching(&mut root, &mut app, &controller, |_| {});
    assert_at_rest(&controller, &root, 1);
}

#[test]
fn a_secondary_press_mid_drag_does_not_end_the_swipe() {
    let (controller, mut root, mut app, _) = swipe_rig(1);
    hold_swipe(&mut root, &mut app);
    let secondary = InputEvent::Pointer(PointerEvent {
        phase: PointerPhase::Down,
        position: Point::new(30.0, 50.0),
        button: PointerButton::Secondary,
    });
    root.event(&mut (), &secondary);
    assert!(nav_widget(&root).edge.active, "the drag goes on");
    assert_eq!(published(&controller), (2, true, true));
}

#[test]
fn a_rebuild_with_the_swipe_off_mid_drag_still_settles_on_release() {
    for commit in [false, true] {
        let controller: NavigatorController<()> = NavigatorController::new();
        let enabled = Rc::new(Cell::new(true));
        let mut app: AppLogic = {
            let (ctrl, enabled) = (controller.clone(), Rc::clone(&enabled));
            Box::new(move |_: &mut ()| {
                navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(enabled.get())
            })
        };
        controller.push(|| sized_page(100.0, 60.0));
        let mut root = RenderRoot::new();
        full_frame(&mut root, &mut app, &mut (), ft(0));
        hold_swipe(&mut root, &mut app);

        enabled.set(false);
        full_frame(&mut root, &mut app, &mut (), ft(132));
        assert!(!nav_widget(&root).pop_swipe_enabled, "the swipe is now off");
        assert_eq!(published(&controller), (2, true, true), "still undecided");

        let x = if commit { 90.0 } else { 40.0 };
        root.event(&mut (), &move_to(x, 50.0));
        root.event(&mut (), &up(x, 50.0));
        settle_watching(&mut root, &mut app, &controller, |_| {});
        assert_at_rest(&controller, &root, if commit { 1 } else { 2 });
    }
}

#[test]
fn removing_the_dragged_page_by_token_completes_the_swipe() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut app: AppLogic = {
        let ctrl = controller.clone();
        Box::new(move |_: &mut ()| navigator(&ctrl, || sized_page(100.0, 100.0)).pop_swipe(true))
    };
    let token = PageToken::new();
    controller.push_with_options(
        || sized_page(100.0, 60.0),
        PushOptions::opaque().token(token.clone()),
    );
    let mut root = RenderRoot::new();
    full_frame(&mut root, &mut app, &mut (), ft(0));
    hold_swipe(&mut root, &mut app);

    controller.pop_page(&token);
    full_frame(&mut root, &mut app, &mut (), ft(132));
    assert_at_rest(&controller, &root, 1);

    // The finger finishing its drag finds nothing left to settle.
    root.event(&mut (), &up(40.0, 50.0));
    run_until_settled(&mut root, &mut app, &mut (), 148);
    assert_at_rest(&controller, &root, 1);
}

/// The published reads agree with the pages present once everything settled,
/// whatever the stack's depth turned out to be.
fn assert_published_matches_pages(
    controller: &NavigatorController<()>,
    root: &RenderRoot<(), NavigatorView<()>>,
) {
    let widget = nav_widget(root);
    let depth = widget.pages.len();
    assert!(widget.transition.is_none(), "the transition finalized");
    assert!(!widget.edge.active && !widget.edge.armed, "no drive left");
    assert_eq!(published(controller), (depth, depth > 1, depth > 1));
}

#[test]
fn a_push_or_replace_mid_drag_still_settles_to_a_consistent_stack() {
    // An instant op leaves the swipe held back (see the router's placement
    // test); the release then decides it, and the published reads follow.
    for replace in [false, true] {
        for commit in [false, true] {
            let (controller, mut root, mut app, _) = swipe_rig(1);
            hold_swipe(&mut root, &mut app);
            if replace {
                controller.replace(|| sized_page(100.0, 40.0));
            } else {
                controller.push(|| sized_page(100.0, 40.0));
            }
            full_frame(&mut root, &mut app, &mut (), ft(132));

            let x = if commit { 90.0 } else { 40.0 };
            root.event(&mut (), &move_to(x, 50.0));
            root.event(&mut (), &up(x, 50.0));
            settle_watching(&mut root, &mut app, &controller, |_| {});
            assert_published_matches_pages(&controller, &root);
        }
    }
}
