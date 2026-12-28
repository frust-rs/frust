//! Draws one styled string into RGBA pixels on the CPU: no window, no GPU, no
//! UI runtime.
//!
//! [`rasterize`] lays the text out with a [`TextContext`] (the framework's own
//! font matching, shaping and wrapping) and draws the glyph runs with
//! `vello_cpu`. It runs on any thread that owns the context.
//!
//! The pixels are **not** promised to match the same text on screen, and may
//! differ by one level between CPUs; the size and every position do not.
//! Underline and line-through are not drawn.
//!
//! # Fonts that cannot be drawn
//!
//! [`RasterizedText::skipped_glyphs`] counts glyphs that cannot be drawn. Some
//! Apple system fonts for Chinese have outlines only in an `hvgl` table: Apple
//! platforms draw them through CoreText, and elsewhere they are skipped.
//! Register a font that covers the scripts you draw
//! ([`TextContext::register_fonts`]) to be sure they are drawn.
//!
//! A face that does not parse is skipped too. The glyphs *inside* one that does
//! are not checked: a font built to be malicious can make drawing panic, hang or
//! use a great deal of time and memory, here as on screen, where the same library
//! reads it. Register only fonts you trust: [`rasterize`] has no timeout.
//!
//! The guide is `docs/render/text-rasterize.md` in the repository.

mod hvgl;

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;

use frust_coretext::Outline;
use frust_scene::GlyphRun;
use frust_text::{TextContext, TextStyle};
use glifo::FontEmbolden;
use kurbo::{Affine, Diagonal2, Point, Rect, Shape as _, Vec2};
use peniko::{Brush, FontData};
use read_fonts::model::pen::OutlinePen;
use read_fonts::ps::cff::CffFontRef;
use read_fonts::ps::error::Error as CharstringError;
use read_fonts::tables::colr::{ClipBox, Colr};
use read_fonts::tables::glyf::{Anchor, CompositeGlyph, CompositeGlyphFlags, Glyf, Glyph as Shape};
use read_fonts::tables::{gvar::GlyphDelta, gvar::Gvar, hmtx::Hmtx, loca::Loca};
use read_fonts::types::{F2Dot14, Fixed, GlyphId, Tag};
use read_fonts::{FontRef, TableProvider};
use vello_cpu_oracle as vello_cpu;

use hvgl::{Hvgl, placement};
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
    /// the padding, plus the room for ink that leaves the box on that side.
    pub origin_x: u32,
    /// The top edge of the text's box, in pixels from the top of the image.
    pub origin_y: u32,
    /// Some ink may be missing: it reaches more than one em outside the text's
    /// box, or a size limit left less room.
    pub clipped: bool,
    /// The face's own box stood in for a glyph this crate cannot measure, so
    /// `clipped` cannot be relied on: ink that leaves that box may be cut off
    /// without it. The image may also be up to one em larger on each side than
    /// its ink. Few ordinary fonts cause this; the guide lists what does.
    pub approximate_bounds: bool,
    /// How many glyphs were left out because their face cannot be drawn: it
    /// does not parse, has no outlines (`glyf`, `CFF `, `CFF2`) and no `COLR`
    /// table, or draws from bitmaps first, as many emoji fonts do.
    ///
    /// On Apple platforms a face with outlines only in `hvgl` is drawn through
    /// CoreText, without synthetic bold or slant, when the system confirms the
    /// face (same name, glyph count, units, axes and a sample of its character
    /// map); a glyph it has no outline for is counted. The face is counted on
    /// other systems and when the system cannot confirm it, and so is a run
    /// when the system reports another variation than the one asked for.
    ///
    /// The rule is per run, so two kinds of glyph **draw nothing** and are not
    /// counted: one that is only a bitmap in a face that has outlines, and one
    /// missing from `COLR` in a face without outlines. A character no font
    /// covers is not counted either: it is drawn as a missing-glyph box
    /// ([`TextContext::notdef_glyph_count`]).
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
            .field("approximate_bounds", &self.approximate_bounds)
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
    /// The most pixels (width times height) the image may have. Default
    /// [`DEFAULT_MAX_PIXELS`]. The peak memory is 4 bytes for each, held once,
    /// plus the renderer's own working memory. Raise it only for a size the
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
/// grown on each side by the ink that leaves the box, plus the padding. That
/// ink is computed from the glyphs' outlines, so the size is the same on every
/// CPU. The image may be larger than what is drawn: a little as a rule, on a
/// side up to 2 px plus a twelfth of an em for a variable font, and up to one
/// em with [`approximate_bounds`](RasterizedText::approximate_bounds).
/// The box is [`max_width`](RasterizeOptions::max_width) wide, or as wide as the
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
    let level = Level::try_detect().unwrap_or(Level::baseline());
    rasterize_at(level, cx, text, style, options)
}

/// [`rasterize`] with the CPU instructions of `level`. Only the drawing uses
/// them: every number of the result but the pixels is computed without.
fn rasterize_at(
    level: Level,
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
    let mut hvgl = Hvgl::default();
    let (ink, approximate_bounds) = ink_bounds(&runs, &mut hvgl, Affine::scale(scale));
    let canvas = Canvas::new(bare, ink, (f64::from(em) * scale).ceil() as u32, options);
    let mut rgba = transparent_pixels(canvas.width, canvas.height)?;
    let origin = (f64::from(canvas.origin_x), f64::from(canvas.origin_y));
    let to_image = Affine::translate(origin) * Affine::scale(scale);
    let (width, height) = (canvas.width, canvas.height);
    let skipped_glyphs = draw_runs(&runs, &mut hvgl, to_image, width, height, level, &mut rgba)?;
    unpremultiply(&mut rgba);

    Ok(RasterizedText {
        width: u32::from(width),
        height: u32::from(height),
        rgba,
        baseline: (layout.first_baseline() * scale + f64::from(canvas.origin_y)) as f32,
        origin_x: canvas.origin_x,
        origin_y: canvas.origin_y,
        clipped: canvas.clipped,
        approximate_bounds,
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

/// The image to draw: the text's box, the ink that leaves it, and the padding.
struct Canvas {
    width: u16,
    height: u16,
    /// The top left corner of the text's box.
    origin_x: u32,
    origin_y: u32,
    /// Whether `ink` reaches past the image.
    clipped: bool,
}

impl Canvas {
    /// Grows a `bare` image (padding included) by the `ink` outside the text's
    /// box: at most one `em` on a side, or what the limits leave.
    fn new(bare: (u16, u16), ink: Option<Rect>, em: u32, options: &RasterizeOptions) -> Self {
        let (width, height) = (u32::from(bare.0), u32::from(bare.1));
        let padding = options.padding;
        let ink = ink.unwrap_or_default();
        // No side alone may grow past a limit, so the sums below cannot wrap.
        let most = em.min(MAX_HEIGHT);
        let past = |edge: f64| (edge.ceil().max(0.0) as u32).min(most);
        let mut left = past(-ink.x0);
        let mut right = past(ink.x1 - f64::from(width - 2 * padding));
        let mut top = past(-ink.y0);
        let mut bottom = past(ink.y1 - f64::from(height - 2 * padding));
        while width + left + right > MAX_WIDTH {
            (left, right) = (left / 2, right / 2);
        }
        while height + top + bottom > MAX_HEIGHT {
            (top, bottom) = (top / 2, bottom / 2);
        }
        while area(width + left + right, height + top + bottom) > options.max_pixels
            && left + right + top + bottom > 0
        {
            (left, right) = (left / 2, right / 2);
            (top, bottom) = (top / 2, bottom / 2);
        }
        let (width, height) = (width + left + right, height + top + bottom);
        let (origin_x, origin_y) = (left + padding, top + padding);
        let image = Rect::new(0.0, 0.0, f64::from(width), f64::from(height))
            - Vec2::new(f64::from(origin_x), f64::from(origin_y));
        Self {
            // Both fit: the limits are below `u16::MAX`.
            width: width as u16,
            height: height as u16,
            origin_x,
            origin_y,
            clipped: !image.contains_rect(ink),
        }
    }
}

/// Room left around computed ink for what the drawing rounds, in pixels.
const INK_MARGIN: f64 = 1.0 / 32.0;

/// The same, in font units: `glifo` rounds a variable outline to whole units.
const INK_MARGIN_UNITS: f64 = 1.0;

/// Deeper than this, `glifo`'s font reader refuses a composite glyph.
const MAX_COMPONENT_DEPTH: u32 = 32;

/// A box that holds every pixel `runs` can ink, mapped by `to_pixels`, and
/// whether a face's own box stood in for part of it.
///
/// It comes from the outlines' points in plain `f64`, never from drawn pixels:
/// whether a faint edge pixel rounds to zero depends on the CPU, and the size
/// of the image must not. It may be a little larger than the ink.
fn ink_bounds(runs: &[GlyphRun], hvgl: &mut Hvgl, to_pixels: Affine) -> (Option<Rect>, bool) {
    let (mut ink, mut approximate) = (Ink::default(), false);
    for run in runs {
        if hvgl.is_hvgl_only(run.font.font()) {
            ink.add_rect(hvgl_ink(run, hvgl, to_pixels * run.transform));
            continue;
        }
        let Some((face, units_per_em)) = drawable_face(run.font.font()) else {
            continue;
        };
        let coords: Vec<F2Dot14> = run
            .font
            .normalized_coords()
            .iter()
            .map(|coord| F2Dot14::from_bits(*coord))
            .collect();
        let outlines = Outlines::new(&face, units_per_em, &coords);
        let to_run = to_pixels * run.transform;
        let size = f64::from(run.font_size) / f64::from(units_per_em);
        let to_glyph = to_run.with_translation(Vec2::ZERO)
            * lean(run.font.skew_degrees())
            * Affine::scale_non_uniform(size, -size);
        let bold = embolden(run.font.embolden(), units_per_em);
        // A corner grows by the miter limit at most.
        let bold = bold.amount.xx * bold.miter_limit;
        let mut measured = HashMap::new();
        for glyph in &run.glyphs {
            let bounds = *measured
                .entry(glyph.id)
                .or_insert_with(|| outlines.ink(GlyphId::new(glyph.id), to_glyph, bold).0);
            let at = to_run * Point::new(f64::from(glyph.x), f64::from(glyph.y));
            ink.add_rect(bounds.map(|bounds| bounds + at.to_vec2()));
        }
        approximate |= outlines.stood_in.get();
    }
    let ink = ink.0.map(|ink| ink.inflate(INK_MARGIN, INK_MARGIN));
    (ink, approximate)
}

/// The box around the outlines of an `hvgl` run, mapped by `to_run`.
fn hvgl_ink(run: &GlyphRun, hvgl: &mut Hvgl, to_run: Affine) -> Option<Rect> {
    let (instance, units_per_em) = hvgl.instance(run)?;
    let mut ink = Ink::default();
    for glyph in &run.glyphs {
        if let Outline::Path(path) = hvgl.outline(instance, glyph.id) {
            let to_glyph = to_run * placement(glyph, run.font_size, units_per_em);
            ink.add_rect(Some(to_glyph.transform_rect_bbox(path.bounding_box())));
        }
    }
    ink.0
}

/// The box around the points added so far.
#[derive(Default)]
struct Ink(Option<Rect>);

impl Ink {
    fn add(&mut self, point: Point) {
        self.add_rect(Some(Rect::from_points(point, point)));
    }

    fn add_rect(&mut self, rect: Option<Rect>) {
        self.0 = match (self.0, rect) {
            (Some(ink), Some(rect)) => Some(ink.union(rect)),
            (ink, rect) => ink.or(rect),
        };
    }

    /// Moves every point by any of the vectors in `by`, mapped by `to`.
    fn spread(&mut self, to: Affine, by: Rect) {
        let by = to.with_translation(Vec2::ZERO).transform_rect_bbox(by);
        self.0 = self.0.map(|ink| stretch(ink, by));
    }
}

/// Collects the points of a `CFF ` or `CFF2` outline.
struct InkPen {
    ink: Ink,
    to: Affine,
}

impl InkPen {
    fn point(&mut self, x: f32, y: f32) {
        self.ink
            .add(self.to * Point::new(f64::from(x), f64::from(y)));
    }
}

impl OutlinePen for InkPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.point(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.point(x, y);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.point(cx0, cy0);
        self.point(x, y);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.point(cx0, cy0);
        self.point(cx1, cy1);
        self.point(x, y);
    }

    fn close(&mut self) {}
}

/// The tables that say where a face's glyphs have ink.
struct Outlines<'a> {
    units_per_em: u16,
    coords: &'a [F2Dot14],
    /// The face's own box around all its glyphs.
    face_box: Rect,
    /// Whether `face_box` was used for a glyph.
    stood_in: Cell<bool>,
    /// `VARC` shapes come before the others, and are not measured here.
    varc: bool,
    glyf: Option<(Loca<'a>, Glyf<'a>, Hmtx<'a>)>,
    gvar: Option<Gvar<'a>>,
    /// The outlines without `glyf`; an error when the table cannot be read here.
    cff: Option<Result<CffFontRef<'a>, CharstringError>>,
    colr: Option<Colr<'a>>,
}

impl<'a> Outlines<'a> {
    fn new(face: &FontRef<'a>, units_per_em: u16, coords: &'a [F2Dot14]) -> Self {
        let table = |tag: &[u8; 4]| face.table_data(Tag::new(tag));
        let units = Some(i32::from(units_per_em));
        let cff2 = table(b"CFF2").map(|cff| CffFontRef::new_cff2(cff.as_bytes(), units));
        let cff = table(b"CFF ").map(|cff| CffFontRef::new_cff(cff.as_bytes(), 0, units));
        Self {
            units_per_em,
            coords,
            face_box: face.head().map_or(Rect::ZERO, |head| {
                font_box(head.x_min(), head.y_min(), head.x_max(), head.y_max())
            }),
            stood_in: Cell::new(false),
            varc: table(b"VARC").is_some(),
            glyf: face.loca(None).ok().and_then(|loca| {
                let (glyf, hmtx) = (face.glyf().ok()?, face.hmtx().ok()?);
                Some((loca, glyf, hmtx))
            }),
            gvar: face.gvar().ok().filter(|_| !coords.is_empty()),
            cff: match cff2 {
                Some(Ok(cff2)) => Some(Ok(cff2)),
                cff2 => cff.or(cff2),
            },
            colr: face.colr().ok(),
        }
    }

    /// The ink of `glyph`, mapped by `to`, with its outline grown by `bold`
    /// font units on every side. A glyph this cannot measure gets the face's box.
    fn ink(&self, glyph: GlyphId, to: Affine, bold: f64) -> Ink {
        let margin = |units: f64| Rect::ZERO.inflate(units, units);
        if let Some(mut ink) = self.color(glyph, to) {
            ink.spread(to, margin(INK_MARGIN_UNITS));
            return ink;
        }
        let mut ink = self.outline(glyph, to);
        ink.spread(to, margin(bold + INK_MARGIN_UNITS));
        ink
    }

    fn face_box(&self, to: Affine) -> Ink {
        self.stood_in.set(true);
        Ink(Some(to.transform_rect_bbox(self.face_box)))
    }

    /// The ink of a glyph `COLR` draws: its clip box, or its layers' outlines.
    fn color(&self, glyph: GlyphId, to: Affine) -> Option<Ink> {
        let colr = self.colr.as_ref()?;
        if let Ok(Some(_)) = colr.v1_base_glyph(glyph) {
            let Ok(Some(clip)) = colr.v1_clip_box(glyph) else {
                return Some(self.face_box(to));
            };
            let (min, max) = ((clip.x_min(), clip.y_min()), (clip.x_max(), clip.y_max()));
            let mut ink = Ink(Some(to.transform_rect_bbox(font_box(
                min.0.to_i16(),
                min.1.to_i16(),
                max.0.to_i16(),
                max.1.to_i16(),
            ))));
            // This kind of box moves with the variation coordinates.
            if matches!(clip, ClipBox::Format2(_)) && !self.coords.is_empty() {
                ink.add_rect(self.face_box(to).0);
            }
            return Some(ink);
        }
        let mut ink = Ink::default();
        for layer in colr.v0_base_glyph(glyph).ok()?? {
            if let Ok((shape, _)) = colr.v0_layer(layer) {
                ink.add_rect(self.outline(shape.into(), to).0);
            }
        }
        Some(ink)
    }

    fn outline(&self, glyph: GlyphId, to: Affine) -> Ink {
        let ink = if self.varc {
            None
        } else if self.glyf.is_some() {
            self.glyf_outline(glyph, to)
        } else if let Some(cff) = &self.cff {
            cff.as_ref()
                .ok()
                .and_then(|cff| self.cff_outline(cff, glyph, to))
        } else {
            Some(Ink::default())
        };
        ink.unwrap_or_else(|| self.face_box(to))
    }

    fn cff_outline(&self, cff: &CffFontRef<'_>, glyph: GlyphId, to: Affine) -> Option<Ink> {
        let subfont = cff.subfont(cff.subfont_index(glyph)?, self.coords).ok()?;
        let ink = Ink::default();
        let mut pen = InkPen { ink, to };
        let size = Some(f32::from(self.units_per_em));
        cff.draw(&subfont, glyph, self.coords, size, &mut pen)
            .ok()?;
        Some(pen.ink)
    }

    fn glyf_outline(&self, glyph: GlyphId, to: Affine) -> Option<Ink> {
        let (loca, glyf, hmtx) = self.glyf.as_ref()?;
        let (mut ink, metrics) = self.shape(glyph, to, 0)?;
        // The reader moves the outline so that it starts at its side bearing.
        let x_min = match loca.get_glyf(metrics, glyf).ok()? {
            Some(shape) => shape.x_min(),
            None => 0,
        };
        let bearing = hmtx.side_bearing(metrics).unwrap_or_default();
        let mut start = Vec2::new(f64::from(x_min) - f64::from(bearing), 0.0);
        let mut slack = 0.0;
        if let Some(gvar) = &self.gvar {
            let moved = gvar.phantom_point_deltas(glyf, loca, self.coords, glyph);
            start.x += moved.ok()?.map_or(0.0, |moved| moved[0].x.to_f64());
            slack = INK_MARGIN_UNITS;
        }
        ink.spread(to, Rect::ZERO.inflate(slack, slack) - start);
        Some(ink)
    }

    /// The points of a `glyf` shape, and the glyph its side bearing comes from.
    fn shape(&self, glyph: GlyphId, to: Affine, depth: u32) -> Option<(Ink, GlyphId)> {
        let (loca, glyf, _) = self.glyf.as_ref()?;
        let mut ink = Ink::default();
        match loca.get_glyf(glyph, glyf).ok()? {
            None => {}
            Some(Shape::Composite(parts)) => return self.composite(glyph, &parts, to, depth),
            Some(Shape::Simple(simple)) => {
                for point in simple.points() {
                    ink.add(to * Point::new(f64::from(point.x), f64::from(point.y)));
                }
                let points = simple.num_points();
                if points > 0 && ink.0.is_none() {
                    return None;
                }
                ink.spread(to, self.variation(glyph, points)?);
            }
        }
        Some((ink, glyph))
    }

    fn composite(
        &self,
        glyph: GlyphId,
        parts: &CompositeGlyph<'_>,
        to: Affine,
        depth: u32,
    ) -> Option<(Ink, GlyphId)> {
        if depth >= MAX_COMPONENT_DEPTH {
            return None;
        }
        let (mut ink, mut metrics) = (Ink::default(), glyph);
        let moves = self.component_moves(glyph, parts.components().count())?;
        for (part, moved) in parts.components().zip(moves) {
            let Anchor::Offset { x, y } = part.anchor else {
                return None;
            };
            let (mut x, mut y) = (f64::from(x), f64::from(y));
            let matrix = part.transform;
            let [xx, yx, xy, yy] =
                [matrix.xx, matrix.yx, matrix.xy, matrix.yy].map(|value| f64::from(value.to_f32()));
            let scaled = CompositeGlyphFlags::SCALED_COMPONENT_OFFSET;
            if part.flags & (scaled | CompositeGlyphFlags::UNSCALED_COMPONENT_OFFSET) == scaled {
                // The reader's own estimate of a vector's length.
                let length = |a: f64, b: f64| a.abs().max(b.abs()) + 0.375 * a.abs().min(b.abs());
                x *= length(xx, xy);
                y *= length(yy, yx);
            }
            let to_part = to * Affine::new([xx, yx, xy, yy, x, y]);
            let (mut shape, source) = self.shape(part.glyph.into(), to_part, depth + 1)?;
            shape.spread(to, moved);
            ink.add_rect(shape.0);
            if part.flags.contains(CompositeGlyphFlags::USE_MY_METRICS) {
                metrics = source;
            }
        }
        Some((ink, metrics))
    }

    /// A box around the ways the coordinates move the `points` of `glyph`. A
    /// point with no delta of its own moves as far as its neighbours do, or less.
    fn variation(&self, glyph: GlyphId, points: usize) -> Option<Rect> {
        let Some(gvar) = &self.gvar else {
            return Some(Rect::ZERO);
        };
        let mut moved = Rect::ZERO.inflate(INK_MARGIN_UNITS, INK_MARGIN_UNITS);
        let Some(data) = gvar.glyph_variation_data(glyph).ok()? else {
            return Some(moved);
        };
        for (tuple, scalar) in data.active_tuples_at(self.coords) {
            let mut by = Rect::ZERO;
            for delta in tuple.deltas() {
                if usize::from(delta.position) < points {
                    by = by.union_pt(scaled_delta(delta, scalar).to_point());
                }
            }
            moved = stretch(moved, by);
        }
        Some(moved)
    }

    /// The same box for each of a composite's `count` components, which move as
    /// a whole. The deltas are read once for all of them: a glyph can have
    /// thousands of components and of deltas, so not once for each.
    fn component_moves(&self, glyph: GlyphId, count: usize) -> Option<Vec<Rect>> {
        let Some(gvar) = &self.gvar else {
            return Some(vec![Rect::ZERO; count]);
        };
        let margin = Rect::ZERO.inflate(INK_MARGIN_UNITS, INK_MARGIN_UNITS);
        let mut moves = vec![margin; count];
        let Some(data) = gvar.glyph_variation_data(glyph).ok()? else {
            return Some(moves);
        };
        for (tuple, scalar) in data.active_tuples_at(self.coords) {
            for delta in tuple.deltas() {
                if let Some(moved) = moves.get_mut(usize::from(delta.position)) {
                    let by = Rect::ZERO.union_pt(scaled_delta(delta, scalar).to_point());
                    *moved = stretch(*moved, by);
                }
            }
        }
        Some(moves)
    }
}

fn scaled_delta(delta: GlyphDelta, scalar: Fixed) -> Vec2 {
    Vec2::new(f64::from(delta.x_delta), f64::from(delta.y_delta)) * scalar.to_f64()
}

/// `rect` with each edge moved by the same edge of `by`.
fn stretch(rect: Rect, by: Rect) -> Rect {
    Rect::new(
        rect.x0 + by.x0,
        rect.y0 + by.y0,
        rect.x1 + by.x1,
        rect.y1 + by.y1,
    )
}

fn font_box(x_min: i16, y_min: i16, x_max: i16, y_max: i16) -> Rect {
    let [x0, y0, x1, y1] = [x_min, y_min, x_max, y_max].map(f64::from);
    Rect::new(x0, y0, x1, y1)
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
    hvgl: &mut Hvgl,
    to_image: Affine,
    width: u16,
    height: u16,
    level: Level,
    rgba: &mut [u8],
) -> Result<u32, RasterizeError> {
    let settings = RenderSettings {
        level,
        num_threads: 0,
    };
    let mut cx = RenderContext::new_with(width, height, settings);
    let mut resources = Resources::new();
    let mut skipped = 0u32;
    for run in runs {
        let left_out = draw_run(&mut cx, &mut resources, hvgl, run, to_image);
        skipped = skipped.saturating_add(u32::try_from(left_out).unwrap_or(u32::MAX));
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

/// Draws one run and returns how many of its glyphs were left out.
fn draw_run(
    cx: &mut RenderContext,
    resources: &mut Resources,
    hvgl: &mut Hvgl,
    run: &GlyphRun,
    to_image: Affine,
) -> usize {
    let all = run.glyphs.len();
    // Unreachable from a layout, which paints every run in its style's colour.
    let Brush::Solid(color) = &run.brush else {
        return all;
    };
    let font = run.font.font();
    if hvgl.is_hvgl_only(font) {
        cx.set_paint(*color);
        return draw_hvgl_run(cx, hvgl, run, to_image * run.transform);
    }
    let Some((_, units_per_em)) = drawable_face(font) else {
        return all;
    };
    cx.set_transform(to_image * run.transform);
    cx.set_paint(*color);
    let builder = cx
        .glyph_run(resources, font)
        .font_size(run.font_size)
        .font_embolden(embolden(run.font.embolden(), units_per_em))
        .normalized_coords(run.font.normalized_coords())
        .hint(false);
    let builder = match run.font.skew_degrees() {
        0.0 => builder,
        degrees => builder.glyph_transform(lean(degrees)),
    };
    builder.fill_glyphs(run.glyphs.iter().map(|glyph| Glyph {
        id: glyph.id,
        x: glyph.x,
        y: glyph.y,
    }));
    0
}

/// Fills an `hvgl` run's outlines with the context's paint and its non-zero
/// fill rule, the default, and returns how many glyphs have none.
fn draw_hvgl_run(cx: &mut RenderContext, hvgl: &mut Hvgl, run: &GlyphRun, to_run: Affine) -> usize {
    let Some((instance, units_per_em)) = hvgl.instance(run) else {
        return run.glyphs.len();
    };
    let mut missing = 0;
    for glyph in &run.glyphs {
        match hvgl.outline(instance, glyph.id) {
            Outline::Path(path) => {
                cx.set_transform(to_run * placement(glyph, run.font_size, units_per_em));
                cx.fill_path(path);
            }
            Outline::Empty => {}
            Outline::Missing => missing += 1,
        }
    }
    missing
}

/// `font`'s face and units per em, or `None` when the face must not reach
/// `glifo`, which unwraps the face's parse and its `head` table and divides by
/// the units per em.
fn drawable_face(font: &FontData) -> Option<(FontRef<'_>, u16)> {
    let face = FontRef::from_index(font.data.data(), font.index).ok()?;
    let units_per_em = face.head().ok()?.units_per_em();
    (units_per_em > 0 && has_drawable_glyphs(&face)).then_some((face, units_per_em))
}

/// The slant of a synthetic italic. Glyph space is y-down here, so leaning the
/// top to the right is a negative shear. Through `f32`, because the last bit of
/// an `f64` tangent may differ between CPUs.
fn lean(degrees: f32) -> Affine {
    let shear = f64::from(degrees).to_radians().tan() as f32;
    Affine::skew(-f64::from(shear), 0.0)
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
    use frust_coretext::is_hvgl_only;
    use frust_text::{
        FontFamily, FontStyle, FontWeight, LineHeight, RenderCapabilities, TextAlign, TextLayout,
    };
    use peniko::{Blob, Color};

    const LATIN: &[u8] = include_bytes!("../../../testing/fonts/NotoSans-Subset.ttf");
    const ARABIC: &[u8] = include_bytes!("../../../testing/fonts/NotoSansArabic-Subset.ttf");
    const THAI: &[u8] = include_bytes!("../../../testing/fonts/NotoSansThai-Subset.ttf");
    const INTER: &[u8] = include_bytes!("../../frust-shell-web/fonts/InterVariable.ttf");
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
        let everywhere = Rect::new(-1e9, -1e9, 1e9, 1e9);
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
            let canvas = Canvas::new(size, Some(everywhere), em, &options);
            let (width, height) = (u32::from(canvas.width), u32::from(canvas.height));
            assert!(width <= MAX_WIDTH && height <= MAX_HEIGHT, "{size:?}");
            assert!(area(width, height) <= max_pixels, "{size:?}");
            assert!(width >= u32::from(size.0) && height >= u32::from(size.1));
            assert!(canvas.clipped);
        }
    }

    #[test]
    fn the_canvas_grows_by_the_ink_outside_the_box() {
        let canvas = |ink: Rect, padding| {
            let options = RasterizeOptions::new().with_padding(padding);
            let bare = 100 + 2 * padding as u16;
            let canvas = Canvas::new((bare, bare), Some(ink), 30, &options);
            let origin = (canvas.origin_x, canvas.origin_y);
            ((canvas.width, canvas.height), origin, canvas.clipped)
        };
        let inside = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert_eq!(canvas(inside, 0), ((100, 100), (0, 0), false));
        assert_eq!(canvas(inside, 5), ((110, 110), (5, 5), false));
        let around = Rect::new(-0.1, -30.0, 101.2, 129.9);
        assert_eq!(canvas(around, 0), ((103, 160), (1, 30), false));
        // One em is the most a side grows; the padding may hold the rest.
        let past = Rect::new(-32.0, 0.0, 100.0, 100.0);
        assert_eq!(canvas(past, 0), ((130, 100), (30, 0), true));
        assert_eq!(canvas(past, 2), ((134, 104), (32, 2), false));
    }

    /// Every CPU level this machine can draw at, the detected one last.
    fn levels() -> Vec<Level> {
        let detected = Level::try_detect().unwrap_or(Level::baseline());
        let mut levels = vec![Level::baseline()];
        #[cfg(target_arch = "x86_64")]
        levels.extend(detected.as_sse4_2().map(Level::Sse4_2));
        levels.push(detected);
        levels
    }

    /// Fonts, texts and styles that cover the ways a glyph gets its outline
    /// and the ways ink leaves the box.
    fn inked_cases() -> Vec<(&'static str, Vec<u8>, &'static str, TextStyle)> {
        let style = || TextStyle::new(1.0, RED);
        let tight = || style().with_line_height(LineHeight::FontSizeRelative(0.6));
        let bold = || style().with_weight(FontWeight::BOLD);
        let italic = || style().with_style(FontStyle::Italic);
        let vietnamese = "Tiếng Việt: phở, bánh mì, NGUYỄN";
        let thai = "ที่นี่ผู้ดูแลกุ้งปิ้ง";
        vec![
            ("latin", LATIN.to_vec(), "Hello, Hello", style()),
            ("latin tight", LATIN.to_vec(), "Hello\nHello", tight()),
            ("latin bold", LATIN.to_vec(), "Hello", bold()),
            ("latin italic", LATIN.to_vec(), "Hello", italic()),
            (
                "latin moved left",
                renamed(&with_side_bearings(LATIN, -200), "Noto Sans", "Woto Sans"),
                "Hello",
                style(),
            ),
            ("arabic", ARABIC.to_vec(), "مرحبا, مرحبا", style()),
            ("arabic italic", ARABIC.to_vec(), "مرحبا", italic()),
            ("han", CJK.to_vec(), "日本語, 日本", style()),
            ("han bold italic", CJK.to_vec(), "日本語", {
                bold().with_style(FontStyle::Italic)
            }),
            ("thai", THAI.to_vec(), thai, style()),
            ("thai tight", THAI.to_vec(), thai, tight()),
            ("variable", INTER.to_vec(), vietnamese, style()),
            // The `vietnamese` golden's weight.
            ("variable semibold", INTER.to_vec(), vietnamese, {
                style().with_weight(FontWeight::SEMI_BOLD)
            }),
            ("variable bold", INTER.to_vec(), vietnamese, bold()),
            ("variable thin", INTER.to_vec(), vietnamese, {
                style().with_weight(FontWeight::THIN)
            }),
            ("variable black", INTER.to_vec(), vietnamese, {
                style().with_weight(FontWeight::BLACK)
            }),
            ("variable tight", INTER.to_vec(), vietnamese, tight()),
            ("variable italic", INTER.to_vec(), vietnamese, italic()),
            ("color", COLR.to_vec(), "😀", style()),
            ("color tight", COLR.to_vec(), "😀", tight()),
        ]
    }

    /// The `arabic` golden's input: a right-to-left text aligned in a box of
    /// [`ARABIC_MAX_WIDTH`].
    fn arabic_boxed_case() -> (&'static str, Vec<u8>, &'static str, TextStyle) {
        let style = TextStyle::new(1.0, Color::from_rgba8(30, 120, 150, 153));
        ("arabic boxed", ARABIC.to_vec(), "مرحبا, مرحبا", style)
    }

    const ARABIC_MAX_WIDTH: f32 = 240.0;

    /// Calls `check` with each of [`inked_cases`], and [`arabic_boxed_case`]
    /// with its width, at several sizes and scales.
    fn for_each_inked_case(
        mut check: impl FnMut(&str, &mut TextContext, &str, &TextStyle, RasterizeOptions),
    ) {
        let unwrapped = inked_cases().into_iter().map(|case| (case, None));
        let boxed = (arabic_boxed_case(), Some(ARABIC_MAX_WIDTH));
        for ((name, font, text, style), max_width) in unwrapped.chain([boxed]) {
            let (mut cx, named) = setup(font, 1.0);
            for size in [13.0, 32.0, 48.0, 160.0] {
                let mut style = style.clone().with_family(named.family.clone());
                style.size = size;
                for scale in [0.5, 1.0, 1.7, 3.3] {
                    let mut options = RasterizeOptions::new().with_scale(scale);
                    options.max_width = max_width;
                    let name = format!("{name} {size} x {scale}");
                    check(&name, &mut cx, text, &style, options);
                }
            }
        }
    }

    #[test]
    fn the_cpu_level_changes_no_size_and_no_position() {
        for_each_inked_case(|name, cx, text, style, options| {
            let mut figures = levels().into_iter().map(|level| {
                let image = rasterize_at(level, cx, text, style, &options).expect("draws");
                assert!(ink(&image) > 0, "{name}");
                (
                    (image.width, image.height),
                    (image.origin_x, image.origin_y),
                    image.baseline.to_bits(),
                    (image.clipped, image.skipped_glyphs),
                )
            });
            let first = figures.next().expect("there is a level");
            assert!(figures.all(|other| other == first), "{name}");
        });
    }

    /// The figures of each of [`for_each_inked_case`]'s cases: a line for each
    /// size, and in it, for each scale, the width, the height, `origin_x`,
    /// `origin_y` and the baseline. No image is clipped.
    #[rustfmt::skip]
    const FIGURES: [(&str, [&str; 4]); 21] = [
        ("latin", [
            "35 9 0 0 6.5, 70 18 0 0 13, 119 31 0 0 22.1, 231 59 0 0 42.899998",
            "87 22 0 0 17, 173 44 0 0 34, 293 75 0 0 57.800003, 569 144 0 0 112.2",
            "130 33 0 0 25.5, 259 66 0 0 51, 440 112 0 0 86.700005, 853 216 0 0 168.3",
            "431 109 0 0 85, 861 218 0 0 170, 1464 371 0 0 289, 2841 720 0 0 561",
        ]),
        ("latin tight", [
            "16 10 0 1 5, 32 19 0 2 10, 54 32 0 4 17.6, 105 61 0 7 33.4",
            "39 23 0 2 13, 78 45 0 3 25, 132 76 0 5 42.4, 257 145 0 8 80.6",
            "59 34 0 3 19, 117 67 0 5 37, 198 113 0 8 62.4, 385 219 0 15 120.6",
            "195 110 0 6 61, 389 220 0 12 122, 660 375 0 21 208, 1281 725 0 39 402",
        ]),
        ("latin bold", [
            "16 9 0 0 6.5, 32 18 0 0 13, 55 31 0 0 22.1, 106 59 0 0 42.899998",
            "40 22 0 0 17, 79 44 0 0 34, 133 75 0 0 57.800003, 258 144 0 0 112.2",
            "59 33 0 0 25.5, 117 66 0 0 51, 199 112 0 0 86.700005, 386 216 0 0 168.3",
            "195 109 0 0 85, 390 218 0 0 170, 663 371 0 0 289, 1286 720 0 0 561",
        ]),
        ("latin italic", [
            "17 9 0 0 6.5, 33 18 0 0 13, 55 31 0 0 22.1, 106 59 0 0 42.899998",
            "40 22 0 0 17, 79 44 0 0 34, 134 75 0 0 57.800003, 261 144 0 0 112.2",
            "60 33 0 0 25.5, 119 66 0 0 51, 201 112 0 0 86.700005, 391 216 0 0 168.3",
            "198 109 0 0 85, 395 218 0 0 170, 670 371 0 0 289, 1301 720 0 0 561",
        ]),
        ("latin moved left", [
            "18 9 2 0 6.5, 35 18 3 0 13, 59 31 5 0 22.1, 114 59 9 0 42.899998",
            "43 22 4 0 17, 85 44 7 0 34, 143 75 11 0 57.800003, 279 144 22 0 112.2",
            "64 33 5 0 25.5, 127 66 10 0 51, 215 112 17 0 86.700005, 417 216 32 0 168.3",
            "212 109 17 0 85, 422 218 33 0 170, 715 371 55 0 289, 1388 720 107 0 561",
        ]),
        ("arabic", [
            "31 14 0 0 8.5, 62 28 0 0 17, 105 47 0 0 28.900002, 204 91 0 0 56.1",
            "76 34 0 0 21.5, 152 68 0 0 43, 258 115 0 0 73.1, 501 224 0 0 141.9",
            "114 51 0 0 33, 228 102 0 0 66, 387 173 0 0 112.200005, 751 335 0 0 217.8",
            "379 169 0 0 109.5, 758 338 0 0 219, 1289 575 0 0 372.30002, 2501 1116 0 0 722.7",
        ]),
        ("arabic italic", [
            "14 14 0 0 8.5, 28 28 0 0 17, 47 47 0 0 28.900002, 91 91 0 0 56.1",
            "34 34 0 0 21.5, 68 68 0 0 43, 115 115 0 0 73.1, 223 224 0 0 141.9",
            "51 51 0 0 33, 101 102 0 0 66, 172 173 0 0 112.200005, 334 335 0 0 217.8",
            "169 169 0 0 109.5, 337 338 0 0 219, 573 575 0 0 372.30002, 1111 1116 0 0 722.7",
        ]),
        ("han", [
            "36 10 0 0 7, 72 19 0 0 14, 122 33 0 0 23.800001, 237 63 0 0 46.2",
            "89 24 0 0 18.5, 177 47 0 0 37, 300 79 0 0 62.9, 582 153 0 0 122.1",
            "133 35 0 0 27.5, 265 70 0 0 55, 449 119 0 0 93.5, 872 230 0 0 181.5",
            "441 116 0 0 92.5, 881 232 0 0 185, 1497 394 0 0 314.5, 2906 765 0 0 610.5",
        ]),
        ("han bold italic", [
            "22 10 0 0 7, 43 19 0 0 14, 72 33 0 0 23.800001, 139 63 0 0 46.2",
            "52 24 0 0 18.5, 103 47 0 0 37, 175 79 0 0 62.9, 340 153 0 0 122.1",
            "78 35 0 0 27.5, 155 70 0 0 55, 263 119 0 0 93.5, 509 230 0 0 181.5",
            "257 116 0 0 92.5, 514 232 0 0 185, 874 394 0 0 314.5, 1696 765 0 0 610.5",
        ]),
        ("thai", [
            "39 11 0 1 7.5, 77 21 0 1 14, 131 35 0 1 23.1, 253 66 0 1 43.899998",
            "95 25 0 0 17, 189 49 0 0 34, 321 83 0 0 57.800003, 623 160 0 0 112.2",
            "142 37 0 0 25, 283 73 0 0 50, 481 124 0 0 85, 934 240 0 0 165",
            "472 121 0 0 84.5, 944 242 0 0 169, 1604 411 0 0 287.30002, 3113 798 0 0 557.7",
        ]),
        ("thai tight", [
            "39 10 0 4 7.5, 77 18 0 7 14, 131 29 0 11 22.9, 253 56 0 21 44.1",
            "95 21 0 7 16.5, 189 42 0 14 33, 321 70 0 23 55.3, 623 135 0 44 106.7",
            "142 32 0 11 25, 283 62 0 21 49, 481 105 0 35 82.6, 934 203 0 68 160.4",
            "472 103 0 33 81.5, 944 205 0 65 162, 1604 348 0 110 274.9, 3113 675 0 214 534.1",
        ]),
        ("variable", [
            "107 10 0 2 8, 213 19 0 3 15, 362 31 0 4 24.400002, 702 60 0 8 47.6",
            "262 23 0 3 18, 524 44 0 5 35, 890 75 0 9 60, 1727 144 0 16 115",
            "393 34 0 4 27, 785 66 0 7 53, 1335 110 0 11 89.200005, 2590 213 0 21 172.8",
            "1308 108 0 11 88, 2616 215 0 21 175, 4447 365 0 35 296.80002, 8633 706 0 67 575.2",
        ]),
        ("variable semibold", [
            "109 10 0 2 8, 217 19 0 3 15, 368 31 0 4 24.400002, 713 60 0 8 47.6",
            "266 23 0 3 18, 532 45 0 6 36, 905 75 0 9 60, 1755 145 0 17 116",
            "399 34 0 4 27, 798 66 0 7 53, 1357 111 0 12 90.200005, 2633 214 0 22 173.8",
            "1330 108 0 11 88, 2660 216 0 22 176, 4521 367 0 37 298.80002, 8775 710 0 71 579.2",
        ]),
        ("variable bold", [
            "109 10 0 2 8, 218 19 0 3 15, 371 31 0 4 24.400002, 719 60 0 8 47.6",
            "269 23 0 3 18, 537 45 0 6 36, 912 75 0 9 60, 1770 146 0 18 117",
            "403 34 0 4 27, 805 66 0 7 53, 1367 112 0 12 90.200005, 2654 216 0 23 174.8",
            "1341 109 0 11 88, 2681 217 0 22 176, 4557 370 0 38 299.80002, 8846 716 0 72 580.2",
        ]),
        ("variable thin", [
            "104 10 1 2 8, 207 19 1 3 15, 350 32 1 5 25.400002, 679 61 1 9 48.6",
            "254 23 1 3 18, 507 46 1 6 36, 860 78 1 11 62, 1669 149 1 20 119",
            "380 34 1 4 27, 759 68 1 8 54, 1290 116 1 14 92.200005, 2503 223 1 26 177.8",
            "1265 113 1 13 90, 2528 226 1 26 180, 4297 383 2 44 305.80002, 8341 741 3 84 592.2",
        ]),
        ("variable black", [
            "112 10 0 2 8, 223 19 0 3 15, 378 32 0 5 25.400002, 734 61 0 8 47.6",
            "274 23 0 3 18, 548 46 0 6 36, 931 77 0 10 61, 1806 148 0 18 117",
            "411 34 0 4 27, 821 68 0 8 54, 1396 115 0 13 91.200005, 2709 222 0 24 175.8",
            "1368 113 0 12 89, 2736 225 0 24 178, 4651 381 0 40 301.80002, 9028 738 0 77 585.2",
        ]),
        ("variable tight", [
            "107 10 0 4 8, 213 18 0 7 15, 362 30 0 11 24.6, 702 57 0 21 47.4",
            "262 21 0 7 17.5, 524 42 0 14 35, 890 72 0 24 59.7, 1727 139 0 46 115.299995",
            "393 32 0 11 26.5, 785 64 0 22 53, 1335 108 0 37 89.700005, 2590 208 0 71 173.3",
            "1308 106 0 35 88, 2616 210 0 69 175, 4447 356 0 116 296.2, 8633 690 0 225 574.8",
        ]),
        ("variable italic", [
            "107 10 0 2 8, 214 19 0 3 15, 364 31 0 4 24.400002, 706 60 0 8 47.6",
            "264 23 0 3 18, 527 44 0 5 35, 895 75 0 9 60, 1737 144 0 16 115",
            "395 34 0 4 27, 790 66 0 7 53, 1342 110 0 11 89.200005, 2605 213 0 21 172.8",
            "1316 108 0 11 88, 2631 215 0 21 175, 4473 365 0 35 296.80002, 8682 706 0 67 575.2",
        ]),
        ("color", [
            "9 8 0 0 6, 17 16 0 0 12, 28 26 0 0 20.400002, 54 51 0 0 39.6",
            "20 19 0 0 14.5, 40 38 0 0 29, 68 64 0 0 49.300003, 132 124 0 0 95.7",
            "30 29 0 0 22, 60 57 0 0 44, 102 96 0 0 74.8, 198 186 0 0 145.2",
            "100 94 0 0 74, 200 188 0 0 148, 339 319 0 0 251.6, 658 619 0 0 488.4",
        ]),
        ("color tight", [
            "9 8 0 2 6, 17 15 0 4 12, 28 24 0 6 19.6, 54 47 0 12 38.4",
            "20 19 0 5 15, 40 36 0 9 29, 68 59 0 14 48, 132 113 0 27 93",
            "30 27 0 7 22, 60 53 0 13 43, 102 88 0 21 72, 198 169 0 40 139",
            "100 87 0 20 71, 200 172 0 39 141, 339 290 0 65 238.40001, 658 563 0 126 462.6",
        ]),
        ("arabic boxed", [
            "120 14 0 0 8.5, 240 28 0 0 17, 409 47 0 0 28.900002, 792 91 0 0 56.1",
            "120 34 0 0 21.5, 240 68 0 0 43, 409 115 0 0 73.1, 792 224 0 0 141.9",
            "120 51 0 0 33, 240 102 0 0 66, 409 173 0 0 112.200005, 792 335 0 0 217.8",
            "211 338 0 0 109.5, 422 676 0 0 219, 716 1149 0 0 372.30002, 1390 2231 0 0 722.7",
        ]),
    ];

    /// They have to come out the same on every machine: a test process has only
    /// its own CPU's levels. An intended change of a size changes them too.
    #[test]
    fn every_machine_computes_the_same_sizes_and_positions() {
        let mut expected = FIGURES.iter().flat_map(|(name, lines)| {
            let figures = lines.iter().flat_map(|line| line.split(", "));
            figures.map(move |figures| (*name, figures))
        });
        let mut wrong = String::new();
        for_each_inked_case(|name, cx, text, style, options| {
            let image = rasterize(cx, text, style, &options).expect("draws");
            let (width, height) = (image.width, image.height);
            let (x, y, baseline) = (image.origin_x, image.origin_y, image.baseline);
            let found = format!("{width} {height} {x} {y} {baseline}");
            let (case, figures) = expected.next().expect("a line for every case");
            assert!(name.starts_with(case), "{name} is compared with {case}");
            if found != figures {
                wrong += &format!("{name}: {found}, expected {figures}\n");
            }
            assert!(!image.clipped && !image.approximate_bounds, "{name}");
        });
        assert_eq!(expected.next(), None);
        assert!(wrong.is_empty(), "{wrong}");
    }

    /// How far `image` reaches past the text's box at the left, the top, the
    /// right and the bottom.
    fn growth(image: &RasterizedText, box_width: f64, box_height: f64) -> [i64; 4] {
        let right = i64::from(image.width - image.origin_x) - box_width as i64;
        let bottom = i64::from(image.height - image.origin_y) - box_height as i64;
        let (left, top) = (i64::from(image.origin_x), i64::from(image.origin_y));
        [left, top, right, bottom]
    }

    /// The box around the ink is computed, so hold it to what is drawn.
    #[test]
    fn the_computed_size_holds_all_the_ink_and_little_more() {
        for_each_inked_case(|name, cx, text, style, options| {
            let scale = f64::from(options.scale);
            let em = f64::from(style.size) * scale;
            let layout = cx.layout(text, style, options.max_width).size();
            let longest = layout.width as f32;
            let width = options.max_width.map_or(longest, |w| w.max(longest));
            let (box_width, box_height) = (
                (f64::from(width) * scale).ceil(),
                (layout.height * scale).ceil(),
            );

            let image = rasterize(cx, text, style, &options).expect("draws");
            assert!(!image.clipped, "{name}");
            let grown = growth(&image, box_width, box_height);

            let padding = em as u32 + 8;
            let options = options.with_padding(padding);
            let roomy = rasterize(cx, text, style, &options).expect("draws");
            let (width, height) = (roomy.width as usize, roomy.height as usize);
            let (left, last_column) = ink_columns(&roomy, 0..height);
            let inked = |row: usize| {
                pixels(&roomy)[row * width..][..width]
                    .iter()
                    .any(|p| p[3] != 0)
            };
            let top = (0..height).find(|row| inked(*row)).expect("ink");
            let last_row = (0..height).rfind(|row| inked(*row)).expect("ink");
            let [to_left, to_top, to_right, to_bottom] = growth(&roomy, box_width, box_height);
            let drawn = [
                to_left - left as i64,
                to_top - top as i64,
                to_right - (width - 1 - last_column) as i64,
                to_bottom - (height - 1 - last_row) as i64,
            ];
            for (grown, drawn) in grown.into_iter().zip(drawn) {
                let spare = grown - drawn.max(0);
                assert!(spare >= 0, "{name}: ink outside the image, {spare}");
                assert!(
                    spare as f64 <= 2.0 + em / 12.0,
                    "{name}: {spare} px to spare"
                );
            }
        });
    }

    /// Each glyph alone and large, where a font unit is a third of a pixel.
    #[test]
    fn the_computed_ink_holds_every_glyph() {
        for (name, font, text, style) in inked_cases() {
            let (mut cx, named) = setup(font, 1.0);
            let mut style = style.with_family(named.family);
            style.size = 400.0;
            let runs = cx.layout(text, &style, None).to_scene_runs(Point::ZERO);
            for run in &runs {
                for glyph in &run.glyphs {
                    let mut run = run.clone();
                    run.glyphs = vec![frust_scene::Glyph {
                        x: 300.0,
                        y: 700.0,
                        ..*glyph
                    }];
                    run.transform = Affine::IDENTITY;
                    let runs = [run];
                    let mut rgba = transparent_pixels(1200, 1200).expect("allocates");
                    let level = Level::baseline();
                    let (mut hvgl, to) = (Hvgl::default(), Affine::IDENTITY);
                    draw_runs(&runs, &mut hvgl, to, 1200, 1200, level, &mut rgba).expect("draws");
                    let mut drawn = Ink::default();
                    for (i, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
                        if pixel[3] != 0 {
                            drawn.add(Point::new((i % 1200) as f64, (i / 1200) as f64));
                        }
                    }
                    let Some(drawn) = drawn.0 else { continue };
                    let ink = ink_bounds(&runs, &mut hvgl, to).0.expect("ink");
                    let ink = Rect::new(ink.x0.floor(), ink.y0.floor(), ink.x1, ink.y1);
                    assert!(
                        ink.contains_rect(drawn),
                        "{name} {}: {ink} {drawn}",
                        glyph.id
                    );
                }
            }
        }
    }

    /// A glyph that cannot be measured counts as large as the face's own box.
    #[test]
    fn a_color_glyph_without_a_clip_box_gets_the_face_box() {
        let mut font = COLR.to_vec();
        let offset = table_offset(&font, b"COLR");
        // The offset of the version 1 header's clip list.
        font[offset + 22..][..4].fill(0);
        // Swapped into the run, not registered: every context of the process
        // would find a second emoji font.
        let (mut cx, style) = setup(COLR.to_vec(), 48.0);
        let boxed = cx.layout("😀", &style, None).to_scene_runs(Point::ZERO);
        let mut whole = boxed.clone();
        whole[0].font = frust_scene::FontHandle::new(FontData::new(Blob::from(font), 0));
        let ink = |runs: &[GlyphRun]| ink_bounds(runs, &mut Hvgl::default(), Affine::IDENTITY);
        let ((whole, guessed), (boxed, known)) = (ink(&whole), ink(&boxed));
        assert!(guessed && !known);
        let (whole, boxed) = (whole.expect("ink"), boxed.expect("ink"));
        assert!(whole.contains_rect(boxed) && whole != boxed);
        assert!(whole.width() < 4.0 * 48.0, "{whole}");
    }

    /// `glifo` draws a face that calls itself CID-keyed and has no font
    /// dictionaries; the parser that measures refuses it.
    #[test]
    fn a_cff_table_that_cannot_be_measured_gets_the_face_box() {
        let mut font = CJK.to_vec();
        let offset = table_offset(&font, b"CFF ");
        // The operator of the font dictionaries' offset, made an unknown one.
        let operator = font[offset..][..100].windows(2).position(|b| b == [12, 36]);
        font[offset + operator.expect("a CID-keyed font") + 1] = 0xff;

        let (known, guessed) = (run_of(CJK.to_vec()), run_of(font));
        let (mut hvgl, to) = (Hvgl::default(), Affine::IDENTITY);
        assert!(!ink_bounds(&[known], &mut hvgl, to).1);
        let (bounds, approximate) = ink_bounds(std::slice::from_ref(&guessed), &mut hvgl, to);
        assert!(approximate && bounds.is_some_and(|bounds| bounds.area() > 0.0));
        let (skipped, rgba) = draw_glyphs(&[guessed]);
        assert!(skipped == 0 && rgba.iter().any(|byte| *byte != 0));
    }

    /// Whatever room the limit leaves, even one that ends between two marks.
    #[test]
    fn missing_ink_is_always_reported() {
        let (mut cx, style) = setup(INTER.to_vec(), 160.0);
        let style = style.with_line_height(LineHeight::FontSizeRelative(0.2));
        let mut draw = |max_pixels| {
            let options = RasterizeOptions::new().with_max_pixels(max_pixels);
            rasterize(&mut cx, "Ễ", &style, &options)
        };
        let whole = draw(DEFAULT_MAX_PIXELS).expect("draws");
        assert!(!whole.clipped);
        let (all, mut cut) = (area(whole.width, whole.height), 0);
        for max_pixels in (1..=20).map(|part| all * part / 20) {
            let Ok(image) = draw(max_pixels) else {
                continue;
            };
            let missing = ink(&image) < ink(&whole);
            cut += u32::from(missing);
            assert!(image.clipped || !missing, "{image:?}");
        }
        assert!(cut > 2, "{cut}");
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
                pixels(&image)[row * width..][..width]
                    .iter()
                    .any(|pixel| pixel[3] != 0)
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
        draw_runs(
            &runs,
            &mut Hvgl::default(),
            to_right,
            image_width,
            image_height,
            Level::baseline(),
            &mut rgba,
        )
        .expect("draws");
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
            ("CFF2", with(&bare, &[(*b"CFF2", vec![0; 8])]), 0),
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
    fn an_hvgl_face_without_a_name_is_skipped_and_never_opened() {
        let run = run_of(sfnt(LATIN, &[b"glyf", b"loca"], &[(*b"hvgl", vec![0; 8])]));
        assert!(is_hvgl_only(run.font.font()) && run.font.postscript_name().is_none());
        let mut rgba = transparent_pixels(32, 32).expect("allocates");
        let (mut hvgl, to) = (Hvgl::default(), Affine::IDENTITY);
        let runs = [run];
        assert_eq!(ink_bounds(&runs, &mut hvgl, to).0, None);
        let level = Level::baseline();
        let skipped = draw_runs(&runs, &mut hvgl, to, 32, 32, level, &mut rgba).expect("draws");
        assert_eq!(skipped, 3);
        assert!(hvgl.faces_asked() == 0 && rgba.iter().all(|byte| *byte == 0));
    }

    /// A named `hvgl` face the system does not confirm (none has this name, and
    /// off Apple every face is refused): skipped whole, refused once for both runs.
    #[test]
    fn a_refused_hvgl_face_is_skipped_and_asked_for_once() {
        let mut run = run_of(sfnt(LATIN, &[b"glyf", b"loca"], &[(*b"hvgl", vec![0; 8])]));
        let name = std::sync::Arc::from("FrustNoSuchFace-Regular");
        run.font = run.font.with_identity(Some(name), false);
        let runs = [run.clone(), run];
        let mut rgba = transparent_pixels(32, 32).expect("allocates");
        let (mut hvgl, to) = (Hvgl::default(), Affine::IDENTITY);
        assert_eq!(ink_bounds(&runs, &mut hvgl, to).0, None);
        let level = Level::baseline();
        let skipped = draw_runs(&runs, &mut hvgl, to, 32, 32, level, &mut rgba).expect("draws");
        assert_eq!(skipped, 6);
        assert_eq!(hvgl.faces_asked(), 1);
        assert!(rgba.iter().all(|byte| *byte == 0));
    }

    /// `text`'s runs in the system's Han face, or `None`, printing why, where
    /// that face's tables are not `hvgl`-only. `FRUST_REQUIRE_SYSTEM_HAN=1`
    /// fails the case instead.
    #[cfg(target_os = "macos")]
    pub(crate) fn system_han_runs(text: &str) -> Option<Vec<GlyphRun>> {
        let style = TextStyle::new(32.0, RED).with_locale(Some("zh-Hans"));
        let layout = TextContext::new().layout(text, &style, None);
        let runs = layout.to_scene_runs(Point::ZERO);
        assert!(!runs.is_empty());
        for run in &runs {
            let font = run.font.font();
            let face = FontRef::from_index(font.data.data(), font.index).expect("the face parses");
            let has = |tag: &[u8; 4]| face.table_data(Tag::new(tag)).is_some();
            let name = run.font.postscript_name();
            if !has(b"hvgl") || has(b"glyf") || has(b"CFF ") || has(b"CFF2") {
                let why = format!("system Han face is {name:?}, not `hvgl`-only");
                let required = std::env::var_os("FRUST_REQUIRE_SYSTEM_HAN");
                assert!(required.is_none_or(|set| set != "1"), "skipped: {why}");
                eprintln!("skipped: {why}");
                return None;
            }
            assert!(
                name.is_some_and(|name| name.starts_with("PingFang")),
                "the system `hvgl` Han face is {name:?}, not a PingFang"
            );
        }
        Some(runs)
    }

    /// A glyph CoreText has no outline for is counted, and its neighbours draw.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_missing_hvgl_glyph_is_counted_and_the_others_draw() {
        let Some(mut runs) = system_han_runs("\u{6837}\u{7247}\u{4e2d}") else {
            return;
        };
        assert_eq!((runs.len(), runs[0].glyphs.len()), (1, 3));
        let draw = |runs: &[GlyphRun]| {
            let mut rgba = transparent_pixels(128, 64).expect("allocates");
            let (mut hvgl, to) = (Hvgl::default(), Affine::IDENTITY);
            let level = Level::baseline();
            let skipped = draw_runs(runs, &mut hvgl, to, 128, 64, level, &mut rgba);
            (skipped.expect("draws"), rgba)
        };
        runs[0].glyphs[1].id = u32::MAX;
        let (skipped, rgba) = draw(&runs);
        assert_eq!(skipped, 1);
        runs[0].glyphs.remove(1);
        let (rest_skipped, rest) = draw(&runs);
        assert_eq!(rest_skipped, 0);
        assert!(rest.iter().any(|byte| *byte != 0) && rest == rgba);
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
        let (mut hvgl, to) = (Hvgl::default(), Affine::IDENTITY);
        let level = Level::baseline();
        let skipped = draw_runs(runs, &mut hvgl, to, 32, 32, level, &mut rgba).expect("draws");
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

    /// Where `tag`'s table starts in `font`.
    fn table_offset(font: &[u8], tag: &[u8; 4]) -> usize {
        let record = table_record(font, tag);
        font[record + 8..record + 12]
            .iter()
            .fold(0, |offset, byte| offset << 8 | usize::from(*byte))
    }

    /// `font` with every outline moved to start `units` right of its origin.
    fn with_side_bearings(font: &[u8], units: i16) -> Vec<u8> {
        let mut font = font.to_vec();
        let (hhea, hmtx) = (table_offset(&font, b"hhea"), table_offset(&font, b"hmtx"));
        let metrics = usize::from(u16::from_be_bytes([font[hhea + 34], font[hhea + 35]]));
        for metric in font[hmtx..].as_chunks_mut::<4>().0.iter_mut().take(metrics) {
            metric[2..].copy_from_slice(&units.to_be_bytes());
        }
        font
    }

    /// `font` with a `head.unitsPerEm` of zero.
    fn with_zero_units_per_em(font: &[u8]) -> Vec<u8> {
        let mut font = font.to_vec();
        let offset = table_offset(&font, b"head");
        font[offset + 18..offset + 20].fill(0);
        font
    }

    /// Runs `work` on a thread of its own, so that a hang fails the test. The
    /// limit is far above what a slow machine needs.
    fn in_time<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(work()));
        let limit = std::time::Duration::from_secs(20);
        result.recv_timeout(limit).expect("the work ends in time")
    }

    /// The glyphs `text` is drawn with.
    fn glyph_ids(cx: &mut TextContext, style: &TextStyle, text: &str) -> Vec<u16> {
        let runs = cx.layout(text, style, None).to_scene_runs(Point::ZERO);
        let glyphs = runs.iter().flat_map(|run| &run.glyphs);
        glyphs.map(|glyph| glyph.id as u16).collect()
    }

    fn glyph_count(font: &[u8]) -> u16 {
        let face = FontRef::new(font).expect("the font parses");
        face.maxp().expect("the font has the table").num_glyphs()
    }

    /// A `glyf` composite of `parts`, each at its own origin.
    fn composite_glyph(parts: &[u16]) -> Vec<u8> {
        // No contours, and an empty box.
        let mut glyph = vec![0xff, 0xff, 0, 0, 0, 0, 0, 0, 0, 0];
        for (i, part) in parts.iter().enumerate() {
            // The offsets are bytes, and are offsets; whether more follow.
            glyph.extend([0, if i + 1 < parts.len() { 0x22 } else { 0x02 }]);
            glyph.extend(part.to_be_bytes());
            glyph.extend([0, 0]);
        }
        glyph
    }

    /// `font` with the `glyf` data of some glyphs replaced, and with `gvar`.
    fn with_glyphs(font: &[u8], glyphs: &[(u16, Vec<u8>)], gvar: Vec<u8>) -> Vec<u8> {
        let face = FontRef::new(font).expect("the font parses");
        let table = |tag| face.table_data(Tag::new(tag)).expect("the table is there");
        let (old, loca) = (table(b"glyf"), face.loca(None).expect("loca"));
        let (mut glyf, mut offsets) = (Vec::new(), vec![0; 4]);
        for glyph in 0..glyph_count(font) {
            let at = |index: u16| loca.get_raw(index.into()).expect("in range") as usize;
            match glyphs.iter().find(|(id, _)| *id == glyph) {
                Some((_, data)) => glyf.extend(data),
                None => glyf.extend(&old.as_bytes()[at(glyph)..at(glyph + 1)]),
            }
            glyf.resize(glyf.len().next_multiple_of(4), 0);
            offsets.extend((glyf.len() as u32).to_be_bytes());
        }
        // `indexToLocFormat`: the offsets are 32 bits wide.
        let mut head = table(b"head").as_bytes().to_vec();
        head[51] = 1;
        let new = [
            (*b"glyf", glyf),
            (*b"loca", offsets),
            (*b"head", head),
            (*b"gvar", gvar),
        ];
        sfnt(font, &[b"glyf", b"loca", b"head", b"gvar"], &new)
    }

    /// A `gvar` table for two axes, whose `data` is all for `glyph`.
    fn gvar_table(count: u16, glyph: u16, data: &[u8]) -> Vec<u8> {
        let start = 20 + 4 * (u32::from(count) + 1);
        // No shared tuples, and 32-bit offsets.
        let mut gvar = vec![0, 1, 0, 0, 0, 2, 0, 0];
        gvar.extend(20u32.to_be_bytes());
        gvar.extend(count.to_be_bytes());
        gvar.extend([0, 1]);
        gvar.extend(start.to_be_bytes());
        gvar.extend([0; 4]);
        let end = |id| if id < glyph { 0 } else { data.len() as u32 };
        gvar.extend((0..count).flat_map(|id| end(id).to_be_bytes()));
        gvar.extend(data);
        gvar
    }

    /// Reading all the deltas again for each component would take minutes.
    #[test]
    fn many_components_and_many_deltas_draw_in_time() {
        const PARTS: usize = 10_000;
        const TUPLES: usize = 20;
        let (mut cx, style) = setup(INTER.to_vec(), 32.0);
        let style = style.with_weight(FontWeight::BOLD);
        let ids = glyph_ids(&mut cx, &style, "Ho");
        let part = (1..).find(|id| !ids.contains(id)).expect("a free glyph");
        // One contour of three points, all with 16-bit steps.
        let mut triangle = vec![0, 1, 0, 0, 0, 0, 5, 0, 5, 0, 0, 2, 0, 0, 1, 1, 1];
        triangle.extend([0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 5, 0]);
        let glyphs = [
            (ids[0], composite_glyph(&vec![part; PARTS])),
            (part, triangle),
        ];

        // Each tuple is at the bold end of the second axis, weight, and holds a
        // delta for every component and for the four points after them.
        let values = 2 * (PARTS + 4);
        let mut deltas = vec![0x80 | 63; values / 64];
        deltas.push(0x80 | (values % 64 - 1) as u8);
        let mut data = vec![0, TUPLES as u8, 0, 4 + 8 * TUPLES as u8];
        for _ in 0..TUPLES {
            data.extend((deltas.len() as u16).to_be_bytes());
            data.extend([0x80, 0, 0, 0, 0x40, 0]);
        }
        data.extend(deltas.repeat(TUPLES));
        let gvar = gvar_table(glyph_count(INTER), ids[0], &data);
        let font = with_glyphs(INTER, &glyphs, gvar);
        let (mut cx, named) = setup(renamed(&font, "Inter", "Jnter"), 32.0);
        let style = style.with_family(named.family);
        let image = in_time(move || {
            rasterize(&mut cx, "Ho", &style, &RasterizeOptions::new()).expect("draws")
        });
        assert_eq!(image.skipped_glyphs, 0);
        // Measured, so the deltas were read.
        assert!(!image.approximate_bounds && !image.clipped);
        assert!(ink(&image) > 0);
    }
}
