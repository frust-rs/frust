//! Chinese in Apple's system font, whose outlines are only in `hvgl`. Each case
//! passes without running where the system Han face is not `hvgl`-only, and
//! fails there instead with `FRUST_REQUIRE_SYSTEM_HAN=1`.
#![cfg(target_os = "macos")]

use std::time::Instant;

use frust_text::{FontWeight, RenderCapabilities, TextContext, TextStyle};
use frust_text_raster::{RasterizeOptions, RasterizedText, rasterize};
use kurbo::Point;
use peniko::{Color, FontData};
use read_fonts::FontRef;

/// The Simplified and Traditional strings, with their locales.
const SAMPLE: (&str, &str) = ("\u{6837}\u{7247}", "zh-Hans");
const NAME: (&str, &str) = ("\u{9648}\u{96c5}", "zh-Hans");
const TRADITIONAL: (&str, &str) = ("\u{6a23}\u{7247}", "zh-Hant");

fn style(locale: &str) -> TextStyle {
    TextStyle::new(32.0, Color::BLACK).with_locale(Some(locale))
}

/// The tags of `font`'s tables.
fn tables(font: &FontData) -> Vec<String> {
    let face = FontRef::from_index(font.data.data(), font.index).expect("the face parses");
    let records = face.table_directory().table_records().iter();
    records.map(|record| record.tag().to_string()).collect()
}

/// Whether the system draws every string here from an `hvgl`-only face, which
/// must then be a PingFang; says which face it is when not `hvgl`-only.
fn system_han_is_hvgl(cx: &mut TextContext) -> bool {
    for (text, locale) in [SAMPLE, NAME, TRADITIONAL] {
        let layout = cx.layout(text, &style(locale), None);
        let runs = layout.to_scene_runs(Point::ZERO);
        let run = runs.first().expect("a run");
        let name = run.font.postscript_name();
        let tables = tables(run.font.font());
        let has = |tag: &str| tables.iter().any(|table| table == tag);
        if !has("hvgl") || ["glyf", "CFF ", "CFF2"].into_iter().any(has) {
            let why = format!("system Han face is {name:?} {tables:?}");
            let required = std::env::var_os("FRUST_REQUIRE_SYSTEM_HAN");
            assert!(required.is_none_or(|set| set != "1"), "skipped: {why}");
            eprintln!("skipped: {why}");
            return false;
        }
        assert!(
            name.is_some_and(|name| name.starts_with("PingFang")),
            "the system `hvgl` Han face for {locale} is {name:?}, not a PingFang: {tables:?}"
        );
    }
    true
}

fn draw(cx: &mut TextContext, text: &str, style: &TextStyle) -> RasterizedText {
    rasterize(cx, text, style, &RasterizeOptions::new()).expect("the text draws")
}

/// How many pixels hold any ink.
fn inked(image: &RasterizedText) -> usize {
    let pixels = image.rgba.as_chunks::<4>().0;
    pixels.iter().filter(|pixel| pixel[3] > 0).count()
}

#[test]
fn simplified_han_is_drawn_inside_the_image() {
    let mut cx = TextContext::new();
    if !system_han_is_hvgl(&mut cx) {
        return;
    }
    let style = style(SAMPLE.1);
    let options = RasterizeOptions::new().with_padding(1);
    let mut times = Vec::new();
    let mut images = Vec::new();
    for _ in 0..10 {
        let start = Instant::now();
        images.push(rasterize(&mut cx, SAMPLE.0, &style, &options).expect("draws"));
        times.push(start.elapsed());
    }
    eprintln!("first call {:?}, tenth call {:?}", times[0], times[9]);

    let image = &images[0];
    assert_eq!(image.skipped_glyphs, 0);
    assert!(inked(image) > 300, "{image:?}");
    assert!(!image.clipped && !image.approximate_bounds, "{image:?}");
    let (width, height) = (image.width as usize, image.height as usize);
    for (i, pixel) in image.rgba.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % width, i / width);
        let edge = x == 0 || y == 0 || x == width - 1 || y == height - 1;
        assert!(!edge || pixel[3] == 0, "ink at the edge: {x} {y}");
    }
}

#[test]
fn other_han_strings_are_drawn() {
    let mut cx = TextContext::new();
    if !system_han_is_hvgl(&mut cx) {
        return;
    }
    for (text, locale) in [NAME, TRADITIONAL] {
        let image = draw(&mut cx, text, &style(locale));
        assert_eq!(image.skipped_glyphs, 0, "{text}");
        assert!(inked(&image) > 300, "{text}: {image:?}");
    }
}

#[test]
fn a_heavier_weight_has_more_ink() {
    let mut cx = TextContext::new();
    if !system_han_is_hvgl(&mut cx) {
        return;
    }
    let mut ink = |weight| {
        let image = draw(&mut cx, SAMPLE.0, &style(SAMPLE.1).with_weight(weight));
        assert_eq!(image.skipped_glyphs, 0);
        inked(&image)
    };
    let (light, semibold) = (ink(FontWeight::LIGHT), ink(FontWeight::SEMI_BOLD));
    assert!(semibold > light, "{semibold} {light}");
}

#[test]
fn latin_and_han_are_drawn_together() {
    let mut cx = TextContext::new();
    if !system_han_is_hvgl(&mut cx) {
        return;
    }
    let style = style(SAMPLE.1);
    let mixed = draw(&mut cx, &format!("Abc {}", SAMPLE.0), &style);
    assert_eq!(mixed.skipped_glyphs, 0);
    for part in ["Abc", SAMPLE.0] {
        assert!(mixed.width > draw(&mut cx, part, &style).width, "{part}");
    }
}

#[test]
fn every_call_and_thread_draws_the_same_bytes() {
    let mut cx = TextContext::new();
    if !system_han_is_hvgl(&mut cx) {
        return;
    }
    let first = draw(&mut cx, SAMPLE.0, &style(SAMPLE.1));
    let second = draw(&mut cx, SAMPLE.0, &style(SAMPLE.1));
    assert!(first == second, "{first:?} {second:?}");
    let there = std::thread::spawn(|| {
        let mut cx = TextContext::new();
        draw(&mut cx, SAMPLE.0, &style(SAMPLE.1))
    })
    .join()
    .expect("the thread finishes");
    assert!(first == there, "{first:?} {there:?}");
}

#[test]
fn a_context_that_refuses_hvgl_draws_missing_glyph_boxes() {
    if !system_han_is_hvgl(&mut TextContext::new()) {
        return;
    }
    let capabilities = RenderCapabilities {
        hvgl_via_coretext: false,
        ..RenderCapabilities::default()
    };
    let mut cx = TextContext::builder()
        .render_capabilities(capabilities)
        .build();
    let image = draw(&mut cx, SAMPLE.0, &style(SAMPLE.1));
    assert_eq!(cx.notdef_glyph_count(), 2);
    assert_eq!(image.skipped_glyphs, 0);
}
