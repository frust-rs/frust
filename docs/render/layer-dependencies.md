# Layer Dependencies and Dependency Seams

Which crates RENDER depends on, where `wgpu` and the text engine are confined, and the deliberate
public seams.

Owning crates: `frust-render`, `frust-gpu`, `frust-engine`, `frust-coretext`, `frust-text`,
`frust-text-raster`

Read when: adding a dependency to a RENDER crate or exposing a `wgpu` or `parley_engine` type from a
public API.

## Layer Dependencies

Both crates depend on `frust-scene` (CORE) for the `Scene`/`Command`/`GlyphRun` types — the stable
widget↔GPU seam neither crate may bypass. `frust-render` additionally depends on `wgpu`, and
unconditionally on `frust-engine` (the only renderer it contains) and `frust-gpu` (the
device/surface foundation, workspace-internal and unpinned like `frust-engine`) — neither is a cargo
feature, so every build of this crate carries both; `frust-text` depends on `parley_engine` (plus
`parlance`/`fontique` for types only). `kurbo` and `peniko` supply the geometry/color vocabulary
shared across both crates' public APIs and `frust-scene`'s. `frust-render` also depends on
`android_system_properties` on Android.

`frust-render` confines every `wgpu` type behind its own API except three deliberate seams:
`SurfaceRenderer::on_surface_created` and `SurfaceFactory::create_detached_surface` (the latter
`frust-gpu`'s, re-exported here) each take a raw `wgpu::SurfaceTarget` (the render-thread split's
surface-creation entry points — a shell must hand over a window either way); `external_pass`'s
`ExternalFrame` is the third, and the one that points outward rather than in — it hands a
caller-registered `ExternalPass` the frame's own `wgpu::Device`/`Queue`/`CommandEncoder` so a pass
can record its own work into the same encoder ahead of the scene (see GPU Seam above), unconditional
in this crate's public API regardless of the `gpu` feature below. Beyond those three, the only two
opaque wgpu wrappers that ever leave the crate are `DetachedSurface` and `DeferredPresent`, used for
cross-thread/cross-transaction handoff — a bare `wgpu::Surface` or `wgpu::Device` never does.
`DeviceHandle` is a fourth named exception, but stays behind this crate's own `gpu` feature rather
than the unconditional re-export, so a default build gains no new public symbol from it (see GPU
Seam above). `frust-text` mirrors this with no parley at all: `parley_engine` is named only by
`shape/` (and `oracle/` names no engine type), the seam between them is the `FontSelector` the
oracle answers, and the one public capability type is `RenderCapabilities` (what the renderer can
draw, filtering oracle candidates). `TextEditor` is the sole owner of UTF-16↔byte index conversion —
everything else in the crate works in byte offsets.

The scene-layer purity boundary these confinement rules enforce against `frust-scene`/`frust-core`
is a cross-unit rule; see [ARCHITECTURE.md](../ARCHITECTURE.md).

`frust-gpu` sits outside that graph: it depends on `wgpu`/`kurbo`/`peniko` only, not on
`frust-scene`/`frust-render`/`frust-text`. `frust-engine` depends on `frust-gpu` + `frust-scene` +
`frust-coretext`, plus `glifo` (exact-pinned) for glyph outline fetch/scale/cache —
`frust-engine::text` is its sole adapter onto that dependency (see above); nothing above RENDER
depends on `frust-gpu` (bar the facade's optional `gpu` seam) or `frust-engine` — the same
GPU-substrate layer boundary [ARCHITECTURE.md](../ARCHITECTURE.md) records at the cross-unit level.

`frust-coretext` is a leaf with no `frust-*` dependency: `kurbo`, `peniko` and, on Apple targets,
`objc2-core-foundation`, `objc2-core-graphics` and `objc2-core-text`. `frust-engine` and
`frust-text-raster` depend on it.
