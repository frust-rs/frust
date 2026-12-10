//! `validate_scene` runs the up-front refusals `compile` runs, with no strips
//! and no GPU, and names the command it refuses; `validate_frame_plan` adds
//! the compile and the scheduler.

use frust_engine::filters::{MAX_BACKDROPS_PER_FRAME, max_backdrops_per_frame};
use frust_engine::schedule::MAX_CHAIN_DEPTH;
use frust_engine::{EngineError, SceneCompiler, validate_frame_plan, validate_scene};
use frust_scene::{Scene, SceneBuilder};
use kurbo::{Affine, BezPath, Point, Rect};
use peniko::Brush;
use peniko::color::palette::css::RED;

const VIEWPORT: (u16, u16) = (200, 200);

fn scene_of(record: impl FnOnce(&mut SceneBuilder<'_>)) -> Scene {
    let mut scene = Scene::new();
    let mut builder = SceneBuilder::new(&mut scene);
    record(&mut builder);
    scene
}

fn red() -> Brush {
    Brush::Solid(RED)
}

fn compile_error(scene: &Scene, root: Affine) -> Option<EngineError> {
    SceneCompiler::new(VIEWPORT.0, VIEWPORT.1)
        .compile(scene, root, VIEWPORT)
        .err()
}

#[test]
fn an_infinite_corner_radius_names_the_command_and_its_kind() {
    let scene = scene_of(|b| {
        b.fill_rect(Rect::new(0.0, 0.0, 10.0, 10.0), red());
        b.fill_rounded_rect(Rect::new(0.0, 0.0, 40.0, 40.0), f64::INFINITY, red());
    });

    assert!(matches!(
        validate_scene(&scene, Affine::IDENTITY, VIEWPORT),
        Err(EngineError::InvalidGeometry {
            command: Some(1),
            kind: "RoundedRect"
        })
    ));
}

#[test]
fn a_finite_scene_validates() {
    let scene = scene_of(|b| b.fill_rect(Rect::new(0.0, 0.0, 40.0, 40.0), red()));

    assert!(validate_scene(&scene, Affine::IDENTITY, VIEWPORT).is_ok());
    assert!(compile_error(&scene, Affine::IDENTITY).is_none());
}

#[test]
fn validation_and_compile_agree_on_a_nan_transform() {
    let scene = scene_of(|b| {
        b.push_transform(Affine::scale(f64::NAN));
        b.fill_rect(Rect::new(0.0, 0.0, 40.0, 40.0), red());
        b.pop_transform();
    });

    let validated = validate_scene(&scene, Affine::IDENTITY, VIEWPORT).unwrap_err();
    let compiled = compile_error(&scene, Affine::IDENTITY).expect("compile refuses");
    assert!(matches!(
        validated,
        EngineError::InvalidTransform {
            command: Some(_),
            kind: "FillRect"
        }
    ));
    assert_eq!(validated.to_string(), compiled.to_string());
}

#[test]
fn validation_and_compile_agree_on_a_non_finite_path_point() {
    let mut path = BezPath::new();
    path.move_to(Point::new(0.0, 0.0));
    path.line_to(Point::new(f64::NAN, 10.0));
    path.line_to(Point::new(10.0, 10.0));
    path.close_path();
    let scene = scene_of(|b| b.fill_path(path, red()));

    let validated = validate_scene(&scene, Affine::IDENTITY, VIEWPORT).unwrap_err();
    let compiled = compile_error(&scene, Affine::IDENTITY).expect("compile refuses");
    assert!(matches!(
        validated,
        EngineError::InvalidGeometry {
            command: Some(0),
            kind: "Path"
        }
    ));
    assert_eq!(validated.to_string(), compiled.to_string());
}

#[test]
fn the_display_names_command_and_kind() {
    let error = EngineError::InvalidGeometry {
        command: Some(41),
        kind: "RoundedRect",
    };
    assert_eq!(
        error.to_string(),
        "non-finite geometry refused (command 41, RoundedRect)"
    );
}

#[test]
fn an_unknown_command_index_is_not_printed_as_zero() {
    let error = EngineError::InvalidGeometry {
        command: None,
        kind: "PushLayer",
    };
    assert_eq!(error.to_string(), "non-finite geometry refused (PushLayer)");
}

/// `count` backdrops over `rect` at one sigma, each on its own row.
fn backdrops(count: usize, x_offset: f64) -> Scene {
    scene_of(|b| {
        for i in 0..count {
            let y = 10.0 + 20.0 * i as f64;
            b.backdrop_blur(
                Rect::new(x_offset + 10.0, y, x_offset + 50.0, y + 15.0),
                2.0,
            );
        }
    })
}

/// These tests rely on the default cap; nothing in this binary changes the
/// process-wide cap, so it cannot race another test.
fn default_cap() -> usize {
    assert_eq!(max_backdrops_per_frame(), MAX_BACKDROPS_PER_FRAME);
    MAX_BACKDROPS_PER_FRAME
}

#[test]
fn more_on_target_backdrops_than_the_cap_are_refused_by_both() {
    let scene = backdrops(default_cap() + 1, 0.0);

    let validated = validate_scene(&scene, Affine::IDENTITY, VIEWPORT).unwrap_err();
    let compiled = compile_error(&scene, Affine::IDENTITY).expect("compile refuses");
    assert!(matches!(
        validated,
        EngineError::TooManyBackdrops { recorded, max }
            if recorded == MAX_BACKDROPS_PER_FRAME + 1 && max == MAX_BACKDROPS_PER_FRAME
    ));
    assert_eq!(validated.to_string(), compiled.to_string());
}

#[test]
fn the_same_backdrops_moved_off_the_target_are_accepted_by_both() {
    let scene = backdrops(default_cap() + 1, 1000.0);

    assert!(validate_scene(&scene, Affine::IDENTITY, VIEWPORT).is_ok());
    assert!(compile_error(&scene, Affine::IDENTITY).is_none());
}

#[test]
fn backdrops_at_the_cap_are_accepted_by_both() {
    let scene = backdrops(default_cap(), 0.0);

    assert!(validate_scene(&scene, Affine::IDENTITY, VIEWPORT).is_ok());
    assert!(compile_error(&scene, Affine::IDENTITY).is_none());
}

/// `root` backdrops at the frame root, then `inside` more recorded under
/// layers opened at `opacities` (outermost first).
fn layered_backdrops(root: usize, opacities: &[f32], inside: usize) -> Scene {
    let view = Rect::new(0.0, 0.0, 200.0, 200.0);
    let row = |index: usize| {
        let y = 5.0 + 15.0 * index as f64;
        Rect::new(10.0, y, 50.0, y + 10.0)
    };
    scene_of(|b| {
        for index in 0..root {
            b.backdrop_blur(row(index), 2.0);
        }
        for alpha in opacities {
            b.push_layer(view, *alpha);
        }
        for index in 0..inside {
            b.backdrop_blur(row(root + index), 2.0);
        }
        for _ in opacities {
            b.pop_layer();
        }
    })
}

/// [`compile_error`] with retention on, the renderer's own setting.
fn compile_error_retaining(scene: &Scene) -> Option<EngineError> {
    let mut compiler = SceneCompiler::new(VIEWPORT.0, VIEWPORT.1);
    compiler.set_retained_layers(true);
    compiler.compile(scene, Affine::IDENTITY, VIEWPORT).err()
}

/// Validation, the frame plan and compile (retention off and on) all accept
/// `scene`.
fn all_accept(scene: &Scene) {
    assert!(validate_scene(scene, Affine::IDENTITY, VIEWPORT).is_ok());
    assert!(validate_frame_plan(scene, Affine::IDENTITY, VIEWPORT).is_ok());
    assert!(compile_error(scene, Affine::IDENTITY).is_none());
    assert!(compile_error_retaining(scene).is_none());
}

/// All of them refuse `scene` for the cap, with `recorded` counted.
fn all_refuse(scene: &Scene, recorded: usize) {
    let validated = validate_scene(scene, Affine::IDENTITY, VIEWPORT).unwrap_err();
    let planned = validate_frame_plan(scene, Affine::IDENTITY, VIEWPORT).unwrap_err();
    let compiled = compile_error(scene, Affine::IDENTITY).expect("compile refuses");
    let retaining = compile_error_retaining(scene).expect("compile with retention refuses");
    assert!(matches!(
        validated,
        EngineError::TooManyBackdrops { recorded: r, max }
            if r == recorded && max == MAX_BACKDROPS_PER_FRAME
    ));
    assert_eq!(validated.to_string(), compiled.to_string());
    assert_eq!(planned.to_string(), compiled.to_string());
    assert_eq!(retaining.to_string(), compiled.to_string());
}

#[test]
fn backdrops_inside_an_isolated_layer_are_not_counted_by_either() {
    let cap = default_cap();
    all_accept(&layered_backdrops(cap, &[0.9], 3));
    all_refuse(&layered_backdrops(cap + 1, &[0.9], 3), cap + 1);
}

#[test]
fn backdrops_inside_a_full_opacity_layer_are_counted_by_either() {
    let cap = default_cap();
    all_refuse(&layered_backdrops(cap, &[1.0], 1), cap + 1);
}

#[test]
fn an_isolated_layer_inside_a_full_opacity_one_exempts_in_either() {
    let cap = default_cap();
    all_accept(&layered_backdrops(cap, &[1.0, 0.9], 3));
}

/// A backdrop row `index` steps down the viewport.
fn row(index: usize) -> Rect {
    let y = 5.0 + 15.0 * index as f64;
    Rect::new(10.0, y, 50.0, y + 10.0)
}

#[test]
fn a_layer_left_open_across_a_retained_pop_is_counted_by_every_check() {
    // With retention on the bracket's pop closes the alpha layer its body
    // left open, so the backdrops after it are drawn at the root.
    let cap = default_cap();
    let view = Rect::new(0.0, 0.0, 200.0, 200.0);
    let scene = scene_of(|b| {
        b.push_retained(9, view, 1.0, 1.0);
        b.push_layer(view, 0.5);
        b.pop_retained();
        for index in 0..=cap {
            b.backdrop_blur(row(index), 2.0);
        }
        b.pop_layer();
    });
    all_refuse(&scene, cap + 1);
}

#[test]
fn a_stray_pop_inside_a_retained_body_is_counted_by_every_check() {
    // The body pops below the depth it opened at, closing the alpha layer
    // around the bracket when retention is off.
    let cap = default_cap();
    let view = Rect::new(0.0, 0.0, 200.0, 200.0);
    let scene = scene_of(|b| {
        b.push_layer(view, 0.5);
        b.push_retained(9, view, 1.0, 1.0);
        b.pop_layer();
        for index in 0..=cap {
            b.backdrop_blur(row(index), 2.0);
        }
        b.pop_retained();
        b.pop_layer();
    });
    all_refuse(&scene, cap + 1);
}

#[test]
fn a_balanced_retained_body_inside_an_isolated_layer_exempts_in_every_check() {
    let cap = default_cap();
    let view = Rect::new(0.0, 0.0, 200.0, 200.0);
    let scene = scene_of(|b| {
        for index in 0..cap {
            b.backdrop_blur(row(index), 2.0);
        }
        b.push_layer(view, 0.5);
        b.push_retained(9, view, 1.0, 1.0);
        b.push_clip(view);
        b.pop_clip();
        for index in cap..cap + 3 {
            b.backdrop_blur(row(index), 2.0);
        }
        b.pop_retained();
        b.pop_layer();
    });
    all_accept(&scene);
}

#[test]
fn a_pop_of_either_kind_closes_the_innermost_bracket_in_every_check() {
    let cap = default_cap();
    let view = Rect::new(0.0, 0.0, 200.0, 200.0);
    // A clip pop closes the alpha layer opened inside the clip, so the
    // backdrops after it sit in the clip alone and count.
    let layer_closed = scene_of(|b| {
        b.push_clip(view);
        b.push_layer(view, 0.5);
        b.pop_clip();
        for index in 0..=cap {
            b.backdrop_blur(row(index), 2.0);
        }
        b.pop_layer();
    });
    all_refuse(&layer_closed, cap + 1);
    // A layer pop closes the clip opened inside the alpha layer, which stays
    // open: the backdrops after it are dropped and do not count.
    let clip_closed = scene_of(|b| {
        for index in 0..cap {
            b.backdrop_blur(row(index), 2.0);
        }
        b.push_layer(view, 0.5);
        b.push_clip(view);
        b.pop_layer();
        for index in cap..cap + 3 {
            b.backdrop_blur(row(index), 2.0);
        }
        b.pop_clip();
    });
    all_accept(&clip_closed);
}

#[test]
fn a_draw_retained_is_not_refused_by_validation() {
    let scene = scene_of(|b| {
        b.draw_retained(7, Rect::new(0.0, 0.0, 40.0, 40.0), 1.0, 1.0);
    });

    assert!(validate_scene(&scene, Affine::IDENTITY, VIEWPORT).is_ok());
}

#[test]
fn validation_and_compile_agree_over_every_refusal_case() {
    let mut nan_path = BezPath::new();
    nan_path.move_to(Point::new(0.0, 0.0));
    nan_path.line_to(Point::new(f64::NAN, 10.0));
    nan_path.close_path();

    let nan_transform = scene_of(|b| {
        b.push_transform(Affine::scale(f64::NAN));
        b.fill_rect(Rect::new(0.0, 0.0, 40.0, 40.0), red());
        b.pop_transform();
    });
    let infinite_radius = scene_of(|b| {
        b.fill_rounded_rect(Rect::new(0.0, 0.0, 40.0, 40.0), f64::INFINITY, red());
    });
    let non_finite_path = scene_of(|b| b.fill_path(nan_path, red()));
    let finite = scene_of(|b| b.fill_rect(Rect::new(0.0, 0.0, 40.0, 40.0), red()));

    let cases: Vec<(&str, Scene, Affine)> = vec![
        ("finite", finite, Affine::IDENTITY),
        ("nan transform", nan_transform, Affine::IDENTITY),
        ("infinite radius", infinite_radius, Affine::IDENTITY),
        ("non-finite path", non_finite_path, Affine::IDENTITY),
        (
            "non-finite root",
            scene_of(|b| b.fill_rect(Rect::new(0.0, 0.0, 40.0, 40.0), red())),
            Affine::scale(f64::NAN),
        ),
        (
            "too many backdrops",
            backdrops(default_cap() + 1, 0.0),
            Affine::IDENTITY,
        ),
        (
            "backdrops off target",
            backdrops(default_cap() + 1, 1000.0),
            Affine::IDENTITY,
        ),
    ];

    for (name, scene, root) in cases {
        let validated = validate_scene(&scene, root, VIEWPORT).err();
        let compiled = compile_error(&scene, root);
        assert_eq!(
            validated.as_ref().map(ToString::to_string),
            compiled.as_ref().map(ToString::to_string),
            "{name}: validate_scene and compile disagree"
        );
    }

    let too_large = (u16::MAX, u16::MAX);
    let scene = scene_of(|b| b.fill_rect(Rect::new(0.0, 0.0, 4.0, 4.0), red()));
    let validated = validate_scene(&scene, Affine::IDENTITY, too_large).unwrap_err();
    let compiled = SceneCompiler::new(64, 64)
        .compile(&scene, Affine::IDENTITY, too_large)
        .unwrap_err();
    assert_eq!(validated.to_string(), compiled.to_string());
}

/// `depth` alpha-0.5 layers nested inside one another, each with a fill.
fn nested_layers(depth: usize) -> Scene {
    scene_of(|b| {
        for level in 0..depth {
            let inset = 4.0 * level as f64;
            let rect = Rect::new(inset, inset, 120.0 - inset, 120.0 - inset);
            b.push_layer(rect, 0.5);
            b.fill_rect(rect, red());
        }
        for _ in 0..depth {
            b.pop_layer();
        }
    })
}

#[test]
fn a_chain_deeper_than_the_scheduler_serves_is_refused_by_the_frame_plan() {
    let scene = nested_layers(MAX_CHAIN_DEPTH + 1);

    assert!(validate_scene(&scene, Affine::IDENTITY, VIEWPORT).is_ok());
    match validate_frame_plan(&scene, Affine::IDENTITY, VIEWPORT) {
        Err(EngineError::SchedulerEscalation { reason }) => assert!(
            reason.contains(&format!("{MAX_CHAIN_DEPTH}-deep chain")),
            "{reason}"
        ),
        other => panic!("expected a scheduler escalation, got {other:?}"),
    }
}

#[test]
fn one_alpha_layer_plans() {
    let scene = nested_layers(1);

    assert!(validate_frame_plan(&scene, Affine::IDENTITY, VIEWPORT).is_ok());
}

#[test]
fn the_frame_plan_runs_the_scene_checks_first() {
    let scene = scene_of(|b| {
        b.fill_rounded_rect(Rect::new(0.0, 0.0, 40.0, 40.0), f64::INFINITY, red());
    });

    let planned = validate_frame_plan(&scene, Affine::IDENTITY, VIEWPORT).unwrap_err();
    let validated = validate_scene(&scene, Affine::IDENTITY, VIEWPORT).unwrap_err();
    assert_eq!(planned.to_string(), validated.to_string());
}

#[test]
fn a_draw_retained_is_not_refused_by_the_frame_plan() {
    let scene = scene_of(|b| {
        b.push_retained(3, Rect::new(0.0, 0.0, 40.0, 40.0), 0.5, 1.0);
        b.fill_rect(Rect::new(0.0, 0.0, 40.0, 40.0), red());
        b.pop_retained();
        b.draw_retained(7, Rect::new(40.0, 40.0, 80.0, 80.0), 1.0, 1.0);
    });

    assert!(validate_frame_plan(&scene, Affine::IDENTITY, VIEWPORT).is_ok());
}
