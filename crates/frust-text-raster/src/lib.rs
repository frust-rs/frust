//! Draws one styled string into RGBA pixels on the CPU: no window, no GPU, no
//! UI runtime.
//!
//! [`rasterize`] lays the text out with a [`TextContext`] (the framework's own
//! font matching, shaping and wrapping) and draws the resulting glyph runs
//! with `vello_cpu`, the CPU renderer built on the same strip core as
//! `frust-engine`. It runs on any thread that owns the context.
//!
//! # What the pixels are
//!
//! - Glyphs are never hinted, on any platform, so the output does not follow a
//!   platform's hinting policy. It matches the engine's unhinted (mobile) path.
//! - The best vector instructions the CPU has are used, and a colour channel
//!   may differ by one level between CPUs. Compare images from different
//!   machines with a tolerance.
//! - A run's variation coordinates, synthetic bold and synthetic slant are all
//!   drawn.
//! - Text decorations (underline, line-through) are not drawn: the layout
//!   reports them as rectangles, never as glyph runs.
//!
//! # Fonts that cannot be drawn
//!
//! See [`RasterizedText::skipped_glyphs`]. A face that does not parse is
//! skipped, not a panic. The outlines *inside* a face that does parse are not
//! validated: `glifo` panics on a corrupt one, so register only font files you
//! trust.

use frust_scene::GlyphRun;
use frust_text::{TextContext, TextStyle};
use glifo::FontEmbolden;
use kurbo::{Affine, Diagonal2, Point};
use peniko::{Brush, FontData};
use read_fonts::types::Tag;
use read_fonts::{FontRef, TableProvider};
use vello_cpu_oracle::{Glyph, Level, PixmapMut, RenderContext, RenderSettings, Resources};

/// The widest image drawn, in pixels. Measured for `vello_cpu` 0.2.0: from
/// 65,409 px a release build paints wrong pixels and reports nothing. Measure
/// again when that pin moves.
const MAX_WIDTH: u32 = 65_408;

/// The tallest image drawn, in pixels. Measured for `vello_cpu` 0.2.0: from
/// 65,533 px it panics. Measure again when that pin moves.
const MAX_HEIGHT: u32 = 65_532;

/// Bytes per RGBA8 pixel.
const BYTES_PER_PIXEL: usize = 4;

/// A string drawn into pixels by [`rasterize`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct RasterizedText {
    /// The image's width in pixels, padding included.
    pub width: u32,
    /// The image's height in pixels, padding included.
    pub height: u32,
    /// Straight (not premultiplied) RGBA8, row-major from the top left:
    /// `width * height * 4` bytes. A fully transparent pixel is all zeros.
    pub rgba: Vec<u8>,
    /// The first line's baseline, in pixels from the top of the image.
    pub baseline: f32,
    /// How many glyphs were left out of the image because their face cannot be
    /// drawn.
    ///
    /// The rule is per face, and counts every glyph of a run on it:
    ///
    /// - a face with bitmap colour glyphs (a `CBDT` or `sbix` table) and no
    ///   `COLR` table, as many emoji fonts are: bitmaps are not decoded;
    /// - a face that cannot be parsed.
    ///
    /// A `COLR` face is drawn in colour and not counted. A character no font
    /// covers is not counted either: it is drawn as the face's missing-glyph
    /// box ([`TextContext::notdef_glyph_count`] counts those).
    pub skipped_glyphs: u32,
}

/// How [`rasterize`] sizes the image.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct RasterizeOptions {
    /// The width lines wrap at, in the style's own units (before `scale`).
    /// `None`, the default, breaks only at hard line breaks.
    pub max_width: Option<f32>,
    /// Pixels per layout unit: 2.0 draws the same layout at twice the
    /// resolution. Must be finite and above zero. Default 1.0.
    pub scale: f32,
    /// Transparent pixels added on every side, after `scale`. Default 0.
    ///
    /// The image is otherwise exactly the layout's box, and ink can leave it: a
    /// tall fallback face, a synthetic slant or an overhanging glyph may cross
    /// an edge and is cut off there. A few pixels of padding keep it.
    pub padding: u32,
}

impl Default for RasterizeOptions {
    fn default() -> Self {
        Self {
            max_width: None,
            scale: 1.0,
            padding: 0,
        }
    }
}

impl RasterizeOptions {
    /// The defaults: no wrapping, scale 1.0, no padding.
    pub fn new() -> Self {
        Self::default()
    }

    /// Wraps lines at `max_width` layout units.
    #[must_use]
    pub fn with_max_width(mut self, max_width: f32) -> Self {
        self.max_width = Some(max_width);
        self
    }

    /// Draws `scale` pixels per layout unit.
    #[must_use]
    pub fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    /// Adds `padding` transparent pixels on every side.
    #[must_use]
    pub fn with_padding(mut self, padding: u32) -> Self {
        self.padding = padding;
        self
    }
}

/// Why [`rasterize`] returned no image.
#[derive(thiserror::Error, Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RasterizeError {
    /// The text is empty, or lays out to no area (whitespace only).
    #[error("the text has no area to draw")]
    Empty,
    /// The image would be wider than 65,408 px or taller than 65,532 px, or
    /// its pixels do not fit in memory. Carries the size it would have had.
    #[error("a {width} x {height} px image is too large to draw")]
    TooLarge {
        /// The refused width in pixels, padding included.
        width: u32,
        /// The refused height in pixels, padding included.
        height: u32,
    },
    /// [`RasterizeOptions::scale`] is zero, negative or not finite.
    #[error("the scale must be finite and above zero")]
    InvalidScale,
}

/// Lays `text` out in `style` and draws it into a transparent image.
///
/// The image is the layout's size times [`RasterizeOptions::scale`], rounded
/// up, plus [`RasterizeOptions::padding`] on every side. The text is drawn in
/// the style's colour; see the [crate docs](crate) for what is not drawn.
///
/// # Errors
///
/// See [`RasterizeError`]. The size is checked before any pixel is allocated.
pub fn rasterize(
    cx: &mut TextContext,
    text: &str,
    style: &TextStyle,
    options: &RasterizeOptions,
) -> Result<RasterizedText, RasterizeError> {
    let scale = f64::from(options.scale);
    if !(scale.is_finite() && scale > 0.0) {
        return Err(RasterizeError::InvalidScale);
    }
    let layout = cx.layout(text, style, options.max_width);
    let size = layout.size();
    // Negated so a NaN dimension counts as no area.
    if text.is_empty() || !(size.width > 0.0 && size.height > 0.0) {
        return Err(RasterizeError::Empty);
    }

    let (width, height) = image_size(size.width, size.height, scale, options.padding)?;
    let mut rgba = transparent_pixels(width, height)?;
    let to_image = Affine::translate((f64::from(options.padding), f64::from(options.padding)))
        * Affine::scale(scale);
    let runs = layout.to_scene_runs(Point::ZERO);
    let skipped_glyphs = draw_runs(&runs, to_image, width, height, &mut rgba)?;
    unpremultiply(&mut rgba);

    Ok(RasterizedText {
        width: u32::from(width),
        height: u32::from(height),
        rgba,
        baseline: (layout.first_baseline() * scale + f64::from(options.padding)) as f32,
        skipped_glyphs,
    })
}

/// The image's size for a `width` x `height` layout, or `TooLarge` past
/// [`MAX_WIDTH`] or [`MAX_HEIGHT`].
fn image_size(
    width: f64,
    height: f64,
    scale: f64,
    padding: u32,
) -> Result<(u16, u16), RasterizeError> {
    // In `f64` throughout, so nothing wraps; the casts to `u32` saturate.
    let pixels = |length: f64| ((length * scale).ceil() + 2.0 * f64::from(padding)) as u32;
    let (width, height) = (pixels(width), pixels(height));
    let too_large = RasterizeError::TooLarge { width, height };
    if width > MAX_WIDTH || height > MAX_HEIGHT {
        return Err(too_large);
    }
    match (u16::try_from(width), u16::try_from(height)) {
        (Ok(width), Ok(height)) => Ok((width, height)),
        _ => Err(too_large),
    }
}

/// The image's zeroed pixels, or `TooLarge` when they cannot be allocated (two
/// allowed sides can still multiply past a 32-bit address space).
fn transparent_pixels(width: u16, height: u16) -> Result<Vec<u8>, RasterizeError> {
    let too_large = RasterizeError::TooLarge {
        width: u32::from(width),
        height: u32::from(height),
    };
    let len = usize::from(width)
        .checked_mul(usize::from(height))
        .and_then(|pixels| pixels.checked_mul(BYTES_PER_PIXEL))
        .ok_or(too_large)?;
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(len).map_err(|_| too_large)?;
    rgba.resize(len, 0);
    Ok(rgba)
}

/// Draws `runs`, mapped by `to_image`, into `rgba` as premultiplied pixels, and
/// returns how many glyphs were skipped.
fn draw_runs(
    runs: &[GlyphRun],
    to_image: Affine,
    width: u16,
    height: u16,
    rgba: &mut [u8],
) -> Result<u32, RasterizeError> {
    let settings = RenderSettings {
        level: Level::try_detect().unwrap_or(Level::baseline()),
        num_threads: 0,
    };
    let mut cx = RenderContext::new_with(width, height, settings);
    let mut resources = Resources::new();
    let mut skipped = 0u32;
    for run in runs {
        if !draw_run(&mut cx, &mut resources, run, to_image) {
            let glyphs = u32::try_from(run.glyphs.len()).unwrap_or(u32::MAX);
            skipped = skipped.saturating_add(glyphs);
        }
    }
    cx.flush();
    // The buffer was sized for this image, so the view always exists.
    let target = PixmapMut::new(width, height, rgba).ok_or(RasterizeError::TooLarge {
        width: u32::from(width),
        height: u32::from(height),
    })?;
    cx.render(target, &mut resources);
    Ok(skipped)
}

/// Draws one run, or returns `false` when it cannot be drawn.
fn draw_run(
    cx: &mut RenderContext,
    resources: &mut Resources,
    run: &GlyphRun,
    to_image: Affine,
) -> bool {
    let font = run.font.font();
    let Some(units_per_em) = drawable_units_per_em(font) else {
        return false;
    };
    // A layout paints every run in its style's one colour.
    let Brush::Solid(color) = &run.brush else {
        return false;
    };
    cx.set_transform(to_image * run.transform);
    cx.set_paint(*color);
    let builder = cx
        .glyph_run(resources, font)
        .font_size(run.font_size)
        .font_embolden(embolden(run.font.embolden(), units_per_em))
        .normalized_coords(run.font.normalized_coords())
        .hint(false);
    // Glyph space is y-down here, so leaning the top to the right is a negative
    // shear.
    let builder = match run.font.skew_degrees() {
        0.0 => builder,
        degrees => {
            builder.glyph_transform(Affine::skew(-f64::from(degrees).to_radians().tan(), 0.0))
        }
    };
    builder.fill_glyphs(run.glyphs.iter().map(|glyph| Glyph {
        id: glyph.id,
        x: glyph.x,
        y: glyph.y,
    }));
    true
}

/// `font`'s units per em, or `None` when the face must not reach `glifo`.
///
/// `glifo` unwraps both the face's parse and its `head` table, and divides by
/// the units per em; it draws nothing for bitmap colour glyphs and does not say
/// so (see [`RasterizedText::skipped_glyphs`]).
fn drawable_units_per_em(font: &FontData) -> Option<u16> {
    let face = FontRef::from_index(font.data.data(), font.index).ok()?;
    let units_per_em = face.head().ok()?.units_per_em();
    let has = |tag: &[u8; 4]| face.table_data(Tag::new(tag)).is_some();
    let bitmap_only_color = (has(b"CBDT") || has(b"sbix")) && !has(b"COLR");
    (units_per_em > 0 && !bitmap_only_color).then_some(units_per_em)
}

/// The outline growth for a synthetic bold of `fraction` em.
///
/// `fraction` is the whole added stroke, so each side grows by half of it. The
/// unit is the face's own: `glifo` emboldens an unhinted outline before scaling
/// it from units per em to the drawn size.
fn embolden(fraction: f32, units_per_em: u16) -> FontEmbolden {
    let per_side = f64::from(fraction) * f64::from(units_per_em) * 0.5;
    if per_side > 0.0 {
        FontEmbolden::new(Diagonal2::new(per_side, per_side))
    } else {
        FontEmbolden::default()
    }
}

/// Compiles the README's example.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

/// Turns premultiplied RGBA8 into straight RGBA8, in place.
fn unpremultiply(rgba: &mut [u8]) {
    for pixel in rgba.as_chunks_mut::<BYTES_PER_PIXEL>().0 {
        match pixel[3] {
            0 => pixel.fill(0),
            u8::MAX => {}
            alpha => {
                let alpha = u32::from(alpha);
                for channel in &mut pixel[..3] {
                    let straight = (u32::from(*channel) * 255 + alpha / 2) / alpha;
                    *channel = straight.min(255) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust_text::{FontFamily, FontStyle, FontWeight, TextLayout};
    use peniko::{Blob, Color};

    const LATIN: &[u8] = include_bytes!("../../../testing/fonts/NotoSans-Subset.ttf");
    const CJK: &[u8] = include_bytes!("../../../testing/fonts/NotoSansJP-Subset.otf");
    const COLR: &[u8] = include_bytes!("../../../testing/fonts/NotoEmoji-COLRv1-Subset.ttf");
    const CBDT: &[u8] = include_bytes!("../../../testing/fonts/NotoColorEmoji-CBDT-Subset.ttf");
    const RED: Color = Color::from_rgb8(255, 0, 0);

    /// A context and a style on `font` alone.
    fn setup(font: Vec<u8>, size: f32) -> (TextContext, TextStyle) {
        let mut cx = TextContext::builder().without_font_cache().build();
        let families = cx.register_fonts(font).expect("the test font registers");
        let names = families.into_iter().map(|family| family.name);
        let style = TextStyle::new(size, RED).with_family(FontFamily::stack(names));
        (cx, style)
    }

    fn latin(size: f32) -> (TextContext, TextStyle) {
        setup(LATIN.to_vec(), size)
    }

    fn draw(cx: &mut TextContext, style: &TextStyle, options: RasterizeOptions) -> RasterizedText {
        rasterize(cx, "Hello", style, &options).expect("the text draws")
    }

    fn pixels(image: &RasterizedText) -> &[[u8; 4]] {
        image.rgba.as_chunks::<4>().0
    }

    /// The sum of the image's alpha: how much ink it holds.
    fn ink(image: &RasterizedText) -> u64 {
        pixels(image).iter().map(|p| u64::from(p[3])).sum()
    }

    /// The mean column of the ink in `rows`.
    fn ink_center_x(image: &RasterizedText, rows: std::ops::Range<usize>) -> f64 {
        let width = image.width as usize;
        let (mut sum, mut weight) = (0.0, 0.0);
        for row in pixels(image)
            .chunks_exact(width)
            .take(rows.end)
            .skip(rows.start)
        {
            for (x, pixel) in row.iter().enumerate() {
                sum += x as f64 * f64::from(pixel[3]);
                weight += f64::from(pixel[3]);
            }
        }
        assert!(weight > 0.0, "no ink in rows {rows:?}");
        sum / weight
    }

    #[test]
    fn the_image_is_the_scaled_layout_plus_padding() {
        let (mut cx, style) = latin(32.0);
        let layout = cx.layout("Hello", &style, None);
        for (scale, padding) in [(1.0, 0), (1.5, 0), (1.0, 3), (2.25, 7)] {
            let options = RasterizeOptions::new()
                .with_scale(scale)
                .with_padding(padding);
            let image = draw(&mut cx, &style, options);
            let scaled = |length: f64| (length * f64::from(scale)).ceil() as u32 + 2 * padding;
            assert_eq!(image.width, scaled(layout.size().width));
            assert_eq!(image.height, scaled(layout.size().height));
            assert_eq!(image.rgba.len(), (image.width * image.height * 4) as usize);
            let baseline = layout.first_baseline() * f64::from(scale) + f64::from(padding);
            assert!((f64::from(image.baseline) - baseline).abs() < 1e-3);
            assert!(ink(&image) > 0);
            assert_eq!(image.skipped_glyphs, 0);
        }
    }

    #[test]
    fn scale_two_doubles_the_image() {
        let (mut cx, style) = latin(32.0);
        let once = draw(&mut cx, &style, RasterizeOptions::new());
        let twice = draw(&mut cx, &style, RasterizeOptions::new().with_scale(2.0));
        // Each side is rounded up once, so doubling may land one pixel lower.
        assert!(once.width * 2 - twice.width <= 1);
        assert!(once.height * 2 - twice.height <= 1);
        assert_eq!(twice.baseline, once.baseline * 2.0);
    }

    #[test]
    fn padding_moves_the_ink_and_nothing_else() {
        let (mut cx, style) = latin(32.0);
        let plain = draw(&mut cx, &style, RasterizeOptions::new());
        let padded = draw(&mut cx, &style, RasterizeOptions::new().with_padding(5));
        let rows = pixels(&plain).chunks_exact(plain.width as usize);
        let padded_rows = pixels(&padded).chunks_exact(padded.width as usize).skip(5);
        for (y, (row, padded_row)) in rows.zip(padded_rows).enumerate() {
            assert_eq!(row, &padded_row[5..5 + row.len()], "row {y}");
        }
    }

    #[test]
    fn colors_are_straight_alpha() {
        let (mut cx, style) = latin(32.0);
        let image = draw(&mut cx, &style, RasterizeOptions::new());
        let mut partial = 0;
        for pixel in pixels(&image) {
            match pixel[3] {
                0 => assert_eq!(*pixel, [0; 4]),
                alpha => assert_eq!(*pixel, [255, 0, 0, alpha]),
            }
            partial += usize::from(!matches!(pixel[3], 0 | 255));
        }
        assert!(partial > 0, "antialiased edges have partial alpha");
    }

    #[test]
    fn unpremultiply_restores_the_color() {
        let mut rgba = vec![64, 32, 0, 128, 9, 9, 9, 0, 1, 2, 3, 255, 200, 0, 0, 100];
        unpremultiply(&mut rgba);
        assert_eq!(
            rgba,
            [128, 64, 0, 128, 0, 0, 0, 0, 1, 2, 3, 255, 255, 0, 0, 100]
        );
    }

    #[test]
    fn a_max_width_wraps_into_more_rows() {
        let (mut cx, style) = latin(32.0);
        let text = "Hello Hello Hello";
        let one = rasterize(&mut cx, text, &style, &RasterizeOptions::new()).expect("draws");
        let options = RasterizeOptions::new().with_max_width(100.0);
        let wrapped = rasterize(&mut cx, text, &style, &options).expect("draws");
        assert!(wrapped.height > one.height);
        assert!(wrapped.width < one.width);
        assert_eq!(wrapped.baseline, one.baseline);
    }

    #[test]
    fn a_bad_scale_is_refused() {
        let (mut cx, style) = latin(16.0);
        for scale in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let options = RasterizeOptions::new().with_scale(scale);
            assert_eq!(
                rasterize(&mut cx, "Hello", &style, &options),
                Err(RasterizeError::InvalidScale),
                "scale {scale}"
            );
        }
    }

    #[test]
    fn text_without_area_is_empty() {
        let (mut cx, style) = latin(16.0);
        for text in ["", " ", "   ", "\n"] {
            let options = RasterizeOptions::new().with_padding(4);
            assert_eq!(
                rasterize(&mut cx, text, &style, &options),
                Err(RasterizeError::Empty),
                "{text:?}"
            );
        }
    }

    #[test]
    fn the_size_limits_are_exact() {
        let size = |width, height, padding| image_size(width, height, 1.0, padding);
        assert_eq!(size(65_408.0, 65_532.0, 0), Ok((65_408, 65_532)));
        assert_eq!(size(65_398.0, 65_522.0, 5), Ok((65_408, 65_532)));
        for (width, height, padding, refused) in [
            (65_408.1, 10.0, 0, (65_409, 10)),
            (65_399.0, 10.0, 5, (65_409, 20)),
            (10.0, 65_532.1, 0, (10, 65_533)),
            (10.0, 10.0, u32::MAX, (u32::MAX, u32::MAX)),
            (f64::INFINITY, 10.0, 0, (u32::MAX, 10)),
        ] {
            let (width_px, height_px) = refused;
            assert_eq!(
                size(width, height, padding),
                Err(RasterizeError::TooLarge {
                    width: width_px,
                    height: height_px
                })
            );
        }
    }

    #[test]
    fn an_oversized_image_is_refused() {
        let (mut cx, style) = latin(16.0);
        for options in [
            RasterizeOptions::new().with_scale(1e6),
            RasterizeOptions::new().with_scale(f32::MAX),
            RasterizeOptions::new().with_padding(40_000),
            RasterizeOptions::new().with_padding(u32::MAX),
        ] {
            let result = rasterize(&mut cx, "Hello", &style, &options);
            assert!(
                matches!(result, Err(RasterizeError::TooLarge { .. })),
                "{options:?}"
            );
        }
    }

    #[test]
    fn the_widest_image_still_holds_its_last_glyph() {
        let (mut cx, style) = latin(16.0);
        let layout = cx.layout("Hello", &style, None);
        let width = layout.size().width;
        let runs = layout.to_scene_runs(Point::ZERO);
        let (image_width, image_height) = (MAX_WIDTH as u16, 32);
        let mut rgba = transparent_pixels(image_width, image_height).expect("allocates");
        let to_right = Affine::translate((f64::from(MAX_WIDTH) - width.ceil(), 0.0));
        draw_runs(&runs, to_right, image_width, image_height, &mut rgba).expect("draws");
        let painted: Vec<usize> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel[3] != 0)
            .map(|(i, _)| i % usize::from(image_width))
            .collect();
        let left = MAX_WIDTH as usize - width.ceil() as usize;
        assert!(!painted.is_empty());
        assert!(
            painted.iter().all(|x| *x + 1 >= left),
            "ink only at the right"
        );
    }

    #[test]
    fn synthetic_bold_adds_ink() {
        let (mut cx, style) = latin(64.0);
        let bold = style.clone().with_weight(FontWeight::BOLD);
        let runs = cx.layout("Hello", &bold, None).to_scene_runs(Point::ZERO);
        assert!(runs.iter().all(|run| run.font.embolden() > 0.0));
        let regular = draw(&mut cx, &style, RasterizeOptions::new().with_padding(4));
        let bold = draw(&mut cx, &bold, RasterizeOptions::new().with_padding(4));
        assert!(ink(&bold) * 100 > ink(&regular) * 110);
    }

    #[test]
    fn synthetic_oblique_leans_the_top_to_the_right() {
        let (mut cx, style) = latin(64.0);
        let oblique = style.clone().with_style(FontStyle::Italic);
        let runs = cx.layout("H", &oblique, None).to_scene_runs(Point::ZERO);
        assert!(runs.iter().all(|run| run.font.skew_degrees() > 0.0));
        let options = RasterizeOptions::new().with_padding(16);
        let lean = |cx: &mut TextContext, style: &TextStyle| {
            let image = rasterize(cx, "H", style, &options).expect("draws");
            let baseline = image.baseline as usize;
            ink_center_x(&image, baseline - 40..baseline - 30)
                - ink_center_x(&image, baseline - 12..baseline - 2)
        };
        assert!(lean(&mut cx, &style).abs() < 0.5);
        assert!(lean(&mut cx, &oblique) > 3.0);
    }

    #[test]
    fn cff_outlines_draw() {
        let (mut cx, style) = setup(CJK.to_vec(), 32.0);
        let image = rasterize(&mut cx, "日本語", &style, &RasterizeOptions::new()).expect("draws");
        assert!(ink(&image) > 0);
        assert_eq!(image.skipped_glyphs, 0);
    }

    #[test]
    fn colr_glyphs_draw_in_color() {
        let (mut cx, style) = setup(COLR.to_vec(), 32.0);
        let image = rasterize(&mut cx, "😀", &style, &RasterizeOptions::new()).expect("draws");
        assert_eq!(image.skipped_glyphs, 0);
        // The style is red, so any green is the font's own palette.
        assert!(pixels(&image).iter().any(|p| p[3] != 0 && p[1] > 64));
    }

    #[test]
    fn bitmap_color_glyphs_are_counted_as_skipped() {
        // Drawn from the run itself: whether a layout ever picks a bitmap face
        // depends on the context's render capabilities.
        assert_eq!(skipped_with(CBDT.to_vec()), 3);
        assert_eq!(skipped_with(LATIN.to_vec()), 0);
        assert_eq!(skipped_with(COLR.to_vec()), 0);
    }

    #[test]
    fn unparsable_font_data_is_skipped() {
        for data in [
            Vec::new(),
            b"OTTO".to_vec(),
            b"not a font at all".to_vec(),
            LATIN[..200].to_vec(),
            without_table(LATIN, b"head"),
            with_zero_units_per_em(LATIN),
        ] {
            let len = data.len();
            assert_eq!(skipped_with(data), 3, "{len} bytes");
        }
    }

    #[test]
    fn a_registered_font_with_a_broken_head_does_not_panic() {
        // Registered fonts are shared by every context in the process, so the
        // broken faces take a family name of their own.
        for (data, name) in [
            (without_table(LATIN, b"head"), "Xoto Sans"),
            (with_zero_units_per_em(LATIN), "Yoto Sans"),
        ] {
            let (mut cx, style) = setup(renamed(&data, "Noto Sans", name), 32.0);
            assert_eq!(style.family, FontFamily::stack([name]));
            // Such a face has no usable metrics, so the layout may have no
            // finite size: any answer but a panic will do.
            let _ = rasterize(&mut cx, "Hello", &style, &RasterizeOptions::new());
        }
    }

    #[test]
    fn odd_styles_and_widths_do_not_panic() {
        let odd = [0.0, -0.0, -16.0, f32::MIN_POSITIVE, 1e9, f32::MAX];
        let not_finite = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
        for value in odd.into_iter().chain(not_finite) {
            let (mut cx, style) = latin(value);
            let _ = rasterize(&mut cx, "Hello", &style, &RasterizeOptions::new());
            let (mut cx, style) = latin(16.0);
            let options = RasterizeOptions::new().with_max_width(value);
            let _ = rasterize(&mut cx, "Hello Hello", &style, &options);
            let spaced = style.with_letter_spacing(value);
            let _ = rasterize(&mut cx, "Hello", &spaced, &RasterizeOptions::new());
        }
    }

    #[test]
    fn it_runs_on_a_thread_that_owns_its_context() {
        fn assert_send<T: Send>() {}
        assert_send::<RasterizedText>();
        assert_send::<TextContext>();
        assert_send::<TextLayout>();

        let (mut cx, style) = latin(32.0);
        let here = draw(&mut cx, &style, RasterizeOptions::new());
        let there = std::thread::spawn(|| {
            let (mut cx, style) = latin(32.0);
            draw(&mut cx, &style, RasterizeOptions::new())
        })
        .join()
        .expect("the thread finishes");
        assert_eq!(here, there);
    }

    /// Draws three glyphs of the face in `data` and returns how many were
    /// skipped.
    fn skipped_with(data: Vec<u8>) -> u32 {
        let glyph = |id| frust_scene::Glyph {
            id,
            x: 0.0,
            y: 24.0,
        };
        let run = GlyphRun {
            font: frust_scene::FontHandle::new(FontData::new(Blob::from(data), 0)),
            font_size: 16.0,
            brush: Brush::Solid(RED),
            transform: Affine::IDENTITY,
            glyphs: vec![glyph(0), glyph(1), glyph(2)],
        };
        let mut rgba = transparent_pixels(32, 32).expect("allocates");
        draw_runs(&[run], Affine::IDENTITY, 32, 32, &mut rgba).expect("draws")
    }

    /// The byte offset of `tag`'s record in `font`'s table directory.
    fn table_record(font: &[u8], tag: &[u8; 4]) -> usize {
        (12..)
            .step_by(16)
            .find(|at| &font[*at..at + 4] == tag)
            .expect("the font has the table")
    }

    /// `font` with `tag`'s record renamed, so the table cannot be found. The
    /// last byte only drops by one, which keeps the directory sorted.
    fn without_table(font: &[u8], tag: &[u8; 4]) -> Vec<u8> {
        let mut font = font.to_vec();
        let record = table_record(&font, tag);
        font[record + 3] -= 1;
        font
    }

    /// `font` with the family name `from` replaced by `to`, of the same length.
    fn renamed(font: &[u8], from: &str, to: &str) -> Vec<u8> {
        let utf16 =
            |name: &str| -> Vec<u8> { name.encode_utf16().flat_map(u16::to_be_bytes).collect() };
        let (from, to) = (utf16(from), utf16(to));
        assert_eq!(from.len(), to.len());
        let mut font = font.to_vec();
        for at in 0..=font.len() - from.len() {
            if font[at..].starts_with(&from) {
                font[at..at + to.len()].copy_from_slice(&to);
            }
        }
        font
    }

    /// `font` with a `head.unitsPerEm` of zero.
    fn with_zero_units_per_em(font: &[u8]) -> Vec<u8> {
        let mut font = font.to_vec();
        let record = table_record(&font, b"head");
        let offset = font[record + 8..record + 12]
            .iter()
            .fold(0, |offset, byte| offset << 8 | usize::from(*byte));
        font[offset + 18..offset + 20].fill(0);
        font
    }
}
