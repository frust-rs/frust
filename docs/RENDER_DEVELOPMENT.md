# Frust - RENDER Development

Version pins owned by the RENDER unit (`frust-render`, `frust-text`, `frust-text-raster`). Shared
prerequisites, the GPU smoke gate, the non-default-feature test commands, and the version-pin
*policy* live in [DEVELOPMENT.md](DEVELOPMENT.md); the unit's design lives in
[RENDER_ARCHITECTURE.md](RENDER_ARCHITECTURE.md).

Detail lives in topic files under `docs/render/`; each opens with its purpose, owning crates and a
"Read when" line.

## Version Pins

- [version-pins.md](render/version-pins.md) — the `wgpu`, `image`, `vello_common`/`glifo`, `skrifa`, mobile-large, `vello_cpu` (`frust-text-raster`) and `parley_engine` rows, and the backend-routing note. Read when touching a pin.

## Engine

- [engine-knobs.md](render/engine-knobs.md) — the engine is an unconditional dependency; `perf-trace`. Read when toggling an engine feature.

## Instrumentation (render path)

- [render-path-instrumentation.md](render/render-path-instrumentation.md) — GPU timestamps, refusal injection, first-frame warm-up, the `frust-perf enc` line, device A/B recipes. Read when measuring.
- [engine-knobs.md](render/engine-knobs.md) — the `FRUST_ENGINE_*` knob table. Read when adding or flipping a knob.
- [browser-gate.md](render/browser-gate.md) — the WebGL browser gate. Read when running `wasm_goldens`.

## GPU Substrate (`frust-gpu`, `frust-engine`)

- [gpu-tests.md](render/gpu-tests.md) — `frust-gpu` arms, ExternalPass suites, downlevel lints. Read when running `frust-gpu` tests.
- [engine-tests.md](render/engine-tests.md) — `frust-engine` arms, goldens, `perf-trace` islands, lean check. Read when running `frust-engine` tests.

## Golden / Oracle Tests

- [golden-tests.md](render/golden-tests.md) — CPU-arm gate, filter goldens, iOS Simulator engine gate. Read when isolating a golden gate.
- [gate-records.md](render/gate-records.md) — dated device results for the text rasteriser.

## See Also

- [DEVELOPMENT.md](DEVELOPMENT.md) — prerequisites, build/run/test gates, version-pin policy
- [RENDER_ARCHITECTURE.md](RENDER_ARCHITECTURE.md) — the unit's design, incl. the render-path
  data flows the knobs above switch between
