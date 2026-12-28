//! Glyphs of an `hvgl`-only face, drawn from CoreText's outlines.
//!
//! Apple ships some system faces — PingFang, the iOS Han fallback, is the one
//! that matters — with their outlines only in an `hvgl` table and no `glyf`,
//! `CFF ` or `CFF2` table at all. `skrifa` cannot read `hvgl`, so `glifo`
//! finds no outline for any glyph of such a face and silently skips it: the
//! text comes out blank and is not even counted as skipped. CoreText can read
//! it, so a run in such a face never reaches `glifo`. Instead each glyph's
//! outline is asked of CoreText (`CTFontCreatePathForGlyph`) once, kept as a
//! `kurbo::BezPath` in font units, and filled per frame through the engine's
//! own glyph sink — the path every outline glyph takes, under the transform
//! `glifo` builds for an unhinted outline glyph ([`glyph_transform`]).
//!
//! # Which faces
//!
//! [`font_needs_hvgl_provider`] answers per face, from its table directory: an
//! `hvgl` table and none of the three outline tables `skrifa` reads. A face
//! carrying both keeps the ordinary route, since `glifo` can draw it. Such a
//! run is classified like any other and, when the atlas takes it, inserted
//! frust-side ([`super::hvgl_atlas`]): this module then supplies the outline
//! each new glyph is rasterized from, and the outline a glyph the atlas
//! refused is filled from. Off that route (`SceneCompiler::set_hvgl_atlas`,
//! or a face or brush the insert cannot take) every glyph is filled per frame
//! as below.
//!
//! # Opening the face in CoreText
//!
//! `frust-coretext` opens and checks the face ([`frust_coretext::Face::open`]),
//! by the PostScript name the run's handle carries
//! ([`FontHandle::postscript_name`](frust_scene::FontHandle::postscript_name)):
//! the text tier's font oracle already resolved which face a run draws with.
//! A handle with no name cannot be opened, and neither can one whose name
//! CoreText does not honour: its glyphs are counted in
//! [`CompiledFrame::skipped_glyphs`](crate::compile::CompiledFrame::skipped_glyphs),
//! as are all of them on a target without CoreText.
//!
//! # Drawability
//!
//! A run's glyph ids index the face the shaper chose, so they are drawn only
//! from that face: one CoreText substitutes another face for is a refusal,
//! cached like a face, warned once with the names escaped and counted
//! ([`HvglOutlines::identity_mismatches`]). A nameless handle is refused the
//! same way ([`HvglOutlines::nameless_faces`]), and so is a face whose bytes
//! disagree with the face the name opens ([`HvglOutlines::bytes_mismatches`];
//! `frust-coretext` names the fields compared). A hidden handle therefore draws
//! only when CoreText honours its name.
//!
//! Refusals are remembered apart from the open faces, in a set of at most
//! `MAX_REFUSED_FACES` (oldest out), so no refusal evicts a live face. One
//! warning and one count go to each face while the set holds it; a refused
//! face that has aged out of the set is counted again if a run asks for it.
//!
//! # Variation instances
//!
//! A run carries the normalized coordinates its shaper chose
//! ([`FontHandle::normalized_coords`](frust_scene::FontHandle::normalized_coords));
//! [`frust_coretext::Face::instance`] copies the face at them and reads the copy
//! back. A refused instance is counted
//! ([`HvglOutlines::variation_mismatches`]), its glyphs unavailable and nothing
//! cached under its key — never drawn from another instance. An unverified one
//! is drawn from the copy as made, and counted
//! ([`HvglOutlines::variation_unverified`]). Each kind is warned about once per
//! open face, the name escaped. Each face keeps its few most recently used
//! instances open ([`MAX_INSTANCES_PER_FACE`]) and remembers as many refused
//! ones. A run with no coordinates — every non-variable face, and a variable
//! one at its default — draws from the face as opened.
//!
//! # The cache
//!
//! Outlines are retained in a least-recently-used cache bounded by entry count
//! ([`MAX_CACHED_OUTLINES`]), keyed by the open face (one per PostScript name,
//! blob id and face index) plus the glyph id and a
//! [`VariationKey`](frust_coretext::VariationKey) built from the run's
//! coordinates, so one instance's outline is never served for
//! another's. A glyph CoreText cannot supply is remembered as missing too, so a
//! refusal is paid for once.
//!
//! # Layout
//!
//! This file is the public surface: the draw entry points, [`HvglOutlines`]
//! and its counters, and every capacity. `face` decides which face a run's
//! glyph ids are drawn from and keeps the refusals. `outline` holds what is
//! drawn from it — each face's variation instances and the outline cache — and
//! the one bounded least-recently-used map ([`outline::Lru`]) those two and the
//! open faces are kept in; the refusals stay first in, first out. Every CoreText
//! call is made by the `frust-coretext` crate.

mod face;
mod outline;

use frust_coretext::{Outline, VariationKey};
use frust_scene::{FontHandle, GlyphRun};
use glifo::DrawSink as _;
use kurbo::{Affine, BezPath};
use peniko::FontData;

use self::face::FaceTable;
use self::outline::{OutlineCache, OutlineKey, VariationCounts};
use super::backend::EngineGlyphSink;

/// How many glyph outlines the cache keeps.
///
/// Bounded by count rather than bytes because a glyph's cost is roughly
/// constant: PingFang's Han glyphs measured 57-133 path elements each (spike
/// h2-01), and a `kurbo::PathEl` is 56 bytes, so an entry is about 3-7.5 KiB
/// and a full cache about 3-7.5 MiB. 1024 distinct glyphs is a dense phone
/// page of Han text with room to spare; a page past it re-fetches its oldest
/// glyphs from CoreText (about 6 us each on an iPhone 13 mini) rather than
/// growing without bound.
pub(crate) const MAX_CACHED_OUTLINES: usize = 1024;

/// How many faces stay open in CoreText at once. A frame draws a handful of
/// fallback faces; one evicted is simply opened again by name.
const MAX_OPEN_FACES: usize = 16;

/// How many refused faces are remembered at once, oldest out. Kept apart from
/// the open faces, so no refusal evicts a live one.
const MAX_REFUSED_FACES: usize = 256;

/// How many variation instances of one face stay open at once. A screen uses
/// a few weights of a family (regular, medium, semibold); one evicted is
/// copied from the face again.
pub(crate) const MAX_INSTANCES_PER_FACE: usize = 8;

/// What [`HvglOutlines::outline`] answers for one glyph.
#[derive(Debug)]
pub(crate) enum GlyphOutline<'a> {
    /// The glyph's outline in font units (y up), and the face's units-per-em.
    Path {
        /// The outline.
        path: &'a BezPath,
        /// The face's `head.unitsPerEm`, which scales the outline to a size.
        units_per_em: f64,
    },
    /// A glyph with no ink: nothing to draw, nothing skipped.
    Empty,
    /// The glyph cannot be drawn — its face was refused, or CoreText has no
    /// outline for it. Counted as skipped.
    Unavailable,
}

/// Whether `font`'s face keeps its outlines only in an `hvgl` table, so its
/// glyphs must come from this module rather than from `glifo`.
pub(crate) fn font_needs_hvgl_provider(font: &FontData) -> bool {
    frust_coretext::is_hvgl_only(font)
}

/// The draw transform of one glyph of an `hvgl` run: the run's device
/// transform, the glyph's run-space position, then font units scaled to the
/// run's size with y flipped — the unhinted outline transform `glifo` builds.
pub(crate) fn glyph_transform(
    run: Affine,
    x: f32,
    y: f32,
    font_size: f32,
    units_per_em: f64,
) -> Affine {
    let scale = f64::from(font_size) / units_per_em;
    run * Affine::translate((f64::from(x), f64::from(y))) * Affine::scale_non_uniform(scale, -scale)
}

/// Fill every glyph of `run` from `outlines` into `sink`, under the run's
/// device `transform`, answering how many glyphs could not be drawn.
///
/// The glyphs are drawn at the variation instance the run's handle carries.
pub(crate) fn draw_run(
    run: &GlyphRun,
    transform: Affine,
    sink: &mut EngineGlyphSink<'_>,
    outlines: &mut HvglOutlines,
) -> u32 {
    let mut unavailable = 0_u32;
    for glyph in &run.glyphs {
        if !draw_glyph(run, transform, glyph, sink, outlines) {
            unavailable = unavailable.saturating_add(1);
        }
    }
    unavailable
}

/// Fill one glyph of `run` from `outlines` into `sink` under the run's device
/// `transform`, answering `false` when it could not be drawn (a glyph with no
/// ink draws nothing and answers `true`).
pub(crate) fn draw_glyph(
    run: &GlyphRun,
    transform: Affine,
    glyph: &frust_scene::Glyph,
    sink: &mut EngineGlyphSink<'_>,
    outlines: &mut HvglOutlines,
) -> bool {
    match outlines.outline(&run.font, glyph.id) {
        GlyphOutline::Path { path, units_per_em } => {
            sink.set_transform(glyph_transform(
                transform,
                glyph.x,
                glyph.y,
                run.font_size,
                units_per_em,
            ));
            sink.fill_path(path);
            true
        }
        GlyphOutline::Empty => true,
        GlyphOutline::Unavailable => false,
    }
}

/// The compiler's retained `hvgl` state: the faces open in CoreText and the
/// bounded outline cache, with what they have refused.
///
/// A face is refused when CoreText opens another face for its name
/// ([`Self::identity_mismatches`]), when its handle carries no name
/// ([`Self::nameless_faces`]), or when its bytes disagree with the face the
/// name opens — glyph count, `unitsPerEm`, `fvar` axis tags, or the glyphs a
/// sample of its `cmap` codepoints map to ([`Self::bytes_mismatches`]). A
/// variation instance of an open face is refused when CoreText makes no copy
/// at it or its copy contradicts a value asked for
/// ([`Self::variation_mismatches`]); one whose copy leaves an axis
/// unreported is drawn, and counted apart ([`Self::variation_unverified`]).
pub(crate) struct HvglOutlines {
    /// The faces opened (or refused) most recently.
    faces: FaceTable,
    /// The outlines fetched, least recently used evicted first.
    outlines: OutlineCache,
    /// Glyphs the draw routes could not supply.
    unavailable: u64,
    /// Variation instances refused, and drawn unverified.
    variations: VariationCounts,
}

impl Default for HvglOutlines {
    fn default() -> Self {
        Self::with_capacity(MAX_CACHED_OUTLINES)
    }
}

impl core::fmt::Debug for HvglOutlines {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("HvglOutlines")
            .field("open_faces", &self.faces.open.len())
            .field("refused_faces", &self.faces.refused.len())
            .field("outlines", &self.outlines.len())
            .field("capacity", &self.outlines.capacity())
            .finish()
    }
}

impl HvglOutlines {
    /// A provider whose outline cache keeps at most `capacity` glyphs (at
    /// least one).
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            faces: FaceTable::default(),
            outlines: OutlineCache::new(capacity),
            unavailable: 0,
            variations: VariationCounts::default(),
        }
    }

    /// Whether `handle`'s face can be drawn from CoreText: opened (or opened
    /// now) by its PostScript name with no refusal. Never on a target without
    /// CoreText. A refusal is counted and warned once, as on a first draw.
    pub(crate) fn face_drawable(&mut self, handle: &FontHandle) -> bool {
        self.faces.open(handle).is_some()
    }

    /// How many glyph outlines are cached.
    pub(crate) fn cached_outlines(&self) -> usize {
        self.outlines.len()
    }

    /// How many glyph outlines the cache keeps at most.
    pub(crate) fn capacity(&self) -> usize {
        self.outlines.capacity()
    }

    /// How many faces CoreText resolved to a different PostScript name than
    /// the one asked for, since the provider was built. Each was refused.
    pub(crate) fn identity_mismatches(&self) -> u32 {
        self.faces.mismatches
    }

    /// How many faces were refused for carrying no PostScript name, since the
    /// provider was built.
    pub(crate) fn nameless_faces(&self) -> u32 {
        self.faces.nameless
    }

    /// How many faces were refused because their bytes and the CoreText face
    /// their name opened disagree (glyph count, `unitsPerEm`, `fvar` axis
    /// tags, or the glyph a sample of the bytes' `cmap` codepoints maps to),
    /// since the provider was built.
    pub(crate) fn bytes_mismatches(&self) -> u32 {
        self.faces.bytes_mismatches
    }

    /// How many variation instances were refused because CoreText made no
    /// copy of a face at them, or the copy reports an axis at another value
    /// than asked (read back from the copy), since the provider was built
    /// (saturating). Their glyphs are unavailable rather than drawn from
    /// another instance.
    ///
    /// Counts refusal events: a face remembers its last
    /// [`MAX_INSTANCES_PER_FACE`] refusals, so an instance refused again after
    /// it left that set — or after its face was closed and opened again —
    /// counts again. Warned about once per open face.
    pub(crate) fn variation_mismatches(&self) -> u32 {
        self.variations.mismatches
    }

    /// How many variation instances were drawn unverified, since the provider
    /// was built (saturating): CoreText's copy contradicts no value asked for
    /// but does not report an axis asked off its default, so whether it
    /// carries that value is unknown. Drawn from the copy as made.
    ///
    /// Counts copies: an instance copied again after it left its face's
    /// [`MAX_INSTANCES_PER_FACE`] open instances counts again. Warned about
    /// once per open face.
    pub(crate) fn variation_unverified(&self) -> u32 {
        self.variations.unverified
    }

    /// How many outline fetches the cache answered without asking CoreText,
    /// since the provider was built (saturating).
    ///
    /// Counted per fetch call, not per distinct glyph — and a fetch at a
    /// refused instance is neither a hit nor a miss: on the atlas route an
    /// absent glyph is fetched twice (measured, then rasterized into the
    /// atlas), so one new inked glyph reads as one miss and one hit while the
    /// frame's new glyphs fit the cache; an inkless glyph is only measured,
    /// and a glyph resident in the atlas never fetches at all.
    pub(crate) fn outline_hits(&self) -> u64 {
        self.outlines.hits
    }

    /// How many outline fetches asked CoreText for the glyph (a cache miss),
    /// since the provider was built (saturating). A miss costs a path read
    /// and build, plus a font copy for each new variation instance. A fetch
    /// at a refused instance asks for no glyph and is not a miss, though a
    /// first refusal did ask CoreText for the copy it refused. Counted per
    /// fetch call, as [`Self::outline_hits`] explains.
    pub(crate) fn outline_misses(&self) -> u64 {
        self.outlines.misses
    }

    /// How many glyphs of `hvgl` runs could not be drawn, since the provider
    /// was built (saturating): the face refused, or CoreText had no path.
    /// Added by the draw routes through [`Self::note_unavailable`].
    pub(crate) fn unavailable_glyphs(&self) -> u64 {
        self.unavailable
    }

    /// Add `count` glyphs a draw route could not supply to
    /// [`Self::unavailable_glyphs`].
    pub(crate) fn note_unavailable(&mut self, count: u32) {
        self.unavailable = self.unavailable.saturating_add(u64::from(count));
    }

    /// `glyph_id`'s outline in `handle`'s face at the variation instance its
    /// coordinates name (normalized F2Dot14 values in `fvar` axis order; empty
    /// for the default instance), fetched from CoreText on a cache miss.
    ///
    /// Coordinates on a face with no `fvar` axes name nothing to vary, and
    /// draw from the face as opened. A refused instance answers
    /// [`GlyphOutline::Unavailable`] and caches nothing under its key.
    pub(crate) fn outline(&mut self, handle: &FontHandle, glyph_id: u32) -> GlyphOutline<'_> {
        let Self {
            faces,
            outlines,
            variations,
            ..
        } = self;
        let coords = handle.normalized_coords();
        let Some(face) = faces.open(handle) else {
            return GlyphOutline::Unavailable;
        };
        let units_per_em = face.ct.units_per_em();
        let variation = if face.ct.axes().is_empty() {
            VariationKey::DEFAULT
        } else {
            VariationKey::of(coords)
        };
        let key = OutlineKey {
            face: face.id,
            glyph_id,
            variation,
        };
        let fetched = outlines.get_or_fetch(key, || {
            let name = handle.postscript_name().unwrap_or_default();
            face.outline(variation, coords, glyph_id, name, variations)
        });
        match fetched {
            Some(Outline::Path(path)) => GlyphOutline::Path { path, units_per_em },
            Some(Outline::Empty) => GlyphOutline::Empty,
            Some(Outline::Missing) | None => GlyphOutline::Unavailable,
        }
    }
}

/// [`face::truncated`] for the compiler's log lines.
pub(crate) fn truncated_name(name: &str) -> &str {
    face::truncated(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_glyphs_accumulate_and_saturate() {
        let mut outlines = HvglOutlines::with_capacity(2);
        outlines.note_unavailable(3);
        outlines.note_unavailable(4);
        assert_eq!(outlines.unavailable_glyphs(), 7);
        outlines.unavailable = u64::MAX;
        outlines.note_unavailable(1);
        assert_eq!(outlines.unavailable_glyphs(), u64::MAX);
    }

    #[test]
    fn a_glyph_is_scaled_to_the_run_size_with_y_flipped() {
        let transform = glyph_transform(Affine::translate((10.0, 20.0)), 5.0, 0.0, 20.0, 1000.0);
        let origin = transform * kurbo::Point::new(0.0, 0.0);
        assert_eq!((origin.x, origin.y), (15.0, 20.0));
        let up = transform * kurbo::Point::new(0.0, 1000.0);
        assert!((up.y - 0.0).abs() < 1e-9, "{up:?}");
    }
}
