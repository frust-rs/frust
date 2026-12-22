# Engine Build Wiring and FRUST_ENGINE_* Knobs

How the engine is wired into `frust-render` and the environment knobs `frust-gpu`/`frust-engine`
read.

Owning crates: `frust-engine`, `frust-gpu`, `frust-render`

Read when: toggling an engine feature for an A/B, adding a `FRUST_ENGINE_*` knob, or wondering why a
`--define` will not switch an arm.

## Engine

`frust-engine`/`frust-gpu` are plain, unconditional dependencies of `frust-render`
(`crates/frust-render/Cargo.toml`) — not a cargo feature. `frust-engine`'s strip pipeline is the
only renderer this crate contains, so every build of `frust-render`, `--no-default-features`
included, is an engine build; the facade carries no forwarding feature for it either, since there is
no longer a choice to forward. `perf-trace` remains an ordinary opt-in feature (gates the
`FRUST_TRACE`-driven probe log lines plus, through `frust-gpu`'s own `perf-trace` row, the device's
`TIMESTAMP_QUERY` request).

## Instrumentation (render path)

**`FRUST_ENGINE_*` knobs (`frust-gpu`/`frust-engine`-owned, distinct from the GPU-timestamps row
above):**

| Variable | Purpose | Status |
|---|---|---|
| `FRUST_ENGINE_NO_DEPTH` | Disables the engine's depth attachment/test (`config::depth_disabled`); the two draw passes collapse into one blended painter-order pass. | Wired |
| `FRUST_ENGINE_NO_ATLAS` | Routes every glyph/image atlas resolution to a logged skip instead. | Wired |
| `FRUST_ENGINE_ATLAS_SIZE=<W>x<H>` | Overrides the tier-chosen per-layer atlas extent (e.g. `2048x2048`); runtime wins over compile-time. The override is budgeted against the resolved tier (`mobile`, `mobile_large` at 64 MiB, or `desktop`), so the layer count follows the tier's byte total. | Wired |
| `FRUST_ENGINE_UBER_PROGRAM=1` | Draws every strip run with the whole (Uber) program: nothing is split into paint-class runs and no class program is warmed — the paint-class A/B off-arm. `EngineRenderer::set_uber_program` is the programmatic counterpart. | Wired |
| `FRUST_ENGINE_RUN_SPLIT_MIN=<n>` | Shortest class run worth a pipeline switch (`config::run_split_min`); shorter runs merge into Uber. Default 16, measured on a Pixel 4a; runtime wins over the compile-time define. `EngineRenderer::set_run_split_min`. | Wired |
| `FRUST_ENGINE_NO_PASS_MERGE=1` | Records the clear and the opaque strips as passes of their own ahead of every round, and every surface round in a pass of its own, instead of the one-pass surface opening. `EngineRenderer::set_pass_merge` is the programmatic counterpart; `last_frame_passes` shows which arm a frame took. | Wired |
| `FRUST_ENGINE_IMAGE_SAMPLER` | On by default: bilinear atlas images use the hardware sampler program family. `0` or `false` selects the manual four-`textureLoad` family, pixel-identical to the engine before the sampler. Read once per process; `EngineRenderer::with_image_sampler` picks per renderer. `engine_goldens` are meant to run in both arms; the WebGL2 `wasm_goldens` re-run with the sampler family as default is still owed. | Wired |
| `FRUST_ENGINE_DOWNLEVEL=1` | Rehearses the WebGL2/GLES3.0 limit ceiling (`downlevel_webgl2_defaults()`) against a desktop adapter — `frust-gpu`'s `TierCaps`/device-request path only (see GPU Substrate below). A real browser measurement now exists too (`examples/web-spike/RESULTS.md` §§ 16-17): Chrome WebGL2 (`Backend::Gl`/ANGLE) renders shapes, shaped text, images, gradients, blur and layers pixel-correct against the same Chrome WebGPU arm, once the atlas stated its view dimension (`texture_binding_view_dimension` is `D2Array`, which is what selects the GL array target, so the atlas may be one layer). | Wired |
| `FRUST_ENGINE_NO_GLYPH_QUADS=1` | Draws a cached atlas glyph the general way (one image record and one generated rectangle per glyph) instead of as a `PaintClass::Glyph` quad — the glyph-quad off-arm. `SceneCompiler::set_glyph_quads` is the per-compiler counterpart. | Wired |
| `FRUST_ENGINE_NO_GLYPH_RUN_CACHE=1` | Disables the resident glyph-run cache, so every run goes through `glifo`'s per-glyph probe again (quads stay on unless also switched off). `SceneCompiler::set_glyph_run_cache`; `resident_glyph_run_count` reports the population. | Wired |
| `FRUST_ENGINE_NO_PARALLEL=1` | The sequential strip walk: no planning pass, no helper thread — the parallel-walk off-arm and its revert path. Wins over the two knobs below. `SceneCompiler::set_parallel_workers(1)` per compiler. | Wired |
| `FRUST_ENGINE_PARALLEL_WORKERS=<n>` | Threads generating a frame's strips, the walk included; default 3, capped by `available_parallelism`; `0` or unparsable is no override. `SceneCompiler::set_parallel_workers` (capped at `MAX_PARALLEL_WORKERS` 8 rather than the machine). | Wired |
| `FRUST_ENGINE_PARALLEL_MIN_COST=<n>` | Planned-cost threshold below which no helper is spawned; default `DEFAULT_PARALLEL_MIN_COST` (8000, measured on the Pixel 4a — a spawn+join costs about 130 us there). `0` hands every planned frame to the helpers, which is how the goldens are run through them. `SceneCompiler::set_parallel_min_cost`. | Wired |
| `FRUST_ENGINE_NO_STAGING_RING=1` | Sends every per-frame upload (coverage, encoded paints, instances, viewport and page uniforms) through `queue.write_buffer`/`write_texture` again instead of the staging ring (`config::staging_ring_disabled`, logged once as `frust-engine staging ring: off (FRUST_ENGINE_NO_STAGING_RING)`) — the ring's off-arm and the escape hatch for a driver that mishandles the copies; the enc line's `staged_bytes` and staging counts then read zero. `EngineRenderer::set_staging_ring` is the per-renderer counterpart. | Wired |
| `FRUST_ENGINE_NO_LAYERS` | The engine-side retained-pages kill switch: the compiler records no `RetainedBracket` and lowers every `PushRetained` inline, so the store and the resident-key ledger stay empty and no `DrawRetained` is ever emitted. The widget-side switch is `FRUST_NO_RETAINED_LAYERS` ([CORE_DEVELOPMENT.md](../CORE_DEVELOPMENT.md)). | Wired |
| `FRUST_ENGINE_RETAINED_BUDGET_MB=<n>` | Whole MiB overriding the adapter-tier budget of the retained-page store (`cache::retained`); unset, empty or non-numeric is no override, `0` refuses every bracket (retains nothing). | Wired |
| `FRUST_ENGINE_NO_POOL` / `FRUST_ENGINE_MAX_TEX=<n>` | Parsed and cached (`crates/frust-engine/src/config.rs`) but consulted by nothing yet — reserved for the resource-pool/texture-ceiling subsystems that will read them. | Reserved (no effect) |

Every `FRUST_ENGINE_*` knob is read once per process and cached (`config.rs`'s `OnceLock` readers;
`FRUST_ENGINE_DOWNLEVEL` in `frust-gpu`'s `caps.rs`). A runtime variable wins over the build-time
`option_env!` value a `frust build --define` bakes in, except for `FRUST_ENGINE_DOWNLEVEL`: it is on
when either half is set to anything but `0`, so a runtime `0` cannot switch a baked-in value off. No
knob can be toggled after the first read — a per-renderer or per-compiler A/B uses the programmatic
counterpart named in its row. A `--define` left in a build is the trap to check when an arm will not
switch.

Each follows `FRUST_TRACE`'s compile-time-`option_env!`-or-runtime-`std::env::var` shape, runtime
winning (`FRUST_ENGINE_DOWNLEVEL` aside, see above).
