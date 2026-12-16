# GPU Substrate: Device, Surface and Import

The `frust-gpu` foundation for adapter capabilities, the device and context, the surface lifecycle,
textures and platform-buffer import.

Owning crates: `frust-gpu`, `frust-render`

Read when: changing `TierCaps`, `RenderContext`/`DeviceHandle`, `SurfacePhase`, `SurfaceFactory`,
texture vocabulary or a native importer.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-render::native_import` | `install(&RenderContext)`, the shells' one-call importer installer (Android registers its `AndroidImporter` once, only when the device reports `hwbuffer_import`; the Android shell calls it first in `render_scene`; the importer's `unsafe` call rests on the `NativeHandle::new` contract); Apple registers an `AppleImporter` (one `MetalImporter` per device behind a `Mutex`) once whenever the context reports capabilities, and the iOS `render_scene` and the macOS desktop `render_frame` call it first |

## GPU Substrate (`frust-gpu`, `frust-engine`)

`frust-gpu` is the `wgpu` adapter/device/surface substrate the frust-owned render engine
(`frust-engine`) builds on. It owns no scene display list, no shader pipeline for a specific
renderer, and no `vello`/`glifo` dependency — its job is everything directly above `wgpu` itself:
probing adapter capabilities, and turning that into instances, devices, surfaces, and pooled GPU
resources a renderer built on top can consume without re-deriving them. Neither crate has a spoke of
its own (see [DOC_POLICY.md](../DOC_POLICY.md)); both document here because `frust-engine`'s render
pipeline is built on `frust-gpu` and reaches a surface only through RENDER.

### Module Structure (`frust-gpu`)

| Module | Responsibility |
|--------|-----------------|
| `frust-gpu::caps` | `TierCaps` is plain adapter data (`TierCaps::probe` from a real `wgpu::Adapter`, or `TierCaps::fake` with none) driving pipeline/atlas decisions; `DownlevelProfile` is `Full` or `WebGl2` — `WebGl2` whenever the backend is `Gl` or the `FRUST_ENGINE_DOWNLEVEL` override rehearses the browser ceiling on a desktop adapter. `hwbuffer_import` reports the Android hardware-buffer import capability |
| `frust-gpu::import` | Zero-copy platform-buffer import. Android: `import::android::import_hardware_buffer(device, *mut AHardwareBuffer)` wraps an RGBA8 buffer as a `wgpu::Texture` on a hand-opened Vulkan device (`context.rs`), behind the default-off `FRUST_ANDROID_HWBUFFER_IMPORT=1` / `debug.frust.hwbuffer_import` knob (honoured in release builds too); debug builds assert (`check_import_thread`) that a device's imports come from one thread, and other threads submitting wgpu work are unsupported while it is on. Apple (`import::apple::MetalImporter`; `new(&wgpu::Device)` is safe and answers `Unsupported` off Metal, `unsafe fn import(*mut c_void)` returns the texture and its size): a per-device `CVMetalTextureCache` wraps a 32BGRA IOSurface-backed `CVPixelBuffer` as a `Bgra8Unorm` `TEXTURE_BINDING` texture whose drop callback owns the `CVMetalTexture` plus a retain on the buffer; it never touches the queue. NV12 buffers answer `Unsupported` (`nv12-import-unsupported`); a null, non-IOSurface or wrong-type buffer answers `Failed` |
| `frust-gpu::context` | `RenderContext` owns one `wgpu::Instance` and creates its one logical `DeviceHandle` lazily on first surface creation (`create_render_surface`) or an explicit `device()`/`ensure_device_headless` pre-init, then reuses it (a logical device is display-independent and must survive surface loss/recreation); requests `wgpu::Features::PIPELINE_CACHE` plus any app-requested optional features (`request_optional_features`, process-wide union) opportunistically (`optional_device_features` — narrowed to what the adapter actually advertises, never a hard requirement); `DeviceHandle` carries a process-wide `generation()` and a latched `is_lost()`; `DeviceHandle` is cheap to clone since wgpu's `Adapter`/`Device`/`Queue` are themselves `Arc`-backed handles to the same underlying device; instance flags strip `DEBUG` on the Android emulator, which cannot survive it; a device request on the iOS Simulator is forced back up to a 256-byte uniform alignment since the Simulator misreports its own (`effective_limits`, kept until upstream [gfx-rs/wgpu#10189](https://github.com/gfx-rs/wgpu/pull/10189) ships); an installed `on_uncaptured_error` handler latches the first error into `DeviceHandle::first_uncaptured_error` (never overwritten) while logging a bounded, periodically-resumed count of the rest |
| `frust-gpu::lifecycle` | `SurfacePhase`/`AcquireOutcome`/`FrameOutcome` model a surface Android can destroy and recreate at any time (rotation, backgrounding), driven by shell lifecycle callbacks; also holds the crate's two sanctioned-`unsafe` surface constructors, `create_android_surface` (raw `ANativeWindow*`) and `create_metal_surface` (raw `CAMetalLayer*`), each isolating its safety contract in one function; `MAX_TRANSIENT_SKIPS` (3) bounds a run of acquire `Timeout`/`Occluded` skips (`decide_acquire_streaks`, `next_transient_streak`) before the swapchain is reconfigured, because a dropped un-presented texture leaks its image on Vulkan (`wgpu-vulkan-discard-texture-noop`); the main surface (`consecutive_transient`) and overlays share the rule, and an overlay keeps an acquired texture across frames in `reserved` rather than dropping it |
| `frust-gpu::surface` | `SurfaceFactory` creates a `DetachedSurface` from a window handle on the thread the windowing backend requires, handed off `Send` to the render thread for `ConfiguredSurface`; alpha-mode policy (`resolve_alpha_mode`, `select_surface_format` — the first format the surface reports that is `Rgba8Unorm` or `Bgra8Unorm`, an error when it reports neither, `surface_config`) is pure functions over plain values, so it is host-testable with neither a GPU nor a window server; every swapchain is `RENDER_ATTACHMENT`-only. Also owns the two platform-fact predicates `frust-render::context` routes on: `alpha_mode_is_straight_translucent` and `compositor_expects_premultiplied` (the Metal `PostMultiplied` truth-bug carve-out, see Data Flow) |
| `frust-gpu::texture` | `TextureDesc`/`Texture`/`RenderTarget`/`Attachment` vocabulary; `TextureId` is a caller-assigned handle for an external binding, `SceneTextureId` is minted per-`Texture` off a process-wide atomic counter (the same mechanism `frust_scene::ShaderProgram::id` uses) and is what `frust-engine`'s `gpu::bindings::ExternalTextures` registry resolves `Command::SceneTexture`/`Command::ShaderQuad` against; `SceneTextureId::for_shader_program` mints a distinct id space by reserving the top bit, so a shader-effect target's id can never collide with an ordinary mint |

### Design Rule

`TierCaps::probe` is the only place a live `wgpu::Adapter` is consulted for a policy decision;
elsewhere `frust-gpu` reads it only to build a device request (`adapter.limits()`/`features()`), to
key the pipeline cache (`get_info()`) and in `missing_requested_features`. Every policy decision
built on top of it — tier/pipeline/pool/surface choices alike — is a pure function over the plain
`TierCaps` value, so it is unit-testable via `TierCaps::fake` with no GPU in the loop. `context` and
`surface` follow the identical pure-decision/platform-lookup split: a small set of named,
platform-gated lookups (`is_android_emulator`, `is_ios_simulator`) answer what the environment is,
and everything downstream of them is a plain-value decision.

## Key Types

| Type | Purpose |
|------|---------|
| `SurfacePhase` / `FrameOutcome` / `EncodeOutcome` / `AcquireOutcome` | The surface-can-be-destroyed-anytime lifecycle state machine shared by every shell |
