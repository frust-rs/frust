//! A navigation transition that fades a page holding many translucent
//! children, frame by frame: every frame of the push and of the pop is
//! scheduled, and none needs more than `MAX_LIVE_PAGES` live pages.
//!
//! The freeze shape. A two-route navigator whose lower route shows a glass bar
//! (a backdrop blur at the root) and whose upper route is a page holding a row
//! of translucent widgets, three glass controls and some opaque content. While
//! the transition fades that page, the navigator records it inside one
//! isolating layer at a fractional opacity, and every translucent widget of
//! the row becomes a sibling layer inside it: a fan as wide as the row, under
//! an isolated layer, over a backdrop blur. A surface has no fallback
//! renderer, so a frame the scheduler refuses is a skipped frame, and a
//! refusal that holds for the whole of a transition reads on a device as a
//! frozen screen rather than as a wrong pixel.
//!
//! The shape is recorded through the real widgets, not by hand: the navigator
//! is built from `frust-widgets`' public API, pushed and popped on one retained
//! root exactly as a shell drives it, the clock stepped in 16 ms steps, and
//! each captured frame is compiled and scheduled the way the engine's own
//! scheduler tests do. Besides scheduling, every direction must record the
//! page's isolating layer with the whole row inside it, so the test cannot
//! pass by never fading. Which walk serves a frame is told through
//! `Schedule::build_walk` with `Walk::Lazy`: the custom fade (lower bar's
//! backdrop at the root, three glass controls inside the page layer) and the
//! reduced crossfade are asserted to need the second walk; `Glyph` is served
//! by the first (see `assert_fades`). Every glass surface carries an explicit
//! translucent material, since an opaque one records no backdrop blur.
//!
//! The scheduler is host-only (no device is opened), so this runs in the
//! ordinary gate.

use std::time::Duration;

use frust_core::{Curve, FrameTime, RenderRoot, View};
use frust_engine::SceneCompiler;
use frust_engine::schedule::{MAX_LIVE_PAGES, PageConfig, RetainedLayers, Round, Schedule, Walk};
use frust_gpu::{DownlevelProfile, TierCaps};
use frust_scene::Scene;
use frust_testing::frame::{FrameSpec, frame, test_text_context};
use frust_theme::{GlassFill, GlassMaterial, ShadowSpec, Theme};
use frust_widgets::motion::animated_opacity;
use frust_widgets::nav::transition::Layer;
use frust_widgets::{
    Column, NavigatorController, PageTransition, Timing, TransitionSpec, colored_box,
    glass_surface, navigator, row,
};
use kurbo::{Affine, Size};
use peniko::Color;

/// The translucency every widget of the row is drawn at.
const SEVENTY: f64 = 0.7;

/// Logical viewport; small, since only the layer structure matters.
const VIEWPORT: Size = Size::new(402.0, 874.0);

/// The clock step: one 60 Hz frame, rounded up.
const STEP_MS: u64 = 16;

/// Steps taken through each direction: enough for the longest transition used
/// here (the Glyph preset's 340 ms) to settle with frames to spare.
const STEPS: u64 = 50;

/// How long the custom transition and the reduced crossfade run.
const FADE: Duration = Duration::from_millis(300);

fn ms(ms: u64) -> FrameTime {
    FrameTime::from_nanos(ms * 1_000_000)
}

/// The progress `p` mapped through a linear window `[start, end]`, clamped.
fn window(p: f64, start: f64, end: f64) -> f32 {
    ((p - start) / (end - start)).clamp(0.0, 1.0) as f32
}

/// A transition that keeps the page whole until half way and then fades it on
/// pop, and fades it in over the first 40% on push. The page below stays put.
fn fade_page(progress: f64, is_pop: bool, _size: Size) -> (Layer, Layer) {
    let whole = Layer::IDENTITY;
    if is_pop {
        // Pop: the revealed page is `entering`, the popped page `leaving`.
        let leaving = Layer {
            alpha: 1.0 - window(progress, 0.5, 1.0),
            ..Layer::IDENTITY
        };
        (whole, leaving)
    } else {
        let entering = Layer {
            alpha: window(progress, 0.0, 0.4),
            ..Layer::IDENTITY
        };
        (entering, whole)
    }
}

/// A translucent glass material. The neutral theme's tiers are opaque, and an
/// opaque material records no backdrop blur, so each surface here carries this
/// one explicitly: every glass surface then records a real backdrop blur.
fn glass(blur: f64) -> GlassMaterial {
    GlassMaterial {
        blur_radius_intent: blur,
        fills_light: vec![GlassFill::new(1.0, 1.0, 1.0, 0.3)],
        fills_dark: vec![GlassFill::new(0.0, 0.0, 0.0, 0.4)],
        hairline_alpha: 0.3,
        shadow: ShadowSpec {
            y_offset: 2.0,
            blur_std_dev: 4.0,
            color_alpha: 0.12,
        },
    }
}

/// The lower route: a glass bar over the whole width, a backdrop blur at the
/// root.
fn lower_page() -> impl View<()> {
    glass_surface(
        colored_box()
            .fill(Color::from_rgb8(200, 210, 230))
            .size(402.0, 56.0),
    )
    .material(glass(20.0))
}

/// A glass control.
fn control() -> impl View<()> {
    glass_surface(
        colored_box()
            .fill(Color::from_rgb8(220, 220, 240))
            .size(80.0, 40.0),
    )
    .material(glass(8.0))
}

/// The upper route: a row of `children` translucent widgets, three glass
/// controls and some opaque content.
fn upper_page(children: usize) -> impl View<()> {
    let fan = (0..children).fold(row::<()>(), |fan, index| {
        let shade = u8::try_from(40 + index * 20).expect("a few children");
        fan.child(animated_opacity(
            SEVENTY,
            colored_box()
                .fill(Color::from_rgb8(shade, 120, 200))
                .size(24.0, 24.0),
        ))
    });
    Column((
        fan,
        row::<()>()
            .child(control())
            .child(control())
            .child(control()),
        colored_box()
            .fill(Color::from_rgb8(30, 30, 30))
            .size(300.0, 200.0),
    ))
}

/// The indices of the layers whose opacity is `SEVENTY`.
fn is_row_child(opacity: f32) -> bool {
    (f64::from(opacity) - SEVENTY).abs() < 1e-3
}

/// Whether `recorder` holds a layer at a fractional opacity with at least
/// `children` direct child layers at the row's translucency: the page's
/// isolating layer with the whole row inside it.
fn page_layer_with_row(
    recorder: &vello_common::record::CommandRecorder<frust_engine::EngineDraw>,
    children: usize,
) -> bool {
    recorder.layers.iter().any(|layer| {
        layer.props.opacity > 0.0
            && layer.props.opacity < 1.0
            && layer
                .nodes
                .iter()
                .filter_map(|node| node.layer)
                .filter(|&child| is_row_child(recorder.layers[child as usize].props.opacity))
                .count()
                >= children
    })
}

/// The layer tree of `recorder`, one line per layer, for a refusal report.
fn layer_tree(
    recorder: &vello_common::record::CommandRecorder<frust_engine::EngineDraw>,
) -> String {
    let mut out = String::new();
    for (index, layer) in recorder.layers.iter().enumerate() {
        let kids: Vec<u32> = layer.nodes.iter().filter_map(|node| node.layer).collect();
        out.push_str(&format!(
            "layer {index}: opacity {:.3} depth {} kind {:?} children {kids:?}\n",
            layer.props.opacity, layer.depth, layer.kind
        ));
    }
    out
}

/// How many of `backdrops` sit at the root (not inside any other layer that
/// is not itself a backdrop) and how many inside some other layer.
fn backdrops_by_place(
    recorder: &vello_common::record::CommandRecorder<frust_engine::EngineDraw>,
    backdrops: &[frust_engine::filters::Backdrop],
) -> (usize, usize) {
    let mut parent = vec![None; recorder.layers.len()];
    for (index, layer) in recorder.layers.iter().enumerate() {
        for child in layer.nodes.iter().filter_map(|node| node.layer) {
            parent[child as usize] = Some(index);
        }
    }
    let root = backdrops
        .iter()
        .filter(|b| parent[b.layer as usize].is_none())
        .count();
    (root, backdrops.len() - root)
}

/// The most pages any round of `rounds` holds live at once.
fn peak_live_pages(rounds: &[Round]) -> usize {
    let mut live = [false; MAX_LIVE_PAGES];
    let mut peak = 0;
    for round in rounds {
        let own = round.page().map(|page| page.parity.index());
        let during = live
            .iter()
            .enumerate()
            .filter(|(index, held)| **held || Some(*index) == own)
            .count();
        peak = peak.max(during);
        for parity in &round.released {
            live[parity.index()] = false;
        }
        if let Some(index) = own {
            live[index] = true;
        }
    }
    peak
}

/// What one transition direction recorded.
#[derive(Default)]
struct Direction {
    /// Frames captured.
    frames: usize,
    /// Frames with the page's isolating layer holding the whole row.
    fading: usize,
    /// Of those, the frames the first walk alone refuses.
    refused_by_first_walk: usize,
    /// Of those, the frames with at least one backdrop recorded at the root.
    with_root_backdrop: usize,
    /// The most backdrops one frame carried at the root.
    root_backdrops: usize,
    /// The most backdrops one frame carried inside the page layer.
    page_backdrops: usize,
    /// The most live pages any frame held.
    peak: usize,
}

/// Compiles and schedules the frame recorded in `scene`, asserting it is
/// served, and folds it into `direction`.
fn check_frame(
    scene: &Scene,
    size: (u16, u16),
    children: usize,
    label: &str,
    index: usize,
    direction: &mut Direction,
) {
    let compiled = SceneCompiler::new(size.0, size.1)
        .compile(scene, Affine::IDENTITY, size)
        .expect("an in-range scene compiles");
    let caps = TierCaps::fake(DownlevelProfile::Full);
    let config = PageConfig::default();
    let retained = RetainedLayers::new();
    let (rounds, _walk) = Schedule::build_frame_walked(
        &compiled.recorder,
        &caps,
        &config,
        &retained,
        &compiled.backdrops,
    )
    .unwrap_or_else(|error| {
        panic!(
            "{label} frame {index} was refused: {error:?}\nlayer tree:\n{}",
            layer_tree(&compiled.recorder)
        )
    });
    let peak = peak_live_pages(&rounds);
    assert!(
        peak <= MAX_LIVE_PAGES,
        "{label} frame {index} holds {peak} live pages, past {MAX_LIVE_PAGES}"
    );
    direction.frames += 1;
    direction.peak = direction.peak.max(peak);
    if page_layer_with_row(&compiled.recorder, children) {
        direction.fading += 1;
        let (root, inside) = backdrops_by_place(&compiled.recorder, &compiled.backdrops);
        if root >= 1 {
            direction.with_root_backdrop += 1;
        }
        direction.root_backdrops = direction.root_backdrops.max(root);
        direction.page_backdrops = direction.page_backdrops.max(inside);
        let first = Schedule::build_walk(
            &compiled.recorder,
            &caps,
            &config,
            &retained,
            &compiled.backdrops,
            Walk::Lazy,
        );
        if first.is_err() {
            direction.refused_by_first_walk += 1;
        }
    }
}

/// Pushes the upper route under `spec`, then pops it, stepping the clock in
/// 16 ms steps through the whole of each, and returns what each direction
/// recorded.
fn run(spec: TransitionSpec, children: usize) -> (Direction, Direction) {
    let (mut tcx, _family) = test_text_context();
    let controller: NavigatorController<()> = NavigatorController::new();
    let mut root: RenderRoot<(), _> = RenderRoot::new();
    root.set_theme(Box::new(Theme::neutral()));
    let mut state = ();
    let mut logic = |_: &mut ()| navigator(&controller, lower_page);
    let base = FrameSpec::phone();
    let spec_at = |time| FrameSpec {
        size: VIEWPORT,
        time,
        ..base
    };
    let size = (
        u16::try_from(spec_at(ms(0)).physical_width()).expect("inside the device grid"),
        u16::try_from(spec_at(ms(0)).physical_height()).expect("inside the device grid"),
    );

    // Mount the lower route and settle.
    let mut scene = Scene::new();
    for at in [0, 1000] {
        frame(
            &mut root,
            &mut logic,
            &mut state,
            &mut tcx,
            &spec_at(ms(at)),
            &mut scene,
        );
    }

    let mut directions = [Direction::default(), Direction::default()];
    let mut clock = 2000;
    for (direction, label) in directions.iter_mut().zip(["push", "pop"]) {
        if label == "push" {
            controller.push_with(move || upper_page(children), spec);
        } else {
            controller.pop();
        }
        // The first frame after the request seeds the transition's clock.
        for step in 0..=STEPS {
            let mut scene = Scene::new();
            frame(
                &mut root,
                &mut logic,
                &mut state,
                &mut tcx,
                &spec_at(ms(clock + step * STEP_MS)),
                &mut scene,
            );
            check_frame(
                &scene,
                size,
                children,
                label,
                usize::try_from(step).unwrap(),
                direction,
            );
        }
        assert!(
            !controller.transition().active,
            "the {label} had not settled after {STEPS} steps"
        );
        clock += (STEPS + 1) * STEP_MS + 1000;
    }
    let [push, pop] = directions;
    (push, pop)
}

/// Asserts both directions faded the page over the whole row and, when
/// `second_walk` is set, that some of those frames are ones the first walk
/// alone refuses, so they really are served by the second.
///
/// Measured when this test was written, with real backdrop blurs recorded:
/// the custom fade carries one backdrop at the root (the lower route's bar)
/// and three inside the page layer, four in all, the default per-frame cap,
/// and the first walk alone refuses every fading frame of it. The reduced
/// crossfade isolates both pages, so its backdrops all sit inside layers
/// (none at the root) and the first walk refuses it too. `Glyph` also has no
/// backdrop at the root and its fading frames are served by the first walk in
/// two live pages, so it sets neither flag. Every frame must schedule,
/// whichever walk serves it.
fn assert_fades(
    push: &Direction,
    pop: &Direction,
    label: &str,
    root_backdrop: bool,
    second_walk: bool,
) {
    for (direction, name) in [(push, "push"), (pop, "pop")] {
        assert!(
            direction.frames > 1,
            "{label} {name}: the transition recorded no frames"
        );
        assert!(
            direction.fading >= 1,
            "{label} {name}: no frame recorded the page's isolating layer holding the whole row, \
             so the shape this test guards is no longer produced"
        );
        assert!(
            direction.root_backdrops + direction.page_backdrops >= 1,
            "{label} {name}: no fading frame carried a backdrop blur, so the glass surfaces \
             recorded no real backdrop"
        );
        assert!(
            !root_backdrop || direction.with_root_backdrop >= 1,
            "{label} {name}: no fading frame carried a backdrop blur at the root"
        );
        assert!(
            !second_walk || direction.refused_by_first_walk >= 1,
            "{label} {name}: the first walk alone served every fading frame, so the second walk \
             is not what this test pins"
        );
    }
}

fn custom(timing: Timing) -> TransitionSpec {
    TransitionSpec::new(PageTransition::Custom(fade_page), timing)
}

fn linear() -> Timing {
    Timing::Duration(FADE, Curve::Linear)
}

#[test]
fn a_custom_page_fade_over_five_translucent_children_schedules_every_frame() {
    let (push, pop) = run(custom(linear()), 5);
    assert_fades(&push, &pop, "custom, five children", true, true);
}

#[test]
fn a_custom_page_fade_over_eight_translucent_children_schedules_every_frame() {
    let (push, pop) = run(custom(linear()), 8);
    assert_fades(&push, &pop, "custom, eight children", true, true);
}

/// `ReducedCrossfade` fades both pages by plain alpha with no motion, so the
/// upper page is recorded inside an isolating layer for the whole transition,
/// beside the lower page's own, and the first walk alone refuses those frames.
#[test]
fn the_reduced_crossfade_over_five_translucent_children_schedules_every_frame() {
    let spec = TransitionSpec::new(PageTransition::ReducedCrossfade, linear());
    let (push, pop) = run(spec, 5);
    assert_fades(&push, &pop, "reduced crossfade", false, true);
}

/// `Glyph` fades a page too: its entering page ramps `0 -> 1` over the last
/// 56% of the progress and its leaving page fades out over the first 44%,
/// both with a 16 px slide. On a pop the leaving page is the upper one, so it
/// is recorded inside an isolating layer from the start of the pop.
#[test]
fn the_glyph_transition_over_five_translucent_children_schedules_every_frame() {
    let (push, pop) = run(TransitionSpec::glyph(), 5);
    assert_fades(&push, &pop, "glyph", false, false);
}
