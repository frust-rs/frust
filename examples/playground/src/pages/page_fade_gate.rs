//! The "Fade" section: the device gate for a page transition that fades a
//! whole page holding translucent children over glass.
//!
//! The shape it reproduces: a lower route (this page) that shows a glass bar,
//! and an upper route holding a row of five widgets at opacity 0.7, three
//! glass controls and a large opaque block, pushed with a custom transition
//! that fades the page. Every glass surface carries an explicit translucent
//! material, since an opaque one records no backdrop blur, so the lower bar
//! is a real backdrop blur at the root and the three controls are real
//! blurs inside the fading page's isolating layer.
//!
//! # Driving it
//!
//! - **Push**: tap the full-width `Push fading page` button at the top of this
//!   page. The route fades in over the first 40 % of 600 ms.
//! - **Pop**: tap the full-width `Pop` button at the top of the pushed route.
//!   The transition runs 600 ms: the route stays whole for the first half and
//!   fades out over the last 300 ms.
//!
//! Both buttons are 72 logical px tall so an `adb` tap is easy to aim.

use std::time::Duration;

use frust::authoring::Size;
use frust::motion::AnimatedOpacity;
use frust::{
    ButtonStyle, Color, CrossAxisAlignment, Curve, EdgeInsets, GlassFill, GlassMaterial, Layer,
    NavigatorController, Padding, PageTransition, ShadowSpec, SizedBox, Timing, TransitionSpec,
    View, button, colored_box, column, glass_surface, row, text,
};

use crate::PlaygroundState;

/// Height of both buttons, logical px.
const BUTTON_HEIGHT: f64 = 72.0;

/// How long the push and the pop run.
const FADE: Duration = Duration::from_millis(600);

/// The translucency each widget of the row is drawn at.
const ROW_OPACITY: f64 = 0.7;

/// How many translucent widgets the row holds.
const ROW_CHILDREN: usize = 5;

/// A progress `p` mapped through the linear window `[start, end]`, clamped.
fn window(p: f64, start: f64, end: f64) -> f32 {
    ((p - start) / (end - start)).clamp(0.0, 1.0) as f32
}

/// Keeps the page whole until half way and then fades it on pop; fades it in
/// over the first 40 % on push. The page below stays put.
fn fade_page(progress: f64, is_pop: bool, _size: Size) -> (Layer, Layer) {
    let whole = Layer::IDENTITY;
    if is_pop {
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

/// The spec both directions use: [`fade_page`] over [`FADE`], linear.
fn fade_spec() -> TransitionSpec {
    TransitionSpec::new(
        PageTransition::Custom(fade_page),
        Timing::Duration(FADE, Curve::Linear),
    )
}

/// A translucent material with a real blur intent (a Gaussian sigma in
/// logical px): it records a backdrop blur where an opaque one would not.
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

/// A full-width, tall button.
fn big_button(
    label: &'static str,
    on_press: impl Fn(&mut PlaygroundState) + 'static,
) -> impl View<PlaygroundState> {
    SizedBox::<PlaygroundState>(None, Some(BUTTON_HEIGHT))
        .child(button(label, on_press).style(ButtonStyle::Primary))
}

/// A glass control over some colour, one real backdrop blur.
fn control() -> impl View<PlaygroundState> {
    glass_surface(
        colored_box()
            .fill(Color::from_rgb8(220, 220, 240))
            .size(88.0, 48.0),
    )
    .material(glass(8.0))
}

/// The section page (the lower route): the push button and a glass bar, a
/// backdrop blur at the root.
pub fn page(state: &PlaygroundState) -> impl View<PlaygroundState> + use<> {
    let nav = state.nav.clone();
    column::<PlaygroundState>()
        .cross_axis(CrossAxisAlignment::Stretch)
        .gap(8.0)
        .child(big_button(
            "Push fading page",
            move |_state: &mut PlaygroundState| {
                let host = nav.clone();
                nav.push_with(move || upper(host.clone()), fade_spec());
            },
        ))
        .child(
            text(
                "Pushes a route that fades in over 600 ms: five widgets at opacity 0.7, three \
                 glass controls and a large opaque block, over the glass bar below.",
            )
            .size(12.0),
        )
        .child(
            glass_surface(
                colored_box()
                    .fill(Color::from_rgb8(200, 210, 230))
                    .size(f64::from(u16::MAX), 56.0),
            )
            .material(glass(20.0)),
        )
}

/// The pushed route (the upper route): the pop button, the translucent row,
/// three glass controls and a large opaque block.
pub fn upper(nav: NavigatorController<PlaygroundState>) -> impl View<PlaygroundState> {
    let fan = (0..ROW_CHILDREN).fold(row::<PlaygroundState>().gap(8.0), |fan, index| {
        let shade = u8::try_from(40 + index * 20).unwrap_or(u8::MAX);
        fan.child(AnimatedOpacity(
            ROW_OPACITY,
            colored_box()
                .fill(Color::from_rgb8(shade, 120, 200))
                .size(40.0, 40.0),
        ))
    });
    Padding(
        EdgeInsets::all(16.0),
        column::<PlaygroundState>()
            .cross_axis(CrossAxisAlignment::Stretch)
            .gap(12.0)
            .child(big_button("Pop", move |_state: &mut PlaygroundState| {
                nav.pop();
            }))
            .child(fan)
            .child(
                row::<PlaygroundState>()
                    .gap(8.0)
                    .child(control())
                    .child(control())
                    .child(control()),
            )
            .child(
                colored_box()
                    .fill(Color::from_rgb8(30, 30, 30))
                    .size(f64::from(u16::MAX), 420.0),
            ),
    )
}
