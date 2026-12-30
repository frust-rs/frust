# Frust - RENDER Architecture

## Overview

RENDER covers six crates that turn a display list and styled text into pixels: `frust-render` and
`frust-text` below, plus `frust-gpu` and `frust-engine` (see GPU Substrate), `frust-text-raster`,
a CPU text rasteriser with no GPU dependency, and `frust-coretext`, the CoreText outlines of
`hvgl`-only fonts for both renderers. `frust-render` is the
wgpu GPU backend that presents the renderer-agnostic `frust-scene` display list to a window surface,
driving the frust-owned `frust-engine` strip renderer (the only renderer this crate contains — see
GPU Substrate below) and owning the render-path decision, the engine's adapter capability gate, and
per-surface fragment-shader effects. `frust-text` is frust's own text stack — a font oracle (per-OS
fallback), a shaping driver over `parley_engine`, frust's line layout and its own editor — behind a
renderer-agnostic API (`TextContext`/`TextStyle`/`TextLayout`) producing `frust-scene` `GlyphRun`s,
plus the `TextEditor` engine the platform IME bridges drive. `frust-render` and `frust-text` keep
their heavy engine dependencies (`wgpu`, `parley_engine`) out of their public surface so the GPU and
text backends stay swappable.

See [ARCHITECTURE.md](ARCHITECTURE.md) for how RENDER relates to the other units.

The unit is documented as an index (this file) plus topic files in `docs/render/`. Each topic file
opens with its purpose, owning crates and a "Read when" line; read only the one your task touches.

## Module Structure

Each module is a row in the Module Structure section of the topic file for its subject:

- [render-surface-and-present.md](render/render-surface-and-present.md) — `frust-render::{context,renderer,overlay,tier}`. Read when changing the render thread, the render-path decision or overlay surfaces.
- [external-passes-and-texture-bus.md](render/external-passes-and-texture-bus.md) — `frust-render::{headless,external_pass,texture_bus}`. Read when changing external passes, the texture bus or headless rendering.
- [gpu-device-and-surface.md](render/gpu-device-and-surface.md) — `frust-render::native_import`. Read when changing a native importer (the `frust-gpu` modules are under GPU Substrate).
- [text-shaping.md](render/text-shaping.md) — `frust-text::{context,oracle,shape,locale,style}`. Read when changing font fallback, shaping or the styling vocabulary.
- [text-layout-and-editor.md](render/text-layout-and-editor.md) — `frust-text::{layout,editor}`. Read when changing layout geometry or `TextEditor`.
- [text-rasterize.md](render/text-rasterize.md) — `frust-text-raster`: a styled string to RGBA pixels on the CPU. Read when drawing text into an image.

## GPU Substrate (`frust-gpu`, `frust-engine`)

`frust-gpu` is the `wgpu` substrate (devices, surfaces, pipelines, pools); `frust-engine` is the
stateless-per-frame strip renderer built on it. Both document here, in these topic files. On Apple targets every surface configure commits its Core
Animation transaction (`configure_committed`): wgpu's Metal configure enrols the layer in the calling
thread's implicit transaction, and a thread with no run loop never commits it.

- [gpu-device-and-surface.md](render/gpu-device-and-surface.md) — `frust-gpu` caps, import, context, lifecycle, surface, texture; the Design Rule. Read when changing the device or surface foundation.
- [gpu-pipelines-and-pools.md](render/gpu-pipelines-and-pools.md) — `frust-gpu` shaders, pipelines, pools, staging, encoder, effects, diagnostics, lints; the Shader Source Contract. Read when changing GPU resource handling or writing a fragment shader.
- [engine-scene-compiler.md](render/engine-scene-compiler.md) — `frust-engine` compile, validation, parallel strips, clip, cull, layers. Read when changing how a `Scene` becomes strips.
- [engine-glyph-lowering.md](render/engine-glyph-lowering.md) — `frust-engine::text` and `hvgl`. Read when changing glyph lowering or the atlas policy.
- [engine-caches-and-atlas.md](render/engine-caches-and-atlas.md) — gradient, retained-page, image and atlas residency, GPU layouts. Read when changing resident engine state.
- [engine-renderer.md](render/engine-renderer.md) — `EngineRenderer`, present passes, diagnostics, depth and target pools, the structural guard. Read when changing the prepare/encode contract.
- [engine-pipelines-and-schedule.md](render/engine-pipelines-and-schedule.md) — render states, `Schedule`, filters, backdrops, shader quads. Read when changing passes or filters.
- [external-passes-and-texture-bus.md](render/external-passes-and-texture-bus.md) — GPU Seam (`frust::gpu`). Read when changing the facade `gpu` seam or `ExternalPass`.

## Layer Dependencies

[layer-dependencies.md](render/layer-dependencies.md) — crate dependency edges, `wgpu` confinement and the deliberate public seams. Read when adding a dependency or exposing a `wgpu` type.

## Data Flow

Each flow sits in the Data Flow section of the topic file that owns it:

- [engine-renderer.md](render/engine-renderer.md) — scene to submit, partial repaint (NO-GO). [render-surface-and-present.md](render/render-surface-and-present.md) — render-path arms, refusal, `SurfaceAlphaRequest`, `engine_support`.
- [engine-caches-and-atlas.md](render/engine-caches-and-atlas.md) — retained layers. [engine-scene-compiler.md](render/engine-scene-compiler.md) — dashed strokes, per-corner blur, measured non-strip experiments.
- [engine-pipelines-and-schedule.md](render/engine-pipelines-and-schedule.md) — `Command::ShaderQuad`.
- [text-shaping.md](render/text-shaping.md) — text shaping, rich layout, font registration. [text-layout-and-editor.md](render/text-layout-and-editor.md) — layout geometry, editor events.

## Key Types

Each key type is a row in the Key Types section of the topic file that owns it; search the directory
for the type name. Surface and capability types: `render-surface-and-present`; `HeadlessRenderer`:
`external-passes-and-texture-bus`; `SurfacePhase` and friends: `gpu-device-and-surface`; scene geometry:
`engine-scene-compiler`; text types: `text-shaping`, `text-layout-and-editor`.
