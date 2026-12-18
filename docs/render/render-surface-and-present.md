# Surface Rendering, Render Path and Present

How `frust-render` drives a surface: the render thread, the render-path decision, the capability
gate, refusal handling and overlay surfaces.

Owning crates: `frust-render`

Read when: changing `SurfaceRenderer`, `choose_engine_render_path`, the present arms,
`engine_support`, overlay surfaces or frame refusal.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-render::context` | The render-path decision (`choose_engine_render_path` over `RenderPathKind::{EngineDirect, EngineDirectUnpremultiply}`), the engine's per-surface resources (depth attachment; on the unpremultiply arm, the intermediate + `UnpremultiplyPass`), and the engine's capability check ahead of surface creation. The device/surface foundation itself (`RenderContext`, `SurfaceFactory`/`DetachedSurface`) is `frust-gpu`'s, re-exported here (see GPU Substrate below) |
| `frust-render::renderer` | `SurfaceRenderer` drives per-frame encode/present on a dedicated render thread by default. `encode` plans; a refused plan never acquires: it runs `EngineRenderer::prepare` (every plan-stage refusal), returns `Skipped` with no swapchain texture held, and `submit` then records through `encode_prepared`. A refusal found only while recording lands after acquire: `AlphaCapacity` / `PaintCapacity` when the held plan matches, and any `prepare` error when `encode_prepared` must re-plan (plan missing or stale: a changed texture extent, resize, retained-store or atlas setter, another target). The main surface then presents the acquired image (`RefusalBackstop`, `TierBackend::present_refused_frame`: the last frame re-converted on the straight-alpha arm, a base-colour clear on the direct arm) and records no overlay that frame; an overlay whose record is refused keeps its acquired texture un-presented in `reserved` (the previous overlay frame stays on screen; its next record draws into it). No acquired texture is dropped while its swapchain lives (accepted trade-off, `engine-scheduler-skip-on-escalation`). `engine_refusals() -> EngineRefusalReport { count, first_reason, last_reason }` counts both stages across every surface the renderer held, and `FRUST_RENDER_INJECT_REFUSAL` (`plan:N`/`record:N`) forces either stage; `DeferredPresent` lets iOS present inside a platform-view transaction. The segmented API (`encode_segmented(ctx, scene, base, cuts)`, `submit_segmented`, `submit_segmented_deferred`) compiles the frame once, records the main segment as the complement of the `OverlayCut`s and each cut onto its own overlay surface, and submits once per frame (a refused segmented frame also submits once: `SegmentedOutcome.submits`; engine `record_range`/`project_command_range(s)`/`RangeCut`/`RangeOptions`). A cut the overlay cannot serve (`overlay::cut_is_servable`) keeps its range in the main segment and its overlay records `0..0`; `OverlayCutOutcome.serviceability` reports each cut (`overlay-unservable-content-stays-on-main`). Every surface install builds a fresh engine, and the first encode after it meets that engine's pipeline warm-up once through `FirstFrameWarmUp` (`FRUST_FIRST_FRAME_WARM_UP`: `steal`, the default, settles nothing up front, so the frame requests what it draws, stealing queued variants and waiting only for one in flight; `await` parks up to 1 s on the worker; `finish` builds the rest of the list on the render thread), logged once per process as `frust-render first-frame warm-up: strategy=…`; `pipeline_warm_up_done()` tells a shell when a blob read holds the whole list, and `pipeline_cache_data()` stays readable between a surface's destroy and the next install, from the cache that surface left behind once its warm-up worker was joined |
| `frust-render::overlay` | `OverlaySurface` (an `OverlayTarget::{RawHandle, CoreAnimationLayer}` surface with `record(encoder, scene, range)`, `record_scene(encoder, scene, scale)` and `render_scene` — a hosted surface's whole own scene at its origin, scaled by `hosted_transform`, the latter on an encoder and submit of its own — `end_frame`, `present`, `take_deferred_present`, `resize`; `new` is the one unsafe crossing), `OverlayCut`, the servability rule (`cut_is_servable(commands, range) -> CutServiceability::{Servable, Unservable { reason, at }}`; `UnservableReason`, non-exhaustive: `RetainedComposite`, `RetainedRecording`, `RetainedBracketCrossing`, `SceneTexture`, `BackdropBlur` — everything else, shader quads included, is servable; the spike path `set_overlay_split` / `OverlaySurface::render` applies no rule), and the segmented results (`SegmentedOutcome`, `SegmentedPresents::{present_all, into_vec}`) a host presents main-first. The Android, iOS and macOS hosts drive it (`CoreAnimationLayer` is the Apple target). A hosted surface is an `OverlaySurface` on a layer its shell placed, with `OverlayRenderer::record_scene` underneath: one swapchain and one renderer per surface, dropped at dispose and rebuilt at the next create |
| `frust-render::tier` | `engine_support` checks a real adapter's downlevel flags against `ENGINE_REQUIRED_DOWNLEVEL_FLAGS` (deliberately empty) and refuses one that cannot run the engine — the only renderer this crate contains, so there is no tier to select between |

## Data Flow

- `context::choose_engine_render_path` resolves every (backend, alpha mode) pair to one of two arms
  — the engine refuses no surface's translucency. `RenderPathKind::EngineDirect` serves
  `Opaque`/`Auto`, Android's `Inherit`/`PreMultiplied` (the engine's strip pipelines already write
  premultiplied alpha, so these need no conversion pass), and `PostMultiplied` on
  `wgpu::Backend::Metal` alone: Core Animation's `CAMetalLayer` composites premultiplied regardless
  of the mode's advertised name, an upstream wgpu-hal truth bug (`compositor_expects_premultiplied`,
  now `frust-gpu::surface`'s; `engine-metal-postmultiplied-truth-bug` in LIMITATIONS.md), so handing
  Metal's `PostMultiplied` swapchain (iOS's sole translucent mode) the spec-correct straight-alpha
  conversion would double-correct it. Every other backend's genuinely-straight `PostMultiplied`
  (e.g. Vulkan's own flag) takes `RenderPathKind::EngineDirectUnpremultiply` instead: the frame
  renders into a surface-owned intermediate and `gpu::present::UnpremultiplyPass` converts it into
  the swapchain on the way out. One decision is per frame: `context::frame_renders_via_intermediate`
  sends a direct-arm frame whose scene carries a `BackdropBlur` through a surface-owned
  `BackdropRoot` (an intermediate in the swapchain's format, dropped on resize) presented by
  `gpu::present::CopyPresentPass`, because the swapchain stays `RENDER_ATTACHMENT`-only and cannot
  be read back; the unpremultiply arm's intermediate gained `COPY_SRC` instead. The extra present
  copy measured ≈0.239 ms/frame at 1080x2400 and ≈0.189 ms at 1920x1080 (T400) and is paid only by
  direct-arm frames carrying a backdrop. `EngineDirect` renders straight into the acquired swapchain
  view, `RENDER_ATTACHMENT` only in whatever format the surface reports — no intermediate, no blit,
  plus a `Depth24Plus` attachment configured alongside the swapchain (both attachments are recreated
  on resize, matched to the new extent). A refusal at the plan stage acquires nothing; one found
  while recording still submits and presents the acquired texture with its backstop (a base-colour
  clear on the direct arm, the last frame re-converted on the straight-alpha arm). Either way the
  frame is `FrameOutcome::Skipped` and the surface's `refused_frames` counter increments. There is
  no fallback renderer — a refused frame is never retried through anything else; the arm a surface
  takes is decided once at configure time (only the backdrop root above is per frame).

- `SurfaceAlphaRequest` resolves the platform's compositing/alpha mode to pick the presentation
  path, feeding translucency state upstream to paint.

- `context::engine_support` (`frust-render::tier`) is asked once per surface creation, and again by
  `HeadlessRenderer::new`: it refuses an adapter missing a flag in `ENGINE_REQUIRED_DOWNLEVEL_FLAGS`
  — deliberately empty, since the engine's downlevel design rules (no compute, no storage buffer, no
  indirect draw) need neither `COMPUTE_SHADERS` nor `INDIRECT_EXECUTION`, the pair the deleted
  vello-classic tier required and the iOS Simulator's Apple2 GPU family lacks. There is no other
  renderer to select between — an incapable adapter simply cannot render.

## Key Types

| Type | Purpose |
|------|---------|
| `RenderContext` / `SurfaceFactory` / `DetachedSurface` (`frust-gpu`, re-exported) / `SurfaceRenderer` / `DeferredPresent` | Device ownership and surface lifecycle (`frust-gpu`), the per-surface renderer and present owner (`frust-render`), and the two sanctioned opaque wgpu wrappers for cross-thread handoff |
| `EngineCaps` / `engine_support` | Plain adapter-capability data and the one capability question left: whether an adapter can run the engine (see Data Flow) — there is no tier selection any more; `TierCaps` survives only as a deprecated alias of `EngineCaps` |
