# Lab 15 — Text inside the engine (`frust-engine::text`)

**Concept:** [Lab 6](06-text-pipeline.md) ends where `frust-text` hands the display list a
positioned `GlyphRun`. This lab starts there. Inside the engine a glyph run is the one primitive
the compiler does not rasterize itself: each run is handed to `glifo` (outline fetch, scale, hint,
cache), which calls back into the compiler's own strip generator. Before that happens, a policy
decides — once per run, per frame — whether its glyphs are *sampled from the glyph atlas* or
*rasterized as outlines*. Almost everything interesting in this chapter is that decision.

## Where it lives

| Thing | File |
|---|---|
| `lower_glyph_run` — one `GlyphRun` → one `glifo::GlyphRunBuilder`; returns `GlyphRunOutcome`; `ResidentPlan` | `crates/frust-engine/src/text/mod.rs` |
| `glyph_atlas_policy`; `font_is_readable` (font gate); `font_has_color_glyphs` (COLR check); `font_is_bitmap_first` | `crates/frust-engine/src/text/mod.rs` |
| `EngineTextBackend` / `EngineGlyphSink` — glifo's backend/sink pair; `GlyphRunOutcome` | `crates/frust-engine/src/text/backend.rs` |
| `AtlasPolicy::classify_run` / `admit_run` / `would_overspend`; `RunRoute`, `OutlineReason` | `crates/frust-engine/src/text/atlas_policy.rs` |
| `device_font_size` / `absorbed_scale` / `quantize_font_size` | `crates/frust-engine/src/text/atlas_policy.rs` |
| `glyph_texel_budget`, `glyph_texels_at`, `GLYPH_ATLAS_SHARE`, `SETTLE_FRAMES`, `MAX_CACHED_FONT_SIZE`, `MAX_BITMAP_RUN_SIZE` | `crates/frust-engine/src/text/atlas_policy.rs` |
| `ColorGlyph` — COLR clip/fill stream → one shape + brush per layer | `crates/frust-engine/src/text/color.rs` |
| `bitmap_route` (colour-emoji strikes) and `hvgl` / `hvgl_atlas` (`hvgl`-only faces, Apple) | `crates/frust-engine/src/text/` |
| `SceneCompiler::for_caps` (hinting), `classify_runs`, `take_run_route`, `compile_glyph_run` | `crates/frust-engine/src/compile/mod.rs` |
| `CompileSpans` (`glyphs` is a subset of `walk`) | `crates/frust-engine/src/compile/mod.rs` |
| `ENCODE_TRACE_COLUMNS` — the `frust-perf enc` line's fields | `crates/frust-engine/src/renderer.rs` |
| `atlas_disabled` — reads `FRUST_ENGINE_NO_ATLAS` once per process | `crates/frust-engine/src/config.rs` |
| The glifo pin: `glifo = { version = "=0.3.0", … }` | `Cargo.toml` (workspace) |

## The four ideas

1. **One run, one glifo builder, one brush.** `compile_glyph_run` returns early for an empty run or
   one under a coverage mask that blocks everything, checks the run's font is readable, encodes
   the run's brush **once**, then picks a lowering. Most runs go to `lower_glyph_run`: one
   `glifo::GlyphRunBuilder` (exact-pinned `=0.3.0`) with the run's own variation coordinates, the
   faux-bold embolden its handle asks for, an explicit `.hint(..)`, and a skew glyph transform for
   the opt-in synthetic oblique, fed the run's `{id, x, y}` glyphs. glifo drives `EngineTextBackend`
   (the retained `GlyphPrepCache` plus an `AtlasCacher`) and issues per-glyph commands to
   `EngineGlyphSink`, which rasterizes through the compiler's own `StripGenerator` and records one
   `EngineDraw` per glyph — all painted with that one encoded `Paint`. Two kinds of face skip
   glifo: a bitmap-first face (colour emoji strikes) is drawn by `bitmap_route`, and an
   `hvgl`-only face (Apple's PingFang) by `hvgl`/`hvgl_atlas`. The route was decided *before* this
   walk: `SceneCompiler::compile` runs `classify_runs` (the `classify` lap), closes the atlas frame
   with `AtlasPolicy::build` (the `admit` lap), then walks (chapter 11 covers those phases);
   `take_run_route` hands each run its route, re-tested by `admit_run`.

2. **Routing: `RunRoute::Atlas` or `RunRoute::Outline(reason)`.** A settled run goes to the atlas:
   glifo resolves or allocates a slot, and a glyph hit is drawn from it. A run whose every glyph is
   already resident draws as *glyph quads* (one rect instance per glyph, one paint record per run
   and atlas layer, `PaintType::Glyph`), and once drawn that way is remembered in the resident-run
   cache and drawn on later frames without reaching glifo; any other atlas run gets one image paint
   naming the slot per glyph (`set_paint_image` + `fill_rect` at the sink).
   `FRUST_ENGINE_NO_GLYPH_QUADS` and `FRUST_ENGINE_NO_GLYPH_RUN_CACHE` turn the two shortcuts off.
   Everything else is one outline per glyph. `classify_run` answers in this order, each an
   `OutlineReason`:
   - `Disabled` — `FRUST_ENGINE_NO_ATLAS` (or a disabled image residency; `glyph_atlas_policy`).
   - `NotCollecting` — the compiler is outside the `classify` lap's `Phase::Collect` window;
     unreachable for a correctly phased compile, since `classify_run` is only ever called from
     within it.
   - `ColorFont` — the face has a `COLR` table (idea 3).
   - `SyntheticOblique` — the run is faux-obliqued; glifo caches no skewed run.
   - `VariationAxes` — the face's variation instance has more axes than a cache key holds inline.
   - `TransformUncacheable` — `device_font_size` returned `None`: not a positive uniform scale
     without skew. Refused outright, not as an optimisation: glifo probes its cache with the
     *unabsorbed* size before discovering it will not cache, so a rotated run could hit a bitmap
     rasterized unrotated and draw it.
   - `UnusableSize` — `quantize_font_size` refused it (NaN, infinite, ≤ 0).
   - `SizeTooLarge` — device size past `MAX_CACHED_FONT_SIZE` (128 px; a bitmap-first run's
     ceiling is `MAX_BITMAP_RUN_SIZE`, 1024 px).
   - `SizeAnimating` — `observe_size` saw this font at a new device size within `SETTLE_FRAMES`
     (8). A bitmap-first run is exempt: its strike is cached at the strike's size whatever size
     the run is drawn at.
   - `ResidencyFull` — `would_overspend`: `resident_texels` + this run's demand (distinct glyph ids
     ×
     `glyph_texels_at(size)`) exceeds `glyph_texel_budget` = array texels / `GLYPH_ATLAS_SHARE`
     (a half). Each glyph is priced at its full em square — a deliberate over-estimate, so glyphs
     never quietly eat the images' half of the shared allocator. The budget refuses insertions,
     not service: a run whose every glyph is already resident is served from the atlas whatever
     the running total says.

   An `hvgl`-only face the frust-side insert cannot take is routed to outlines with `Hvgl`, decided
   by the caller before classification. The size watched is always the **device** size: `font_size`
   × the transform's absorbed uniform scale, which is what glifo keys on — never the raw
   display-list `font_size`. `admit_run` re-asks the budget as each route is consumed (glifo
   inserts nothing until a run is drawn) and can only narrow `Atlas` to `Outline`.
   (`glyph_entry_ceiling` only *reports* the budget.)

3. **Safety and colour.** `font_is_readable` checks the table directory and `head.unitsPerEm`
   itself, because glifo `unwrap`s both — a non-font blob would panic the frame path (E17 in
   `docs/CODE_STANDARDS.md`). A refused run draws nothing and counts into
   `CompiledFrame::skipped_glyphs`. A COLR face is refused the atlas *before insertion*: glifo would
   record its layers into the page recorder every glyph on that page shares, this tier's replay
   cannot lower them, and glifo 0.3.0 cannot withdraw the entries afterwards. On the outline path
   `ColorGlyph` recombines glifo's clip/fill stream into one shape + brush per layer and drops the
   **whole** glyph (`refuse`) when a layer has no exact engine spelling — missing, never
   half-painted. Hinting is split: `SceneCompiler::for_caps` sets `hint_text =
   !is_mobile_tier(caps)`
   (`new` defaults to `false`), and glifo hints only under a positive uniform scale on top of that.

4. **What it costs.** Atlas hits save rasterization, not the walk: a measured finding recorded
   outside the repo found glyph lowering at 87–92% of the compile walk on text-heavy scenes even
   with every glyph an atlas hit (measured before the glyph-quad and resident-run shortcuts, which
   exist to cut that walk cost). The counter is `CompileSpans::glyphs`, lapped around each
   `Command::GlyphRun` arm — a **subset** of `walk`, left out of `CompileSpans::total`. It reads
   non-zero only in a `perf-trace` build, where `EncodeTrace` logs (at `info`) one `frust-perf enc`
   line per 60 frames in `ENCODE_TRACE_COLUMNS` order: compare `glyphs_us` with `walk_us`, and read
   `glyph_draws=` / `atlas_glyphs=` for how many glyphs drew and how many sampled the atlas.

## Experiments

GPU-free except 15.5. Use a per-worktree `CARGO_TARGET_DIR`. Run the crate's tests per file,
never bare — see the README's note on `proptest_strips`.

### 15.1 — The outline path, end to end

```bash
cargo test -p frust-engine --test text_basic
```

Its `compiler()` helper turns the atlas **off** (`ImageResidency::disabled`), so every case pins the
outline route: `every_inked_glyph_of_a_run_becomes_one_draw`,
`a_gradient_brushed_run_encodes_one_entry_and_one_ramp_for_the_whole_run` (encode-once), and
`a_font_blob_that_is_not_a_face_skips_its_run_instead_of_panicking` (the font gate). The
atlas-vs-outline pair is in `crates/frust-engine/tests/atlas_churn.rs`:
`a_settled_run_draws_every_glyph_out_of_the_atlas` (5 atlas draws, 4 entries — the two `l`s share a
key) versus `an_animating_size_never_reaches_the_atlas_through_the_compiler`.

### 15.2 — The routing and budget rules

```bash
cargo test -p frust-engine --lib text::atlas_policy
cargo test -p frust-engine --test atlas_churn          # two GPU cases are ignored
```

The lib's own `text::atlas_policy` tests cover the resident-run buckets, the synthesis and axis
keys, the settle window and the bitmap-strike route. The compiler-level routing and the budget rules
are tested in atlas_churn, which compiles `atlas_policy.rs` (`pub(crate)` and pure) into itself via
a `#[path]` attribute. Read `the_atlas_route_closes_once_glyph_residency_reaches_its_ceiling`,
`mixed_sizes_spend_one_shared_texel_budget_in_either_order`,
`one_admitted_run_cannot_overshoot_the_budget_by_its_whole_self` (why `admit_run` exists) and
`a_scale_that_moves_reads_as_an_animation_though_the_font_size_never_does`.

### 15.3 — COLR and hinting

```bash
cargo test -p frust-engine --test text_color_hint
```

Also outline-only (`outline_only`):
`a_colour_glyph_paints_one_draw_per_layer_and_counts_as_one_glyph`
and `a_colour_glyph_costs_the_compiler_no_clip_at_all` pin the layer recombination;
`a_mobile_tier_compiler_draws_unhinted_output_byte_identical_to_hint_text_false` and
`a_desktop_tier_compiler_draws_hinted_output_byte_identical_to_hint_text_true` pin the hinting
rule. The COLR *atlas refusal* is atlas_churn's
`a_colour_face_never_reaches_the_atlas_and_its_glyphs_still_draw`.

### 15.4 — Watch a run change route (write your own; do not commit it)

In a scratch file under `crates/frust-engine/tests/`, copy `LATIN_FONT`, `HELLO = [5, 6, 7, 7, 8]`
and a 24 px `GlyphRun` from atlas_churn. Build **one** `FontHandle` (size history is keyed on the
blob id; a fresh handle reads as a first appearance) and compile the same scene each frame on a
`SceneCompiler::new(512, 256)`, calling `acknowledge_glyph_clears()`/`acknowledge_glyph_replay()`
after each; print `glyph_draws`, `atlas_glyph_draws`, `glyph_atlas_entries()`. A: identity root;
B: root `Affine::scale` 1.0→1.3, then held; C: `Affine::skew(0.3, 0.0)`. `--nocapture` output
recorded when this lab was written (the route column is what atlas_churn's
assertions pin; the entry counts depend on the glyph cache's current keying, so check them
against your own run):

```text
-- A: same run, fixed root
fixed f0               glyph_draws=5 atlas_glyph_draws=5 entries=4 -> Atlas
fixed f1               glyph_draws=5 atlas_glyph_draws=5 entries=4 -> Atlas
fixed f2               glyph_draws=5 atlas_glyph_draws=5 entries=4 -> Atlas
-- B: same run, root scale changes every frame, then holds
scale 1.0 f0           glyph_draws=5 atlas_glyph_draws=5 entries=4 -> Atlas
scale 1.1 f1           glyph_draws=5 atlas_glyph_draws=0 entries=4 -> Outline
scale 1.2 f2           glyph_draws=5 atlas_glyph_draws=0 entries=4 -> Outline
scale 1.3 f3           glyph_draws=5 atlas_glyph_draws=0 entries=4 -> Outline
hold 1.3 f4            glyph_draws=5 atlas_glyph_draws=0 entries=4 -> Outline
hold 1.3 f5            glyph_draws=5 atlas_glyph_draws=0 entries=4 -> Outline
hold 1.3 f6            glyph_draws=5 atlas_glyph_draws=0 entries=4 -> Outline
hold 1.3 f7            glyph_draws=5 atlas_glyph_draws=0 entries=4 -> Outline
hold 1.3 f8            glyph_draws=5 atlas_glyph_draws=0 entries=4 -> Outline
hold 1.3 f9            glyph_draws=5 atlas_glyph_draws=0 entries=4 -> Outline
hold 1.3 f10           glyph_draws=5 atlas_glyph_draws=0 entries=4 -> Outline
hold 1.3 f11           glyph_draws=5 atlas_glyph_draws=0 entries=4 -> Outline
hold 1.3 f12           glyph_draws=5 atlas_glyph_draws=5 entries=9 -> Atlas
hold 1.3 f13           glyph_draws=5 atlas_glyph_draws=5 entries=9 -> Atlas
-- C: skewed root
skew 0.3 f0            glyph_draws=5 atlas_glyph_draws=0 entries=0 -> Outline
```

`font_size` never changed — only the root scale did — yet the run read as animating. The last change
was frame 3, so outlines hold through frame 11 (3 + `SETTLE_FRAMES`) and frame 12 caches. 9 entries,
not 8: at 1.3× the two `l`s land in different subpixel buckets. The skewed run never touches the
cache (`TransformUncacheable`).

### 15.5 — OPTIONAL (needs a GPU): real glyph pixels in the atlas

```bash
cargo test -p frust-engine --test atlas_render -- --ignored
```

Replays atlas pages on a real device and reads the layer back: an outline covers only its slot.

## What to notice before moving on

- Lab 6 §6.3 summarises the same routing from the frust-text side: COLR glyphs do **not** ride the
  atlas — they are refused it per face (`OutlineReason::ColorFont`) and drawn through `ColorGlyph`.
- Every refusal is a *route*, never a failure: outlines are correct pixels, only slower — which is
  why `FRUST_ENGINE_NO_ATLAS` is a safe bisection switch for a text-rendering defect.
