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
//! [`RasterizedText::skipped_glyphs`] counts glyphs whose face has nothing to
//! draw, such as one with outlines only in an `hvgl` table. Some Apple system
//! fonts for Chinese are of that kind: register a font that covers the scripts
//! you draw ([`TextContext::register_fonts`]) to be sure they are drawn.
//!
//! A face that does not parse is skipped too, and so is a glyph built to take
//! very long to draw. The glyphs of a face that parses are not checked for
//! damage: `glifo` can still panic on a corrupt outline or on corrupt `COLR`
//! data, so register only font files you trust.
//!
//! The guide is `docs/render/text-rasterize.md` in the repository.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;

use frust_scene::{FontHandle, GlyphRun};
use frust_text::{TextContext, TextStyle};
use glifo::FontEmbolden;
use kurbo::{Affine, Diagonal2, Point, Rect, Vec2};
use peniko::{Brush, FontData};
use read_fonts::model::pen::OutlinePen;
use read_fonts::ps::cff::{CffFontRef, blend::BlendState, dict, fd_select::FdSelect, index::Index};
use read_fonts::ps::cs::{self, CharstringContext, CharstringKind, CommandSink};
use read_fonts::ps::error::Error as CharstringError;
use read_fonts::tables::cff::Cff;
use read_fonts::tables::cff2::Cff2;
use read_fonts::tables::colr::{ClipBox, Colr, Paint};
use read_fonts::tables::glyf::{Anchor, CompositeGlyph, CompositeGlyphFlags, Glyf, Glyph as Shape};
use read_fonts::tables::varc::{Condition, Varc, VarcComponent, VarcFlags};
use read_fonts::tables::variations::ItemVariationStore;
use read_fonts::tables::{
    gvar::GlyphDelta, gvar::Gvar, hmtx::Hmtx, layout::CoverageTable, loca::Loca,
};
use read_fonts::types::{F2Dot14, Fixed, GlyphId, Tag, Uint24};
use read_fonts::{FontRead, FontRef, TableProvider};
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
    /// its ink. No ordinary outline font causes this; the guide lists what does.
    pub approximate_bounds: bool,
    /// How many glyphs were left out. All of a run's are when its face cannot
    /// be drawn: it does not parse, has no outlines (`glyf`, `CFF `, `CFF2`)
    /// and no `COLR` table, or draws from bitmaps first, as many emoji fonts
    /// do. One glyph alone is when it would take far more work to draw than any
    /// real glyph does, which only a corrupt or hostile font asks for, or when
    /// that cannot be told (the guide says for which).
    ///
    /// Two kinds of glyph in a face that is drawn **draw nothing** and are not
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
    let mut runs = layout.to_scene_runs(Point::ZERO);
    let costly_glyphs = drop_costly_glyphs(&mut runs);

    let em = runs.iter().fold(0.0, |em: f32, run| em.max(run.font_size));
    let (ink, approximate_bounds) = ink_bounds(&runs, Affine::scale(scale));
    let canvas = Canvas::new(bare, ink, (f64::from(em) * scale).ceil() as u32, options);
    let mut rgba = transparent_pixels(canvas.width, canvas.height)?;
    let origin = (f64::from(canvas.origin_x), f64::from(canvas.origin_y));
    let to_image = Affine::translate(origin) * Affine::scale(scale);
    let (width, height) = (canvas.width, canvas.height);
    let skipped_glyphs = draw_runs(&runs, to_image, width, height, level, &mut rgba)?;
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
        skipped_glyphs: skipped_glyphs.saturating_add(costly_glyphs),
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

/// Deeper than this, `glifo`'s font reader refuses a composite glyph. It has no
/// limit of its own for the conditions in `VARC`, so they get the same one here.
const MAX_COMPONENT_DEPTH: u32 = 32;

/// The most [`Work`] a glyph may take; one over it is left out of the drawing.
///
/// Nested components, subroutines and paints can double at each level, so a
/// small font can ask `glifo` for hours of work. No real glyph comes near: the
/// largest count over every glyph of the fonts in this repository is 3,836, for
/// an emoji of the `COLR` test font.
const WORK_BUDGET: usize = 1 << 20;

/// The work of visiting one component or one paint, which costs a reader far
/// more than a point does.
const VISIT_WORK: usize = 64;

/// Deeper than this, `glifo`'s font reader refuses a `COLR` paint graph.
const MAX_PAINT_DEPTH: u32 = 64;

/// What it takes to read a glyph, counted instead of timed so that every
/// machine agrees: about one unit for a point, a delta or a charstring's byte.
/// It is never less than what the reader does, whatever is wrong with the font.
#[derive(Default)]
struct Work(Cell<usize>);

impl Work {
    /// Adds `units`; `None` once the glyph is over the budget.
    fn spend(&self, units: usize) -> Option<()> {
        self.0.set(self.0.get().saturating_add(units));
        (self.0.get() <= WORK_BUDGET).then_some(())
    }

    /// Puts the glyph over the budget, where its work cannot be told.
    fn refuse(&self) -> Option<()> {
        self.spend(WORK_BUDGET + 1)
    }
}

/// Removes the glyphs over [`WORK_BUDGET`] from `runs`, and returns how many.
fn drop_costly_glyphs(runs: &mut [GlyphRun]) -> u32 {
    let mut dropped = 0u32;
    for run in runs {
        let Some((face, _)) = drawable_face(run.font.font()) else {
            continue;
        };
        let coords = coords_of(&run.font);
        let reader = Reader::new(&face, &coords);
        let mut affordable = HashMap::new();
        run.glyphs.retain(|glyph| {
            let keep = *affordable
                .entry(glyph.id)
                .or_insert_with(|| reader.work(GlyphId::new(glyph.id)) <= WORK_BUDGET);
            dropped = dropped.saturating_add(u32::from(!keep));
            keep
        });
    }
    dropped
}

/// The variation coordinates `font` is drawn at.
fn coords_of(font: &FontHandle) -> Vec<F2Dot14> {
    let coords = font.normalized_coords().iter();
    coords.map(|coord| F2Dot14::from_bits(*coord)).collect()
}

/// The subroutines of a `CFF ` or `CFF2` outline; every call is counted, so an
/// evaluation ends when it is over the budget.
struct Subroutines<'a> {
    /// The table, its charstrings, and the global and local subroutines.
    cff: (&'a [u8], &'a Index<'a>, &'a Index<'a>, &'a Index<'a>),
    byte_work: usize,
    work: &'a Work,
}

impl Subroutines<'_> {
    fn spend(&self, units: usize) -> Result<(), CharstringError> {
        let spent = self.work.spend(units);
        spent.ok_or(CharstringError::CharstringNestingDepthLimitExceeded)
    }

    fn count<'s>(&self, code: &'s [u8]) -> Result<&'s [u8], CharstringError> {
        self.spend(self.byte_work.saturating_mul(1 + code.len()))?;
        Ok(code)
    }
}

impl CharstringContext for Subroutines<'_> {
    fn kind(&self) -> CharstringKind {
        self.cff.kind()
    }

    fn seac_components(&self, base: i32, accent: i32) -> Result<[&[u8]; 2], CharstringError> {
        // Each of the two is searched for in the list of glyph names.
        self.spend((self.cff.1.count() as usize).saturating_mul(2))?;
        let [base, accent] = self.cff.seac_components(base, accent)?;
        Ok([self.count(base)?, self.count(accent)?])
    }

    fn global_subr(&self, index: i32) -> Result<&[u8], CharstringError> {
        self.count(self.cff.global_subr(index)?)
    }

    fn subr(&self, index: i32) -> Result<&[u8], CharstringError> {
        self.count(self.cff.subr(index)?)
    }
}

/// Draws nothing, for an evaluation that only counts.
struct NoSink;

impl CommandSink for NoSink {
    fn move_to(&mut self, _: Fixed, _: Fixed) {}
    fn line_to(&mut self, _: Fixed, _: Fixed) {}
    fn curve_to(&mut self, _: Fixed, _: Fixed, _: Fixed, _: Fixed, _: Fixed, _: Fixed) {}
    fn close(&mut self) {}
}

/// The most regions one delta of `store` has, and the number of axes.
fn store_size(store: &ItemVariationStore<'_>) -> (usize, usize) {
    let data = store.item_variation_data();
    let regions = data.iter().flatten().flatten();
    let regions = regions.map(|data| data.region_indexes().len()).max();
    let axes = store.variation_region_list();
    let axes = axes.map_or(0, |list| usize::from(list.axis_count()));
    (regions.unwrap_or(0), axes)
}

/// The work of reading one delta from `store`.
fn delta_work(store: Option<ItemVariationStore<'_>>) -> usize {
    let (regions, axes) = store.map_or((0, 0), |store| store_size(&store));
    regions * (1 + axes)
}

/// A `CFF ` or `CFF2` table as `glifo`'s font reader sees it. [`CffFontRef`],
/// which measures, is stricter and picks a glyph's subroutines by other rules.
struct CffReader<'a> {
    data: &'a [u8],
    is_cff2: bool,
    global_subrs: Index<'a>,
    charstrings: Index<'a>,
    font_dicts: Index<'a>,
    select: Option<FdSelect<'a>>,
    private: Range<usize>,
    store: Option<ItemVariationStore<'a>>,
    /// The work of a charstring's byte: one that blends or picks its variation
    /// data goes through the axes of the regions.
    byte_work: usize,
}

impl<'a> CffReader<'a> {
    /// `None` where the reader refuses the table too.
    fn new(face: &FontRef<'a>) -> Option<Self> {
        let cff2 = || {
            let cff: Cff2<'a> = face.cff2().ok()?;
            let (data, top) = (cff.offset_data().as_bytes(), cff.top_dict_data());
            Self::with_top_dict(data, true, top, cff.global_subrs().into())
        };
        cff2().or_else(|| {
            let cff: Cff<'a> = face.cff().ok()?;
            let (data, top) = (cff.offset_data().as_bytes(), cff.top_dicts().get(0).ok()?);
            Self::with_top_dict(data, false, top, cff.global_subrs().into())
        })
    }

    fn with_top_dict(
        data: &'a [u8],
        is_cff2: bool,
        top_dict: &'a [u8],
        global_subrs: Index<'a>,
    ) -> Option<Self> {
        let from = |at: usize| data.get(at..).unwrap_or_default();
        let index = |at| Index::new(from(at), is_cff2).ok();
        let mut cff = Self {
            data,
            is_cff2,
            global_subrs,
            charstrings: Index::Empty,
            font_dicts: Index::Empty,
            select: None,
            private: 0..0,
            store: None,
            byte_work: 1,
        };
        for entry in dict::entries(top_dict, None) {
            match entry.ok()? {
                dict::Entry::CharstringsOffset(at) => cff.charstrings = index(at)?,
                dict::Entry::FdArrayOffset(at) => cff.font_dicts = index(at)?,
                dict::Entry::FdSelectOffset(at) => {
                    cff.select = Some(FdSelect::read(from(at).into()).ok()?);
                }
                dict::Entry::PrivateDictRange(range) => cff.private = range,
                dict::Entry::VariationStoreOffset(at) if is_cff2 => {
                    // Two bytes of length come first.
                    let store = from(at.checked_add(2)?);
                    cff.store = Some(ItemVariationStore::read(store.into()).ok()?);
                }
                _ => {}
            }
        }
        if let Some(store) = &cff.store {
            let (regions, axes) = store_size(store);
            // It keeps the scalars of 16 regions, and computes the others again.
            cff.byte_work = 1 + axes * (1 + regions.saturating_sub(16));
        }
        Some(cff)
    }

    /// `None` where the reader gives up on the glyph, or when the budget is spent.
    fn glyph_work(&self, glyph: GlyphId, coords: &[F2Dot14], work: &Work) -> Option<()> {
        let private = if self.font_dicts.count() == 0 {
            self.private.clone()
        } else {
            let select = self.select.as_ref();
            let index = select.and_then(|select| select.font_index(glyph));
            let font_dict = self.font_dicts.get(index.unwrap_or(0).into()).ok()?;
            work.spend(font_dict.len())?;
            let mut private = None;
            for entry in dict::entries(font_dict, None) {
                if let dict::Entry::PrivateDictRange(range) = entry.ok()? {
                    private = Some(range);
                }
            }
            private?
        };
        let blend = |index| match self.store.clone() {
            Some(store) => BlendState::new(store, coords, index).ok().map(Some),
            None => Some(None),
        };
        let private_dict = self.data.get(private.clone())?;
        work.spend(self.byte_work.saturating_mul(16 + private_dict.len()))?;
        let (mut subrs_at, mut store_index) = (None, 0);
        for entry in dict::entries(private_dict, blend(0)?) {
            match entry.ok()? {
                dict::Entry::SubrsOffset(at) => subrs_at = Some(private.start.checked_add(at)?),
                dict::Entry::VariationStoreIndex(index) => store_index = index,
                _ => {}
            }
        }
        let subrs = match subrs_at {
            Some(at) => Index::new(self.data.get(at..).unwrap_or_default(), self.is_cff2).ok()?,
            None => Index::Empty,
        };
        let calls = Subroutines {
            cff: (self.data, &self.charstrings, &self.global_subrs, &subrs),
            byte_work: self.byte_work,
            work,
        };
        let code = self.charstrings.get(glyph.to_u32() as usize).ok()?;
        let code = calls.count(code).ok()?;
        cs::evaluate(&calls, blend(store_index)?, code, &mut NoSink).ok()?;
        Some(())
    }
}

/// The tables `glifo` and its font reader go through to draw a glyph, to count
/// the work of it.
///
/// The counting walks visit all that the reader visits, and more. In each method
/// `None` means only that the budget is spent: what cannot be read adds nothing
/// and the count goes on, because the reader often does too. It draws a glyph
/// without its deltas when they are bad, and tries a paint again after an error.
/// Deltas count at any coordinates, for a component can have its own.
struct Reader<'a> {
    coords: &'a [F2Dot14],
    colr: Option<Colr<'a>>,
    /// The work of one delta of a paint.
    paint_delta: usize,
    varc: Option<(Varc<'a>, CoverageTable<'a>)>,
    /// The axes of the face, which a `VARC` component can set.
    axes: usize,
    glyf: Option<(Loca<'a>, Glyf<'a>)>,
    gvar: Option<Gvar<'a>>,
    cff: Option<CffReader<'a>>,
    /// The work of the advance width, which is read with a `CFF2` outline.
    advance_delta: usize,
}

impl<'a> Reader<'a> {
    fn new(face: &FontRef<'a>, coords: &'a [F2Dot14]) -> Self {
        let colr = face.colr().ok();
        let paint_store = colr.as_ref().and_then(|colr| colr.item_variation_store());
        let hvar = face.hvar().ok();
        let varc = face.varc().ok();
        Self {
            coords,
            paint_delta: delta_work(paint_store.and_then(Result::ok)),
            colr,
            varc: varc.and_then(|varc| varc.coverage().ok().map(|covered| (varc, covered))),
            axes: face.fvar().map_or(0, |fvar| fvar.axis_count().into()),
            glyf: face.loca(None).ok().zip(face.glyf().ok()),
            gvar: face.gvar().ok(),
            cff: CffReader::new(face),
            advance_delta: delta_work(hvar.and_then(|hvar| hvar.item_variation_store().ok())),
        }
    }

    /// The work of drawing `glyph`, counted to a little past the budget at most.
    fn work(&self, glyph: GlyphId) -> usize {
        let work = Work::default();
        let _ = self.glyph_work(glyph, &work);
        work.0.get()
    }

    fn glyph_work(&self, glyph: GlyphId, work: &Work) -> Option<()> {
        let Some(colr) = &self.colr else {
            return self.outline_work(glyph, work);
        };
        if let Ok(Some((paint, _))) = colr.v1_base_glyph(glyph) {
            return self.paint_work(colr, &paint, None, 0, work);
        }
        let Ok(Some(layers)) = colr.v0_base_glyph(glyph) else {
            return self.outline_work(glyph, work);
        };
        for layer in layers {
            work.spend(VISIT_WORK)?;
            if let Ok((shape, _)) = colr.v0_layer(layer) {
                self.outline_work(shape.into(), work)?;
            }
        }
        Some(())
    }

    /// `filled` is the glyph that each colour in `paint` is drawn through, one
    /// at a time.
    fn paint_work(
        &self,
        colr: &Colr<'_>,
        paint: &Paint<'_>,
        filled: Option<GlyphId>,
        depth: u32,
        work: &Work,
    ) -> Option<()> {
        work.spend(VISIT_WORK)?;
        if depth >= MAX_PAINT_DEPTH {
            return Some(());
        }
        let data = paint.offset_data();
        // The formats with deltas are the odd ones, but for two; none has more
        // than six.
        let varies = matches!(data.read_at::<u8>(0), Ok(format) if format % 2 == 1)
            && !matches!(paint, Paint::ColrLayers(_) | Paint::ColrGlyph(_));
        let paint_delta = if varies { self.paint_delta } else { 0 };
        work.spend(paint_delta.saturating_mul(6))?;
        // Where the 24-bit offset in byte `at` of the paint leads. Byte 1 of
        // every format below holds its colour line, its child or its source.
        let follow = |at| data.split_off(data.read_at::<Uint24>(at).ok()?.to_u32() as usize);
        let visit = |paint: Option<Paint<'_>>, filled| match paint {
            Some(paint) => self.paint_work(colr, &paint, filled, depth + 1, work),
            None => Some(()),
        };
        let child = |at, filled| visit(follow(at).and_then(|data| Paint::read(data).ok()), filled);
        let fill = || filled.map_or(Some(()), |glyph| self.outline_work(glyph, work));
        match paint {
            Paint::Solid(_) | Paint::VarSolid(_) => fill(),
            Paint::LinearGradient(_)
            | Paint::VarLinearGradient(_)
            | Paint::RadialGradient(_)
            | Paint::VarRadialGradient(_)
            | Paint::SweepGradient(_)
            | Paint::VarSweepGradient(_) => {
                let stops = follow(1).and_then(|line| line.read_at::<u16>(1).ok());
                let stop_work = paint_delta.saturating_mul(2).saturating_add(1);
                work.spend(stop_work.saturating_mul(stops.unwrap_or(0).into()))?;
                fill()
            }
            Paint::ColrLayers(layers) => {
                let first = layers.first_layer_index() as usize;
                let end = first.saturating_add(layers.num_layers().into());
                (first..end).try_for_each(|layer| {
                    visit(colr.v1_layer(layer).ok().map(|(paint, _)| paint), filled)
                })
            }
            Paint::ColrGlyph(glyph) => {
                let base = colr.v1_base_glyph(glyph.glyph_id().into()).ok().flatten();
                visit(base.map(|(paint, _)| paint), filled)
            }
            Paint::Glyph(glyph) => {
                let glyph = glyph.glyph_id().into();
                // The reader first tries to fill the glyph with each colour. If
                // that fails it clips to the glyph and starts over.
                child(1, Some(glyph))?;
                self.outline_work(glyph, work)?;
                child(1, None)
            }
            // A layer ends the first try, so nothing in it is filled there.
            Paint::Composite(_) => {
                child(5, None)?;
                child(1, None)
            }
            _ => child(1, filled),
        }
    }

    fn outline_work(&self, glyph: GlyphId, work: &Work) -> Option<()> {
        if let Some((varc, covered)) = &self.varc
            && let Some(index) = covered.get(glyph)
        {
            self.varc_work((varc, covered), glyph, index, &mut Vec::new(), work)?;
        }
        // Also for such a glyph: the reader ignores a `VARC` table with a bad
        // variation store.
        self.base_work(glyph, work)
    }

    fn varc_work(
        &self,
        tables: (&Varc<'_>, &CoverageTable<'_>),
        glyph: GlyphId,
        index: u16,
        parents: &mut Vec<GlyphId>,
        work: &Work,
    ) -> Option<()> {
        let (varc, covered) = tables;
        if parents.len() >= MAX_COMPONENT_DEPTH as usize {
            return Some(());
        }
        let Ok(shape) = varc.glyph(index.into()) else {
            return Some(());
        };
        parents.push(glyph);
        for part in shape.components() {
            work.spend(VISIT_WORK)?;
            // Where the next component starts is not known then.
            let Ok(part) = part else {
                break;
            };
            self.component_work(varc, &part, work)?;
            let part = part.gid();
            match covered.get(part).filter(|_| !parents.contains(&part)) {
                Some(index) => self.varc_work(tables, part, index, parents, work)?,
                None => self.base_work(part, work)?,
            }
        }
        parents.pop();
        Some(())
    }

    /// The condition, the coordinates and the transform of a `VARC` component.
    fn component_work(&self, varc: &Varc<'_>, part: &VarcComponent<'_>, work: &Work) -> Option<()> {
        let values = part.axis_values();
        let values = values.map_or(0, |values| values.count_or_compute());
        work.spend(values)?;
        let own_coords = VarcFlags::HAVE_AXES | VarcFlags::RESET_UNSPECIFIED_AXES;
        if part.flags().intersects(own_coords) {
            let store = varc.multi_var_store().and_then(Result::ok);
            let regions = store.and_then(|store| store.region_list().ok());
            work.spend(self.axes + regions.map_or(0, |list| list.region_count().into()))?;
            // Which subroutines a charstring calls can depend on the coordinates,
            // and those are not computed here.
            let cff = self.cff.as_ref().filter(|_| self.glyf.is_none());
            if cff.is_some_and(|cff| cff.store.is_some()) {
                return work.refuse();
            }
        }
        if let Some(index) = part.condition_index()
            && let Some(Ok(list)) = varc.condition_list()
            && let Ok(condition) = list.conditions().get(index as usize)
        {
            Self::condition_work(varc, &condition, 0, work)?;
        }
        if let Some(index) = part.axis_values_var_index() {
            Self::tuple_work(varc, index, values, work)?;
        }
        match part.transform_var_index() {
            // A transform has nine fields.
            Some(index) => Self::tuple_work(varc, index, 9, work),
            None => Some(()),
        }
    }

    fn condition_work(
        varc: &Varc<'_>,
        condition: &Condition<'_>,
        depth: u32,
        work: &Work,
    ) -> Option<()> {
        work.spend(VISIT_WORK)?;
        if depth > MAX_COMPONENT_DEPTH {
            return work.refuse();
        }
        let visit = |nested: &Condition<'_>| Self::condition_work(varc, nested, depth + 1, work);
        match condition {
            Condition::Format1AxisRange(_) => Some(()),
            Condition::Format2VariableValue(value) => {
                Self::tuple_work(varc, value.var_index(), 1, work)
            }
            Condition::Format3And(all) => {
                let mut nested = all.conditions().iter().flatten();
                nested.try_for_each(|nested| visit(&nested))
            }
            Condition::Format4Or(any) => {
                let mut nested = any.conditions().iter().flatten();
                nested.try_for_each(|nested| visit(&nested))
            }
            Condition::Format5Negate(not) => {
                let nested = not.condition().ok();
                nested.map_or(Some(()), |nested| visit(&nested))
            }
        }
    }

    /// `count` deltas from the variation store of `VARC`.
    fn tuple_work(varc: &Varc<'_>, index: u32, count: usize, work: &Work) -> Option<()> {
        let store = varc.multi_var_store().and_then(Result::ok);
        let Some((store, regions)) = store.and_then(|store| {
            let regions = store.region_list().ok()?;
            Some((store, regions))
        }) else {
            return Some(());
        };
        let Ok(data) = store.variation_data().get((index >> 16) as usize) else {
            return Some(());
        };
        let regions = regions.regions();
        data.region_indices().iter().try_for_each(|index| {
            let region = regions.get(index.get().into());
            let axes = region.map_or(0, |region| usize::from(region.region_axis_count()));
            work.spend(1 + axes + count)
        })
    }

    /// The outline in `glyf` or `CFF `.
    fn base_work(&self, glyph: GlyphId, work: &Work) -> Option<()> {
        if let Some((loca, glyf)) = &self.glyf {
            return self.shape_work((loca, glyf), glyph, 0, work);
        }
        if let Some(cff) = &self.cff {
            work.spend(self.advance_delta)?;
            // The evaluation is the reader's own, so it ends where that ends.
            let _ = cff.glyph_work(glyph, self.coords, work);
        }
        work.spend(0)
    }

    fn shape_work(
        &self,
        tables: (&Loca<'_>, &Glyf<'_>),
        glyph: GlyphId,
        depth: u32,
        work: &Work,
    ) -> Option<()> {
        work.spend(VISIT_WORK)?;
        if depth > MAX_COMPONENT_DEPTH {
            return Some(());
        }
        let points = match tables.0.get_glyf(glyph, tables.1) {
            Ok(Some(Shape::Simple(simple))) => {
                simple.num_points() + simple.end_pts_of_contours().len()
            }
            Ok(Some(Shape::Composite(parts))) => {
                let mut count = 0;
                for (part, _) in parts.component_glyphs_and_flags() {
                    self.shape_work(tables, part.into(), depth + 1, work)?;
                    count += 1;
                }
                count
            }
            Ok(None) | Err(_) => 0,
        };
        work.spend(points)?;
        let Some(gvar) = &self.gvar else {
            return Some(());
        };
        // The reader draws the shape without its deltas when they are bad.
        let Ok(Some(data)) = gvar.glyph_variation_data(glyph) else {
            return Some(());
        };
        let axes = usize::from(gvar.axis_count());
        for tuple in data.tuples() {
            work.spend(1 + axes)?;
            // A reader steps over the positions without a delta one by one.
            let (count, end) = tuple.deltas().fold((0, 0), |(count, _), delta| {
                (count + 1, usize::from(delta.position) + 1)
            });
            // It may also step through a list of points without deltas. A longer
            // one than this stands for all points, and is not stepped through.
            let listed = Some(tuple.point_numbers().count()).filter(|count| *count <= 0x7fff);
            work.spend(points.max(count).max(end).max(listed.unwrap_or(0)))?;
        }
        Some(())
    }
}

/// A box that holds every pixel `runs` can ink, mapped by `to_pixels`, and
/// whether a face's own box stood in for part of it.
///
/// It comes from the outlines' points in plain `f64`, never from drawn pixels:
/// whether a faint edge pixel rounds to zero depends on the CPU, and the size
/// of the image must not. It may be a little larger than the ink.
fn ink_bounds(runs: &[GlyphRun], to_pixels: Affine) -> (Option<Rect>, bool) {
    let (mut ink, mut approximate) = (Ink::default(), false);
    for run in runs {
        let Some((face, units_per_em)) = drawable_face(run.font.font()) else {
            continue;
        };
        let coords = coords_of(&run.font);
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
    let Some((_, units_per_em)) = drawable_face(font) else {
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
    let builder = match run.font.skew_degrees() {
        0.0 => builder,
        degrees => builder.glyph_transform(lean(degrees)),
    };
    builder.fill_glyphs(run.glyphs.iter().map(|glyph| Glyph {
        id: glyph.id,
        x: glyph.x,
        y: glyph.y,
    }));
    true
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
                    draw_runs(&runs, Affine::IDENTITY, 1200, 1200, level, &mut rgba)
                        .expect("draws");
                    let mut drawn = Ink::default();
                    for (i, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
                        if pixel[3] != 0 {
                            drawn.add(Point::new((i % 1200) as f64, (i / 1200) as f64));
                        }
                    }
                    let Some(drawn) = drawn.0 else { continue };
                    let ink = ink_bounds(&runs, Affine::IDENTITY).0.expect("ink");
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
        let ink = |runs: &[GlyphRun]| ink_bounds(runs, Affine::IDENTITY);
        let ((whole, guessed), (boxed, known)) = (ink(&whole), ink(&boxed));
        assert!(guessed && !known);
        let (whole, boxed) = (whole.expect("ink"), boxed.expect("ink"));
        assert!(whole.contains_rect(boxed) && whole != boxed);
        assert!(whole.width() < 4.0 * 48.0, "{whole}");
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
        let skipped =
            draw_runs(runs, Affine::IDENTITY, 32, 32, Level::baseline(), &mut rgba).expect("draws");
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

    /// `font` with the `glyf` data of some glyphs replaced, and without `drop`.
    fn with_glyphs(font: &[u8], glyphs: &[(u16, Vec<u8>)], drop: &[&[u8; 4]]) -> Vec<u8> {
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
        let new = [(*b"glyf", glyf), (*b"loca", offsets), (*b"head", head)];
        sfnt(font, &[drop, &[b"glyf", b"loca", b"head"]].concat(), &new)
    }

    /// Pairs of a glyph and the one it is to hold twice, from `root`: 31 levels.
    fn doubling(font: &[u8], root: u16, spare: u16) -> Vec<(u16, u16)> {
        let free = (1..glyph_count(font)).filter(|id| *id != root && *id != spare);
        let chain: Vec<u16> = std::iter::once(root).chain(free).take(32).collect();
        assert_eq!(chain.len(), 32);
        chain.windows(2).map(|pair| (pair[0], pair[1])).collect()
    }

    /// A `CFF ` INDEX with 32-bit offsets.
    fn cff_index(items: &[Vec<u8>]) -> Vec<u8> {
        let mut index = (items.len() as u16).to_be_bytes().to_vec();
        index.push(4);
        let mut offset = 1u32;
        index.extend(offset.to_be_bytes());
        for item in items {
            offset += item.len() as u32;
            index.extend(offset.to_be_bytes());
        }
        index.extend(items.concat());
        index
    }

    /// A number in a `CFF ` dictionary, always 5 bytes long.
    fn cff_number(number: usize) -> Vec<u8> {
        [vec![29], (number as u32).to_be_bytes().to_vec()].concat()
    }

    /// The subroutines of [`nested_subroutines`] and its charstrings.
    fn nested_charstrings(count: u16, root: u16) -> [Vec<u8>; 2] {
        // In a charstring a byte `139 + n` is the number `n`, which is 107 less
        // than the subroutine's index; 29 calls it and 11 returns.
        let calls = |next: u8| [32 + next, 29].repeat(100);
        let mut subrs: Vec<Vec<u8>> = (1..10)
            .map(|next| [calls(next), vec![11]].concat())
            .collect();
        subrs.push(vec![11]);
        let square = vec![139, 139, 21, 239, 6, 239, 7, 39, 6, 14];
        let glyphs: Vec<Vec<u8>> = (0..count)
            .map(|id| {
                if id == root {
                    [calls(0), vec![14]].concat()
                } else {
                    square.clone()
                }
            })
            .collect();
        [cff_index(&subrs), cff_index(&glyphs)]
    }

    /// A `CFF ` table whose `root` calls nested subroutines, each one the next
    /// a hundred times, and whose other glyphs are a square. `tail` ends it, and
    /// `more` is added to its top dictionary, given where the tail starts.
    fn nested_subroutines(
        count: u16,
        root: u16,
        tail: &[u8],
        more: impl Fn(usize) -> Vec<u8>,
    ) -> Vec<u8> {
        let [subrs, glyphs] = nested_charstrings(count, root);
        let start = [vec![1, 0, 4, 4], cff_index(&[b"A".to_vec()])].concat();
        // The top dictionary says where the charstrings are.
        let top = |at: usize| {
            let end = at + glyphs.len();
            cff_index(&[[cff_number(at), vec![17], more(end)].concat()])
        };
        let at = start.len() + top(0).len() + 2 + subrs.len();
        [start, top(at), vec![0, 0], subrs, glyphs, tail.to_vec()].concat()
    }

    /// The same as a `CFF2` table, with a variation store that has no regions.
    fn nested_subroutines_cff2(count: u16, root: u16) -> Vec<u8> {
        // An INDEX has a 32-bit count here.
        let [subrs, glyphs] =
            nested_charstrings(count, root).map(|index| [&[0, 0], &index[..]].concat());
        let dicts = [&[0, 0], &cff_index(&[vec![139, 139, 18]])[..]].concat();
        // Its length, one set of data, two axes; then the data, of no items.
        let mut store = vec![0, 22, 0, 1, 0, 0, 0, 12, 0, 1, 0, 0, 0, 16];
        store.extend([0, 2, 0, 0, 0, 0, 0, 0, 0, 0]);
        let top = |at: usize| {
            let dicts_at = at + glyphs.len();
            let store_at = dicts_at + dicts.len();
            [
                [cff_number(at), vec![17]].concat(),
                [cff_number(dicts_at), vec![12, 36]].concat(),
                [cff_number(store_at), vec![24]].concat(),
            ]
            .concat()
        };
        let len = top(0).len();
        let start = vec![2, 0, 5, 0, len as u8];
        let at = start.len() + len + subrs.len();
        [start, top(at), subrs, glyphs, dicts, store].concat()
    }

    /// A `COLR` table with the paints in `paints` for `root`.
    fn colr_table(root: u16, paints: &[u8]) -> Vec<u8> {
        // Version 1, no version 0 records; the base glyph list follows.
        let mut colr = vec![0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 34];
        colr.resize(34, 0);
        colr.extend([0, 0, 0, 1]);
        colr.extend(root.to_be_bytes());
        colr.extend([0, 0, 0, 10]);
        colr.extend(paints);
        colr
    }

    /// Composites that each paint the next one twice.
    fn doubling_paints() -> Vec<u8> {
        [[32, 0, 0, 8, 3, 0, 0, 8].repeat(40), vec![2, 0, 0, 0x40, 0]].concat()
    }

    /// A `VARC` table with the components of some glyphs, a list of conditions,
    /// and a variation store whose list of no regions is at `regions`: 8.
    fn varc_table(glyphs: &[(u16, Vec<u8>)], conditions: &[u8], regions: u32) -> Vec<u8> {
        let mut glyphs = glyphs.to_vec();
        glyphs.sort();
        let mut varc = vec![0, 1, 0, 0, 0, 0, 0, 24];
        // The coverage, the store, the conditions, no axis lists, the glyphs.
        let store = 24 + 4 + 2 * glyphs.len() as u32;
        let list = store + 10;
        varc.extend(store.to_be_bytes());
        varc.extend(if conditions.is_empty() { 0 } else { list }.to_be_bytes());
        varc.extend([0; 4]);
        varc.extend((list + conditions.len() as u32).to_be_bytes());
        varc.extend([0, 1, 0, glyphs.len() as u8]);
        varc.extend(glyphs.iter().flat_map(|(glyph, _)| glyph.to_be_bytes()));
        varc.extend([0, 1]);
        varc.extend(regions.to_be_bytes());
        varc.extend([0; 4]);
        varc.extend(conditions);
        // An INDEX as in `CFF2`: its count is 32 bits wide.
        let parts: Vec<Vec<u8>> = glyphs.into_iter().map(|(_, parts)| parts).collect();
        varc.extend([0, 0]);
        varc.extend(cff_index(&parts));
        varc
    }

    /// The components of the first glyph of each pair: the second one, twice.
    fn doubling_parts(pairs: &[(u16, u16)]) -> Vec<(u16, Vec<u8>)> {
        let parts = |part: u16| {
            let [high, low] = part.to_be_bytes();
            vec![0, high, low, 0, high, low]
        };
        let pairs = pairs.iter();
        pairs.map(|(glyph, part)| (*glyph, parts(*part))).collect()
    }

    /// A `gvar` table for two axes: where its shared tuples are said to start,
    /// the data, and where the data of each glyph ends.
    fn gvar_table(count: u16, shared: u32, data: &[u8], end: impl Fn(u16) -> u32) -> Vec<u8> {
        let start = 20 + 4 * (u32::from(count) + 1);
        // No shared tuples, and 32-bit offsets.
        let mut gvar = vec![0, 1, 0, 0, 0, 2, 0, 0];
        gvar.extend(shared.to_be_bytes());
        gvar.extend(count.to_be_bytes());
        gvar.extend([0, 1]);
        gvar.extend(start.to_be_bytes());
        gvar.extend([0; 4]);
        gvar.extend((0..count).flat_map(|id| end(id).to_be_bytes()));
        gvar.extend(data);
        gvar
    }

    /// The test font's glyphs for "Ho" and a third one, and a tree of doubling
    /// composites from the first.
    struct Tree {
        root: u16,
        other: u16,
        spare: u16,
        pairs: Vec<(u16, u16)>,
        glyphs: Vec<(u16, Vec<u8>)>,
    }

    fn tree() -> Tree {
        let (mut cx, style) = setup(INTER.to_vec(), 32.0);
        let ids = glyph_ids(&mut cx, &style, "Hol");
        let (root, other, spare) = (ids[0], ids[1], ids[2]);
        let pairs: Vec<_> = doubling(INTER, root, other)
            .into_iter()
            .filter(|(glyph, _)| *glyph != spare)
            .collect();
        assert_eq!(pairs.len(), 31, "the third glyph is not in the tree");
        let mut glyphs: Vec<_> = pairs
            .iter()
            .map(|(glyph, part)| (*glyph, composite_glyph(&[*part, *part])))
            .collect();
        // Nothing at the end: the reader refuses more than 65,535 points.
        glyphs.push((pairs[pairs.len() - 1].1, Vec::new()));
        Tree {
            root,
            other,
            spare,
            pairs,
            glyphs,
        }
    }

    /// Asserts that "Ho" in `font`, renamed to `name`, ends in time and leaves
    /// out the first letter only; `plain` draws the second as `font` does.
    fn assert_only_the_root_is_skipped(name: &str, font: &[u8], weight: FontWeight, plain: &[u8]) {
        let (mut cx, style) = setup(renamed(font, "Inter", name), 32.0);
        let style = style.with_weight(weight);
        let image = in_time(move || {
            rasterize(&mut cx, "Ho", &style, &RasterizeOptions::new()).expect("draws")
        });
        assert_eq!(image.skipped_glyphs, 1, "{name}");

        let mut run = run_of(plain.to_vec());
        run.glyphs.truncate(1);
        run.glyphs[0].id = tree().other.into();
        run.font_size = 32.0;
        let (_, alone) = draw_glyphs(&[run]);
        let alone = alone.as_chunks::<4>().0.iter();
        let alone: u64 = alone.map(|p| u64::from(p[3])).sum();
        assert!(
            alone > 0 && ink(&image).abs_diff(alone) * 50 < alone,
            "{name}: {} {alone}",
            ink(&image)
        );
    }

    const NO_GLYF: &[&[u8; 4]] = &[b"glyf", b"loca"];

    /// The test font with `CFF ` outlines instead of its own.
    fn with_cff(cff: Vec<u8>) -> Vec<u8> {
        sfnt(INTER, NO_GLYF, &[(*b"CFF ", cff)])
    }

    /// The same with plain squares. The one glyph that is not is not drawn.
    fn squares() -> Vec<u8> {
        with_cff(nested_subroutines(glyph_count(INTER), 0, &[], |_| {
            Vec::new()
        }))
    }

    /// Small acyclic fonts, one for each table a glyph can nest in, that would
    /// keep the font reader busy for hours: only the glyph itself is left out.
    #[test]
    fn a_glyph_that_would_take_hours_is_skipped_and_the_rest_is_drawn() {
        let tree = tree();
        let count = glyph_count(INTER);
        let cff = nested_subroutines(count, tree.root, &[], |_| Vec::new());
        let cff2 = nested_subroutines_cff2(count, tree.root);
        let colr = colr_table(tree.root, &doubling_paints());
        let varc = varc_table(&doubling_parts(&tree.pairs), &[], 8);
        for (name, font, plain) in [
            ("Anter", with_glyphs(INTER, &tree.glyphs, &[]), INTER),
            ("Bnter", with_cff(cff), &squares()),
            (
                "Nnter",
                sfnt(INTER, NO_GLYF, &[(*b"CFF2", cff2)]),
                &squares(),
            ),
            ("Cnter", sfnt(INTER, &[], &[(*b"COLR", colr)]), INTER),
            ("Dnter", sfnt(INTER, &[], &[(*b"VARC", varc)]), INTER),
        ] {
            assert_only_the_root_is_skipped(name, &font, FontWeight::REGULAR, plain);
        }
    }

    /// The reader draws a glyph with bad variation data without its deltas, so
    /// the parts after it are still to be counted.
    #[test]
    fn bad_deltas_before_a_costly_part_do_not_hide_it() {
        let mut tree = tree();
        // The first part's data is said to end far outside the table.
        let parts = [tree.spare, tree.pairs[0].1];
        tree.glyphs[0].1 = composite_glyph(&parts);
        let gvar = gvar_table(glyph_count(INTER), 20, &[], |id| {
            if id < tree.spare { 0 } else { 0x00ff_ffff }
        });
        let font = with_glyphs(INTER, &tree.glyphs, &[b"gvar"]);
        let font = sfnt(&font, &[], &[(*b"gvar", gvar)]);
        assert_only_the_root_is_skipped("Enter", &font, FontWeight::BOLD, INTER);
    }

    /// The same with every glyph's data unreadable.
    #[test]
    fn bad_shared_tuples_do_not_hide_a_costly_glyph() {
        let tree = tree();
        let gvar = gvar_table(glyph_count(INTER), 0x00ff_ffff, &[], |_| 0);
        let font = with_glyphs(INTER, &tree.glyphs, &[b"gvar"]);
        let font = sfnt(&font, &[], &[(*b"gvar", gvar)]);
        assert_only_the_root_is_skipped("Fnter", &font, FontWeight::BOLD, INTER);
    }

    /// The reader takes the first font dictionary for a glyph that `FDSelect`
    /// does not have.
    #[test]
    fn a_glyph_without_a_font_dictionary_does_not_hide_its_subroutines() {
        // One dictionary, with an empty private one, and a list of no ranges.
        let dicts = cff_index(&[vec![139, 139, 18]]);
        let tail = [&dicts[..], &[3, 0, 0, 0, 0]].concat();
        let count = glyph_count(INTER);
        let cff = nested_subroutines(count, tree().root, &tail, |at| {
            let select = cff_number(at + dicts.len());
            [cff_number(at), vec![12, 36], select, vec![12, 37]].concat()
        });
        assert_only_the_root_is_skipped("Gnter", &with_cff(cff), FontWeight::REGULAR, &squares());
    }

    /// The reader draws a face that calls itself CID-keyed and has no font
    /// dictionaries; the parser that measures refuses it.
    #[test]
    fn a_cff_table_that_cannot_be_measured_does_not_hide_its_subroutines() {
        let cff = nested_subroutines(glyph_count(INTER), tree().root, &[], |_| {
            vec![139, 139, 139, 12, 30]
        });
        assert_only_the_root_is_skipped("Hnter", &with_cff(cff), FontWeight::REGULAR, &squares());
    }

    /// The reader walks what a glyph paint holds a second time even after an
    /// error in it, when a layer was opened before the error.
    #[test]
    fn a_bad_paint_does_not_hide_the_second_try() {
        let tree = tree();
        let [high, low] = tree.other.to_be_bytes();
        // Then a composite of a colour over a list of layers that is not there.
        let paints = [
            [10, 0, 0, 6, high, low].repeat(40),
            vec![32, 0, 0, 14, 3, 0, 0, 8],
            vec![1, 1, 0, 0, 0, 0],
            vec![2, 0, 0, 0x40, 0],
        ];
        let colr = colr_table(tree.root, &paints.concat());
        let font = sfnt(INTER, &[], &[(*b"COLR", colr)]);
        assert_only_the_root_is_skipped("Mnter", &font, FontWeight::REGULAR, INTER);
    }

    /// The reader ignores a `VARC` table with a bad variation store, and draws
    /// the glyphs that it covers from `glyf`.
    #[test]
    fn a_bad_varc_table_does_not_hide_the_outlines() {
        let tree = tree();
        let [high, low] = tree.other.to_be_bytes();
        let varc = varc_table(&[(tree.root, vec![0, high, low])], &[], 0x00ff_ffff);
        let font = with_glyphs(INTER, &tree.glyphs, &[]);
        let font = sfnt(&font, &[], &[(*b"VARC", varc)]);
        assert_only_the_root_is_skipped("Knter", &font, FontWeight::REGULAR, INTER);
    }

    /// Conditions nest like components do.
    #[test]
    fn a_costly_condition_counts() {
        let tree = tree();
        let [high, low] = tree.other.to_be_bytes();
        // One condition, 8 bytes in: "and" of the next one, twice, and at last
        // that the first axis is between -1 and 1.
        let conditions = [
            vec![0, 0, 0, 1, 0, 0, 0, 8],
            [0, 3, 2, 0, 0, 9, 0, 0, 9].repeat(40),
            vec![0, 1, 0, 0, 0xc0, 0, 0x40, 0],
        ];
        let parts = [(tree.root, vec![0x80, 0x80, high, low, 0])];
        let varc = varc_table(&parts, &conditions.concat(), 8);
        let font = sfnt(INTER, &[], &[(*b"VARC", varc)]);
        assert_only_the_root_is_skipped("Lnter", &font, FontWeight::REGULAR, INTER);
    }

    /// A `VARC` component with coordinates of its own can make a `CFF2` outline
    /// call other subroutines than the ones that are counted.
    #[test]
    fn a_cff2_outline_at_unknown_coordinates_is_skipped() {
        let tree = tree();
        let [high, low] = tree.other.to_be_bytes();
        let varc = varc_table(&[(tree.root, vec![1, high, low])], &[], 8);
        // The one costly glyph is not used.
        let cff2 = nested_subroutines_cff2(glyph_count(INTER), 0);
        let font = sfnt(INTER, NO_GLYF, &[(*b"CFF2", cff2), (*b"VARC", varc)]);
        assert_only_the_root_is_skipped("Onter", &font, FontWeight::REGULAR, &squares());
    }

    /// The reader fills a glyph paint once for each colour under it.
    #[test]
    fn every_colour_of_a_glyph_paint_counts_its_outline() {
        const LAYERS: u8 = 200;
        let tree = tree();
        let [high, low] = tree.other.to_be_bytes();
        // The paint, its layers, and the list of layers: one colour, many times.
        let mut paints = vec![10, 0, 0, 6, high, low, 1, LAYERS, 0, 0, 0, 0];
        paints.extend([0, 0, 0, LAYERS]);
        let solid = 4 + 4 * u32::from(LAYERS);
        paints.extend(solid.to_be_bytes().repeat(LAYERS.into()));
        paints.extend([2, 0, 0, 0x40, 0]);
        let mut colr = colr_table(tree.root, &paints);
        // The list is 12 bytes into the paints, which start at 44.
        colr[18..22].copy_from_slice(&56u32.to_be_bytes());
        let font = sfnt(INTER, &[], &[(*b"COLR", colr)]);
        let (mut cx, style) = setup(renamed(&font, "Inter", "Pnter"), 32.0);
        let [paint, outline] = ["H", "o"].map(|text| work_of(&mut cx, &style, text));
        assert!(paint > usize::from(LAYERS) * outline, "{paint} {outline}");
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
        let font = with_glyphs(INTER, &glyphs, &[b"gvar"]);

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
        let gvar = gvar_table(glyph_count(INTER), 20, &data, |id| {
            if id < ids[0] { 0 } else { data.len() as u32 }
        });
        let font = sfnt(&font, &[], &[(*b"gvar", gvar)]);
        let (mut cx, named) = setup(renamed(&font, "Inter", "Jnter"), 32.0);
        let style = style.with_family(named.family);
        let work = work_of(&mut cx, &style, "H");
        assert!(work > PARTS * VISIT_WORK + TUPLES * PARTS, "{work}");
        let image = in_time(move || {
            rasterize(&mut cx, "Ho", &style, &RasterizeOptions::new()).expect("draws")
        });
        assert_eq!(image.skipped_glyphs, 0);
        assert!(ink(&image) > 0 && !image.clipped);
    }

    /// The largest [`Work`] of a glyph in `text`.
    fn work_of(cx: &mut TextContext, style: &TextStyle, text: &str) -> usize {
        let runs = cx.layout(text, style, None).to_scene_runs(Point::ZERO);
        let work = runs.iter().flat_map(|run| {
            let (face, _) = drawable_face(run.font.font()).expect("drawable");
            let coords = coords_of(&run.font);
            let reader = Reader::new(&face, &coords);
            let glyphs = run.glyphs.iter();
            let work = glyphs.map(|glyph| reader.work(GlyphId::new(glyph.id)));
            work.collect::<Vec<_>>()
        });
        work.max().expect("the text has a glyph")
    }

    #[test]
    fn real_glyphs_are_far_below_the_work_budget() {
        for (name, font, text, style) in inked_cases() {
            let (mut cx, named) = setup(font, 32.0);
            let work = work_of(&mut cx, &style.with_family(named.family), text);
            assert!((1..WORK_BUDGET / 100).contains(&work), "{name}: {work}");
        }
    }
}
