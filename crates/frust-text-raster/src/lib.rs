//! Draws one styled string into RGBA pixels on the CPU: no window, no GPU, no
//! UI runtime.
//!
//! [`rasterize`] lays the text out with a [`TextContext`] (the framework's own
//! font matching, shaping and wrapping) and draws the glyph runs with
//! `vello_cpu`. It runs on any thread that owns the context.
//!
//! The pixels are **not** promised to match the same text on screen, and may
//! differ by one level between CPUs. Underline and line-through are not drawn.
//!
//! # Fonts that cannot be drawn
//!
//! [`RasterizedText::skipped_glyphs`] counts glyphs whose face has nothing to
//! draw, such as one with outlines only in an `hvgl` table. Some Apple system
//! fonts for Chinese are of that kind: register a font that covers the scripts
//! you draw ([`TextContext::register_fonts`]) to be sure they are drawn.
//!
//! A face that does not parse is skipped too. The glyphs *inside* one that does
//! are not checked: `glifo` can panic on a corrupt outline or on corrupt `COLR`
//! data, so register only font files you trust.
//!
//! The guide is `docs/render/text-rasterize.md` in the repository.

use std::fmt;
use std::ops::Range;

use frust_scene::GlyphRun;
use frust_text::{TextContext, TextStyle};
use glifo::FontEmbolden;
use kurbo::{Affine, Diagonal2, Point};
use peniko::{Brush, FontData};
use read_fonts::types::Tag;
use read_fonts::{FontRef, TableProvider};
use vello_cpu_oracle as vello_cpu;

use vello_cpu::{Glyph, Level, PixmapMut, RenderContext, RenderSettings, Resources};

/// The widest image drawn, in pixels; no option raises it. Measured for
/// `vello_cpu` 0.2.0: one pixel more and a release build paints wrong pixels.
/// Measure again when that pin moves.
pub const MAX_WIDTH: u32 = 65_408;

/// The tallest image drawn, in pixels; no option raises it. Measured as
/// [`MAX_WIDTH`] was: one pixel more and `vello_cpu` panics.
pub const MAX_HEIGHT: u32 = 65_532;

/// The default of [`RasterizeOptions::max_pixels`]: 256 MB of RGBA8.
pub const DEFAULT_MAX_PIXELS: u64 = 64_000_000;

const BYTES_PER_PIXEL: usize = 4;

/// `sbix` header flag: draw the outlines as well as the bitmaps.
const SBIX_DRAW_OUTLINES: u16 = 0x0002;

/// A string drawn into pixels by [`rasterize`].
#[derive(Clone, PartialEq)]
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
    /// The left edge of the text's box, in pixels from the left of the image:
    /// the padding, plus any ink that leaves the box on that side.
    pub origin_x: u32,
    /// The top edge of the text's box, in pixels from the top of the image.
    pub origin_y: u32,
    /// Ink reached the edge of the area drawn, so some may be missing: it lies
    /// more than one em outside the text's box, or a size limit left less room.
    pub clipped: bool,
    /// How many glyphs were left out because their face cannot be drawn: it
    /// does not parse, has no outlines (`glyf`, `CFF `, `CFF2`) and no `COLR`
    /// table, or draws from bitmaps first, as many emoji fonts do.
    ///
    /// The rule is per run. A character no font covers is not counted: it is
    /// drawn as a missing-glyph box ([`TextContext::notdef_glyph_count`]).
    pub skipped_glyphs: u32,
}

impl fmt::Debug for RasterizedText {
    /// Prints the number of bytes, not the bytes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RasterizedText")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("rgba", &format_args!("{} bytes", self.rgba.len()))
            .field("baseline", &self.baseline)
            .field("origin_x", &self.origin_x)
            .field("origin_y", &self.origin_y)
            .field("clipped", &self.clipped)
            .field("skipped_glyphs", &self.skipped_glyphs)
            .finish()
    }
}

/// How [`rasterize`] sizes the image.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct RasterizeOptions {
    /// The width lines wrap at, in the style's own units (before `scale`), and
    /// the width of the text's box, however short the text. `None`, the
    /// default, breaks only at hard line breaks; so does a value that is not
    /// finite.
    pub max_width: Option<f32>,
    /// Pixels per layout unit: 2.0 draws the same layout at twice the
    /// resolution. Must be finite and above zero. Default 1.0.
    pub scale: f32,
    /// Transparent pixels added on every side, after `scale`. Default 0: the
    /// image already grows to hold ink that leaves the text's box.
    pub padding: u32,
    /// The most pixels (width times height) the image may have; each takes 4
    /// bytes. Default [`DEFAULT_MAX_PIXELS`]. Raise it only for a size the
    /// device can hold: a system may end the app instead of failing the
    /// allocation. [`MAX_WIDTH`] and [`MAX_HEIGHT`] hold whatever it is.
    pub max_pixels: u64,
}

impl Default for RasterizeOptions {
    fn default() -> Self {
        Self {
            max_width: None,
            scale: 1.0,
            padding: 0,
            max_pixels: DEFAULT_MAX_PIXELS,
        }
    }
}

impl RasterizeOptions {
    /// No wrapping, scale 1.0, no padding, [`DEFAULT_MAX_PIXELS`].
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

    /// Allows up to `max_pixels` pixels.
    #[must_use]
    pub fn with_max_pixels(mut self, max_pixels: u64) -> Self {
        self.max_pixels = max_pixels;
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
    /// The image would be wider than [`MAX_WIDTH`], taller than [`MAX_HEIGHT`]
    /// or over [`RasterizeOptions::max_pixels`], or it cannot be allocated.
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

/// Lays `text` out in `style` and draws it, in the style's colour, into a
/// transparent image.
///
/// The image is the text's box times [`RasterizeOptions::scale`], rounded up,
/// grown on each side by the ink that leaves the box, plus the padding. The box
/// is [`max_width`](RasterizeOptions::max_width) wide, or as wide as the
/// longest line when that is wider or there is no `max_width`; lines are
/// aligned across it by [`TextStyle::align`].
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
    let max_width = options.max_width.filter(|width| width.is_finite());
    let layout = cx.layout(text, style, max_width);
    let size = layout.size();
    // Negated so a NaN dimension counts as no area.
    if text.is_empty() || !(size.width > 0.0 && size.height > 0.0) {
        return Err(RasterizeError::Empty);
    }

    // The lines are aligned across `max_width`, which one that cannot be broken
    // may exceed: a right-to-left one then starts left of zero. Aligning across
    // the box's own width keeps every line inside it.
    let longest = size.width as f32;
    let box_width = max_width.map_or(longest, |width| width.max(longest));
    let bare = image_size(f64::from(box_width), size.height, scale, options)?;
    let layout = layout.aligned_to(box_width);
    let runs = layout.to_scene_runs(Point::ZERO);

    let em = runs.iter().fold(0.0, |em: f32, run| em.max(run.font_size));
    let canvas = Canvas::new(bare, (f64::from(em) * scale).ceil() as u32, options);
    let mut rgba = transparent_pixels(canvas.width, canvas.height)?;
    let origin = (f64::from(canvas.box_x.start), f64::from(canvas.box_y.start));
    let to_canvas = Affine::translate(origin) * Affine::scale(scale);
    let skipped_glyphs = draw_runs(&runs, to_canvas, canvas.width, canvas.height, &mut rgba)?;
    let clipped = canvas.ink_at_edge(&rgba);
    let (columns, rows) = canvas.image_area(&rgba, options.padding);
    crop(&mut rgba, u32::from(canvas.width), &columns, &rows);
    unpremultiply(&mut rgba);

    let origin_y = canvas.box_y.start - rows.start;
    Ok(RasterizedText {
        width: columns.end - columns.start,
        height: rows.end - rows.start,
        rgba,
        baseline: (layout.first_baseline() * scale + f64::from(origin_y)) as f32,
        origin_x: canvas.box_x.start - columns.start,
        origin_y,
        clipped,
        skipped_glyphs,
    })
}

/// The size of a `width` x `height` layout's image before any ink outside the
/// box, or `TooLarge` past a limit.
fn image_size(
    width: f64,
    height: f64,
    scale: f64,
    options: &RasterizeOptions,
) -> Result<(u16, u16), RasterizeError> {
    // In `f64` throughout, so nothing wraps; the casts to `u32` saturate.
    let padding = 2.0 * f64::from(options.padding);
    let pixels = |length: f64| ((length * scale).ceil() + padding) as u32;
    let (width, height) = (pixels(width), pixels(height));
    let too_large = RasterizeError::TooLarge { width, height };
    if width > MAX_WIDTH || height > MAX_HEIGHT || area(width, height) > options.max_pixels {
        return Err(too_large);
    }
    match (u16::try_from(width), u16::try_from(height)) {
        (Ok(width), Ok(height)) => Ok((width, height)),
        _ => Err(too_large),
    }
}

fn area(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height)
}

/// The area drawn: the image with a margin around it, where ink that leaves the
/// text's box lands and can be measured, so the text is drawn only once.
struct Canvas {
    width: u16,
    height: u16,
    /// The columns and the rows of the text's box.
    box_x: Range<u32>,
    box_y: Range<u32>,
}

impl Canvas {
    /// The canvas of a `bare` image (padding included): one `em` of margin, or
    /// what the limits leave, so the canvas never exceeds them either.
    fn new(bare: (u16, u16), em: u32, options: &RasterizeOptions) -> Self {
        let (width, height) = (u32::from(bare.0), u32::from(bare.1));
        let mut x = em.min((MAX_WIDTH - width) / 2);
        let mut y = em.min((MAX_HEIGHT - height) / 2);
        while area(width + 2 * x, height + 2 * y) > options.max_pixels && x + y > 0 {
            (x, y) = (x / 2, y / 2);
        }
        let (left, top) = (x + options.padding, y + options.padding);
        Self {
            // Both fit: the limits are below `u16::MAX`.
            width: (width + 2 * x) as u16,
            height: (height + 2 * y) as u16,
            box_x: left..left + width - 2 * options.padding,
            box_y: top..top + height - 2 * options.padding,
        }
    }

    /// Whether ink touches the canvas's outermost pixels.
    fn ink_at_edge(&self, rgba: &[u8]) -> bool {
        let mut rows = self.rows(rgba);
        let inked = |row: &[[u8; 4]]| row.iter().any(is_ink);
        rows.clone().any(|row| row.first().is_some_and(is_ink))
            || rows.clone().any(|row| row.last().is_some_and(is_ink))
            || rows.next().is_some_and(inked)
            || rows.next_back().is_some_and(inked)
    }

    /// The columns and rows the image keeps: the text's box, grown to the ink
    /// outside it, plus `padding`.
    fn image_area(&self, rgba: &[u8], padding: u32) -> (Range<u32>, Range<u32>) {
        let (mut x, mut y) = (self.box_x.clone(), self.box_y.clone());
        for (row, pixels) in (0u32..).zip(self.rows(rgba)) {
            let (before, rest) = pixels.split_at(self.box_x.start as usize);
            let after = &rest[(self.box_x.end - self.box_x.start) as usize..];
            if let Some(column) = before.iter().position(is_ink) {
                x.start = x.start.min(column as u32);
            }
            if let Some(column) = after.iter().rposition(is_ink) {
                x.end = x.end.max(self.box_x.end + column as u32 + 1);
            }
            if !self.box_y.contains(&row) && pixels.iter().any(is_ink) {
                y = y.start.min(row)..y.end.max(row + 1);
            }
        }
        // Ink past the margin lies in the canvas's padding, and stays.
        let grow = |ink: Range<u32>, size: u16| {
            ink.start.saturating_sub(padding)..(ink.end + padding).min(u32::from(size))
        };
        (grow(x, self.width), grow(y, self.height))
    }

    fn rows<'a>(&self, rgba: &'a [u8]) -> std::slice::ChunksExact<'a, [u8; 4]> {
        let pixels = rgba.as_chunks::<BYTES_PER_PIXEL>().0;
        pixels.chunks_exact(usize::from(self.width))
    }
}

fn is_ink(pixel: &[u8; 4]) -> bool {
    pixel[3] != 0
}

/// Keeps only `columns` and `rows` of an image `width` pixels wide.
fn crop(rgba: &mut Vec<u8>, width: u32, columns: &Range<u32>, rows: &Range<u32>) {
    let bytes = |pixels: u32| pixels as usize * BYTES_PER_PIXEL;
    let kept = bytes(columns.end - columns.start);
    let mut end = 0;
    // Each row moves towards the front, never over one still to be moved.
    for row in rows.clone() {
        let start = row as usize * bytes(width) + bytes(columns.start);
        rgba.copy_within(start..start + kept, end);
        end += kept;
    }
    rgba.truncate(end);
    rgba.shrink_to_fit();
}

/// Zeroed pixels, or `TooLarge` when they cannot be allocated.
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
    // Unreachable (the buffer was sized for this image), so no error of its own.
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
    // Unreachable from a layout, which paints every run in its style's colour.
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

/// `font`'s units per em, or `None` when the face must not reach `glifo`, which
/// unwraps the face's parse and its `head` table and divides by the units per
/// em.
fn drawable_units_per_em(font: &FontData) -> Option<u16> {
    let face = FontRef::from_index(font.data.data(), font.index).ok()?;
    let units_per_em = face.head().ok()?.units_per_em();
    (units_per_em > 0 && has_drawable_glyphs(&face)).then_some(units_per_em)
}

/// Whether `glifo` has something to draw for `face`; it skips a glyph it cannot
/// draw and does not say so.
///
/// Without `glyf`, `CFF ` or `CFF2` only `COLR` is left, and not beside `hvgl`:
/// that face's shapes are in a table `glifo` cannot read. With outlines, an
/// `sbix` table that leaves `DRAW_OUTLINES` clear means the outlines are
/// placeholders for its bitmaps. `frust-engine` routes faces by the same tables.
fn has_drawable_glyphs(face: &FontRef<'_>) -> bool {
    let table = |tag: &[u8; 4]| face.table_data(Tag::new(tag));
    let has = |tag: &[u8; 4]| table(tag).is_some();
    if !(has(b"glyf") || has(b"CFF ") || has(b"CFF2")) {
        return has(b"COLR") && !has(b"hvgl");
    }
    let bitmaps_first = table(b"sbix")
        .and_then(|sbix| sbix.read_at::<u16>(2).ok())
        .is_some_and(|flags| flags & SBIX_DRAW_OUTLINES == 0);
    !bitmaps_first || has(b"COLR")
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
    use frust_text::{
        FontFamily, FontStyle, FontWeight, LineHeight, RenderCapabilities, TextAlign, TextLayout,
    };
    use peniko::{Blob, Color};

    const LATIN: &[u8] = include_bytes!("../../../testing/fonts/NotoSans-Subset.ttf");
    const ARABIC: &[u8] = include_bytes!("../../../testing/fonts/NotoSansArabic-Subset.ttf");
    const CJK: &[u8] = include_bytes!("../../../testing/fonts/NotoSansJP-Subset.otf");
    const COLR: &[u8] = include_bytes!("../../../testing/fonts/NotoEmoji-COLRv1-Subset.ttf");
    const CBDT: &[u8] = include_bytes!("../../../testing/fonts/NotoColorEmoji-CBDT-Subset.ttf");
    const RED: Color = Color::from_rgb8(255, 0, 0);

    /// A context and a style on `font` alone.
    fn setup(font: Vec<u8>, size: f32) -> (TextContext, TextStyle) {
        // As on Apple platforms: a layout elsewhere refuses an `hvgl` face.
        let capabilities = RenderCapabilities {
            hvgl_via_coretext: true,
            ..RenderCapabilities::default()
        };
        let mut cx = TextContext::builder()
            .render_capabilities(capabilities)
            .without_font_cache()
            .build();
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

    /// The first and last columns that hold ink in `rows`.
    fn ink_columns(image: &RasterizedText, rows: std::ops::Range<usize>) -> (usize, usize) {
        let width = image.width as usize;
        let columns = || {
            pixels(image)[rows.start * width..rows.end * width]
                .iter()
                .enumerate()
                .filter(|(_, pixel)| pixel[3] != 0)
                .map(|(i, _)| i % width)
        };
        let first = columns().min().expect("the rows hold ink");
        (first, columns().max().expect("the rows hold ink"))
    }

    /// The gaps left and right of all the ink in `image`.
    fn side_gaps(image: &RasterizedText) -> (usize, usize) {
        let (first, last) = ink_columns(image, 0..image.height as usize);
        (first, image.width as usize - 1 - last)
    }

    /// Asserts the image holds all the ink a wide margin of padding would show.
    fn assert_no_ink_cut(
        cx: &mut TextContext,
        text: &str,
        style: &TextStyle,
        options: RasterizeOptions,
    ) {
        let image = rasterize(cx, text, style, &options).expect("draws");
        let roomy = rasterize(cx, text, style, &options.with_padding(300)).expect("draws");
        let (bare, all) = (ink(&image), ink(&roomy));
        assert!(!image.clipped, "{text:?} {options:?}");
        // An image position far from zero rounds a glyph's place differently.
        assert!(
            bare.abs_diff(all) * 1000 <= all,
            "{text:?} {options:?}: {bare} of {all} ink inside"
        );
    }

    #[test]
    fn alignment_places_the_ink_across_the_max_width() {
        for scale in [1.0, 2.0] {
            let (mut cx, style) = latin(32.0);
            let options = RasterizeOptions::new()
                .with_max_width(300.5)
                .with_scale(scale);
            let expected_width = (300.5 * scale).ceil() as u32;
            let mut gaps = |align| {
                let style = style.clone().with_align(align);
                assert_no_ink_cut(&mut cx, "Hello", &style, options);
                let image = draw(&mut cx, &style, options);
                assert_eq!(image.width, expected_width, "{align:?}");
                side_gaps(&image)
            };
            let near = (8.0 * scale) as usize;
            for align in [TextAlign::Start, TextAlign::Left, TextAlign::Justify] {
                let (left, right) = gaps(align);
                assert!(left < near && right > 10 * near, "{align:?} {left} {right}");
            }
            for align in [TextAlign::End, TextAlign::Right] {
                let (left, right) = gaps(align);
                assert!(right < near && left > 10 * near, "{align:?} {left} {right}");
            }
            let (left, right) = gaps(TextAlign::Center);
            assert!(left.abs_diff(right) < near, "Center {left} {right}");
        }
    }

    #[test]
    fn right_to_left_text_starts_at_the_right_edge() {
        let (mut cx, style) = setup(ARABIC.to_vec(), 32.0);
        let text = "مرحبا";
        let options = RasterizeOptions::new().with_max_width(300.0);
        assert_no_ink_cut(&mut cx, text, &style, options);
        let image = rasterize(&mut cx, text, &style, &options).expect("draws");
        assert_eq!(image.width, 300);
        let (left, right) = side_gaps(&image);
        assert!(right < 8 && left > 100, "{left} {right}");
    }

    #[test]
    fn justified_lines_fill_the_image_and_stay_inside() {
        let (mut cx, style) = latin(32.0);
        let style = style.with_align(TextAlign::Justify);
        // Two words fit on the first line, with room to spare.
        let options = RasterizeOptions::new().with_max_width(200.0);
        let text = "Hello Hello Hello";
        assert_no_ink_cut(&mut cx, text, &style, options);
        let image = rasterize(&mut cx, text, &style, &options).expect("draws");
        assert_eq!(image.width, 200);
        let half = image.height as usize / 2;
        let (first, last) = ink_columns(&image, 0..half);
        assert!(first < 8 && last > 192, "the first line: {first}..{last}");
        let (_, last) = ink_columns(&image, half..2 * half);
        assert!(last < 100, "the last line is not stretched: {last}");
    }

    #[test]
    fn a_word_wider_than_the_max_width_is_drawn_whole() {
        for (font, text) in [(LATIN, "HelloHello\nHello"), (ARABIC, "مرحبامرحبا\nمرحبا")]
        {
            let (mut cx, style) = setup(font.to_vec(), 32.0);
            for align in [
                TextAlign::Start,
                TextAlign::End,
                TextAlign::Left,
                TextAlign::Center,
                TextAlign::Right,
                TextAlign::Justify,
            ] {
                let style = style.clone().with_align(align);
                let options = RasterizeOptions::new().with_max_width(20.0);
                assert_no_ink_cut(&mut cx, text, &style, options);
                let longest = cx.layout(text, &style, None).size().width;
                let image = rasterize(&mut cx, text, &style, &options).expect("draws");
                assert_eq!(image.width, longest.ceil() as u32, "{align:?}");
            }
        }
    }

    #[test]
    fn a_max_width_that_is_not_finite_does_not_wrap() {
        let (mut cx, style) = latin(32.0);
        let style = style.with_align(TextAlign::End);
        let unwrapped = draw(&mut cx, &style, RasterizeOptions::new());
        for width in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let options = RasterizeOptions::new().with_max_width(width);
            // Not `assert_eq!`: it would print every pixel.
            assert!(draw(&mut cx, &style, options) == unwrapped, "{width}");
        }
    }

    #[test]
    fn the_size_limit_applies_to_the_max_width() {
        let (mut cx, style) = latin(16.0);
        let mut width = |max_width, scale| {
            let options = RasterizeOptions::new()
                .with_max_width(max_width)
                .with_scale(scale);
            rasterize(&mut cx, "Hello", &style, &options).map(|image| image.width)
        };
        assert_eq!(width(65_408.0, 1.0), Ok(65_408));
        for (max_width, scale) in [(65_409.0, 1.0), (32_704.5, 2.0)] {
            assert!(matches!(
                width(max_width, scale),
                Err(RasterizeError::TooLarge { width: 65_409, .. })
            ));
        }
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
        let options = RasterizeOptions::new().with_max_pixels(u64::MAX);
        let size =
            |width, height, padding| image_size(width, height, 1.0, &options.with_padding(padding));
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
    fn the_pixel_budget_refuses_sides_that_are_each_legal() {
        let size = |max_pixels| {
            let options = RasterizeOptions::new().with_max_pixels(max_pixels);
            image_size(10_000.0, 6_401.0, 1.0, &options)
        };
        let refused = Err(RasterizeError::TooLarge {
            width: 10_000,
            height: 6_401,
        });
        assert_eq!(size(DEFAULT_MAX_PIXELS), refused);
        assert_eq!(size(64_009_999), refused);
        assert_eq!(size(64_010_000), Ok((10_000, 6_401)));
    }

    #[test]
    fn raising_the_pixel_budget_admits_the_image() {
        let (mut cx, style) = latin(32.0);
        let image = draw(&mut cx, &style, RasterizeOptions::new());
        let pixels = area(image.width, image.height);
        let mut with = |max_pixels| {
            let options = RasterizeOptions::new().with_max_pixels(max_pixels);
            rasterize(&mut cx, "Hello", &style, &options)
        };
        let (width, height) = (image.width, image.height);
        assert!(with(pixels - 1) == Err(RasterizeError::TooLarge { width, height }));
        // With no pixel to spare there is no margin, and nothing is lost.
        let exact = with(pixels).expect("draws");
        assert_eq!((exact.width, exact.height), (width, height));
        assert_eq!(ink(&exact), ink(&image));
    }

    #[test]
    fn the_canvas_stays_inside_every_limit() {
        for (size, em, max_pixels) in [
            ((65_408, 65_532), 100, u64::MAX),
            ((65_000, 40), 1_000, u64::MAX),
            ((8_000, 8_000), 160, DEFAULT_MAX_PIXELS),
            ((7_900, 8_000), 160, DEFAULT_MAX_PIXELS),
            ((10, 10), u32::MAX, DEFAULT_MAX_PIXELS),
        ] {
            let options = RasterizeOptions::new()
                .with_max_pixels(max_pixels)
                .with_padding(2);
            let canvas = Canvas::new(size, em, &options);
            let (width, height) = (u32::from(canvas.width), u32::from(canvas.height));
            assert!(width <= MAX_WIDTH && height <= MAX_HEIGHT, "{size:?}");
            assert!(area(width, height) <= max_pixels, "{size:?}");
            assert_eq!(canvas.box_x.len(), usize::from(size.0) - 4);
            assert_eq!(canvas.box_y.len(), usize::from(size.1) - 4);
        }
    }

    #[test]
    fn ink_above_and_below_the_box_grows_the_image() {
        let (mut cx, style) = latin(64.0);
        let short = style.with_line_height(LineHeight::Absolute(20.0));
        let layout = cx.layout("Hello", &short, None);
        let box_height = layout.size().height.ceil() as u32;
        assert_no_ink_cut(&mut cx, "Hello", &short, RasterizeOptions::new());
        for padding in [0, 3] {
            let options = RasterizeOptions::new().with_padding(padding);
            let image = draw(&mut cx, &short, options);
            assert!(image.height > box_height + 2 * padding, "{image:?}");
            assert!(image.origin_y > padding);
            assert_eq!(image.origin_x, padding);
            let baseline = layout.first_baseline() + f64::from(image.origin_y);
            assert!((f64::from(image.baseline) - baseline).abs() < 1e-3);
            // The image ends where the ink does.
            let inked = |row: usize| {
                let width = image.width as usize;
                pixels(&image)[row * width..][..width].iter().any(is_ink)
            };
            let padding = padding as usize;
            assert!(inked(padding) && (0..padding).all(|row| !inked(row)));
        }
    }

    #[test]
    fn ink_beside_the_box_grows_the_image() {
        let (mut cx, style) = latin(64.0);
        let oblique = style.with_style(FontStyle::Italic);
        let box_width = cx.layout("H", &oblique, None).size().width.ceil() as u32;
        let image = rasterize(&mut cx, "H", &oblique, &RasterizeOptions::new()).expect("draws");
        assert!(image.width > box_width, "{image:?}");
        assert_no_ink_cut(&mut cx, "H", &oblique, RasterizeOptions::new());
    }

    #[test]
    fn ink_beyond_the_margin_is_reported() {
        let (mut cx, style) = latin(64.0);
        let short = style.with_line_height(LineHeight::Absolute(20.0));
        let roomy = draw(&mut cx, &short, RasterizeOptions::new());
        assert!(!roomy.clipped);
        let layout = cx.layout("Hello", &short, None).size();
        let pixels = area(layout.width.ceil() as u32, layout.height.ceil() as u32);
        let options = RasterizeOptions::new().with_max_pixels(pixels);
        let tight = draw(&mut cx, &short, options);
        assert!(tight.clipped);
        assert!(ink(&tight) < ink(&roomy));
    }

    #[test]
    fn debug_prints_the_byte_count() {
        let (mut cx, style) = latin(32.0);
        let image = draw(&mut cx, &style, RasterizeOptions::new());
        let printed = format!("{image:?}");
        assert!(printed.contains(&format!("rgba: {} bytes", image.rgba.len())));
        assert!(printed.len() < 250, "{printed}");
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

    /// What a face draws from, by the tables it has beside Latin's own.
    #[test]
    fn a_face_is_drawn_by_the_tables_it_has() {
        // Headers alone: an `sbix` with no strikes, a `COLR` with no glyphs.
        let sbix = |flags: u8| (*b"sbix", vec![0, 1, 0, flags, 0, 0, 0, 0]);
        let hvgl = || (*b"hvgl", vec![0; 8]);
        let colr = || (*b"COLR", vec![0; 14]);
        let color_bitmaps = || [(*b"CBDT", vec![0, 3, 0, 0]), (*b"CBLC", vec![0; 8])];
        let bitmaps = || [(*b"EBDT", vec![0, 2, 0, 0]), (*b"EBLC", vec![0; 8])];

        let bare = sfnt(LATIN, &[b"glyf", b"loca"], &[]);
        let with = |font: &[u8], tables: &[([u8; 4], Vec<u8>)]| sfnt(font, &[], tables);
        for (name, font, skipped) in [
            ("outlines", with(LATIN, &[]), 0),
            ("outlines, CBDT", with(LATIN, &color_bitmaps()), 0),
            ("outlines, EBDT", with(LATIN, &bitmaps()), 0),
            ("outlines, sbix over them", with(LATIN, &[sbix(3)]), 0),
            ("outlines, sbix first", with(LATIN, &[sbix(1)]), 3),
            (
                "outlines, sbix first, COLR",
                with(LATIN, &[sbix(1), colr()]),
                0,
            ),
            ("outlines, hvgl", with(LATIN, &[hvgl()]), 0),
            ("nothing", bare.clone(), 3),
            ("hvgl", with(&bare, &[hvgl()]), 3),
            ("hvgl, COLR", with(&bare, &[hvgl(), colr()]), 3),
            ("COLR", with(&bare, &[colr()]), 0),
            ("CBDT", with(&bare, &color_bitmaps()), 3),
            ("EBDT", with(&bare, &bitmaps()), 3),
            ("sbix over no outlines", with(&bare, &[sbix(3)]), 3),
        ] {
            let has_ink = font[..].windows(4).any(|tag| tag == b"glyf") && skipped == 0;
            let (count, rgba) = draw_glyphs(&[run_of(font)]);
            assert_eq!(count, skipped, "{name}");
            assert_eq!(rgba.iter().any(|byte| *byte != 0), has_ink, "{name}");
        }
    }

    #[test]
    fn only_the_runs_that_cannot_be_drawn_are_counted() {
        let hvgl = sfnt(LATIN, &[b"glyf", b"loca"], &[(*b"hvgl", vec![0; 8])]);
        let (latin, cbdt) = (LATIN.to_vec(), CBDT.to_vec());
        let runs = [run_of(cbdt), run_of(latin.clone()), run_of(hvgl)];
        let (count, mixed) = draw_glyphs(&runs);
        assert_eq!(count, 6);
        assert!(mixed == draw_glyphs(&[run_of(latin)]).1);
    }

    /// A face as Apple's system Han face is: a layout uses it, and its outlines
    /// are only in `hvgl`.
    #[test]
    fn text_of_only_skipped_glyphs_is_a_transparent_image() {
        let hvgl = sfnt(LATIN, &[b"glyf", b"loca"], &[(*b"hvgl", vec![0; 8])]);
        let (mut cx, style) = setup(renamed(&hvgl, "Noto Sans", "Zoto Sans"), 32.0);
        let layout = cx.layout("Hello", &style, None);
        let runs = layout.to_scene_runs(Point::ZERO);
        assert!(!runs.is_empty());
        for run in &runs {
            let data = run.font.font().data.data();
            assert!(data.windows(4).any(|tag| tag == b"hvgl"), "another face");
        }
        let image = draw(&mut cx, &style, RasterizeOptions::new());
        assert_eq!(image.skipped_glyphs, 5);
        assert_eq!(image.width, layout.size().width.ceil() as u32);
        assert!(image.rgba.iter().all(|byte| *byte == 0));
        assert!(!image.clipped);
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
        draw_glyphs(&[run_of(data)]).0
    }

    /// Three glyphs of the face in `data`: the box and the first two letters
    /// or marks.
    fn run_of(data: Vec<u8>) -> GlyphRun {
        let glyph = |id| frust_scene::Glyph {
            id,
            x: 0.0,
            y: 24.0,
        };
        GlyphRun {
            font: frust_scene::FontHandle::new(FontData::new(Blob::from(data), 0)),
            font_size: 16.0,
            brush: Brush::Solid(RED),
            transform: Affine::IDENTITY,
            glyphs: vec![glyph(0), glyph(1), glyph(2)],
        }
    }

    /// Draws `runs` into 32 x 32 pixels; also how many glyphs were skipped.
    fn draw_glyphs(runs: &[GlyphRun]) -> (u32, Vec<u8>) {
        let mut rgba = transparent_pixels(32, 32).expect("allocates");
        let skipped = draw_runs(runs, Affine::IDENTITY, 32, 32, &mut rgba).expect("draws");
        (skipped, rgba)
    }

    /// `font` rebuilt without the tables `drop` and with the tables `add`.
    fn sfnt(font: &[u8], drop: &[&[u8; 4]], add: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
        let face = FontRef::new(font).expect("the font parses");
        let mut tables: Vec<([u8; 4], Vec<u8>)> = add.to_vec();
        for record in face.table_directory().table_records() {
            let tag = record.tag().to_be_bytes();
            if !drop.contains(&&tag) {
                let data = face.table_data(record.tag()).expect("the table is there");
                tables.push((tag, data.as_bytes().to_vec()));
            }
        }
        // The directory is searched by tag, so it must be sorted.
        tables.sort();
        let mut out = font[..4].to_vec();
        out.extend((tables.len() as u16).to_be_bytes());
        out.extend([0; 6]);
        let mut offset = 12 + 16 * tables.len();
        for (tag, data) in &tables {
            out.extend(tag);
            out.extend([0; 4]);
            out.extend((offset as u32).to_be_bytes());
            out.extend((data.len() as u32).to_be_bytes());
            offset += data.len().next_multiple_of(4);
        }
        for (_, data) in &tables {
            out.extend(data);
            out.resize(out.len().next_multiple_of(4), 0);
        }
        out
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
