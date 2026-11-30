# Limitations: Engine glyphs and text shaping

Glyph and bitmap atlases, hinting, faux styles, hvgl faces, ellipsis and the font cache.

### `engine-glifo-atlas-experimental` — the engine's glyph atlas is built on a cache upstream labels experimental, wrapped in frust-owned policy

**Observed** (evidence: glifo 0.3.0 `glyph.rs`'s atlas-cache doc — "highly
experimental and not recommended for external use" — and
`crates/frust-engine/src/text/atlas_policy.rs`): the engine caches settled
glyph runs in a GPU atlas driven by glifo's cacher, which keys font size by
exact `f32` bits and leaves eviction and layout policy to the integrator.
frust's own routing policy decides which runs are offered, keyed on the
quantized (1/4 px) device-space size. A run goes to outline strips when its
device size changed inside an 8-frame window (a size that once held still is
remembered for 600 frames, at most 16 per font, so a sweep of ever-new sizes
keeps animating on outlines), when it is above the size ceiling, when its face
carries COLR, when its transform is not a positive uniform scale, or when it
would push the resident population past the glyph texel budget. Admission is
sticky: a run whose every glyph is already resident keeps being served, and
LRU eviction drains any excess, so a population over its share does not thrash
(iPhone 13 mini, S6 at 3x: 0 of 527 glyphs resident without it, 527 of 527 with
sticky admission on the `mobile_large` tier).

The budget is an over-estimate kept from admit and evict deltas, not a texel
guarantee: glifo exposes no release-build way to price the resident population,
a glyph wider than its em is under-charged, and a run is charged its distinct
glyph ids at admission, so subpixel-bucket variants can overshoot. A glyph the
atlas cannot place is reported as `unrasterizable` or `no_room`.

The `mobile_large` memory tier (taken on iOS from 3 GiB of `hw.memsize`,
elsewhere from 4 GiB) raises the glyph atlas from 16 to 64 MiB and retained
pages from 32 to 64 MiB; on an iPhone 13 mini it cost about 22 MiB of
`phys_footprint` on S6 (p50 229.9 MiB plain, 252.0 MiB `mobile_large`), the rest
of the 80 MiB being a lazy ceiling. A Critical memory event (the iOS memory
warning; on Android RUNNING_CRITICAL in the foreground, COMPLETE or
`onLowMemory`) drops retained pages to 32 MiB and clamps atlas growth to the
plain tier's bytes, one-way until the renderer is rebuilt. The atlas cannot give
a layer back (`vello_common` 0.2.0's packer only appends), so a trim only stops
growth and resident glyphs keep serving. Android 14+ itself sends only UI_HIDDEN
and BACKGROUND, so there the trim runs only on `onLowMemory`; macOS reports the
event without trimming. On-device delivery of the trim has not been exercised.

The resident glyph-run cache (`ResidentRuns`) restates glifo 0.3.0's private
placement arithmetic and mirrors its eviction schedule, which is part of why
glifo is exact-pinned; a mispredicted eviction costs one frame of probes, never a
pixel. `FRUST_ENGINE_NO_ATLAS` routes every glyph to the outline path, a correct,
slower fallback.

**Accepted because**: the outline fallback is always live (animating sizes,
oversized glyphs, refused allocations and the kill switch all take it), so an
atlas defect degrades to the slower correct path rather than wrong pixels, and
the policy layer pins every behaviour upstream leaves open.

**Trigger for removal**: glifo stabilising its atlas surface, or the engine
absorbing the atlas core itself.

### `engine-hvgl-atlas-pin-bound` — hvgl glyphs reach the atlas through code that restates private glifo 0.3.0 internals

**Observed** (evidence: `crates/frust-engine/src/text/hvgl_atlas.rs`; iPhone 13 mini and M4 Metal
device runs): glifo cannot read the outlines of an `hvgl`-only face
(Apple's PingFang), so the engine inserts those glyphs into the glyph atlas itself. `hvgl_atlas.rs`
restates, over glifo's public API, the private steps glifo runs for an outline it caches: the raster
extent (`raster_metrics`, glifo 0.3.0 `renderer.rs:591`), recording the black outline fill into the slot
(`record_outline`, `renderer.rs:342`) and drawing the slot as a tinted coverage mask (`draw_from_atlas`,
`renderer.rs:521` and `:311`). The restatements are correct for the exact-pinned `=0.3.0` only: a glifo
bump that moves one would put these glyphs on other pixels than glifo's own without failing to compile.
The tripwire is `crates/frust-engine/tests/hvgl_atlas_parity.rs` (PingFang atlas against outlines at
whole-pixel and subpixel origins, and a CFF Hiragino control glifo inserts itself); it needs macOS Metal and
is `#[ignore]`d, so CI on ubuntu does not run it: re-run it by hand with
`cargo test -p frust-engine --test hvgl_atlas_parity -- --ignored --test-threads=1` on every glifo bump.
`crates/frust-testing/tests/dup_identities.rs` (`hvgl_restatement_is_attested_for_the_locked_glifo`) fails on
ubuntu CI when Cargo.lock's glifo differs from `HVGL_PARITY_VERIFIED_GLIFO`, forcing the re-diff to be
acknowledged; it is an attestation, not proof the Metal run happened.
`SceneCompiler::set_hvgl_atlas(false)` routes the glyphs back to outlines
(`OutlineReason::Hvgl`). Measured: PingFang 61 atlas draws and 0 outline fallbacks per window on an iPhone
13 mini (S6, 3x), glyphs_us 5,377 -> 183, CPU work per frame 6,146 -> 1,437 us, presented cadence
unchanged; a 300-glyph PingFang paragraph compiles in 9.7 us instead of
613 on an M4.

**Applies to**: Apple targets drawing `hvgl`-only faces; any glifo version change.

**Accepted because**: the alternative is the outline route, which re-fills every glyph every frame; the restated code is small, each function names its
source line, and the parity test pins it.

**Trigger for removal**: glifo exposing an outline-provider seam for its atlas cache (so the insert can
use glifo's own), or an automated macOS run of the parity test on every glifo bump (the CI check above
acknowledges a bump; it does not run the test).

### `engine-bitmap-glyphs-gap` — some bitmap-strike emoji records and run shapes do not render on the engine tier

**Observed** (evidence: `crates/frust-engine/tests/text_bitmap_strike.rs`,
`crates/frust-engine/tests/apple_raster.rs`, and the Mac (sbix), Android (CBDT) and iPhone gates; the
iOS route is covered by iOS-simulator tests; the iPhone device gate passed):
bitmap-first faces (`sbix` with `DRAW_OUTLINES` clear, or `CBDT`/`EBDT` with no outlines) bypass
glifo for `text::bitmap_route`. CoreText draws every `sbix` glyph on iOS; elsewhere the engine
decodes png, dupe and flip records. Every PNG strike decode is the engine's own and refuses a strike
over 512 px before decoding (glifo's `png` feature is off). What remains missing, counted in
`skipped_glyphs` rather than drawn wrong:

- `emjc` and other non-PNG `sbix` records off iOS; non-PNG `EBDT` strikes; BGRA and Mask strikes.
- A bitmap run under a non-uniform scale or skew draws only already-resident strikes.
- A bitmap run past 1024 px.
- A face with outlines and strikes (`sbix` with `DRAW_OUTLINES` set, `CBDT`/`EBDT` with `glyf`/`CFF`,
  COLR with strikes) draws its outlines, not its strikes.

COLRv1 colour glyphs remain drawn by `crates/frust-engine/src/text/color.rs`. Within COLR, a glyph
whose paint graph needs a shape the engine cannot express exactly — a layer inside an isolated blend
bracket, or two nested outline clips at once — is dropped whole and counted, never half-painted.

**Accepted because**: a wrong-pixels approximation of an inexpressible shape would violate the
backend's never-wrong-pixels invariant, and the target platforms' emoji fonts ship PNG strikes,
CoreText-decodable records on iOS, or COLR.

**Trigger for removal**: an engine decoder for `emjc`/BGRA/Mask records, or a measured need for a
bitmap-strike font on a skewed or oversized run.

### `engine-text-hinting-policy` — hinting is desktop-only and vertical-only; the reference oracle never hints

**Observed** (evidence: `crates/frust-engine/src/compile/mod.rs`'s
`hint_text` from `for_caps`, `crates/frust-engine/src/text/mod.rs`'s
`lower_glyph_run`, glifo 0.3.0 `GlyphRunBuilder::hint`): the engine asks
glifo to hint only when the device class is desktop
(`hint_text = !is_mobile_tier(caps)`); glifo then applies vertical-only
autohinting, and only when the run's full transform is a positive uniform
scale without vertical skew — any other transform falls back to unhinted.
Mobile stays unhinted (≥2x DPR gains nothing and hinting doubles cache
keys), and there is no LCD subpixel rendering on any tier. The `vello_cpu`
golden oracle never hints, so on a desktop-class adapter the engine's text
pixels legitimately differ from the oracle's by a fraction-of-a-pixel grid
snap per glyph edge; the text goldens carry per-case escalation rows
measuring exactly that divergence rather than loosening the corpus budget.

**Accepted because**: hinted small text is measurably crisper on low-DPR
desktop displays, the divergence is deterministic and byte-stable
frame-to-frame, and the unhinted lowering stays fully exercised (mobile,
every oracle, and the dedicated hinted-vs-unhinted stability tests).

**Trigger for removal**: an `EngineRenderer` hint override letting parity
gates compare unhinted-vs-unhinted, or a
DPR-aware policy replacing the binary device-class switch.

### `engine-atlas-pressure-fit-model-blind-to-glyphs` — the pressure-eviction fit model cannot see glyph pages, so a committed plan can still be refused

**Observed**: `ImageResidency::allocate_under_pressure`'s fit model (`plan_pressure_eviction`/
`layer_admits`, `crates/frust-engine/src/cache/images.rs`) walks only the image entries it tracks —
the glyph pages sharing the same allocator are invisible to it — so a plan the model approves can
still be refused by the real packer, costing that plan's bounded evictions with no allocation
(`skipped>0 evicted>0` in the `frust-perf img` line). The search is also bounded per atlas layer, so
a request that recurs across several layers pays that per-refusal search bound once per layer.

**Accepted because**: the model is deliberately optimistic rather than exact — it never refuses a
request eviction could have satisfied — and the cost of a wrong plan is bounded by the same
candidate/area ceiling that bounds every plan, not unbounded churn.

**Trigger for removal**: device data showing this cost is sustained rather than occasional, at which
point a fit test that also accounts for glyph pages, or an incrementally-maintained LRU, would be
warranted.

### `engine-atlas-pending-clear-reallocation-race` — a rectangle with a pending clear can be re-allocated to the glyph atlas before that clear is serviced

**Observed**: `ImageResidency::release` (`crates/frust-engine/src/cache/images.rs`) frees an entry's
rectangle back into the shared `ImageCache` immediately, but only *records* the rectangle in
`evictions`, which survives until a consumer acknowledges the plan (`acknowledge_plan`). Nothing
stops the glyph atlas policy — which allocates through that same shared allocator during compilation
— from being handed that still-not-cleared rectangle on a later frame, ahead of the pending clear
ever reaching a live atlas. Pre-existing (the allocator has always been shared), and now reachable
more often since eviction runs routinely under atlas pressure rather than only on the rare
age-based reap.

**Accepted because**: no observed corruption to date — the window needs a frame between the eviction
and the clear being serviced to land a glyph allocation on the exact freed rectangle — and closing it
needs an allocator-level hold list this crate does not have today.

**Trigger for removal**: an allocator-level hold list that withholds a freed rectangle from
reallocation until its pending clear is acknowledged.

### `text-ellipsis-cursive-truncation` — a native ellipsis cut in a cursive script keeps the joining form

**Observed**: `TextOverflow::Ellipsis` cuts the last visible line at a grapheme boundary that is also a
cluster boundary and does not reshape (`frust-text`'s `layout/truncate.rs`), so the last kept glyph keeps
its contextual (joining) form and its kerning against the dropped neighbour. In a cursive script (Arabic)
a cut inside a word shows a medial form before the ellipsis.

**Applies to**: capped text (`.max_lines` with an ellipsis) whose cut falls inside a cursive-script word.

**Why accepted**: `layout/` never reshapes (a width change re-runs line layout on the cached shaping
result), and the cut is part of that pass.

**Trigger for removal**: reshaping the kept prefix of the cut word.

**Evidence**: the module doc of `crates/frust-text/src/layout/truncate.rs`.

### `text-faux-oblique-off` — synthetic italic is off by default; opting in draws outlines every frame

**Observed**: an italic request on a face with no italic or slant axis draws upright.
`SceneCompiler::set_synthetic_oblique(true)` opts in, and skewed runs then never enter the glyph atlas or the
resident-run cache: they draw as outlines every frame. Measured on scene S6 with an all-italic corpus
(Apple M4), submit time rose from 0.38 ms to 1.88 ms per frame. `EngineRenderer::set_synthetic_oblique`
forwards the same switch on the renderer.

**Applies to**: any target drawing italic text from a face without a real italic or slant axis.

**Workaround**: use a face with a real italic or a slant axis, which stays on the atlas route;
`CompiledFrame::synthetic_oblique_runs` counts the skewed runs when the switch is on.

**Evidence**: Apple M4 S6 all-italic measurement; Pixel 5 faux-oblique probe rows leaned with the switch
on; `crates/frust-engine/src/compile/mod.rs`.

### `text-hvgl-synthesis-not-applied` — faux bold and faux oblique are not drawn on the hvgl (CoreText) route

**Observed**: embolden and skew synthesis are not applied on the `hvgl` route (Apple targets, faces such as
PingFang whose outlines live only in an `hvgl` table). Weight on a variable hvgl face is carried by the handle's
variation coordinates, so it does change. Only a non-variable hvgl face requested heavier than it is draws at
its real weight.

**Applies to**: Apple targets, `hvgl`-only faces without a weight axis.

**Workaround**: use a face with a weight axis (the variable PingFang faces) or a real bold face; on the
`glifo` route the synthesis is applied.

**Evidence**: `crates/frust-engine/src/text/hvgl/mod.rs` (`glyph_transform`, :243-252, is size / `unitsPerEm` only;
the outline key in `HvglOutlines::outline`, :428-460, carries face, glyph id and variation instance, no synthesis);
on the atlas route `classify_hvgl_run` (`crates/frust-engine/src/compile/mod.rs`) keys with embolden 0 and no skew.

### `text-hvgl-identity-checks-are-samples` — the hvgl face checks prove less than they look like

**Observed**: a face opened by PostScript name is checked against the handle's bytes by glyph count, `unitsPerEm`,
`fvar` axis tags and a sample of 16 `cmap` ranges (format 12, else 4). A copy that differs from the installed
face only outside the sampled ranges passes; `GSUB`/`GPOS` and `cmap` format 14 differences are not compared.
The variation read-back proves CoreText recorded the requested instance on the copy, not that its outline code
applied it, and an axis CoreText does not report (and that is not at its default) is drawn unverified: counted in
`SceneCompiler::hvgl_variation_unverified`, warned once per open face, not refused. A copy that silently ignores an
axis without reporting it therefore draws the wrong instance, counted. Only a reported value that contradicts the
request is refused. The read-back is exercised on macOS 27 and iOS 27 only: on an iPhone 13 mini (iOS 27.2, tier
`mobile_large`, 358764edc) PingFang SC drew at three weights, ink 300/400/600 = 24,812 / 34,416 / 48,085, with no
refused, unverified or unavailable warning, so iOS 27's CoreText reports the `wght` axis as applied.

**Applies to**: Apple targets, `hvgl`-only faces (PingFang).

**Workaround**: none needed for the installed system faces; an app that registers its own copy under a system
face's PostScript name should keep glyph ids and `cmap` identical to the installed face.

**Why accepted**: a full `cmap` walk per open is the cost the sample avoids (0.83 us per open in release); the
sample plus the glyph-count, `unitsPerEm` and axis checks catch the realistic substitution, and the known-answer
test (`PingFangSC` Light and Semibold drawn at their coordinates) pins that the instance reaches the outline.

**Evidence**: `crates/frust-engine/src/text/hvgl/face.rs` (`cmap_disagreement`, `CMAP_SAMPLES`);
`crates/frust-engine/src/text/hvgl/outline.rs` (`read_back`, `classify_axis`); `crates/frust-engine/tests/hvgl_provider.rs`;
265aaa068.

### `text-hinted-faux-bold-unhintable-face` — a faux-bold request on a face skrifa cannot hint is almost invisible on the hinted tier

**Observed**: on the hinted (desktop) tier a face whose hinting program `skrifa` rejects is drawn by `glifo` at
`unitsPerEm`, while the faux-bold stroke is computed in device pixels, so the stroke comes out about 1/64 of the
intended width. Every bundled face hints at every engine size; the unhintable set is two macOS system faces.

**Applies to**: `/System/Library/Fonts/Supplemental/Brush Script.ttf` and `/System/Library/Fonts/Courier.ttc`
member 2, when drawn hinted with a synthetic bold; the probe's `#[ignore]` macOS test pins the set.

**Workaround**: use a real bold face or a variable weight axis.

**Evidence**: `crates/frust-engine/tests/hint_instance_probe.rs`; the `embolden_basis` rustdoc in
`crates/frust-engine/src/text/atlas_policy.rs`.

### `text-font-cache-flush-edges` — the font cache is flushed only at the Hidden edge and on exit

**Observed**: the persisted font-oracle cache is written once per lifecycle `Hidden` edge (iOS `didEnterBackground`,
Android `onStop`, desktop every window minimized or occluded, or suspended) and once at desktop exit. Six edges are not
covered. A crashed writer's temp file from another process lingers up to 24 hours, because the sweep does no PID
liveness check (this process's own are swept after 10 minutes). A desktop window that is merely behind another is
neither minimized nor occluded, so winit reports no hide and nothing flushes until it is. On Wayland the compositor
reports no occlusion and no minimized state, so the desktop hide flush fires only on suspend (the exit flush still
covers quit). iOS flushes inside UIKit's background grace, and the shell's own background flush still runs without a `BackgroundTask` assertion (the shell installs no backend): a first write measured 14.3 ms on
an iPhone 13 mini (iOS 27.2), then 0.1 ms. The web tier has no persistent font cache, so nothing persists across page
loads. Two live copies of one cache file exist only after a stamp or font-directory change mid-process; between them
the last writer wins, so a copy whose write was replaced still reports clean and its answers miss the disk until it
records a new one.

**Applies to**: the temp-file linger and the two-copy case, every platform that persists the cache; the hide edge,
desktop; the grace window, iOS; the web cache, web.

**Workaround**: none needed. A flush that fails leaves the latch unarmed, so the next hide retries, and the drop write
remains; `TextContext::font_cache_stats()` reports `write_failures` and `dirty` for an app that wants to watch.

**Why accepted**: the cache is a warm start only (a load expires answers whose font directories or face files changed,
so no wrong answer is served), and merging two copies' entry sets is not worth the code for a mid-process font install;
a liveness check would add a dependency to reclaim only crashed-writer temp files; flushing on every focus
loss or pause that stays visible costs a write per app switch for no durability gain; the iOS write fits the grace
window with a wide margin; the browser offers no file to persist to.

**Evidence**: `crates/frust-text/src/oracle/cache.rs` (`STALE_TEMP_AFTER`, `FOREIGN_STALE_TEMP_AFTER`);
`crates/frust-shell-desktop/src/app_handler.rs` (`font_cache_transition`, `font_cache_exit`);
`crates/frust-shell-ios/src/ffi_glue.rs` (`frust_did_enter_background`); `crates/frust-shell-web/src/app_handler.rs`
(`has_persistent_font_cache`). Device observations: on iOS one flush per background, none on foreground or for a
top-right Control Center pull (a Notification Center pull does report a background, by iOS design); on a Pixel 5 one
flush per `onStop`, 12.1 ms then 0.1 ms, none for the share sheet, and the cache survives `am force-stop`; on macOS
(M4) minimize 1 flush at 11.2 ms, occlusion 1, Quit 1 exit flush, focus loss 0; in Chrome a tab hide logs no flush.
