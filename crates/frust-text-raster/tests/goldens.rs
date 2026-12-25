//! Golden images of [`rasterize`]: one string per script, drawn with a bundled
//! test face at 32 px and scale 1, compared with `tests/goldens/<name>.png`.
//!
//! A missing baseline fails. After an intended change, regenerate with
//!
//! ```text
//! UPDATE_GOLDENS=1 cargo test -p frust-text-raster --test goldens
//! ```
//!
//! then look at every PNG before committing it. A size or baseline that moved
//! is not rewritten: change it in the case's [`Golden`] record first. A
//! failing comparison leaves the drawn image in the build's `tmp` directory.
//!
//! The faces are the only ones registered, and each case checks that every
//! glyph run resolved to its face, so no system font shows in a picture.
//!
//! No bundled face covers the Vietnamese alphabet. The `vietnamese` case
//! stacks the marks the Latin subset does have (a circumflex over `é`), so a
//! golden of real Vietnamese text is still owed.

use std::path::{Path, PathBuf};

use frust_text::{FontFamily, TextContext, TextStyle};
use frust_text_raster::{RasterizeOptions, rasterize};
use image::RgbaImage;
use kurbo::Point;
use peniko::Color;

const LATIN: &[u8] = include_bytes!("../../../testing/fonts/NotoSans-Subset.ttf");
const ARABIC: &[u8] = include_bytes!("../../../testing/fonts/NotoSansArabic-Subset.ttf");
const HAN: &[u8] = include_bytes!("../../../testing/fonts/NotoSansJP-Subset.otf");
const THAI: &[u8] = include_bytes!("../../../testing/fonts/NotoSansThai-Subset.ttf");

// `rasterize` uses the best SIMD level the CPU has. Between two levels (Neon
// on a phone, the baseline level on x86) at most 8 bytes of about 2 MB
// differed, each by 1, so the limits below leave room above that.
/// The most a byte may differ from the baseline's.
const MAX_BYTE_DELTA: u8 = 2;
/// The most bytes that may differ at all, per thousand (0.5 %).
const MAX_DIFFERING_PER_THOUSAND: usize = 5;

/// One golden case and what its image must measure.
struct Golden {
    name: &'static str,
    font: &'static [u8],
    text: &'static str,
    max_width: Option<f32>,
    size: (u32, u32),
    baseline: f32,
}

#[test]
fn latin() {
    check(&Golden {
        name: "latin",
        font: LATIN,
        text: "Hello, Hello",
        max_width: None,
        size: (173, 44),
        baseline: 34.0,
    });
}

#[test]
fn vietnamese() {
    check(&Golden {
        name: "vietnamese",
        font: LATIN,
        text: "é\u{302} He\u{302}é\u{302}llo\u{302}",
        max_width: None,
        size: (123, 44),
        baseline: 34.0,
    });
}

#[test]
fn han() {
    check(&Golden {
        name: "han",
        font: HAN,
        text: "日本語, 日本",
        max_width: None,
        size: (177, 47),
        baseline: 37.0,
    });
}

#[test]
fn thai() {
    check(&Golden {
        name: "thai",
        font: THAI,
        text: "ที่นี่ผู้ดูแลกุ้งปิ้ง",
        max_width: None,
        size: (189, 49),
        baseline: 34.0,
    });
}

/// A right-to-left line in a box wider than itself: it ends at the right edge.
#[test]
fn arabic() {
    check(&Golden {
        name: "arabic",
        font: ARABIC,
        text: "مرحبا, مرحبا",
        max_width: Some(240.0),
        size: (240, 68),
        baseline: 43.0,
    });
}

#[test]
fn the_comparison_holds_both_limits() {
    let baseline = vec![100u8; 1000];
    let changed = |bytes: usize, by: u8| {
        let mut drawn = baseline.clone();
        drawn[..bytes].iter_mut().for_each(|byte| *byte += by);
        compare(&drawn, &baseline)
    };
    assert!(changed(0, 0).is_ok());
    assert!(changed(5, 2).is_ok());
    assert!(changed(6, 1).is_err());
    assert!(changed(1, 3).is_err());
    assert!(compare(&baseline[1..], &baseline).is_err());
}

/// Draws `golden` and compares it with its baseline, or writes the baseline
/// when `UPDATE_GOLDENS=1`.
fn check(golden: &Golden) {
    let mut cx = TextContext::builder().without_font_cache().build();
    let families = cx
        .register_fonts(golden.font.to_vec())
        .expect("the bundled face registers");
    let names = families.into_iter().map(|family| family.name);
    let style = TextStyle::new(32.0, Color::BLACK).with_family(FontFamily::stack(names));

    let runs = cx
        .layout(golden.text, &style, golden.max_width)
        .to_scene_runs(Point::ZERO);
    assert!(!runs.is_empty(), "no glyph runs");
    for run in &runs {
        assert!(
            run.font.font().data.as_ref() == golden.font,
            "a run resolved to a face other than the bundled one"
        );
    }

    let mut options = RasterizeOptions::new();
    if let Some(max_width) = golden.max_width {
        options = options.with_max_width(max_width);
    }
    let image = rasterize(&mut cx, golden.text, &style, &options).expect("the text draws");
    assert_eq!(cx.notdef_glyph_count(), 0, "a character has no glyph");
    assert_eq!(image.skipped_glyphs, 0, "a glyph was not drawn");
    assert_eq!(
        ((image.width, image.height), image.baseline),
        (golden.size, golden.baseline),
        "size and baseline"
    );

    let drawn = RgbaImage::from_raw(image.width, image.height, image.rgba)
        .expect("the pixels fill the size");
    let path = baseline_path(golden.name);
    if std::env::var("UPDATE_GOLDENS").is_ok_and(|value| value == "1") {
        drawn.save(&path).expect("the baseline is written");
        return;
    }
    let expected = image::open(&path)
        .unwrap_or_else(|error| panic!("no baseline at {}: {error}", path.display()))
        .into_rgba8();
    assert_eq!(drawn.dimensions(), expected.dimensions(), "baseline size");
    if let Err(difference) = compare(drawn.as_raw(), expected.as_raw()) {
        let actual =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-actual.png", golden.name));
        drawn.save(&actual).expect("the drawn image is written");
        panic!(
            "{}: {difference}; drawn image: {}",
            golden.name,
            actual.display()
        );
    }
}

fn baseline_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/goldens")
        .join(format!("{name}.png"))
}

/// Holds `drawn` to the two limits against `expected`.
fn compare(drawn: &[u8], expected: &[u8]) -> Result<(), String> {
    if drawn.len() != expected.len() {
        return Err(format!("{} bytes, not {}", drawn.len(), expected.len()));
    }
    let deltas = || drawn.iter().zip(expected).map(|(a, b)| a.abs_diff(*b));
    let differing = deltas().filter(|delta| *delta != 0).count();
    let largest = deltas().max().unwrap_or(0);
    if largest > MAX_BYTE_DELTA || differing * 1000 > drawn.len() * MAX_DIFFERING_PER_THOUSAND {
        return Err(format!(
            "{differing} of {} bytes differ, by up to {largest}",
            drawn.len()
        ));
    }
    Ok(())
}
