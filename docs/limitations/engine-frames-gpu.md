# Limitations: Engine frames and GPU backends

Frame refusal, scheduling, layers, wgpu backend quirks, external passes, window insets and adaptive layout.

### `engine-invalid-geometry-refusal` — the engine refuses a frame with non-finite geometry rather than drawing it

**Observed** (evidence: `crates/frust-engine/tests/proptest_strips.rs`'s
documented reproducer sites and the measured numbers recorded there):
`frust-engine`'s `SceneCompiler::compile` validates every lowered
command's geometry up front (rect extents, corner radii, path points, stroke
width, dash on/off/phase must be finite — and an effective dash cycle must
also be *normalizable*: its derived period `on + off` finite and positive with
the phase reducible into it, since two individually finite lengths can
overflow the period to `+inf` and spin kurbo's dash iterator forever) and
refuses the frame with `EngineError::InvalidGeometry { command, kind }` otherwise (`command` is the offending command's index in the
scene, `kind` its variant name; a filter layer refused while it is recorded reports `None` and `"PushLayer"`; a non-finite transform is
`InvalidTransform` with the same fields), which `frust_engine::validate_scene` and `frust::testing::Tester` raise on the CPU — required for totality: a `NaN`
corner radius on an unbounded rect made `compile` never return, and a `NaN`
stroke width cost ~420 ms/4.8 MB producing zero strips. There is no other
renderer to fall back to, so a scene that emits non-finite geometry (a `NaN`
dash pattern included) simply refuses that frame rather than drawing
anything: one non-finite value from app paint code refuses the whole frame, and the screen
keeps the previous one (a plan-stage refusal, decided before the swapchain is acquired). Two
exceptions: a frame planned again after the acquire (a resize or a changed target) presents a clear
to the base colour on the direct path (see `engine-scheduler-skip-on-escalation`), and a new surface
has no previous frame to keep.

**Accepted because**: the inputs a refusal fires on are already erroneous
(non-finite geometry describes nothing drawable); refusing loudly beats
hanging or panicking in kurbo. The up-front check cannot refuse finite values,
so magnitude is bounded downstream instead: compile cost for a fill, clip
mask, glyph outline, rounded rect or stroke is bounded for every finite input
(`compile/cull.rs`; pinned by `curve_carrying_commands_at_extreme_magnitudes_compile_within_bounds`
and `nested_scales_reaching_extreme_magnitudes_compile_within_bounds`). Output
is exact to the flattening tolerance up to the device extent `cull.rs` states
(about 9.3e27 pixels for a fill; a stroke's device reach about 3e10 pixels);
past it a depth-capped piece is drawn as its chord, with error confined to
that piece, and near `f32`'s range cost stays bounded but drawing is no longer
faithful. A dashed stroke is bounded the same way: it is dashed whole only
where the undashed stroke `fits_the_stroker` and no element exceeds
`MAX_DASHES_PER_ELEMENT` (65 536) periods; otherwise it takes the bounded
lowering, which dashes only the stretch that can reach the expanded viewport,
the pattern's phase carried across the skipped length (to within
`DASH_ARCLEN_RELATIVE_ACCURACY` of a piece's control-polygon length, which moves
where dashes fall, not whether the stroke draws). There a run is stroked solid,
losing the pattern's duty cycle, when the device period (period times the
transform's largest singular value) is under `MIN_DEVICE_DASH_PERIOD` (0.5 px)
or one of its spans is longer than `MAX_DASHES_PER_ELEMENT` periods; total dash
work is bounded by the kept spans, a few per element, times that budget. An
oversized stroke is expanded at a
device-space tolerance, so its outline stays within 0.25 px of the exact outline
under any affine until its device reach passes about 3e10 pixels.

**Trigger for removal**: a widget-visible need for a drawn-anyway fallback
semantics for non-finite input appears (none identified today).

### `engine-image-minify-to-fit` — an image wider than one atlas layer renders minified

**Observed** (evidence: `crates/frust-engine/src/cache/images.rs`'s
`fit_extent`/`minify` and `crates/frust-engine/tests/images.rs`): the engine's
image path is atlas-resident, and a source larger than one atlas layer
(tier-chosen per-layer extent — mobile 1024², `mobile_large` 2048² when the adapter allows it and
1024² with 16 layers when it does not, desktop 2048² — overridable via `FRUST_ENGINE_ATLAS_SIZE`) is downscaled to fit with an aspect-preserving
box filter at upload time, logged once per image. The filter averages
sRGB-encoded premultiplied bytes — exact for a uniform-colour source, very
slightly dark on high-contrast content.

**Accepted because**: cross-frame residency is the engine image path's whole
design, and refusing an oversized image outright would turn a working widget
blank on the engine tier for a size cliff the author cannot see; minifying is
what comparable atlas-based renderers do, and the display size of an image
that large is almost always far below its source resolution anyway. A
linear-light filter would need a transfer-function table this crate does not
carry.

**Trigger for removal**: tiled residency (splitting an oversized source across
atlas rectangles) or a dedicated non-atlas texture path for oversized sources;
either removes the ceiling rather than softening it.

### `engine-padded-bilinear-edge-blend` — a magnified Pad image's last row and column blend half-way into the neighbouring texel

**Observed**: in both strip program families (the manual four-tap path and the hardware sampler),
the engine's padded bilinear clamps the sample position to the image before taking its half-texel
offset, so the last row and column of a magnified Pad image blend half-way into the texel beside
them where the CPU oracle (`vello_cpu`) holds the edge texel. It is invisible at the corpus's 2x
checkerboard (two-pixel cells) and reaches a delta of 128 at 4x magnification on a one-pixel
pattern.

**Applies to**: the engine tier, a bilinear (Medium-quality) atlas image drawn magnified with the
Pad extend mode.

**Why not fixed**: measured, not yet ruled on: the delta only appears where a magnified image's edge
texel differs from its neighbour, which the corpus's two-pixel cells never exercise. Correcting it
changes the filter's edge rule in both program families at once.

**Evidence**: `unit-image-magnified` (`frust_testing::corpus::unit::image_sampler_cases`) is a
measurement case with no reviewed baseline; its source repeats the last row and column so the case
measures the filter rather than this edge rule. Shader: `sampled_bilinear` in `strip.wgsl` and
`bilinear_sample` in `helpers.wgsl`.

### `engine-scheduler-skip-on-escalation` — a layer shape the engine's scheduler cannot serve skips the frame rather than falling back

**Observed** (evidence: `crates/frust-engine/src/schedule/mod.rs`'s module
contract, `EngineRenderer::prepare`, and `SurfaceRenderer::encode` /
`TierBackend::present_refused_frame` in `crates/frust-render/src/renderer.rs`):
the engine tier carries no second renderer — a frame whose layer shape the
scheduler cannot serve is refused with `EngineError::SchedulerEscalation` and
the surface shows nothing new for that frame, a refusal counter increments
(`SurfaceRenderer::engine_refusals()`), and a rate-limited log names the
reason. Every plan-stage refusal is decided in `SurfaceRenderer::encode`
(`EngineRenderer::prepare`) before the swapchain is acquired, so
`encode` returns `Skipped` and no texture is held: the last presented frame
persists on every backend. Only a capacity refusal found while recording
(`AlphaCapacity`, `PaintCapacity`, when the held plan matches), or a re-plan
(missing or stale plan: a texture binding that changed an id's extent, a resize,
the retained-store or atlas setters, a different target; any `prepare` error can
then surface), lands after acquire. The main surface presents the acquired image
(`RefusalBackstop`): the previous frame re-converted on the straight-alpha arm, a
base-colour clear on the direct arm; no overlay is recorded that frame. An
overlay whose record is refused keeps its acquired texture un-presented in
`reserved`, so its previous frame stays and its next record draws into it.
A post-acquire refusal therefore costs at most one frame, but on the direct arm
that frame is the clear, so a sustained capacity refusal flashes the base
colour every frame (accepted; the alternative, dropping the texture, leaks a
swapchain image — `wgpu-vulkan-discard-texture-noop`). Since the shape is a
property of the layer tree, a shape that refuses once refuses every frame: the
surface holds its last presented image while the app keeps running.

Served, in two walks: a lazy walk first, and only when it runs out of pages an eager walk over the same recording, where a layer with isolated children takes its own page early and composites finished children into it in batches. Together they serve every tree of regular isolated layers inside the chain bound (`MAX_CHAIN_DEPTH`), a fan of any width under any ancestor included, within `MAX_LIVE_PAGES` (2 + `MAX_SPILL_PAGES` = 5) live pages; so a fading page holding many translucent children is presented, a frame the eager walk serves paying extra render passes for its batch cuts. Device gate (the playground's Fade page, three push and pop cycles): on an OnePlus 9 (Android 15, Adreno 660) the single-walk scheduler refused 191 of 301 frames, freezing a whole fade, and the two-walk one refused 0 of 251 (frame total p50 14.0 ms, p95 22.6 ms, max 49.2 ms; GPU about 6 ms, 4.7 ms on the frames the old build presented); on an iPhone 13 mini (iOS 27.2) 0 of 224 refused (p50 6.3 ms, p95 23.7 ms, max 34.9 ms; no run before the change). The totals include time blocked in submit, and display wait was not separated from work. The extra passes of a batch cut have no separate measurement. Also served: a single-primitive Gaussian blur or shadow-only drop shadow as a filter-round sequence, sized by `filter_page_size` (refusing with `IntermediateTextureTooLarge` past the adapter ceiling, `IntermediateTextureLimitReached` past the pool's budget). What still refuses: a chain deeper than the chain bound; a filter that is not one of the two served kinds (flood and the composite-original drop shadow are reserved); a filter layer recorded inside another layer; non-default blend, mask and layer-clip layers; and any refusal other than running out of pages, which the first walk returns with no second walk.

**Accepted because**: the engine carries no second renderer to fall back to on
one surface; skipping loudly beats rendering the shape wrong, and a refusal
decided before acquire leaves the previous frame on screen.

**Trigger for removal**: not yet met. What remains is skip-without-fallback for the shapes still
refused (chains past the chain bound, unserved filter kinds, non-default blend, mask and layer-clip
layers): the entry closes when a refused frame has a fallback that presents something, or when no
recorded widget tree reaches any of those shapes. The general algorithm is a stub behind the
`full-scheduler` feature.

### `wgpu-vulkan-discard-texture-noop` — a dropped un-presented swapchain texture leaks its image on Vulkan

**Observed** (evidence: wgpu-hal 30.0.1's Vulkan `discard_texture`, a no-op; upstream
[gfx-rs/wgpu#5723](https://github.com/gfx-rs/wgpu/issues/5723); the frust-side backstops in
`crates/frust-render/src/renderer.rs` and `crates/frust-gpu/src/lifecycle.rs`): dropping an acquired
`wgpu::SurfaceTexture` without presenting it never returns the swapchain image to the
presentation engine on Vulkan, so each such drop permanently consumes one image and a few
of them freeze the swapchain (the Android symptom was an app frozen on its last frame).

**Applies to**: the Vulkan backend (Android and Linux), any path that acquires and then abandons
a frame.

**Why accepted**: the defect is upstream; frust works around it instead. No acquired
texture is dropped while its swapchain lives: a post-acquire refusal presents a
backstop frame on the main surface (`FrameOutcome::Skipped` with the texture still
presented) or keeps the texture un-presented on an overlay, and refusals the plan can foresee are
decided before acquire so nothing is held. An acquire `Timeout`/`Occluded` run reconfigures the
swapchain after `MAX_TRANSIENT_SKIPS` (3) consecutive skips (`decide_acquire_streaks`,
`next_transient_streak`; the main surface and overlays alike) so a wedged swapchain is rebuilt
rather than skipped forever. frust relies on a reconfigure or resize recreating the
swapchain to release the images it still holds (that reconfigure, and
`OverlaySurface::resize`, which drops pending/reserved/recorded first); whether a
rebuild also reclaims an image leaked before this fix is driver-dependent
(unverified on Adreno), and no normal path leaks one now. The
cost is at most one backstop frame per post-acquire refusal (see
`engine-scheduler-skip-on-escalation`), and an occluded window reconfigures on every fourth
acquire attempt.

**Trigger for removal**: a wgpu release whose Vulkan discard returns the image (for example via
`VK_EXT_swapchain_maintenance1`); then the present-anyway backstop can be revisited.

### `engine-metal-postmultiplied-truth-bug` — wgpu-hal's Metal `PostMultiplied` composites premultiplied regardless of its name

**Observed** (evidence: `crates/frust-gpu/src/surface.rs`'s
`compositor_expects_premultiplied` doc comment, citing
`wgpu-hal-30.0.1/src/metal/adapter.rs:468-471` and
`.../metal/surface.rs:269-273`, checked against the 30.0.1 pin):
wgpu-hal's Metal adapter still advertises `CompositeAlphaMode::PostMultiplied`
but implements it as nothing beyond `render_layer.setOpaque(false)` — it never
asks Core Animation for straight alpha, and a `CAMetalLayer` has no such mode;
Core Animation only ever composites premultiplied. A Metal `PostMultiplied`
swapchain therefore reads back exactly like a premultiplied one even though
the mode's name and wgpu's advertised contract say straight: a real
capability wgpu-hal misreports, not a Frust defect. `frust-render::context`'s
`choose_engine_render_path` corrects for it: Metal + `PostMultiplied` (iOS's
sole translucent mode) routes to `RenderPathKind::EngineDirect` — the
engine's already-premultiplied output served as-is — rather than the
spec-correct straight-alpha conversion, which would double-correct
(over-brighten every partial-alpha pixel; an indigo/navy wash near a
translucent split). Every other `PostMultiplied` backend (e.g. Vulkan's
genuinely-straight `POST_MULTIPLIED` flag) keeps the ordinary conversion.

**Accepted because**: fixing the misreport belongs to wgpu-hal, not this
workspace; the workaround is a pure `(backend, mode)` predicate with no
per-frame cost and no user-visible caveat.

**Trigger for removal**: upstream trunk PR [gfx-rs/wgpu#9922](https://github.com/gfx-rs/wgpu/pull/9922)
(merged 2026-08-18) already fixes this — Metal will
advertise `PreMultiplied` and reject `PostMultiplied` with `UnsupportedAlphaMode`
— but it is not in the 30.0.1 pin. The next wgpu bump that carries it is the
trigger: `compositor_expects_premultiplied` collapses to nothing (and, being a
BREAKING wgpu-hal change, needs its own re-scrub of every backend/mode
combination this predicate routes on). No upstream issue is filed by this
workspace.

### `engine-punch-straddles-layer-composite` — an isolated layer whose content straddles a `ClearRect` composites whole after the punch

**Observed** (evidence: `crates/frust-engine/src/compile/clear.rs`'s module
doc, point 3's "One shape the cut cannot express"): the renderer orders a
`ClearRect`'s destination-out punch against the frame's own rounds by cutting
the surface round at the punch's painter-order depth. An isolated
layer reaches the surface as one composite carrying its deepest instance's
depth, so a layer holding content recorded both before and after a clear
composites AFTER the punch as a whole — the half recorded before the clear
survives, where a reference renderer that closes and reopens the bracket
around the punch erases it. The engine's one-composite-per-layer model, not
the punch pass's own ordering.

**Accepted because**: the shape frust's own widget tree does not record —
`ClearRect` comes from `platform_view`, never mid-animation inside an
isolated layer; serving it exactly needs per-sub-range layer compositing,
which the scheduler's one-pass-per-layer design deliberately does not carry.

**Trigger for removal**: the general scheduler (the `full-scheduler` feature), if it composites a
layer in more than one pass.

### `engine-wasm-single-thread` — the pipeline warm-up queue has no worker thread on `wasm32`, so warm-up drains synchronously there

**Observed** (evidence: `crates/frust-gpu/src/pipeline.rs`'s
`VariantCache::warm_up` — `std::thread::Builder::spawn` and its existing
`Err(err)` fallback that drains the queue inline instead;
`crates/frust-engine/tests/{present,atlas_render,encode_contract,
desktop_stress,scrub_served}.rs`'s `#![cfg(not(target_arch = "wasm32"))]`
gates, which already anticipate a wasm target for this crate):
`PipelineCache::warm_up` normally spawns one background OS thread to compile
a frame's variant descriptors ahead of first use, so a request still queued
when needed is stolen and built inline rather than waited on (the
"eager-steal" design the `frust-gpu::shader` + `frust-gpu::pipeline` row of
`docs/render/gpu-pipelines-and-pools.md` describes). `std::thread::Builder::spawn` returns `Err` wherever real OS
threads are unavailable — `wasm32-unknown-unknown` without the unstable
`atomics`/`bulk-memory` target features and a Worker pool — and that path
already falls back to draining the queue synchronously on the calling
thread. Correct, but on wasm every "warm-up" call is a blocking compile with
no background overlap; the mechanism buys nothing there, it only avoids
silently skipping the work. **Measured** (evidence: `examples/web-spike/RESULTS.md`
§ 16.3, three cold runs per arm in Chrome): the first `submit` after bring-up —
the one that pays this synchronous fallback — costs 10.2ms median on WebGPU and
16.7ms median on WebGL2, against a 0.6-1.4ms steady-state `submit` on both
backends once every variant is compiled — roughly 12-19x, once, not a per-frame
cost. The console line this fallback prints (`frust-gpu: could not spawn the
pipeline warm-up thread ...; building the listed variants inline`) is recorded
verbatim in that section's transcripts.

**Accepted because**: single-digit-to-low-double-digit milliseconds, paid once
at bring-up and never per frame, is the same order of magnitude the desktop
tiers already pay for their own first-use pipeline compile — the fallback is
correct by construction and measured cheap.

**Trigger for removal**: a `SharedArrayBuffer`/Worker-backed pool that gives
`wasm32` a real background thread for this queue, if the measured cost above
ever needs to shrink further.

### `engine-scene-texture-always-blended` — a `ShaderQuad` and a texture-bus frame are always blended, with no way to state opacity

**Observed** (evidence: `crates/frust-engine/src/compile/external.rs`,
`crates/frust-engine/tests/scene_texture.rs`, `crates/frust-engine/src/effects/shader_quad.rs`'s
`bind_texture`, `crates/frust-render/src/texture_bus.rs`): the engine never reads a caller's
texels, so a `SceneTexture` is blended unless its binder asserts opacity through
`SceneTextureHints::opaque` (`bind_texture_with`), which a pass can do. Two producers have no such
statement: every `ShaderQuad` draw and every texture-bus frame bind through plain `bind_texture`.
They take the blended painter-order path, paying the blend and forgoing depth occlusion of what
lies beneath them, even when every texel is opaque. Inside an isolated layer (alpha below one)
even an opaque-hinted texture blends offscreen, as an opaque image does.

**Accepted because**: claiming opacity the engine cannot verify would let a translucent texture
occlude what it should have blended over; the default draws correctly.

**Trigger for removal**: `ShaderQuad` and the texture bus gaining an opacity statement of their
own, or the engine verifying a texture's alpha. Colour-space handling stays deferred: texture
bytes pass through unconverted.

### `engine-frame-clears-colour-unconditionally` — content painted into the target ahead of the frame keeps its depth and loses its pixels

**Observed** (evidence: `crates/frust-gpu/src/encoder.rs`'s caller rules;
`crates/frust-engine/tests/shared_encoder.rs`): a foreign pass may share the
frame's encoder and depth attachment — depth-clear ownership belongs to
whoever records first — but `EngineTarget` has no colour load-op axis, so the
frame always clears its colour target. A 3D pass recorded *before* the 2D
frame therefore still occludes the frame where it wrote nearer depth, yet its
own pixels are gone; the working shape for 3D-under-2D today is to record the
3D pass *after* the frame (nearer fragments draw over it).

**Accepted because**: the colour clear is what keeps a surface frame
self-contained; adding a load-op axis is a contract change that belongs with
the first real 3D consumer.

**Trigger for removal**: a colour load-op on `EngineTarget` proven by the
shared-encoder tests in both recording orders.

### `gpu-feature-request-forfeits-android-preinit` — an app that requests optional GPU features loses the Android pre-init overlap

**Observed** (evidence: `crates/frust-shell-android/src/ffi_support.rs`'s `resolve_preinit`,
`crates/frust-shell-android/src/jni_glue.rs`'s `preinit_has_requested_features`,
`crates/frust-gpu/src/context.rs`'s `missing_requested_features`): the load-time pre-init device is
built before the app's `@pre_init` request can shape it, so it is kept only when it already has every
requested feature its adapter offers. Otherwise the shell logs once at info and builds a fresh device
synchronously, which means an app using `app!(.., gpu_features = {..})` pays the full device build on
the first frame of every Android launch.

**Accepted because**: correctness (the requested feature is present) outranks the overlap, and an
app that requests nothing keeps the overlap.

**Trigger for removal**: building the pre-init device with the request already known (or an
asynchronous rebuild that does not block the first frame).

### `corner-insets-ios-26-only` — `WindowInsets::corner_insets` reports zero on all platforms except iPadOS 26+

**Observed**: `WindowInsets::corner_insets` is non-zero only on iPadOS 26+ under the system window control. Android, desktop, web, and iOS < 26 always report zero (by construction: no other shell reads a corner region), so the Glyph and Material app bar shifts never fire there. The Glyph app bar and the Material `app_bar`/`search_app_bar` add the corner width on top of their side-inset padding (the sliver app bar shifts for corners but consumes no side inset), since corner widths are measured from the safe-area edge. Additionally, a bar hosted in a detail pane, sheet, dialog, or below other content cannot detect its window-space origin and still receives the window-wide corner values, causing over-shift; `corner_shift(false)` is exposed as the author's opt-out. Several bars do not honour corner insets at all: the `frust_cupertino::navbar`, `frust_material::selection_app_bar`'s contextual face, and shadcn/beUI header components.

**Applies to**: Android, desktop, web, and iOS < 26; the `frust_glyph::app_bar` and `frust_material::{app_bar, search_app_bar, sliver_app_bar}` widget implementations; also `frust_cupertino::navbar`, `frust_material::selection_app_bar`, and shadcn/beUI headers.

**Why not fixed**: on every other platform zero is the correct value, since no system control occupies a corner there. Detecting a bar's placement automatically would need a scoped context that split views and sheets clear, which is a design change.

**Watch item** (not reproduced on iOS 26.2): a developer-forum report that UIKit's corner layout guide does not reset to zero when a window returns to full screen. On the iPad Pro 13-inch (M5) iOS 26.2 Simulator the guide reset to zero on entering full screen and came back non-zero on return to a window; `.minimal` reports zero corners because the control takes a safe-area strip instead.

**Evidence**: device gate PASSED 2026-10-01 on the iPad Pro 13-inch (M5) iOS 26.2 Simulator (Xcode 27.0; 12 legs — windowed readout TL 66x43 / TR 10x43, bar slot clear, full screen zeros, rotation, Stage Manager resize, automatic/unified/minimal styles, RTL, no-regression).

### `display-features-platform-scope` — display features come from iOS 27.1+ and Android only, only `two_pane` lays out around a fold, and no real foldable was tested

**Observed**: `WindowInsets::display_features` is filled on iOS 27.1+ (when the embedding package is compiled by an Xcode whose SDK has the symbols) and on Android; desktop and web report none. `vertical_bar_edge` is iOS 27.1+ only and a hint: frust-drawn bars stay horizontal. On Android a flat fold is reported inactive even when a physical hinge covers content (a dual-screen device held flat), so nothing avoids it. `two_pane` is the only fold-aware widget: dialogs, sheets, menus and other overlays may sit across an active fold. The camera plugin keeps the lens the app opened and does not re-select the facing camera when the device folds. App Store submissions need iPhone Duo screenshots from April 2027.

**Applies to**: iOS 27.1+ (iPhone Duo) and Android foldables; the camera plugin on a folding device.

**Workaround**: read `display_features.fold()`, which includes an inactive fold, and place content or an overlay's anchor yourself.

**Why not fixed**: the Android embedding maps only `FoldingFeature.state`, not `isSeparating` or `occlusionType`, and fold-aware overlays and bar orientation are design work no app has asked for.

**Unmeasured**: both platforms were checked on a simulator or emulator only (Android: `android-foldables-emulator-only`); on iOS, hardware refresh rate, real display scale, inner-camera occlusion, Split View on the inner display and Dynamic Island expansion were not measured.

**Evidence**: the iPhone Duo simulator run 2026-12-04 and the Android foldable emulator run 2026-12-26 in [shells/gate-records.md](../shells/gate-records.md); `FrustDisplayFeatures.kt`.

### `two-pane-app-cannot-read-panes` — the app cannot ask `two_pane` how many panes show, and a pane kept for focus can outlast the app's choice

**Observed**: no API tells the app whether one pane or two are showing, so a detail page cannot decide from it whether to draw its own back button. When only one pane fits, the pane holding keyboard focus stays, and setting `single` to the value it already has does not dismiss it: only a changed `single`, or focus leaving, does. On a tabletop fold, dismissing the keyboard can show the other pane until the keyboard inset clears.

**Applies to**: every `two_pane`. The split at a fold was checked on a foldable emulator only.

**Workaround**: derive the answer from `WindowMetrics` (the width class and the active fold), and end the field's focus before switching panes.

**Why accepted**: the arrangement is known only at layout, after `build` has run.

**Evidence**: `crates/frust-widgets/src/two_pane.rs` (module docs and `TwoPaneWidget::single_pane`).

### `no-adaptive-navigation-scaffold` — nothing switches a bottom bar to a rail by window width, and the catalogs keep their own cutoffs

**Observed**: `frust_material` has a navigation bar and a navigation rail, but no scaffold picks one
by `WindowSizeClass`. Catalog widgets keep width cutoffs of their own (640 for `glyph_two_pane`, 600
for the Material search view and Glyph chat). `frust-cupertino` draws no hover state and enforces no
minimum touch target (a small button is 28 px high); `frust-native-widgets` adds no hover styling
and no such floor of its own.

**Applies to**: apps on tablets, foldables and resizable windows.

**Workaround**: branch on `WindowMetrics::size_class()` in the app's own shell.

**Why accepted**: not built; navigation layout is a catalog's design decision.

**Evidence**: `plugins/material/src/navigation_rail.rs`; `plugins/glyph/src/settings_scaffold.rs` (`DEFAULT_BREAKPOINT`); `plugins/cupertino/src/button.rs` (`SMALL_HEIGHT`).

### `engine-parallel-walk-power-unmeasured` — the parallel strip walk spawns helper threads per frame; its tails are measured, its power cost is not

**Observed** (evidence: the S1/S6 runs recorded on 2026-10-14, when the parallel walk landed;
`docs/performance/engine-close-out.md` keeps only the governor drop): `frust-engine::compile::parallel` spawns up to two
scoped helper threads inside every frame whose planned shape work reaches
`DEFAULT_PARALLEL_MIN_COST` (8000; a spawn+join costs 127-135 us on the
Pixel 4a), with no persistent pool. The threshold and the three-thread default
were chosen from the S1 stress scene and the host timing report
(`parallel_walk.rs`'s ignored `timing_report`), not from a sweep. On both
phones the CPU-side tails improve in every S1 run (per-run `submit` p95 Pixel 4a
9.7-9.9 to 7.0-7.8 ms, Pixel 4 7.7 to 6.0-6.3 ms; `total` p95 per run Pixel 4a
17.0-17.3 to 13.4-13.9 ms, Pixel 4 8.6-8.7 to 6.8-7.3 ms) and S6 is unchanged
(below the threshold, no helper spawns). Two things the measurement does not
settle: (1) on the Pixel 4a the GPU governor dropped from 430 to 355 MHz once
the CPU stopped pacing the frame (`gpu_main` p50 12.76 to 13.89 ms, p95 14.2),
and in 4 of 10 default-arm runs the swapchain `acquire` p95 rose to 11.4-12.5
ms — a second display period, i.e. an occasional dropped frame the four
off-parallel runs never showed (pooled `total` p95 17.15 vs 17.23 ms); (2) no
battery, CPU-energy or thermal arm was run on either phone, so the cost of two
extra threads per frame on the little cores is unknown.

**Accepted because**: the frame is byte-identical at every worker count (the
goldens run with `FRUST_ENGINE_PARALLEL_MIN_COST=0` and `FRUST_ENGINE_NO_PARALLEL=1`
alike), the median and the CPU-side tails improve on both phones, and
`FRUST_ENGINE_NO_PARALLEL` is a one-variable revert documented in
`docs/render/engine-knobs.md`.

**Trigger for removal**: a power/thermal A/B of the on and off arms (the thread
policy measured neutral and the ADPF session ships opt-in, `android-adpf-opt-in-measured`, so
neither settled the governor interaction), or a parked persistent helper that removes the
per-frame spawn, whichever lands first.

### `engine-strip-curve-flattening-accuracy` — curved strip edges are accurate to the rasteriser's 0.25 px flattening

**Observed** (evidence: an analytic distance-field comparison on a Pixel 4a, S1, 2026-10-14): the strip rasteriser flattens
curves at 0.25 px, so on small circles a strip edge sits 33-70 levels (of 255) off the exact
shape's coverage, where an analytic distance field lands within 0.9-5.3. The CPU oracle flattens at
the same tolerance, so the goldens agree with the strips, not with the exact shape.

**Accepted because**: the error is confined to the anti-aliased edge pixels of small curves, it is
the same accuracy the reference renderer ships, and tightening it costs flattening work on every
curve.

**Trigger for removal**: a flattening tolerance change or an analytic edge path that ships.

### `mobile-unpresented-frame-retry-gaps` — a frame that presented nothing is not always retried, and Android's retry has no backoff

**Observed** (from the code): on iOS, and on Android's hosted and overlay surfaces, a frame that was
not presented is not followed by another for that reason, so the screen can keep stale content until
the next input. Android's main-surface retry has no backoff: a ready surface whose acquire keeps
failing is asked again every vsync tick.

**Applies to**: iOS and Android apps.

**Why accepted**: not built.

**Trigger for removal**: those surfaces ask for another frame, and the retry is bounded.

**Evidence**: `crates/frust-shell-android/src/app/render.rs` (`wants_another_frame`,
`render_hosted_scenes`, `submit_with_overlays`); `crates/frust-shell-ios/src/app/executor.rs`.
