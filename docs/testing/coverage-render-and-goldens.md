# Current Coverage: Render Path, Golden Corpus and Gallery

The real-GPU smoke and `ExternalPass` tests, the `frust-testing` corpus and comparator, and the
gallery gates.

Owning crates: `frust-render`, `frust-gpu`, `frust-engine`, `frust-testing`, `examples/gallery`,
`examples/web-gallery`

Read when: adding a render or golden test, running the ignored GPU arms, or touching the widget
snapshot generator.

## Current Coverage

- `crates/frust-render`: render-path selection, the engine's adapter capability gate, and
  adapter-workaround tests. `crates/frust-gpu`: device/surface lifecycle and pipeline-cache tests.
  `crates/frust-engine`: scene-to-strip compile tests.
- `crates/frust-render/tests/gpu_smoke.rs`: ignored real-GPU offscreen render/readback smoke tests
  over `frust_render::HeadlessRenderer` (`crates/frust-render/src/headless.rs`), engine-backed. Its
  `#[ignore]` GPU siblings cover `ExternalPass`: `external_pass.rs` (per-engine unbind,
  never-concurrent record, `drain_id` / `device_generation`) and `headless_external_pass.rs`
  (explicit and registry-draining renders, per-renderer frame numbering, reserved-id refusal);
  `crates/frust-testing/tests/engine_external_pass.rs` covers `EngineOracle`'s pass methods. Run
  with `-- --ignored --test-threads=1`. `crates/frust-testing/tests/scene_texture_hints.rs` holds
  three ignored parity cases through `EngineOracle::render_with_passes`, compared exactly with
  `CpuOracle`: an unhinted texture at 1:1 on a whole-pixel offset equals `Command::Image` of the
  same pixels; a `Nearest` hint at 4x equals a CPU-side 4x nearest-replicated copy drawn as an image
  at 1:1 (the oracle has no sampling choice); an `opaque` hint on an opaque texture changes routing,
  not colour. `crates/frust-engine/tests/scene_texture.rs` pins the hints at the engine (nearest
  magnification, the opaque pass, a same-extent rebind dropping the held plan), and
  `crates/frust-render/tests/texture_bus.rs` covers `SourceFormat::Bgra8` read-back order and
  `UpdateRegion` (a partial write, a refused region before any full frame, a format change).
  Verified on Vulkan (NVIDIA T400) and Metal (Apple M4).
- `crates/frust-testing`: the versioned golden corpus and comparator — a renderer-agnostic
  `SceneRenderer` pair (`CpuOracle` over the `vello_cpu` 0.2.0 pin, a normal dependency of
  `frust-testing`, `EngineOracle` over `frust-gpu`'s `HeadlessTarget`), a 4-channel diff with a
  separate alpha threshold and 1-px eroded-interior mask, triptych/JSON failure artifacts under
  `target/frust-testing/`, and the committed `testing/goldens/cpu/` class (unit, adversarial,
  widget, page, and text cases, incl. `examples/material3-demo`'s standalone page goldens). The
  adversarial corpus also has an `#[ignore]`d real-GPU arm in
  `crates/frust-testing/tests/adversarial.rs`: every `adv-*` case through `EngineOracle` (no panic,
  no validation error, a rendered/refused/CPU-only outcome per case) plus the `adv-5k-layers`
  bounded-memory assertion on the engine path; it commits no golden. Run it with
  `WGPU_BACKEND=vulkan WGPU_ADAPTER_NAME=T400 FRUST_GOLDEN_EXPECT_ADAPTER=T400 cargo test -p
  frust-testing --locked --test adversarial -- --ignored --test-threads=1`.
- `examples/gallery` (package `frust-gallery`): a hand-authored widget/page case registry, a
  dev-only root workspace member shared by the website's static snapshot generator and the browser
  gallery below. `crates/frust-testing`'s `widget-snapshots` bin walks it through the CPU oracle to
  a light/dark PNG plus `manifest.json` per case — a documentation-asset generator, not a golden
  class (no committed baseline, no promotion); its `--check` mode re-renders and byte-compares,
  proving same-host determinism only. Run via `scripts/widget-snapshots.sh`.
- `examples/web-gallery`: the frust.dev website's live-preview app, rendering the same
  `examples/gallery` case registry in-browser via `frust build web --release`.
  `scripts/ci/web-smoke.sh` (the `web-smoke` CI job) boots it in headless Chrome on the default and
  `arm=webgl` URLs and fails on any panic or missing `wasm module initialized` line; CI (strict
  mode) also requires the render surface online. It proves boot + first surface, not pixels: the
  `frust-testing` `webgl` golden suite below stays the manual pixel gate, and the README's "Browser
  verification" section the manual procedure ("Binary size" holds the artifact measurement,
  deliberately not restated here). The job depends on the runner image's Chrome and a
  sha256-verified wasm-bindgen download, so a failure whose logs show neither a panic nor a missing
  `wasm module initialized` line is an environment flake — re-run before investigating. Its sibling
  gate `scripts/ci/wasm-time-check.sh` is described in
  [compile-and-manual-gates.md](../development/compile-and-manual-gates.md).
