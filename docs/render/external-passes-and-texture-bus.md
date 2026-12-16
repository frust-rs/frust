# External Passes, the GPU Seam and the Texture Bus

The `frust::gpu` seam, caller-registered `ExternalPass`es, the texture-source frame bus and headless
rendering with passes.

Owning crates: `frust-render`, `frust-gpu`, `frust` (facade `gpu` feature)

Read when: changing `ExternalPass`/`ExternalFrame`, `register_external_pass`, `texture_bus`,
`HeadlessRenderer` or `frust::gpu`.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-render::headless` | `HeadlessRenderer`, an offscreen `frust-engine` renderer for goldens/oracles: env-aware adapter resolution (`WGPU_ADAPTER_NAME`/`WGPU_BACKEND`), an expect-adapter/expect-backend fail-fast before any pixel is produced, row-padded readback, and the same capability gate the live surface path resolves. `render` runs no pass; `render_with_passes` runs exactly the explicit passes it is given and `render_draining_registry` opts into the process-wide registry (see GPU Seam) |
| `frust-render::external_pass` | The reachable half of the GPU Seam (see below): a process-wide registry of caller-supplied `ExternalPass`es, each handed the live frame's device/queue/encoder (`ExternalFrame`) once per frame, ahead of the scene pass and its shader-quad pre-pass, into the same encoder the scene then records into. Registration is process-wide; each engine owns an `ExternalPassDrain` that reconciles against the registry before any pass records (see GPU Seam). Drained by `SurfaceRenderer::submit_impl` on the engine tier and, on opt-in, by `HeadlessRenderer`. `texture_bus` registers its passes here |
| `frust-render::texture_bus` | The consumer half of the frame bus: `register_texture_source(FnMut() -> Option<SourceFrame>)` returns a `TextureRegistration { scene_texture_id, frame_size }` (the id lives in the reserved `SceneTextureId::for_texture_source` namespace; unregisters on drop). A CPU frame is uploaded to an `Rgba8Unorm` texture, or for `SourceFormat::Bgra8` (tightly packed premultiplied) as-is to a `Bgra8Unorm` one — except on `wgpu::Backend::Gl`, where it is swizzled on the CPU into `Rgba8Unorm` (a per-frame cost on GL/WebGL2 only); the shown texture is reused only when size and format both match. `SourceFrame::with_update_region(UpdateRegion { x, y, width, height })` makes the payload exactly that rectangle's bytes (the frame's extent stays the full one) and writes only it into the shown texture; it is refused (warned once per registration and reason, frame released at once, previous content kept) with no reusable texture yet (first frame, extent or format change, a device change, the last frame native), an empty or out-of-extent region, a byte-count mismatch, or a `Native` payload; a region producer sends a full frame whenever `frame_size()` is `None` (it is cleared on a device change) or differs from its extent, and after any native frame; a native frame goes to the `NativeImporter` installed for its kind (`set_native_importer`/`clear_native_importer`/`native_importer_installed(kind)`), and one with no importer is refused. Release contract: a CPU frame's `release` runs once its upload is enqueued; a native frame's only after its imported texture was retired and a `Queue::on_submitted_work_done` fence taken then fired (a registration drop chains a second fence — the two fences cover submissions made before the drop plus one more completion point, not a frame recorded before the drop and submitted after it, so that one frame may tear); at most one shown plus `MAX_RETIRING` (4) retiring per registration, the newest frame beyond that is refused and released at once. `NativeHandle` is move-only (no `Clone`/`Copy`, private fields): its only constructor is `unsafe fn new(kind, ptr)` (a live object of that `kind`, kept referenced by the producer until release), read through `kind()`/`ptr()`, in both the plugin and render twins. A `SourceFrame` owns its payload and release behind private fields, built with `new`/`rgba8`/`on_release` and read through `meta()`/`payload()`/`has_release()`; `SourcePayload` is not `Clone`. `unsafe fn into_parts` is the only split (its `# Safety`: run the callback exactly once after the last use of the handle), and the frame releases on drop, so the callback runs exactly once on every path. Every release runs through `run_release` (`catch_unwind`; the renderer logs a caught panic): contained in `panic = "unwind"` builds, inert under the shipped `panic = "abort"` profile, so release callbacks must not panic. It is a closure, not a plugin type, so the renderer never names the plugin substrate. Waking: shells skip frames when nothing is dirty, so a producer with a new frame calls `request_frame` (facade: `frust::texture::request_frame`), which owes one frame through a process-wide coalesced flag; a shell's frame gate reads it with `take_frame_owed`, and a parked loop (desktop) installs `set_frame_request_hook`, fired once on the not-owed to owed edge (a hook installed while a frame is already owed fires at once; one shell per process). Idle cost: nothing checks that a view draws a registration, so a live producer behind an undisplayed registration still runs one frame per pushed frame (at most one per refresh) until the registration drops or the producer stops |

## GPU Substrate (`frust-gpu`, `frust-engine`)

### GPU Seam (`frust::gpu`)

The facade's non-default `gpu` feature (see [ARCHITECTURE.md](../ARCHITECTURE.md)) re-exports the
GPU-substrate vocabulary flat as `frust::gpu` (`Context`/`Texture`/`TextureDesc`/`RenderTarget`/
`SceneTextureId`/`CommandBuffer`/`ShaderLibrary`/`RenderPipelineDesc`/`DeviceHandle`, plus
`ExternalPass`/`ExternalFrame`/`register_external_pass`/`unregister_external_pass`, see below) so an
app, or a future 3D-rendering crate sitting beside the facade, can reach the render engine's texture
seam without a direct `frust-render`/`frust-gpu` dependency — nor a direct `wgpu` one, since
`frust::gpu` also re-exports `wgpu` itself under the same feature, for a crate recording an
`ExternalPass`. `frust::gpu::with_context` reads back the shell's own live `DeviceHandle` through
`frust-shell-common`'s replaceable slot (see [shell-common.md](../shells/shell-common.md))
rather than creating a second device; it answers `None` until a shell has published one, and
otherwise the *current* device, which may differ between calls: never stash device/queue clones
across frames, and rebuild device-owned resources when `frust::gpu::device_generation()` changes.
`DeviceHandle::generation()` is process-wide, monotonic, non-zero and shared by clones; `is_lost()`
latches on wgpu's device-lost callback and never clears (an ordinary drop does not fire it).
`request_optional_features(Features)` (re-exported flat, with `requested_optional_features`;
`frust-gpu` adds `missing_requested_features(&DeviceHandle)`, re-exported by `frust-render`)
unions process-wide, never shrinks, and is adapter-conditioned: a feature the adapter lacks is left
out and none can be required; limits are not opt-in. The headless renderer honours it too. Read the
outcome with `with_context(|h| h.device.features())` or `frame.device().features()` inside a pass.

A pass records only into attachments it owns, so merely sharing the frame's encoder owes none of
`frust-gpu::encoder`'s caller rules above; every externally bound texture the engine draws —
`Command::SceneTexture` and `Command::ShaderQuad` alike — is blended unless the pass binds it with
`SceneTextureHints::opaque` (`ExternalFrame::bind_texture_with`), a claim the engine takes on trust
since it never reads the caller's texels. A host that goes further and also shares the
frame's *depth* attachment (`EngineTarget::depth` plus `EngineRenderer::set_depth_pre_cleared`,
proven by `frust-engine`'s `shared_encoder` test suite, not by `ExternalPass`) owes the depth-clear
rule above. 3D content belongs in a **separate crate** built over this seam (shared encoder, and,
for occlusion against the 2D frame, shared depth, `SceneTexture`), not inside `frust-engine` itself
— the shape Flutter settled on after removing Impeller Scene in favour of a standalone
`flutter_scene` over Flutter GPU.

`register_external_pass`/`unregister_external_pass` (`frust-render::external_pass`) make the
encoder-sharing half of that seam reachable today, not just theorized: a process-wide registry of
caller-supplied `ExternalPass`es, each handed the live frame's device/queue/encoder
(`ExternalFrame`) once per frame, ahead of the engine's own scene pass and its shader-quad pre-pass,
into the very `wgpu::CommandEncoder` the scene then records into and the renderer submits once —
reachable from a crate depending on `frust` alone (the `gpu` feature), with no direct
`frust-render`/`frust-gpu` edge. A pass renders into its own target, never the frame's — the frame's
unconditional colour clear never touches it — and binds that target under a `SceneTextureId`
(`ExternalFrame::bind_texture`, or `bind_texture_with` taking `SceneTextureHints`, re-exported from
`frust::gpu`) for a `Command::SceneTexture` naming the same id to composite — the widget-side draw
is `PaintScene::draw_scene_texture(id, dest)` (`SceneBuilder` forwards it to `scene_texture`; see
CORE_ARCHITECTURE.md). `ExternalFrame` exposes only the frame's device, queue, encoder and frame
index — never its depth view or `set_depth_pre_cleared` — so a pass never shares the frame's depth
attachment and never owes the depth-clear rule; its composite is blended unless the pass opts in
with an `opaque` hint, which it alone vouches for: the engine never reads the texels, so an
unhinted texture pays the blend and forgoes depth occlusion of what lies beneath it. A `ShaderQuad`
and a texture-bus frame have no hint to give and are always blended
(`engine-scene-texture-always-blended` in LIMITATIONS.md).

The registry is process-wide, but binding state is per engine. Each engine has an
`ExternalPassDrain` (a `drain_id` from a process counter, the `DeviceHandle` generation as
`device_generation`, and the id-to-registration-serial map it has bound). Before any pass records,
the drain reconciles: an id gone from the registry, or re-registered under a new serial, is unbound
in *that* engine, so every surface clears its own stale binding with no shared unbind queue.
`SurfaceRenderer` builds a fresh drain with each fresh engine (every surface install). One
registration's `record` never runs concurrently (a per-registration lock, never nested with the
registry lock), so two live surfaces may share a pass without it tolerating re-entry. A pass reads
`ExternalFrame::drain_id()` and `device_generation()` to key per-surface, per-device resources.
`frame_index` is process-wide on surfaces and registry drains (one advance per drain that ran a
pass); on an explicit headless render it counts that renderer's own pass-running renders from 0. A
residual race remains in unwinding builds only: a panicking pass can record once more on a surface
that snapshotted it before retirement. `texture_bus` consumes a source's frame on whichever surface
drains first, so another surface keeps its last bound view until it is itself first to take a fresh
frame (LIMITATIONS `texture-bus-second-surface-keeps-a-stale-view`).

Headless rendering is deterministic by default: `HeadlessRenderer::render` runs no pass;
`render_with_passes(scene, spec, &[(SceneTextureId, Arc<dyn ExternalPass>)])` runs exactly those
(ids in the shader-program or texture-source namespaces and duplicate ids are refused; a panicking
explicit pass fails the render with `Err`); `render_draining_registry` drains the process-wide
registry instead, so passes registered by other tests in the same binary record against its device.
`frust-testing`'s `EngineOracle` has the same two methods. The facade re-exports the renderer as
`frust::gpu::headless::{HeadlessRenderer, HeadlessOptions, HeadlessSpec, HeadlessImage,
HeadlessMeta}` with the golden env-var names, so an app crate can golden-test its own pass.
`ExternalPassDrain`, `run_external_passes` and `run_explicit_external_passes` are `#[doc(hidden)]
pub` in `frust-render` solely for `frust-testing`.

## Key Types

| Type | Purpose |
|------|---------|
| `HeadlessRenderer` | Offscreen `frust-engine` renderer reused across renders (one adapter/device); verifies its resolved adapter/backend against an expectation before rendering and returns plain RGBA8 bytes, never a `wgpu` type; its output is premultiplied alpha |
