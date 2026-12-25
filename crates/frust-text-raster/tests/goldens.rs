//! Golden images of [`rasterize`]: one string per script, drawn with a bundled
//! face at 32 px and scale 1, compared with `tests/goldens/<name>.png`.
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
//! No bundled test face covers the Vietnamese alphabet, so the `vietnamese`
//! case reads the web shell's variable Inter in place. It asks for weight 600,
//! which also holds the drawing of a run's variation coordinates.

use std::path::{Path, PathBuf};

use frust_text::{FontFamily, FontWeight, TextContext, TextStyle};
use frust_text_raster::{RasterizeOptions, rasterize};
use image::RgbaImage;
use kurbo::Point;
use peniko::Color;

const LATIN: &[u8] = include_bytes!("../../../testing/fonts/NotoSans-Subset.ttf");
const ARABIC: &[u8] = include_bytes!("../../../testing/fonts/NotoSansArabic-Subset.ttf");
const HAN: &[u8] = include_bytes!("../../../testing/fonts/NotoSansJP-Subset.otf");
const THAI: &[u8] = include_bytes!("../../../testing/fonts/NotoSansThai-Subset.ttf");
const INTER: &[u8] = include_bytes!("../../frust-shell-web/fonts/InterVariable.ttf");

/// Mid-tone colours: every channel is between 0 and 255 and differs from the
/// others, so a wrong un-premultiply or a swapped channel shows.
const RUST: Color = Color::from_rgb8(190, 90, 40);
const TEAL_60: Color = Color::from_rgba8(30, 120, 150, 153);

// `rasterize` uses the best SIMD level the CPU has. In an experiment made
// before this crate existed, a phone at Neon and x86 at the baseline level
// differed in at most 8 bytes of about 2 MB, each by 1. For these goldens the
// scalar and AVX2 levels of an i5-12600 differ in 0 bytes. The limits below
// leave room above both. They hold the premultiplied bytes: at a low alpha one
// level there is many levels of the straight colour. The size and the baseline
// are the same on every CPU, so they are compared exactly.
/// The most a byte may differ from the baseline's.
const MAX_BYTE_DELTA: u8 = 2;
/// The most bytes that may differ at all, per thousand (0.5 %).
const MAX_DIFFERING_PER_THOUSAND: usize = 5;

/// One golden case and what its image must measure.
struct Golden {
    name: &'static str,
    font: &'static [u8],
    text: &'static str,
    color: Color,
    /// A weight to ask of a variable face, which must then draw it by its
    /// variation coordinates; `None` for the regular weight.
    variable_weight: Option<FontWeight>,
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
        color: RUST,
        variable_weight: None,
        max_width: None,
        size: (173, 44),
        baseline: 34.0,
    });
}

/// The marks over the capital reach above the line's box, and the image grows.
#[test]
fn vietnamese() {
    check(&Golden {
        name: "vietnamese",
        font: INTER,
        text: "Tiếng Việt: phở, bánh mì, NGUYỄN",
        color: Color::BLACK,
        variable_weight: Some(FontWeight::SEMI_BOLD),
        max_width: None,
        size: (532, 45),
        baseline: 36.0,
    });
}

#[test]
fn han() {
    check(&Golden {
        name: "han",
        font: HAN,
        text: "日本語, 日本",
        color: Color::BLACK,
        variable_weight: None,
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
        color: Color::BLACK,
        variable_weight: None,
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
        color: TEAL_60,
        variable_weight: None,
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
    let mut style = TextStyle::new(32.0, golden.color).with_family(FontFamily::stack(names));
    if let Some(weight) = golden.variable_weight {
        style = style.with_weight(weight);
    }

    let runs = cx
        .layout(golden.text, &style, golden.max_width)
        .to_scene_runs(Point::ZERO);
    assert!(!runs.is_empty(), "no glyph runs");
    for run in &runs {
        assert!(
            run.font.font().data.as_ref() == golden.font,
            "a run resolved to a face other than the bundled one"
        );
        if golden.variable_weight.is_some() {
            assert!(
                !run.font.normalized_coords().is_empty(),
                "the weight set no variation coordinates"
            );
            assert_eq!(run.font.embolden(), 0.0, "the weight was faked");
        }
    }

    let mut options = RasterizeOptions::new();
    if let Some(max_width) = golden.max_width {
        options = options.with_max_width(max_width);
    }
    let image = rasterize(&mut cx, golden.text, &style, &options).expect("the text draws");
    assert_eq!(cx.notdef_glyph_count(), 0, "a character has no glyph");
    assert_eq!(image.skipped_glyphs, 0, "a glyph was not drawn");
    assert!(!image.clipped, "ink was cut off");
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
    if let Err(difference) = compare(&premultiplied(&drawn), &premultiplied(&expected)) {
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

/// The bytes the renderer wrote, up to rounding, before they became straight.
fn premultiplied(image: &RgbaImage) -> Vec<u8> {
    image
        .pixels()
        .flat_map(|pixel| {
            let [r, g, b, a] = pixel.0;
            let scaled = |channel| ((u16::from(channel) * u16::from(a) + 127) / 255) as u8;
            [scaled(r), scaled(g), scaled(b), a]
        })
        .collect()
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
