//! The launch screen. Its background animates for ever, so these tests pump a
//! fixed number of frames; the entrance is over 1.95 s in, the opening 2.2 s in.

mod common;

use std::time::Duration;

use common::{PHONE, launch, on_the_tabs, one_app, shows};
use frust::accesskit::Role;
use frust::authoring::{ImeEvent, InputEvent};
use frust::kurbo::{Point, Rect, Shape, Size};
use frust::peniko::Brush;
use frust::testing::{Tester, TesterOptions, find};
use frust::{
    Color, EditCommand, Theme, View, WindowEdgeInsets, WindowInsets, WindowMetrics, component,
};
use frust_scene::{Command, PathStyle};
use showcase::app::ShowcaseApp;
use showcase::features::launch::ENTER_LABEL;
use showcase::theme;

const FRAME: Duration = Duration::from_millis(16);
const HEADLINE: &str = "Everything you own, in one place.";
const EMAIL: &str = "Continue with email";

/// The app after its very first frame.
fn first_frame(theme: Theme) -> Tester<(), impl View<()>> {
    common::bundled_font();
    let options = TesterOptions::default().theme(theme);
    Tester::new_with(PHONE, &options, || {
        ((), |_: &mut ()| component(ShowcaseApp))
    })
}

fn pump<V: View<()>>(app: &mut Tester<(), V>, frames: usize) {
    for _ in 0..frames {
        app.pump(FRAME);
    }
}

fn button<V: View<()>>(app: &Tester<(), V>, label: &str) -> Rect {
    app.bounds(&find::label(Role::Button, label))
}

fn has_button<V: View<()>>(app: &Tester<(), V>, label: &str) -> bool {
    !app.find(&find::label(Role::Button, label)).is_empty()
}

/// The place, the time and value 0 of the one shader the screen draws.
fn shader<V: View<()>>(app: &mut Tester<(), V>) -> (Rect, f32, f32) {
    let scene = app.scene();
    let quads: Vec<_> = scene
        .commands()
        .iter()
        .filter_map(|command| match command {
            Command::ShaderQuad {
                dest,
                transform,
                time,
                params,
                ..
            } => Some((
                transform.transform_rect_bbox(*dest),
                *time,
                params.values()[0],
            )),
            _ => None,
        })
        .collect();
    assert_eq!(quads.len(), 1);
    quads[0]
}

#[test]
fn the_first_view_has_the_design_s_places_and_one_control_that_enters() {
    let _app = one_app();
    let app = launch();
    assert!(shows(&app, "Portfolio"));
    let headline = app.bounds(&find::label(Role::Heading, HEADLINE));
    assert_eq!((headline.x0, headline.y0), (24.0, 132.0));
    assert_eq!(headline.height(), 144.0);

    assert_eq!(
        app.find(&find::label(Role::Button, ENTER_LABEL)).len(),
        1,
        "one control enters the app"
    );
    let phone = button(&app, ENTER_LABEL);
    assert_eq!(phone, Rect::new(20.0, 688.0, 370.0, 744.0));
    assert_eq!(button(&app, EMAIL), Rect::new(20.0, 756.0, 370.0, 812.0));
}

#[test]
fn the_headline_arrives_before_the_buttons() {
    let _app = one_app();
    let mut app = first_frame(theme::theme());
    let headline = |app: &Tester<(), _>| app.bounds(&find::label(Role::Heading, HEADLINE)).y0;
    // 0.88 s: neither has started; both wait 14 px under their places.
    pump(&mut app, 55);
    assert_eq!(headline(&app), 146.0);
    assert_eq!(button(&app, ENTER_LABEL).y0, 702.0);
    // 1.12 s: the headline is on its way.
    pump(&mut app, 15);
    let rising = headline(&app);
    assert!(rising > 132.0 && rising < 146.0, "{rising}");
    assert_eq!(button(&app, ENTER_LABEL).y0, 702.0);
    // 2 s: both have arrived.
    pump(&mut app, 55);
    assert_eq!(headline(&app), 132.0);
    assert_eq!(button(&app, ENTER_LABEL).y0, 688.0);
}

#[test]
fn the_shader_fills_the_screen_and_opens_over_2_2_seconds() {
    let _app = one_app();
    let mut app = first_frame(theme::theme());
    let (place, _, mut last) = shader(&mut app);
    assert_eq!(place, PHONE.to_rect());
    assert_eq!(last, 0.0);

    for _ in 0..10 {
        // 208 ms at a time.
        pump(&mut app, 13);
        let (_, _, open) = shader(&mut app);
        assert!(open > last && open < 1.0, "{open} after {last}");
        last = open;
    }
    // 1 - (1 - k)^3 at 1.1 s, half way, is 0.875; by 2.08 s it is nearly there.
    assert!(last > 0.999, "{last}");
    pump(&mut app, 12);
    let (_, before, open) = shader(&mut app);
    assert_eq!(open, 1.0);
    pump(&mut app, 60);
    let (_, after, open) = shader(&mut app);
    assert_eq!(open, 1.0);
    assert!(after > before, "the picture moves on");
}

#[test]
fn the_opening_eases_out() {
    let _app = one_app();
    let mut app = first_frame(theme::theme());
    // The build shows what the frame before it wrote: 69 steps, 1.104 s.
    pump(&mut app, 70);
    let (_, _, open) = shader(&mut app);
    assert!((open - 0.875).abs() < 0.01, "{open}");
}

#[test]
fn reduced_motion_shows_the_open_picture_and_asks_for_no_frame() {
    let _app = one_app();
    let mut reduced = theme::theme();
    reduced.motion.reduce_motion = true;
    let mut app = first_frame(reduced);
    let (_, time, open) = shader(&mut app);
    assert_eq!((time, open), (2.9, 1.0));
    assert_eq!(app.bounds(&find::label(Role::Heading, HEADLINE)).y0, 132.0);
    for _ in 0..5 {
        assert!(!app.pump(FRAME).needs_frame);
    }
    assert_eq!(shader(&mut app).1, 2.9);
}

#[test]
fn the_email_form_takes_the_buttons_place_and_gives_it_back() {
    let _app = one_app();
    let mut app = launch();
    app.tap(find::label(Role::Button, EMAIL));
    pump(&mut app, 2);
    assert!(!has_button(&app, ENTER_LABEL));
    let field = find::label(Role::TextInput, "Email address");
    assert_eq!(app.bounds(&field), Rect::new(20.0, 688.0, 370.0, 744.0));
    assert_eq!(button(&app, "Back"), Rect::new(20.0, 756.0, 76.0, 812.0));
    assert_eq!(
        button(&app, "Continue"),
        Rect::new(88.0, 756.0, 370.0, 812.0)
    );

    app.tap(find::label(Role::Button, "Back"));
    pump(&mut app, 2);
    assert!(app.find(&field).is_empty());
    assert!(has_button(&app, ENTER_LABEL) && has_button(&app, EMAIL));
}

#[test]
fn the_field_s_caret_and_selection_show_on_white() {
    let _app = one_app();
    let mut app = launch();
    app.tap(find::label(Role::Button, EMAIL));
    pump(&mut app, 2);
    app.tap(find::label(Role::TextInput, "Email address"));
    app.send(&InputEvent::Ime(ImeEvent::Commit("ada@example.com".into())));
    pump(&mut app, 2);
    let filled = |app: &mut Tester<(), _>, color: Color| -> Vec<Rect> {
        app.scene()
            .commands()
            .iter()
            .filter_map(|command| match command {
                Command::FillRect { rect, brush, .. } if *brush == Brush::Solid(color) => {
                    Some(*rect)
                }
                _ => None,
            })
            .collect()
    };
    let selection = theme::ON_LIGHT.with_alpha(0.2);
    let carets = filled(&mut app, theme::ON_LIGHT);
    assert_eq!(carets.len(), 1);
    assert!(carets[0].width() < 3.0, "{carets:?}");
    assert_eq!(filled(&mut app, selection), []);

    app.send(&InputEvent::EditCommand(EditCommand::SelectAll));
    pump(&mut app, 2);
    let selected = filled(&mut app, selection);
    assert_eq!(selected.len(), 1);
    assert!(selected[0].width() > 80.0, "{selected:?}");
}

/// The line of every 3 px stroke in the text colour, and the clips of the
/// layers it is drawn in.
fn rings<V: View<()>>(app: &mut Tester<(), V>) -> Vec<(Rect, Vec<Rect>)> {
    let mut clips = Vec::new();
    let mut found = Vec::new();
    for command in app.scene().commands() {
        match command {
            Command::PushLayer {
                rect, transform, ..
            }
            | Command::PushClip {
                rect, transform, ..
            } => clips.push(transform.transform_rect_bbox(*rect)),
            Command::PopLayer | Command::PopClip => {
                clips.pop();
            }
            Command::Path {
                path,
                style: PathStyle::Stroke { width, dash: None },
                brush,
                transform,
            } if *width == 3.0 && *brush == Brush::Solid(theme::TEXT) => {
                let line = transform.transform_rect_bbox(path.bounding_box());
                found.push((line, clips.clone()));
            }
            _ => {}
        }
    }
    found
}

#[test]
fn the_focused_field_wears_the_design_s_ring() {
    let _app = one_app();
    let mut app = launch();
    assert_eq!(rings(&mut app), []);
    app.tap(find::label(Role::Button, EMAIL));
    pump(&mut app, 2);
    assert_eq!(rings(&mut app), [], "not before the field has focus");

    let field = find::label(Role::TextInput, "Email address");
    app.tap(field.clone());
    pump(&mut app, 2);
    let ring = rings(&mut app);
    assert_eq!(ring.len(), 1);
    let (line, clips) = &ring[0];
    // 4.5 px out, so that the stroke covers 3 to 6 px out.
    let expected = Rect::new(15.5, 683.5, 374.5, 748.5);
    let off = [
        line.x0 - expected.x0,
        line.y0 - expected.y0,
        line.x1 - expected.x1,
        line.y1 - expected.y1,
    ];
    assert!(off.iter().all(|by| by.abs() < 0.01), "{line:?}");
    let painted = expected.inflate(1.5, 1.5);
    for clip in clips {
        assert_eq!(clip.intersect(painted), painted, "{clip:?} cuts the ring");
    }
    // Nothing moved for it.
    assert_eq!(app.bounds(&field), Rect::new(20.0, 688.0, 370.0, 744.0));
    assert_eq!(button(&app, "Back"), Rect::new(20.0, 756.0, 76.0, 812.0));
    assert_eq!(
        button(&app, "Continue"),
        Rect::new(88.0, 756.0, 370.0, 812.0)
    );

    app.tap(Point::new(195.0, 400.0));
    pump(&mut app, 2);
    assert_eq!(rings(&mut app), [], "a tap elsewhere takes the focus");
    app.tap(field.clone());
    pump(&mut app, 2);
    assert_eq!(rings(&mut app).len(), 1);

    app.tap(find::label(Role::Button, "Back"));
    pump(&mut app, 2);
    assert_eq!(rings(&mut app), []);
    app.tap(find::label(Role::Button, EMAIL));
    pump(&mut app, 2);
    assert_eq!(rings(&mut app), [], "a new form starts without focus");
}

#[test]
fn the_ring_is_whole_while_the_form_still_arrives() {
    let _app = one_app();
    let mut app = first_frame(theme::theme());
    // 1.44 s: the buttons are on their way.
    pump(&mut app, 90);
    app.tap(find::label(Role::Button, EMAIL));
    pump(&mut app, 2);
    let field = find::label(Role::TextInput, "Email address");
    app.tap(field.clone());
    pump(&mut app, 2);
    assert!(app.bounds(&field).y0 > 688.0, "it still rises");
    let ring = rings(&mut app);
    assert_eq!(ring.len(), 1);
    let (line, clips) = &ring[0];
    assert!(!clips.is_empty());
    // The stroke's outer edge, less what the curve's flattening may add.
    let painted = line.inflate(1.49, 1.49);
    for clip in clips {
        assert_eq!(clip.intersect(painted), painted, "{clip:?} cuts the ring");
    }
}

/// Whether the last frame painted the headline, the only text of its size.
fn paints_headline<V: View<()>>(app: &mut Tester<(), V>) -> bool {
    app.scene().commands().iter().any(|command| {
        matches!(command, Command::GlyphRun(run) if run.font_size == theme::HEADLINE.size)
    })
}

#[test]
fn the_headline_gives_way_where_there_is_no_room_for_it() {
    let _app = one_app();
    let mut app = launch();
    // Width, height, keyboard, and whether the headline has room.
    let screens = [
        (390.0, 844.0, 0.0, true),
        (390.0, 844.0, 260.0, true),
        (390.0, 844.0, 336.0, true),
        (375.0, 667.0, 0.0, true),
        (375.0, 667.0, 260.0, false),
        (375.0, 667.0, 336.0, false),
        (360.0, 640.0, 0.0, true),
        (360.0, 640.0, 260.0, false),
        (360.0, 640.0, 336.0, false),
        (844.0, 390.0, 0.0, false),
        // No room for the wordmark either.
        (844.0, 390.0, 200.0, false),
    ];
    for (top, controls) in [
        (find::label(Role::Button, ENTER_LABEL), [ENTER_LABEL, EMAIL]),
        (
            find::label(Role::TextInput, "Email address"),
            ["Back", "Continue"],
        ),
    ] {
        if controls[0] == "Back" {
            app.tap(find::label(Role::Button, EMAIL));
        }
        for (width, height, keyboard, room) in screens {
            let screen = format!("{width}x{height}, keyboard {keyboard}, {controls:?}");
            app.set_metrics(WindowMetrics::new(
                Size::new(width, height),
                1.0,
                WindowInsets::new(
                    WindowEdgeInsets::ZERO,
                    WindowEdgeInsets::new(0.0, 0.0, 0.0, keyboard),
                ),
            ));
            // Past the fade.
            pump(&mut app, 12);
            let block_top = app.bounds(&top).y0;
            assert!(block_top >= 0.0, "{screen}: {block_top}");
            for control in controls {
                let bounds = button(&app, control);
                assert!(
                    bounds.x0 >= 0.0 && bounds.x1 <= width && bounds.y1 <= height - keyboard,
                    "{screen}: {control} at {bounds:?}"
                );
            }
            let headline = app.find(&find::label(Role::Heading, HEADLINE));
            assert_eq!(headline.len(), usize::from(room), "{screen}");
            assert_eq!(paints_headline(&mut app), room, "{screen}");
            if let Some(headline) = headline.first() {
                assert!(headline.bounds.y1 <= block_top, "{screen}");
            }
            let wordmark = app.find(&find::text("Portfolio"));
            assert_eq!(wordmark.is_empty(), height - keyboard < 200.0, "{screen}");
            if let Some(wordmark) = wordmark.first() {
                assert!(wordmark.bounds.y1 <= block_top, "{screen}");
            }
        }
        // It comes back with the room.
        app.set_metrics(WindowMetrics::new(PHONE, 1.0, WindowInsets::default()));
        pump(&mut app, 12);
        assert!(paints_headline(&mut app));
    }
}

/// The source the engine compiles: its prelude, a line break, the fragment stage.
#[test]
fn the_shader_is_valid_wgsl() {
    let source = format!(
        "{}\n{}",
        frust_gpu::effects::VERTEX_PRELUDE,
        include_str!("../src/features/launch/launch_shader.wgsl")
    );
    let module = naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
    assert!(
        module
            .entry_points
            .iter()
            .any(|entry| entry.name == "fs_main" && entry.stage == naga::ShaderStage::Fragment)
    );
}

#[test]
fn the_insets_and_the_keyboard_move_the_words_not_the_shader() {
    let _app = one_app();
    let mut app = launch();
    app.tap(find::label(Role::Button, EMAIL));
    let bars = WindowEdgeInsets::new(0.0, 59.0, 0.0, 34.0);
    let keyboard = WindowEdgeInsets::new(0.0, 0.0, 0.0, 336.0);

    app.set_metrics(WindowMetrics::new(
        PHONE,
        1.0,
        WindowInsets::new(bars, WindowEdgeInsets::ZERO),
    ));
    pump(&mut app, 2);
    assert_eq!(app.bounds(&find::label(Role::Heading, HEADLINE)).y0, 147.0);
    assert_eq!(button(&app, "Continue").y1, 844.0 - 34.0 - 12.0);

    app.set_metrics(WindowMetrics::new(
        PHONE,
        1.0,
        WindowInsets::new(bars, keyboard),
    ));
    pump(&mut app, 2);
    let field = app.bounds(&find::label(Role::TextInput, "Email address"));
    assert_eq!(button(&app, "Continue").y1, 844.0 - 336.0 - 12.0);
    assert_eq!(field.y1, 844.0 - 336.0 - 12.0 - 56.0 - 12.0);
    assert_eq!(app.bounds(&find::label(Role::Heading, HEADLINE)).y0, 147.0);
    assert_eq!(shader(&mut app).0, PHONE.to_rect());
}

#[test]
fn the_phone_button_enters_the_app() {
    let _app = one_app();
    let mut app = launch();
    app.tap(find::label(Role::Button, ENTER_LABEL));
    app.pump_and_settle();
    assert!(on_the_tabs(&app));
}

#[test]
fn the_email_form_s_continue_enters_the_app() {
    let _app = one_app();
    let mut app = launch();
    app.tap(find::label(Role::Button, EMAIL));
    pump(&mut app, 2);
    app.tap(find::label(Role::Button, "Continue"));
    app.pump_and_settle();
    assert!(on_the_tabs(&app));
}
