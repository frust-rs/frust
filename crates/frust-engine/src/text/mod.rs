//! Glyph-run lowering: a `frust_scene::GlyphRun` becomes engine strips.
//!
//! Text is the one display-list primitive the compiler does not rasterize
//! itself. A glyph is a font outline that has to be fetched, scaled, hinted,
//! emboldened and cached before it is a path at all, and `glifo` — the same
//! crate the sparse-strip reference renderers drive their text through — is
//! where all of that already lives. This module is the adapter between the
//! two: it turns one display-list run into one
//! [`GlyphRunBuilder`](glifo::GlyphRunBuilder), points that builder at the
//! compiler's own strip generator through [`backend`], and hands back what the
//! run cost.
//!
//! # No conversion at the seam
//!
//! The display list's [`FontHandle`](frust_scene::FontHandle) wraps a
//! `peniko::FontData`, which is exactly what
//! [`GlyphRunBuilder::new`](glifo::GlyphRunBuilder::new) takes, and `glifo`
//! keys its caches on that blob's own process-unique id. So a run reaches
//! `glifo` by handing over the font it already carries — there is no font
//! registry in between, no re-parse, and no identity of the engine's own
//! invention that two paths could disagree about. A run's glyphs convert the
//! same way: `{id, x, y}` on both sides, mapped one for one.
//!
//! # Synthesis the run carries
//!
//! The run's [`FontHandle`](frust_scene::FontHandle) says how its face was
//! chosen, and the run this module builds states all of it explicitly rather
//! than inheriting whatever `glifo`'s defaults happen to be:
//!
//! - **Variation coordinates**, handed to `glifo` as they are
//!   (`normalized_coords`), so a weight-700 run of a variable face is drawn at
//!   700 and not at the default instance.
//! - **Faux bold**, for a static face asked for a weight it lacks: the handle's
//!   em fraction is the whole added stroke width, so
//!   [`atlas_policy::embolden_per_side`] grows each side of the outline by half
//!   of it times [`atlas_policy::embolden_basis`] (the drawn size when hinted,
//!   the face's units-per-em when unhinted), as a symmetric [`FontEmbolden`]
//!   (the same amount horizontally and vertically).
//! - **Faux oblique**, behind the compiler switch
//!   `SceneCompiler::set_synthetic_oblique` (off by default): a skewing glyph transform. `glifo`
//!   caches no skewed run, so such a run is never offered the atlas or the
//!   resident-run path and is drawn as outlines every frame.
//!
//! Coordinates and embolden are folded into every cache key the atlas policy
//! builds (see [`atlas_policy::Synthesis`]), because `glifo` folds them into
//! its own. Hinting is the one knob set *against* the default: `glifo` hints by
//! default, the classic tier does not hint at all, and a hinted outline lands
//! on different pixels — so a run built here states its own hinting choice
//! explicitly too, rather than inheriting `glifo`'s.
//!
//! # The hinting policy, split in two
//!
//! Whether a run ends up hinted is two independent questions, answered on two
//! sides of the `glifo` boundary:
//!
//! - **Device class**, this crate's half: [`lower_glyph_run`]'s `hint`
//!   parameter, which [`SceneCompiler`](crate::compile::SceneCompiler) derives
//!   from the adapter's `TierCaps` in
//!   [`SceneCompiler::for_caps`](crate::compile::SceneCompiler::for_caps) —
//!   on for a desktop-class adapter, off for a mobile one, off by default
//!   until an adapter is known (the same caution
//!   [`AtlasBudget::MOBILE`](crate::cache::AtlasBudget::MOBILE) is chosen
//!   for). Nothing here decides *when* a hinted outline would actually help;
//!   it only decides whether the device is one hinting is worth paying for at
//!   all.
//! - **Transform shape**, `glifo`'s own half and not reimplemented here:
//!   [`GlyphRunBuilder::hint`] documents that hinting is applied only when the
//!   run's combined transform is a positive uniform scale with no vertical
//!   skew or rotation, and falls back to an unhinted direct draw otherwise —
//!   vertical-only hinting cannot answer for a transform it cannot express as
//!   a single vertical scale. A rotated or skewed run is therefore unhinted
//!   regardless of what `hint` this module passes, on `glifo`'s own terms.
//!
//! # Cost
//!
//! The outline and hinting caches are retained across frames by the compiler
//! (they are the reason a steady-state frame of text costs no font-table work
//! at all), and maintained once per compiled frame. What a *glyph* costs on top
//! of that is [`atlas_policy`]'s decision, made once per run before the run is
//! lowered and carried into `glifo` as the
//! [`AtlasCacher`](glifo::AtlasCacher) [`lower_glyph_run`] is handed:
//!
//! - **Routed to the atlas.** `glifo` resolves each glyph against the policy's
//!   [`GlyphAtlas`](glifo::GlyphAtlas), and a hit is one image draw sampling
//!   the slot — no outline fetched, no path flattened. A run whose every
//!   glyph hit is cheaper still: each glyph is one rect instance over its slot
//!   and the run shares one paint record per atlas layer (a *glyph quad*, see
//!   [`backend`]'s module doc), unless `FRUST_ENGINE_NO_GLYPH_QUADS` or
//!   [`SceneCompiler::set_glyph_quads`](crate::compile::SceneCompiler::set_glyph_quads)
//!   turned quads off. A run drawn that way once is remembered with the slots
//!   its glyphs resolved to, and on later frames it is drawn from them
//!   without reaching `glifo` at all — its glyphs placed by `glifo`'s own
//!   arithmetic, so on the same pixels and in the same subpixel buckets (see
//!   [`ResidentPlan`], and `atlas_policy::ResidentRuns` for what keeps a
//!   remembered slot and its LRU age true). `FRUST_ENGINE_NO_GLYPH_RUN_CACHE`
//!   or [`SceneCompiler::set_glyph_run_cache`](crate::compile::SceneCompiler::set_glyph_run_cache)
//!   sends every run back through `glifo`.
//!   A miss allocates a slot out of the *shared* atlas allocator, records the
//!   fills that rasterize it into that page's command recorder, and draws the
//!   slot anyway; the recorded pages are replayed into the atlas by
//!   [`crate::gpu::atlas::AtlasRenderer`] before the frame's scene pass, which
//!   is the ordering that makes sampling a just-filled slot sound. So a page of
//!   static text pays its rasterization on one frame and nothing on the next
//!   thousand.
//! - **Routed to outlines.** Every glyph is fetched, scaled and rasterized as
//!   strips, exactly as before — one draw per glyph, no texture residency at
//!   all. This is what an animating size, an oversized run, an unusable size, a
//!   [colour face](font_has_color_glyphs), a transform `glifo` will not absorb
//!   a scale out of, a full glyph residency and `FRUST_ENGINE_NO_ATLAS` all
//!   get, and it is also where a glyph the atlas had no room for lands on its
//!   own. Correct pixels, slower — never wrong ones.
//!
//! The two paths are not pixel-identical by construction and are not claimed to
//! be: an atlas glyph is rasterized once at its quantized size and sampled,
//! an outline glyph is rasterized per frame at its exact transform.
//!
//! The *size* that quantization applies to is the device one — `font_size` with
//! the run's own transform scale absorbed into it, which is the quantity
//! `glifo` builds its key from. [`atlas_policy::device_font_size`] is where that
//! is restated, and its module doc has the whole reason a guard watching the
//! display list's `font_size` alone watches the wrong number.
//!
//! # Which glyphs never reach the atlas at all
//!
//! A colour (COLR) glyph is not merely uncacheable on this tier — cached, it is
//! *destructive*: `glifo` records it as a clip bracket around a colour-layer
//! stream, into the command recorder shared by every glyph on its atlas page,
//! and a replay that cannot lower a clip loses the whole page while its entries
//! stay resident pointing at texels nothing wrote. `glifo` 0.3.0 has no way to
//! withdraw them afterwards, so the run is refused the route beforehand:
//! [`font_has_color_glyphs`] reads the face's table directory once per run, and
//! a face carrying `COLR` draws every glyph through [`color`]'s layer
//! recombination instead.
//!
//! # Which glyphs never reach `glifo` at all
//!
//! A face that keeps its outlines only in an `hvgl` table — Apple's PingFang,
//! the iOS Han fallback — gives `skrifa` nothing to read, and `glifo` would
//! skip every one of its glyphs without counting them. Such a run never
//! reaches `glifo`: its outlines come from CoreText through [`hvgl`] on Apple
//! targets, opening the face by the PostScript name the run's handle carries
//! (the text tier's oracle decided the face; this module only draws it), and a
//! glyph it cannot supply is counted as skipped. A run the policy routes to
//! the atlas is inserted frust-side ([`hvgl_atlas`]) and then drawn exactly as
//! a cached `glifo` run is, resident-run cache and quads included; one it
//! routes to outlines — or every one, with
//! [`SceneCompiler::set_hvgl_atlas`](crate::compile::SceneCompiler::set_hvgl_atlas)
//! off — is filled from the provider's outlines every frame.
//!
//! A bitmap-first face ([`font_is_bitmap_first`]: colour emoji strikes) never
//! reaches `glifo` either. Its run is drawn by [`bitmap_route`]: each glyph's
//! strike is keyed as `glifo` keys a bitmap, produced on a miss (CoreText on
//! iOS, falling back to the font's own PNG record when CoreText refuses; the
//! PNG record elsewhere, its header checked against a size cap before it is
//! decoded), inserted and charged its real slot, and drawn from the atlas; a
//! glyph the atlas cannot serve is counted skipped, and one whose production
//! failed is remembered and not produced again. Such a run takes neither the
//! resident-run cache nor glyph quads. `glifo` itself decodes no strike: a
//! face with outlines as well as strikes draws its outlines.
//!
//! # The font gate
//!
//! `glifo` takes the font blob as read: it parses the face and reads its
//! `head` table with an `unwrap` on each, so a display list carrying a handle
//! whose blob is not a font — an unloaded resource, a truncated read, a
//! placeholder — would panic the frame path rather than return an
//! [`EngineError`](crate::EngineError) (E17). [`font_is_readable`] is the gate
//! that keeps it out: a run whose face fails it is refused whole, before its
//! brush is even encoded, and its glyphs are counted as skipped. The residual
//! `unwrap`s inside `glifo` — a corrupt outline that fails to draw, a colour
//! layer whose gradient carries no stops — are reachable only from a face that
//! parses and are shared with the reference renderers on the same pinned
//! version; the gate closes the class a plain display list can actually
//! deliver.

#[cfg(target_vendor = "apple")]
#[cfg_attr(
    not(target_os = "ios"),
    allow(dead_code, reason = "the bitmap route reaches CoreText on iOS only")
)]
#[cfg_attr(
    target_os = "ios",
    expect(dead_code, reason = "`glyph_for_char` serves the CoreText tests alone")
)]
pub(crate) mod apple_raster;
pub(crate) mod atlas_policy;
pub(crate) mod backend;
pub(crate) mod bitmap_route;
pub(crate) mod color;
pub(crate) mod hvgl;
pub(crate) mod hvgl_atlas;

use glifo::{AtlasCacher, Glyph, GlyphPrepCache, GlyphRunBuilder, ImageCache};
use kurbo::{Affine, Point, Vec2};
use peniko::FontData;
use peniko::color::{AlphaColor, Srgb};
use vello_common::paint::{Paint, PaintType};
use vello_common::strip_generator::StripGenerator;

use frust_scene::GlyphRun;

use crate::cache::ImageResidency;
use crate::compile::clip::ClipStack;
use crate::compile::{CompiledFrame, DepthCounter};
use crate::config;

pub(crate) use atlas_policy::AtlasPolicy;
pub(crate) use atlas_policy::{OutlineReason, RunBasis, RunKey, RunRoute};

use atlas_policy::{ResidentAnswer, ResidentIdentity};

pub(crate) use backend::{GlyphQuadScratch, GlyphQuadTargets, GlyphRunOutcome, context_paint};

use backend::{EngineGlyphSink, EngineTextBackend};

/// The pieces of a compile in progress a glyph run is drawn against.
///
/// Grouped into one value rather than passed as five arguments because they
/// are borrowed disjointly out of the compiler and the frame it is filling,
/// and naming that split in one place is what keeps the lowering free of
/// borrow gymnastics at the call site.
#[derive(Debug)]
pub(crate) struct GlyphRunTargets<'a> {
    /// The compiler's retained strip generator.
    pub(crate) generator: &'a mut StripGenerator,
    /// The clip stack the run is drawn under.
    pub(crate) clips: &'a mut ClipStack,
    /// The compiler's retained outline/hinting caches.
    pub(crate) prep: &'a mut GlyphPrepCache,
    /// The frame being compiled.
    pub(crate) frame: &'a mut CompiledFrame,
    /// The frame's painter-order depth counter.
    pub(crate) depth: &'a mut DepthCounter,
    /// The compiler's retained outline provider for `hvgl`-only faces.
    pub(crate) hvgl: &'a mut hvgl::HvglOutlines,
}

/// How a glyph run is routed: the atlas it caches through, whether it may be
/// drawn out of the resident-run cache, and where its glyph quads are held
/// back.
///
/// One value because the three are decided together from the policy's route
/// for the run, and each is read by a different half of the lowering.
#[derive(Debug)]
pub(crate) struct GlyphRunRouting<'a> {
    /// The policy and the shared allocator when the policy routed the run to
    /// the atlas, `None` for a run it routed to outlines.
    pub(crate) atlas: Option<(&'a mut AtlasPolicy, &'a mut ImageCache)>,
    /// Whether the run may be drawn out of the resident-run cache (see
    /// [`ResidentPlan`]).
    pub(crate) resident: bool,
    /// Where the run's glyph quads are held back until it is known whether
    /// every glyph of it was resident, or `None` for a run that may not draw
    /// quads at all (see [`backend`]'s module doc).
    pub(crate) quads: Option<GlyphQuadTargets<'a>>,
    /// Whether the run's face keeps its outlines only in an `hvgl` table
    /// ([`hvgl::font_needs_hvgl_provider`]), so its glyphs are drawn from the
    /// frust-side insert ([`hvgl_atlas`]) or filled from [`hvgl`] rather than
    /// handed to `glifo`.
    pub(crate) hvgl_face: bool,
    /// Whether a face with an oblique angle is drawn leaned
    /// ([`SceneCompiler::set_synthetic_oblique`](crate::compile::SceneCompiler::set_synthetic_oblique)).
    pub(crate) synthetic_oblique: bool,
    /// The face's units-per-em ([`FaceFacts::upem`]), the basis of an unhinted
    /// run's faux-bold stroke (see [`atlas_policy::embolden_basis`]).
    pub(crate) upem: f32,
}

/// Draw `run` into `targets`, painted with the already-encoded `paint`.
///
/// `transform` is the run's own transform composed with the frame root — the
/// full device-space mapping — and is what `glifo` derives every glyph's draw
/// transform from. `paint` is the run's brush as the compiler encoded it once
/// against that same transform (see [`backend`]'s module doc for why once is
/// enough), and `context_brush` is the brush it was encoded from, which
/// `glifo` reads back for a colour glyph's context colour. `hint` is the
/// device-class half of the hinting policy this module's doc splits out —
/// [`SceneCompiler`](crate::compile::SceneCompiler)'s own choice, passed
/// through unchanged; `glifo` still applies its transform-shape half on top
/// (see the module doc).
///
/// `routing.atlas` is [`atlas_policy`]'s answer for this run, already decided: the
/// policy's own entry map and the shared atlas allocator for a run it routed
/// to the atlas — handed to `glifo` as [`AtlasCacher::Enabled`] — and `None`
/// for one it routed to outlines. Nothing here re-decides it — the
/// classification happens once, before the brush is even encoded, so a run
/// cannot be routed one way by the policy and drawn the other. The entry map
/// is borrowed rather than handed over as a cacher so its miss count can be
/// read on both sides of the run: a run that missed nothing draws its held-back
/// glyph quads as quads, one that missed draws them the general way (see
/// [`backend`]'s module doc).
///
/// `routing.hvgl_face` keeps the run away from `glifo`. Routed to the atlas,
/// it is drawn out of the resident-run cache when it can be and glyph by glyph
/// through the frust-side insert's entries otherwise ([`hvgl_atlas::draw_run`]);
/// routed to outlines, every glyph is filled from the provider's outline. A
/// glyph the provider cannot supply is counted as skipped either way (see
/// [`hvgl`]'s doc).
///
/// `routing.resident` lets a run the atlas serves be drawn out of the policy's
/// resident-run cache instead of through `glifo` — see [`ResidentPlan`] for
/// when that is possible and why it draws exactly what `glifo` would. A run the
/// cache cannot resolve whole goes to `glifo` as before, and a run `glifo` then
/// draws without a miss of its own, after the cache missed it, is refused the
/// cache from then on.
///
/// Returns what the run cost: how many glyphs became draws, and how many were
/// refused.
pub(crate) fn lower_glyph_run(
    run: &GlyphRun,
    transform: Affine,
    paint: Paint,
    context_brush: &peniko::Brush,
    hint: bool,
    routing: GlyphRunRouting<'_>,
    targets: GlyphRunTargets<'_>,
) -> GlyphRunOutcome {
    let GlyphRunRouting {
        mut atlas,
        resident,
        quads,
        hvgl_face,
        synthetic_oblique,
        upem,
    } = routing;
    let GlyphRunTargets {
        generator,
        clips,
        prep,
        frame,
        depth,
        hvgl,
    } = targets;

    if hvgl_face {
        if let Some((policy, _)) = atlas
            && let context = context_paint(context_brush)
            && let Some(plan) = ResidentPlan::for_hvgl(run, transform, &context)
        {
            let mut sink =
                EngineGlyphSink::new(generator, clips, frame, depth, paint, context, quads);
            let mut missed = None;
            if resident {
                match sink.draw_resident(policy, &plan) {
                    ResidentAnswer::Resolved => return sink.outcome(),
                    ResidentAnswer::Missed(handle) => missed = Some(handle),
                    ResidentAnswer::Bypassed => {}
                }
            }
            let misses_before = policy.atlas().cache_misses();
            let unavailable = hvgl_atlas::draw_run(run, transform, &plan, &mut sink, policy, hvgl);
            let all_resident = policy.atlas().cache_misses() == misses_before;
            sink.finish_quads(all_resident);
            if let (Some(handle), true) = (missed, all_resident) {
                policy.refuse_resident_run(handle);
            }
            let mut outcome = sink.outcome();
            outcome.skipped = outcome.skipped.saturating_add(unavailable);
            hvgl.note_unavailable(unavailable);
            return outcome;
        }
        // Never quads and never the resident-run cache: the run was routed to
        // outlines, and its glyphs are not `glifo`'s to place.
        let mut sink = EngineGlyphSink::new(
            generator,
            clips,
            frame,
            depth,
            paint,
            context_paint(context_brush),
            None,
        );
        let unavailable = hvgl::draw_run(run, transform, &mut sink, hvgl);
        let mut outcome = sink.outcome();
        outcome.skipped = outcome.skipped.saturating_add(unavailable);
        hvgl.note_unavailable(unavailable);
        return outcome;
    }

    let context = context_paint(context_brush);
    // Planned before the sink takes the context paint over.
    let plan = if resident && atlas.is_some() && quads.is_some() {
        ResidentPlan::new(run, transform, hint, &context, synthetic_oblique, upem)
    } else {
        None
    };
    let mut sink = EngineGlyphSink::new(
        generator,
        clips,
        frame,
        depth,
        paint,
        context,
        // Quads only ever come out of the atlas.
        quads.filter(|_| atlas.is_some()),
    );

    let mut missed = None;
    if let (Some(plan), Some((policy, _))) = (&plan, atlas.as_mut()) {
        match sink.draw_resident(policy, plan) {
            ResidentAnswer::Resolved => return sink.outcome(),
            ResidentAnswer::Missed(handle) => missed = Some(handle),
            ResidentAnswer::Bypassed => {}
        }
    }

    let misses = |atlas: &Option<(&mut AtlasPolicy, &mut ImageCache)>| {
        atlas
            .as_ref()
            .map(|(policy, _)| policy.atlas().cache_misses())
    };
    let misses_before = misses(&atlas);
    let cacher = match &mut atlas {
        Some((policy, images)) => AtlasCacher::Enabled(policy.atlas_mut(), images),
        None => AtlasCacher::Disabled,
    };
    // Computed from the same helpers the route key and the resident plan use,
    // so the amount `glifo` keys on is the amount they key on.
    let oblique = atlas_policy::oblique_transform(run, synthetic_oblique);
    let embolden = atlas_policy::embolden_for(atlas_policy::synthesis_embolden(
        run.font.embolden(),
        atlas_policy::embolden_basis(run.font_size, transform, hint, upem),
    ));
    let builder = GlyphRunBuilder::new(
        run.font.font().clone(),
        transform,
        // The brush's own transform relative to the run: the display list has
        // no per-run paint transform, so a run's paint is placed by the run's
        // transform alone.
        Affine::IDENTITY,
        EngineTextBackend::new(&mut sink, prep, cacher),
    )
    .font_size(run.font_size)
    .font_embolden(embolden)
    .normalized_coords(run.font.normalized_coords())
    .hint(hint);
    let builder = match oblique {
        Some(skew) => builder.glyph_transform(skew),
        None => builder,
    };
    builder.fill_glyphs(run.glyphs.iter().map(|glyph| Glyph {
        id: glyph.id,
        x: glyph.x,
        y: glyph.y,
    }));
    let all_resident = misses(&atlas) == misses_before;
    sink.finish_quads(all_resident);
    if let (Some(handle), true, Some((policy, _))) = (missed, all_resident, atlas.as_mut()) {
        policy.refuse_resident_run(handle);
    }

    sink.outcome()
}

/// What drawing one run out of the resident-run cache needs, derived once per
/// run exactly as `glifo` derives it.
///
/// The cache remembers *which slot* each glyph of a run resolved to, per
/// subpixel bucket; everything about *where* the glyph lands is recomputed
/// every frame from the run's transform. That recomputation is `glifo`'s own
/// arithmetic, operation for operation, so a glyph lands on the pixel and in
/// the bucket `glifo` would put it in — not an approximation of them:
///
/// - the run is *absorbed* (the scale moved into the font size) under
///   `glifo`'s own predicate, so only a transform
///   [`atlas_policy::absorbed_scale`] accepts has a plan, and the font size
///   the glyphs are keyed at is `font_size * d` in `f32`, as `glifo` computes
///   it;
/// - a glyph's position is mapped through the run transform's linear part,
///   then translated by the effective transform, then mirrored vertically;
///   its vertical origin is rounded when hinted;
/// - it is cached only when `glifo` would cache it: a fill under a solid paint
///   at a size inside the cache's ceiling.
///
/// The colour is the run's solid context colour — the tint `glifo` hands the
/// sink for every cached outline glyph, and the reason the cache does not key
/// on it.
///
/// A bitmap-first run never has a plan: [`bitmap_route`] draws it glyph by
/// glyph, so the [`atlas_policy::MAX_CACHED_FONT_SIZE`] ceiling below is
/// only ever asked of outline runs.
#[derive(Debug)]
pub(crate) struct ResidentPlan<'r> {
    /// The run's glyphs.
    glyphs: &'r [frust_scene::Glyph],
    /// The run transform's linear part, which positions each glyph.
    positioning: Affine,
    /// The transform each positioned glyph is placed through.
    effective: Affine,
    /// Whether the run is hinted — its vertical origins rounded and its keys
    /// marked hinted.
    hinted: bool,
    /// The run's identity in the cache.
    identity: ResidentIdentity,
    /// The run's solid colour, which every glyph is tinted with.
    color: AlphaColor<Srgb>,
}

impl<'r> ResidentPlan<'r> {
    /// The plan for drawing `run` under `transform`, or `None` when `glifo`
    /// would not draw it out of the atlas cache at all.
    ///
    /// `hint` is the compiler's hinting choice, as handed to `glifo`. Whether
    /// `glifo` then really hints depends on whether the face yields a hinting
    /// instance at that size, which only `glifo` can see; a plan assumes it
    /// does, and a face that does not is caught by the cache itself (its
    /// hinted keys never resolve, and the run is refused once `glifo` has drawn
    /// it without a miss — see [`AtlasPolicy::refuse_resident_run`]).
    pub(crate) fn new(
        run: &'r GlyphRun,
        transform: Affine,
        hint: bool,
        context: &PaintType,
        synthetic_oblique: bool,
        upem: f32,
    ) -> Option<Self> {
        // `glifo` tints a cached outline with the context colour and caches
        // none under any other paint.
        let PaintType::Solid(color) = context else {
            return None;
        };
        // `glifo` composes the run transform with its (absent) glyph transform
        // before deciding anything.
        let full = transform * Affine::IDENTITY;
        atlas_policy::absorbed_scale(full)?;
        // A skewed run is never resident: `glifo` caches none, and an upright
        // record of the same glyphs must not be replayed for it.
        if atlas_policy::oblique_synthesis(run, synthetic_oblique) {
            return None;
        }
        let embolden = atlas_policy::synthesis_embolden(
            run.font.embolden(),
            atlas_policy::embolden_basis(run.font_size, full, hint, upem),
        );
        let synthesis = atlas_policy::Synthesis::new(run.font.normalized_coords(), embolden)?;
        Self::placed(
            run,
            transform,
            hint,
            *color,
            run.font.font().data.id(),
            synthesis,
        )
    }

    /// The plan for drawing `run` of an `hvgl`-only face out of the entries
    /// the frust-side insert made for it ([`hvgl_atlas`]), or `None` when the
    /// atlas cannot serve it: a run `glifo` would cache, keyed the way that
    /// insert keys it — unhinted, at the run's variation coordinates with no
    /// embolden and no skew, under the face identity [`hvgl_atlas::face_id`].
    pub(crate) fn for_hvgl(
        run: &'r GlyphRun,
        transform: Affine,
        context: &PaintType,
    ) -> Option<Self> {
        let PaintType::Solid(color) = context else {
            return None;
        };
        atlas_policy::absorbed_scale(transform)?;
        let synthesis = atlas_policy::Synthesis::new(run.font.normalized_coords(), 0.0)?;
        Self::placed(
            run,
            transform,
            false,
            *color,
            hvgl_atlas::face_id(&run.font),
            synthesis,
        )
    }

    /// The plan's placement half, shared by both constructors: `glifo`'s
    /// absorbed size and glyph placement under `transform` (already known
    /// absorbable), keyed as `font_id` with `synthesis`.
    fn placed(
        run: &'r GlyphRun,
        transform: Affine,
        hint: bool,
        color: AlphaColor<Srgb>,
        font_id: u64,
        synthesis: atlas_policy::Synthesis,
    ) -> Option<Self> {
        let full = transform * Affine::IDENTITY;
        let [_, _, t_c, t_d, t_e, t_f] = full.as_coeffs();
        let size = atlas_policy::drawn_font_size(run.font_size, full);
        // `glifo` caches only at or under its ceiling, which a NaN size is
        // not.
        if size.is_nan() || size > atlas_policy::MAX_CACHED_FONT_SIZE {
            return None;
        }
        let effective = if hint {
            Affine::new([1.0, 0.0, t_c / t_d, 1.0, t_e, t_f])
        } else {
            Affine::new([1.0, 0.0, 0.0, 1.0, t_e, t_f])
        };
        Some(Self {
            glyphs: &run.glyphs,
            positioning: transform.with_translation(Vec2::ZERO),
            effective,
            hinted: hint,
            identity: ResidentIdentity {
                font_id,
                font_index: run.font.font().index,
                size,
                hinted: hint,
                synthesis,
            },
            color,
        })
    }

    /// The run's glyphs.
    pub(crate) fn glyphs(&self) -> &'r [frust_scene::Glyph] {
        self.glyphs
    }

    /// The run's identity in the cache.
    pub(crate) fn identity(&self) -> ResidentIdentity {
        self.identity
    }

    /// The colour every glyph of the run is tinted with.
    pub(crate) fn color(&self) -> AlphaColor<Srgb> {
        self.color
    }

    /// Where `glifo` places `glyph`'s origin on the device: the translation of
    /// its outline transform, whose fraction keys the glyph's subpixel bucket
    /// and whose floor, plus the slot's bearing, is the corner its atlas
    /// rectangle is drawn at.
    pub(crate) fn origin(&self, glyph: &frust_scene::Glyph) -> (f64, f64) {
        let translation = self.positioning * Point::new(f64::from(glyph.x), f64::from(glyph.y));
        let mut coeffs = (Affine::translate(translation.to_vec2()) * self.effective)
            .pre_scale_non_uniform(1.0, -1.0)
            .as_coeffs();
        if self.hinted {
            coeffs[5] = coeffs[5].round();
        }
        (coeffs[4], coeffs[5])
    }
}

/// The glyph-atlas policy for `images`' allocator.
///
/// The policy packs into the residency's own
/// [`ImageCache`](vello_common::image_cache::ImageCache) — the process's single
/// atlas allocator — rather than one of its own, so a glyph slot and an image
/// slot can never be handed the same `ImageId` or overlapping texels of the
/// same layer. [`crate::cache::images`] states why that has to be one cache;
/// here it is simply where the policy's pages come from.
///
/// The tier decision therefore arrives already made. That geometry is
/// [`AtlasBudget::for_caps`](crate::cache::AtlasBudget::for_caps)' — mobile
/// `(1024, 1024)` x4 layers, desktop `(2048, 2048)` x8,
/// `FRUST_ENGINE_ATLAS_SIZE` redistributing that tier's own allowance between
/// extent and depth, then clamped to what the adapter can actually create —
/// applied when the residency was built, and read back off the allocator rather
/// than derived a second time from the same `TierCaps`. Deriving it twice is
/// exactly the shape that let the two halves disagree.
///
/// `FRUST_ENGINE_NO_ATLAS` is read here, once per policy, rather than per run —
/// it is a process-global kill switch ([`config::atlas_disabled`]), and a run
/// that consulted it separately could not be told from one the size tracker
/// refused. A residency that is disabled for any other reason takes the glyphs
/// with it: the two classes share one array, and caching glyphs into an atlas
/// the images were denied would be one class living in a texture the other was
/// told does not exist.
#[must_use]
pub(crate) fn glyph_atlas_policy(images: &ImageResidency) -> AtlasPolicy {
    AtlasPolicy::new(
        images.allocator(),
        images.is_disabled() || config::atlas_disabled(),
    )
}

/// What the font gate answered for one face: whether it is readable at all
/// ([`font_is_readable`]), whether it carries colour glyphs
/// ([`font_has_color_glyphs`]), whether it draws from bitmap strikes first
/// ([`font_is_bitmap_first`], with its strikes), and whether its outlines are
/// `hvgl`-only ([`hvgl::font_needs_hvgl_provider`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FaceFacts {
    /// [`font_is_readable`]'s answer.
    pub(crate) readable: bool,
    /// [`font_has_color_glyphs`]'s answer.
    pub(crate) color: bool,
    /// [`font_is_bitmap_first`]'s answer.
    pub(crate) bitmap_first: bool,
    /// A bitmap-first face's strikes, in table order
    /// ([`StrikePpems::NONE`](atlas_policy::StrikePpems::NONE) otherwise).
    pub(crate) strikes: atlas_policy::StrikePpems,
    /// [`hvgl::font_needs_hvgl_provider`]'s answer.
    pub(crate) hvgl: bool,
    /// The face's units-per-em (`0` when unreadable): the basis of
    /// an unhinted run's faux-bold stroke.
    pub(crate) upem: u16,
}

/// How many faces [`FontFacts`] remembers: a frame of mixed scripts draws a
/// handful of fallback faces between its runs, and a memo of one would be
/// re-read at every script change.
const REMEMBERED_FACES: usize = 8;

/// The font gate's answers for the faces drawn most recently, so a frame of
/// many short runs over a few faces reads each face's table directory once
/// rather than once per run and check.
///
/// Keyed by the blob's process-unique id and the collection index — the same
/// pair `glifo` keys its caches on. A blob's bytes never change under its id
/// (see [`FontData`]), so an answer cannot go stale; a face that is not
/// remembered is simply read again, into the slot used least recently.
#[derive(Debug, Default)]
pub(crate) struct FontFacts {
    /// `(blob id, index, answers, last use)` per remembered face.
    faces: [Option<(u64, u32, FaceFacts, u64)>; REMEMBERED_FACES],
    /// A use counter, for the least-recently-used replacement.
    uses: u64,
}

impl FontFacts {
    /// The gate's answers for `font`, read from its table directory only when
    /// the face is not remembered.
    pub(crate) fn of(&mut self, font: &FontData) -> FaceFacts {
        let id = font.data.id();
        self.uses = self.uses.wrapping_add(1);
        let uses = self.uses;
        for (face_id, index, facts, used) in self.faces.iter_mut().flatten() {
            if *face_id == id && *index == font.index {
                *used = uses;
                return *facts;
            }
        }
        let facts = FaceFacts {
            readable: font_is_readable(font),
            color: font_has_color_glyphs(font),
            bitmap_first: font_is_bitmap_first(font),
            strikes: bitmap_strikes(font).unwrap_or(atlas_policy::StrikePpems::NONE),
            hvgl: hvgl::font_needs_hvgl_provider(font),
            upem: font_units_per_em(font),
        };
        if let Some(slot) = self
            .faces
            .iter_mut()
            .min_by_key(|face| face.map_or(0, |(_, _, _, used)| used))
        {
            *slot = Some((id, font.index, facts, uses));
        }
        facts
    }
}

/// The OpenType table directory's own fixed header length.
const TABLE_DIRECTORY_LEN: usize = 12;
/// One table record: tag, checksum, offset, length.
const TABLE_RECORD_LEN: usize = 16;
/// The `head` table's fixed length.
const HEAD_TABLE_LEN: usize = 54;
/// Byte offset of `unitsPerEm` inside the `head` table.
const HEAD_UNITS_PER_EM: usize = 18;
/// `head`, as a table record's tag reads.
const HEAD_TAG: [u8; 4] = *b"head";
/// `COLR`, on the same terms — the colour-glyph table
/// [`font_has_color_glyphs`] looks for.
const COLR_TAG: [u8; 4] = *b"COLR";
/// Every outline table: TrueType, CFF and CFF2. A `CBDT`/`EBDT` face
/// carrying any is not bitmap-first ([`font_is_bitmap_first`]).
const OUTLINE_TAGS: [[u8; 4]; 3] = [*b"glyf", *b"CFF ", *b"CFF2"];
/// A font collection's own file tag.
const TTC_TAG: [u8; 4] = *b"ttcf";
/// Byte offset of a collection header's major version. Only versions 1 and 2
/// are defined; anything else is a collection this backend does not
/// understand and refuses rather than guesses at.
const TTC_MAJOR_VERSION: usize = 4;
/// Byte offset of a collection header's font count.
const TTC_NUM_FONTS: usize = 8;
/// Byte offset of a collection header's first table-directory offset.
const TTC_OFFSETS: usize = 12;
/// The three single-font file tags: TrueType outlines, CFF outlines, and the
/// legacy Apple TrueType tag.
const SFNT_TAGS: [[u8; 4]; 3] = [[0x00, 0x01, 0x00, 0x00], *b"OTTO", *b"true"];

/// Whether `font`'s blob is a face this backend can hand to `glifo` without
/// tripping one of its `unwrap`s (see this module's doc).
///
/// Answers the two questions `glifo` asks and does not check: does the blob
/// parse as a font at `font.index`, and does that font carry a `head` table
/// with a usable units-per-em? A zero units-per-em passes the parse and then
/// divides every glyph transform by nothing, so it is refused here alongside a
/// missing table rather than allowed to become a non-finite transform later.
///
/// Deliberately stricter than the parser it stands in front of, never looser:
/// it accepts only a known file tag whose table directory and named records
/// all lie inside the blob, which is a subset of what the parser itself will
/// take. A face this refuses but the parser would have accepted loses its
/// text; a face this accepted but the parser would have rejected would lose
/// the frame, which is the failure worth being conservative about.
pub(crate) fn font_is_readable(font: &FontData) -> bool {
    let data = font.data.data();
    table_directory(data, font.index)
        .and_then(|directory| head_units_per_em(data, directory))
        .is_some_and(|units_per_em| units_per_em > 0)
}

/// `font`'s units-per-em, or `0` when there is no readable `head` table.
fn font_units_per_em(font: &FontData) -> u16 {
    let data = font.data.data();
    table_directory(data, font.index)
        .and_then(|directory| head_units_per_em(data, directory))
        .unwrap_or(0)
}

/// Where `index`'s table directory starts inside `data`, or `None` when the
/// blob is not a font file this index names one in.
// A deliberate copy of `frust-coretext`'s `sfnt` reader: both must accept the same bytes.
fn table_directory(data: &[u8], index: u32) -> Option<usize> {
    let tag: [u8; 4] = data.get(0..4)?.try_into().ok()?;

    let start = if tag == TTC_TAG {
        let major_version = read_u16(data, TTC_MAJOR_VERSION)?;
        if major_version != 1 && major_version != 2 {
            return None;
        }
        let count = read_u32(data, TTC_NUM_FONTS)?;
        // The full offsets array `count` implies — not just the one entry this
        // index names — must fit inside the blob before any entry in it is
        // trusted. `read-fonts`' own `TTCHeader::table_directory_offsets()`
        // makes the same check, but fails open on a miss: a `numFonts` too
        // large for the blob does not error, it silently yields an *empty*
        // array, so `CollectionRef::get` returns `InvalidCollectionIndex` and
        // `glifo`'s `FontRef::from_index(..).unwrap()` aborts the process
        // (panic=abort) rather than returning an `EngineError`. Checking the
        // array's own fit here — before `index >= count` even runs — is what
        // keeps this gate from accepting a blob whose one requested entry
        // happens to lie inside a header `read-fonts` itself would refuse.
        if TTC_OFFSETS.checked_add(usize::try_from(count).ok()?.checked_mul(4)?)? > data.len() {
            return None;
        }
        if index >= count {
            return None;
        }
        let entry = TTC_OFFSETS.checked_add(usize::try_from(index).ok()?.checked_mul(4)?)?;
        let inner = usize::try_from(read_u32(data, entry)?).ok()?;
        // The inner table directory is itself a single-font header, so it
        // must carry the same known sfnt tag the single-font branch checks
        // at offset 0 — otherwise the bound check above validates a
        // directory `glifo` would refuse to parse.
        let inner_tag: [u8; 4] = data.get(inner..inner.checked_add(4)?)?.try_into().ok()?;
        if !SFNT_TAGS.contains(&inner_tag) {
            return None;
        }
        inner
    } else {
        // A single font file holds exactly one face, so any other index names
        // nothing in it.
        if index != 0 || !SFNT_TAGS.contains(&tag) {
            return None;
        }
        0
    };

    // The directory's own header plus every record it claims must be inside
    // the blob; a truncated one reads back as no records at all rather than as
    // an error, which would lose the `head` table silently.
    let records = read_u16(data, start.checked_add(4)?)?;
    let end = start
        .checked_add(TABLE_DIRECTORY_LEN)?
        .checked_add(usize::from(records).checked_mul(TABLE_RECORD_LEN)?)?;

    (end <= data.len()).then_some(start)
}

/// Whether `font`'s face carries a `COLR` table, and so could hand `glifo` a
/// colour glyph.
///
/// The gate that keeps colour glyphs off the atlas route — see
/// [`atlas_policy`]'s module doc for why a cached COLR glyph voids the whole
/// atlas page it lands on, and why `glifo` 0.3.0 offers no way to undo that
/// after the fact. A face this answers `true` for has every one of its runs
/// routed to outlines, which is where `text::color` recombines a colour glyph's
/// layers into engine shapes.
///
/// `COLR` alone, because `COLR` alone is what `glifo` looks at: it resolves
/// colour glyphs through `skrifa`'s `color_glyphs()`, which reads COLRv0/v1 and
/// nothing else. A bitmap-first face's strikes reach the atlas through
/// [`bitmap_route`] as pre-rasterized pixmaps on the upload queue rather than
/// as recorded commands, so they dirty no page and need no gate. A face with
/// outlines as well as strikes is `glifo`'s, and `glifo` decodes none of its
/// strikes — its `png` feature is off for this crate, because it sizes the
/// decode from the image header unchecked — so such a face draws its outlines
/// (or nothing, for a glyph without one). Only [`bitmap_route`] decodes a PNG
/// strike, behind its own header cap. BGRA and mask strikes are never decoded,
/// and an `SVG ` table is not a path this backend takes at all.
///
/// Answers per face, not per glyph: `glifo` decides colour-glyph caching from
/// the presence of a cacher, so there is no way to offer a run's outlines the
/// atlas while holding its colour glyphs back. Refusing the whole face is
/// conservative in the direction that costs speed rather than pixels — an
/// emoji font's Latin glyphs, if it has any, rasterize per frame.
pub(crate) fn font_has_color_glyphs(font: &FontData) -> bool {
    let data = font.data.data();
    table_directory(data, font.index)
        .and_then(|directory| table_record(data, directory, COLR_TAG))
        .is_some()
}

/// Whether `font` draws from bitmap strikes first: its `sbix` table leaves
/// `DRAW_OUTLINES` clear (Apple Color Emoji, whose `glyf` holds placeholder
/// contours), or it carries `CBDT` or `EBDT` strikes and no `glyf`, `CFF ` or
/// `CFF2` outlines.
///
/// Such a face's runs are drawn by [`bitmap_route`], never by `glifo`, and
/// the size-based outline reasons do not apply to them (see
/// `RunKey::bitmap_first`). A `CBDT` face with outlines as well is not
/// bitmap-first: `glifo` draws it, and caches its outline glyphs by run size.
pub(crate) fn font_is_bitmap_first(font: &FontData) -> bool {
    let data = font.data.data();
    table_directory(data, font.index)
        .and_then(|directory| bitmap_route::strike_table(data, directory))
        .is_some()
}

/// A bitmap-first face's strikes, read once per face; `None` for any other.
fn bitmap_strikes(font: &FontData) -> Option<atlas_policy::StrikePpems> {
    let data = font.data.data();
    let directory = table_directory(data, font.index)?;
    let table = bitmap_route::strike_table(data, directory)?;
    Some(bitmap_route::strike_ppems(data, directory, table))
}

/// Where the record for `tag` starts inside the table directory at
/// `directory`, or `None` when the directory names no such table.
///
/// The first record carrying the tag, which is the one the parser resolves it
/// to whether or not the directory is sorted.
fn table_record(data: &[u8], directory: usize, tag: [u8; 4]) -> Option<usize> {
    let records = read_u16(data, directory.checked_add(4)?)?;

    for index in 0..usize::from(records) {
        let record = directory
            .checked_add(TABLE_DIRECTORY_LEN)?
            .checked_add(index.checked_mul(TABLE_RECORD_LEN)?)?;
        let found: [u8; 4] = data.get(record..record.checked_add(4)?)?.try_into().ok()?;
        if found == tag {
            return Some(record);
        }
    }

    None
}

/// The units-per-em of the `head` table named by the directory at
/// `directory`, or `None` when there is no readable one.
fn head_units_per_em(data: &[u8], directory: usize) -> Option<u16> {
    let record = table_record(data, directory, HEAD_TAG)?;

    let offset = usize::try_from(read_u32(data, record.checked_add(8)?)?).ok()?;
    let length = usize::try_from(read_u32(data, record.checked_add(12)?)?).ok()?;
    let fits = offset != 0
        && length >= HEAD_TABLE_LEN
        && offset
            .checked_add(length)
            .is_some_and(|end| end <= data.len());
    if !fits {
        return None;
    }

    read_u16(data, offset.checked_add(HEAD_UNITS_PER_EM)?)
}

/// The big-endian `u16` at `at`, or `None` when it does not fit.
fn read_u16(data: &[u8], at: usize) -> Option<u16> {
    let bytes: [u8; 2] = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

/// The big-endian `u32` at `at`, or `None` when it does not fit.
fn read_u32(data: &[u8], at: usize) -> Option<u32> {
    let bytes: [u8; 4] = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes))
}

#[cfg(test)]
mod bitmap_first_tests {
    use super::*;
    use peniko::Blob;
    use std::sync::Arc;

    fn face(bytes: &'static [u8]) -> FontData {
        FontData::new(Blob::new(Arc::new(bytes)), 0)
    }

    /// A single-font file holding `tables` (tag, bytes), directory included.
    fn font_of(tables: &[([u8; 4], Vec<u8>)]) -> FontData {
        let mut out = vec![0x00, 0x01, 0x00, 0x00];
        out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
        out.extend_from_slice(&[0; 6]);
        let mut offset = 12 + 16 * tables.len();
        for (tag, bytes) in tables {
            out.extend_from_slice(tag);
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&(offset as u32).to_be_bytes());
            out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            offset += bytes.len();
        }
        for (_, bytes) in tables {
            out.extend_from_slice(bytes);
        }
        FontData::new(Blob::new(Arc::new(out)), 0)
    }

    /// A minimal `sbix` + `glyf` face: one strike of `ppem`, `flags` as given.
    fn sbix_face(flags: u16, ppem: u16) -> FontData {
        let mut head = vec![0; HEAD_TABLE_LEN];
        head[HEAD_UNITS_PER_EM..HEAD_UNITS_PER_EM + 2].copy_from_slice(&800_u16.to_be_bytes());
        let mut sbix = Vec::new();
        sbix.extend_from_slice(&1_u16.to_be_bytes());
        sbix.extend_from_slice(&flags.to_be_bytes());
        sbix.extend_from_slice(&1_u32.to_be_bytes());
        sbix.extend_from_slice(&12_u32.to_be_bytes());
        sbix.extend_from_slice(&ppem.to_be_bytes());
        sbix.extend_from_slice(&72_u16.to_be_bytes());
        sbix.extend_from_slice(&[0; 8]);
        font_of(&[(*b"glyf", vec![0; 12]), (*b"head", head), (*b"sbix", sbix)])
    }

    #[test]
    fn a_cbdt_face_without_outlines_is_bitmap_first() {
        let font = face(include_bytes!(
            "../../../../testing/fonts/NotoColorEmoji-CBDT-Subset.ttf"
        ));
        assert!(font_is_bitmap_first(&font));
        assert!(!font_has_color_glyphs(&font));
        let facts = FontFacts::default().of(&font);
        assert!(facts.bitmap_first);
        assert_eq!(facts.strikes.as_slice(), &[(109, 109)]);
    }

    /// An `sbix` face with `glyf` placeholders and `DRAW_OUTLINES` clear is
    /// bitmap-first; with the flag set it is not.
    #[test]
    fn an_sbix_face_is_bitmap_first_unless_it_draws_outlines() {
        let bitmaps = sbix_face(0x0001, 64);
        assert!(font_is_readable(&bitmaps));
        assert!(font_is_bitmap_first(&bitmaps));
        assert_eq!(
            FontFacts::default().of(&bitmaps).strikes.as_slice(),
            &[(64, 64)]
        );
        assert!(!font_is_bitmap_first(&sbix_face(0x0003, 64)));
    }

    #[test]
    fn outline_and_colr_faces_are_not_bitmap_first() {
        let outline = face(include_bytes!(
            "../../../../testing/fonts/NotoSans-Subset.ttf"
        ));
        let colr = face(include_bytes!(
            "../../../../testing/fonts/NotoEmoji-COLRv1-Subset.ttf"
        ));
        assert!(!font_is_bitmap_first(&outline));
        assert!(!font_is_bitmap_first(&colr));
        assert!(font_has_color_glyphs(&colr));
        assert_eq!(
            FontFacts::default().of(&outline).strikes,
            atlas_policy::StrikePpems::NONE
        );
    }

    #[test]
    fn an_unparseable_blob_is_not_bitmap_first() {
        assert!(!font_is_bitmap_first(&face(b"not a font")));
    }

    /// The installed Apple Color Emoji: `glyf` beside an `sbix` that does not
    /// ask for outlines, nine strikes up to 160 ppem.
    #[cfg(target_os = "macos")]
    #[test]
    fn apple_color_emoji_is_bitmap_first() {
        let Ok(bytes) = std::fs::read("/System/Library/Fonts/Apple Color Emoji.ttc") else {
            eprintln!("Apple Color Emoji is not installed here; skipping");
            return;
        };
        let font = FontData::new(Blob::new(Arc::new(bytes)), 0);
        assert!(font_is_readable(&font));
        assert!(font_is_bitmap_first(&font));
        let strikes = FontFacts::default().of(&font).strikes;
        assert!(
            strikes.as_slice().iter().any(|&(ppem, _)| ppem == 160),
            "{strikes:?}"
        );
    }
}
