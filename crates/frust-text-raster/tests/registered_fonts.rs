//! A font registered through one [`TextContext`] is drawn by a context built
//! afterwards on another thread.

use frust_text::{FontFamily, TextContext, TextStyle};
use frust_text_raster::{RasterizeOptions, RasterizedText, rasterize};
use kurbo::Point;
use peniko::Color;

const REGISTERED: &[u8] = include_bytes!("../../../testing/fonts/NotoSans-Subset.ttf");
const OTHER: &[u8] = include_bytes!("../../frust-text/tests/fonts/Tuffy-Subset.ttf");
const TEXT: &str = "Hello";

/// Draws [`TEXT`] in `family` and checks the layout used the bytes `font`: an
/// installed system copy of the family would not pass for the registered one.
fn draw(cx: &mut TextContext, family: &str, font: &[u8]) -> RasterizedText {
    let style = TextStyle::new(32.0, Color::BLACK).with_family(FontFamily::stack([family]));
    let runs = cx.layout(TEXT, &style, None).to_scene_runs(Point::ZERO);
    assert!(!runs.is_empty(), "{family}: no glyph runs");
    for run in &runs {
        assert!(
            run.font.font().data.as_ref() == font,
            "{family}: a run resolved to another face"
        );
    }
    rasterize(cx, TEXT, &style, &RasterizeOptions::new()).expect("the text draws")
}

#[test]
fn a_context_on_another_thread_draws_the_registered_face() {
    let mut cx = TextContext::builder().without_font_cache().build();
    let mut register = |font: &[u8]| {
        let families = cx
            .register_fonts(font.to_vec())
            .expect("the face registers");
        families.into_iter().next().expect("one family").name
    };
    let (registered, other) = (register(REGISTERED), register(OTHER));
    assert_ne!(registered, other);

    let (image, different) = std::thread::spawn(move || {
        let mut cx = TextContext::builder().without_font_cache().build();
        (
            draw(&mut cx, &registered, REGISTERED),
            draw(&mut cx, &other, OTHER),
        )
    })
    .join()
    .expect("the thread finishes");

    assert!(image.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
    assert_eq!(image.skipped_glyphs, 0);
    assert!(
        (image.width, image.height, &image.rgba)
            != (different.width, different.height, &different.rgba),
        "two families drew the same image"
    );
}
