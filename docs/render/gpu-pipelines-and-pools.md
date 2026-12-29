# GPU Substrate: Pipelines, Pools and Encoding

The `frust-gpu` shader library, pipeline cache, scratch pools, staging ring, command buffer,
effects, headless target, diagnostics and lints.

Owning crates: `frust-gpu`

Read when: changing `ShaderLibrary`, a pipeline descriptor, `TexturePool`, `StagingRing`,
`CommandBuffer`, `TimestampRing` or the WGSL lints.

## GPU Substrate (`frust-gpu`, `frust-engine`)

### Module Structure (`frust-gpu`)

| Module | Responsibility |
|--------|-----------------|
| `frust-gpu::shader` + `frust-gpu::pipeline` | `ShaderLibrary` registers each WGSL source at start-up behind an opaque `ShaderId` without touching the device (`register_wgsl`) and creates its `wgpu::ShaderModule` on first use — exactly once, by whichever thread asks (the warm-up worker, the render thread, or a pool thread; a concurrent asker waits on the entry's in-flight once-cell), dropping the source afterwards; `insert_wgsl` and `compile_all` are the eager forms. `PipelineCache::warm_up_shaders(ids)` starts listed modules ahead of their first use on a short-lived pool (one thread per module, at most `available_parallelism` − 1, joined by `shutdown`/drop, nothing started after shutdown); `RenderPipelineDesc` packs its six axes — program, colour format, blend, depth/stencil, sample count and the optional explicit `wgpu::PipelineLayout` (an interned 8-bit field keyed by handle identity, `None` = wgpu's derived layout; a variant family whose members read different bindings names one shared layout so their bind groups stay interchangeable) — into a `u64` key so `PipelineCache::get_or_create` compiles a variant at most once — a request still queued on `PipelineCache::warm_up`'s worker is stolen and built inline rather than waited on (Impeller's eager-steal queue); `warm_up_done()` reports whether every listed variant is settled (built, or failed and left to its next request) and `wait_warm_up(timeout)` parks on the worker's `built` condvar until then, compiling and stealing nothing (under `perf-trace` the wait counts toward `take_resolve_wait`) |
| `frust-gpu::pipeline_cache` | Frames a persisted `wgpu::PipelineCache` blob with a magic tag plus adapter fingerprint before it reaches the unsafe `create_pipeline_cache`, rejecting a mismatched/foreign blob as "no cache"; the only copy of this framing (`frust-render` used to carry an identical one, kept in lockstep by a drift-guard test, and now re-exports this module instead) |
| `frust-gpu::pool` + `frust-gpu::arena` | `TexturePool` recycles per-frame scratch textures keyed on a 256-px-quantized extent, aged out after 60 unused frames — a size that keeps changing across a resize drag needs a longer window than a 2-frame one would give it — applying `wgpu::TextureUsages::TRANSIENT` only where `TierCaps::transient_saves_memory` says it helps; `HostBuffer` bump-allocates every small per-frame GPU upload into one buffer, flushed with a single `write_buffer` and reset at frame start, growing geometrically and never shrinking |
| `frust-gpu::staging` | `StagingRing`: `STAGING_SLOTS` (3: two frames in flight plus the one recording) persistently reused `MAP_WRITE \| COPY_SRC` buffers a frame writes its per-frame uploads into back to back and copies out of with `copy_buffer_to_buffer`/`copy_buffer_to_texture` inside the caller's own encoder, so the steady state creates no buffer (on native backends every `Queue::write_buffer` creates and tears down a staging buffer). A slot is created on first use at the next power of two of the frame's need (`MIN_SLOT_BYTES` 64 KiB up to `MAX_SLOT_BYTES` 32 MiB) and replaced by a larger one only while `Ready`; its re-map rides the caller's encoder (`CommandEncoder::map_buffer_on_submit`), so the caller's one submit is the slot's fence and the ring needs no hand-back from the submit site. A frame that finds every slot in flight, or needs more than a slot may hold, gets `None` from `begin` and takes queue writes — the same bytes by the other route; an encoder dropped unsubmitted leaves its slot `Abandoned`, replaced the next time it is picked. Backend-agnostic, web included (its web cost is unmeasured; the measured gains are Android Vulkan's); the slot policy is host-tested over a fake allocator and fence |
| `frust-gpu::encoder` | `CommandBuffer` wraps one `wgpu::CommandEncoder` under a single-submit borrowing contract: a caller records render passes and staged uploads only, never submits, and holds no borrow past return (glyph-atlas uploads are the one sanctioned exception, submitting their own encoder ahead of the scene pass). Two rules govern a caller sharing this encoder with the engine (see GPU seam below): (1) depth-clear ownership — whichever pass records first clears the shared depth attachment and every later pass loads it, with comparison (`LessEqual`), far plane (`1.0`) and extent agreed between the two; colour is not shared the same way, since the frame clears its own colour target unconditionally, so content that must stay visible is recorded after the frame rather than before it; (2) atlas uploads may submit their own encoder ahead of the scene pass — the one sanctioned exception to "never submits" |
| `frust-gpu::effects` | `ShaderEffects` — the GPU half of the shader-showcase feature: lazy per-program pipeline compilation seeded from the surface's persisted `wgpu::PipelineCache`, per-`(program, size)` offscreen target state, fullscreen-triangle pass encoding (`encode_pass`, which writes the draw's uniforms first), and age-based reap. The size-clamp/quad-placement policy that decides which `(id, size)` pairs a frame asks for is `frust-engine::effects::shader_quad`'s (see Module Structure (`frust-engine`) below) |
| `frust-gpu::headless` | `HeadlessTarget` is an offscreen `RENDER_ATTACHMENT \| COPY_SRC` target with no swapchain, for engine-seam tests and tooling; `read_back` strips wgpu's mandatory row padding so an arbitrary width reads back exact |
| `frust-gpu::diag` | `TimestampRing` — real per-pass GPU time via `timestamp_writes` at pass-boundary only (never `write_timestamp` inside an encoder/pass, unsupported on tile-based mobile GPUs); inert (`gpu_q=0`) unless the device actually carries `wgpu::Features::TIMESTAMP_QUERY` (a `perf-trace` build only, and only when the adapter offers it); a ring of independent slots so nothing on the frame path ever blocks on a map, a slot is resolved only after its frame's GPU work completes (`Queue::on_submitted_work_done`; `GpuFrameSpans::is_measured` separates an unmeasured span from a zero duration), and a refused frame calls `abandon_frame` rather than mapping its slot |
| `frust-gpu::lint` | WGSL-directory and pipeline-layout-descriptor scans enforcing the engine's downlevel design rules as design-rule tripwires, run against `frust-engine`'s own shader directory: `lint_wgsl_dir` enforces E1 (no compute), E2 (no storage buffers/textures) and E5 (no bit-manipulation intrinsics); `lint_pipeline_layout` enforces E6 (uniform buffer size) and E8 (bind-group, vertex-attribute and sample-count ceilings); `check_limits_against_webgl2` checks adapter limits for conformance (E7 texture dimension, E8). The other E-numbered rules are not lint-enforced here; E17 is `frust-engine`'s `tests/structure.rs` guard |

## Shader Source Contract

An app supplies only the fragment source of a `ShaderProgram`. `ShaderEffects` compiles it after a
fixed prelude (`VERTEX_PRELUDE`) that holds the fullscreen-triangle vertex stage, its `FrustVsOut`
output (`position`, `uv`) and a 48-byte uniform block bound as `frust_u`:

| Field | Type | Holds |
|-------|------|-------|
| `resolution` | `vec2<f32>` | The drawn rectangle's size in device pixels, never the larger pooled texture's |
| `time` | `f32` | Seconds, as the draw passed them |
| `_pad` | `f32` | Zero; aligns the array to 16 bytes |
| `params` | `array<vec4<f32>, 2>` | The draw's eight app values: value `i` is `frust_u.params[i / 4][i % 4]` |

- The entry point is `@fragment fn fs_main(in: FrustVsOut) -> @location(0) vec4<f32>`.
- The returned colour is read as premultiplied: multiply `rgb` by `a` for a translucent result.
- `params` is two `vec4`s because the uniform address space refuses the 4-byte stride of an
  `array<f32, 8>`. A new value is a uniform write, not a recompile.
- A source that fails to compile is logged as a warning (rate-limited) and skipped: its quads draw
  nothing, and what is behind them shows.
