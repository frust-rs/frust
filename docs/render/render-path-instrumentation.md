# Render-Path Instrumentation and Device A/B

The render-path trace variables, the `frust-perf enc` line and the recipes for measuring on devices.

Owning crates: `frust-render`, `frust-engine`, `frust-shell-common`

Read when: reading GPU timestamps or a `frust-perf enc` line, injecting a refusal, or running a
two-phone A/B capture.

## Instrumentation (render path)

The render-path environment variables, split out of [DEVELOPMENT.md](../DEVELOPMENT.md)'s
Instrumentation table (which keeps the cross-unit ones and points here for this one). Follows
`FRUST_TRACE`'s compile-time-or-runtime parsing shape — a compile-time `option_env!` define or a
runtime env var, resolved once and cached.

| Variable | Purpose | Default |
|---|---|---|
| GPU timestamps (`gpu_q`, `gpu_prepass_us`/`gpu_main_us`/`gpu_composite_us`/`gpu_blit_us` — `FRUST_TRACE_RAW`'s v4 fields) | Real per-pass GPU time via pass-boundary `timestamp_writes` (`wgpu::Features::TIMESTAMP_QUERY`) (`frust_gpu::diag::TimestampRing`, spans named by `frust_engine::diag::EngineSpan`). `gpu_q=1` only on a `perf-trace` build whose adapter actually offers the feature; every other case — no `perf-trace`, no adapter feature, or a frame ahead of the ring's first completed readback (readings lag up to `RING_FRAMES` = 4 frames; a frame whose Main span has no valid pair — its only pass drew nothing, `GpuFrameSpans::is_measured` false — counts too) — reports the ordinary `gpu_q=0`, not a failure; a refused frame abandons its ring slot rather than mapping it. Full raw-line field format: `benchmarks/PROTOCOL.md`. | `gpu_q=0` (no reading) |
| `FRUST_RENDER_INJECT_REFUSAL` = `plan:N` \| `record:N` | Fault-injection knob for the device gate: refuses every Nth (N >= 1) frame reaching that stage, `plan` before acquire (`Skipped`, the last frame persists) and `record` after it (the backstop frame presents). Compile-time define or runtime env var; a non-empty runtime value wins; unset, empty or unparsable is off, and an unparsable value warns once. Honoured in release builds too, so never bake it into a shipped build. Injected refusals are logged and reported as `injected by FRUST_RENDER_INJECT_REFUSAL`; read the outcome from `SurfaceRenderer::engine_refusals() -> EngineRefusalReport` (`#[non_exhaustive]`: `count` over both stages and every surface the renderer held, `first_reason` latched, `last_reason` following the most recent refusal). | off |
| `FRUST_FIRST_FRAME_WARM_UP` = `steal` \| `await` \| `finish` | How the first frame after each surface install meets the engine's pipeline warm-up (`frust-render`'s `FirstFrameWarmUp`, one setting for every shell, logged once per process): `steal` requests only what the frame draws, `await` waits up to 1 s for the worker to build the whole list, `finish` builds the rest of the list on the render thread. Compile-time define or runtime env, a non-empty runtime value winning; an unknown value warns and keeps the default. `await` and `finish` are diagnostics — they make the first frame pay the whole list (see [PERFORMANCE_BASELINES.md](../PERFORMANCE_BASELINES.md) § Engine close-out per device) and widen the window Android's 2 s surface-destroy barrier has to cover. | `steal` |

On Adreno the measured `gpu_main` moves with the governor's DCVS clock choice, so A/B GPU work with
the kgsl `gpuclk`/`gpubusy` counters beside the timing (readable on the Pixel 4a, not the Pixel 4);
see [PERFORMANCE_BASELINES.md](../PERFORMANCE_BASELINES.md) § Engine close-out per device.

**Refused frames in the trace.** The raw line (`FRUST_TRACE_RAW`, format v5) ends with
`refused=0|1`, `1` when `engine_refusals().count` advanced across that frame; it is independent of
`skipped`, and a line without the token reads as not refused. The `frust-perf frame` summary line
carries `refused=<count>` beside `skipped=`, and the devtools `FrameStats` message carries an
optional `refused` (omitted when false). The in-app summary leaves refused frames out of the
duration percentiles but still counts them in `over_60hz` / `over_120hz`;
`benchmarks/harness/stats.py` leaves them out of both, and the TUI and MCP timing summaries do not
yet leave them out of anything (field detail: `benchmarks/PROTOCOL.md`). A refusal is logged in full
for the first five, then once as a suppression notice naming the running total, then as a warn-level
summary at most once per 2 seconds while refusals continue: the count since the last summary, the
running total and the first 160 characters of the latest reason. The summary fires only from a
refusal, so the tail of a streak that ends inside a window is not logged; read `refused=` or
`engine_refusals()` for the total.

**The `frust-perf enc` line** (`perf-trace` only, one per 60 frames): a `<phase>_us` median per
`CompileSpans`/`EncodeSpans` column plus `total`, then the counts in `ENCODE_TRACE_COUNTS` order —
`draws strips alphas glyph_draws atlas_glyphs` (medians), `replays dirty_pages atlas_refused
glyph_misses glyph_evicted` (window sums), `run_keys` (median), `staged_bytes` (median, zero on the
queue-write route) and `staging_busy staging_too_large staging_buffers bind_groups` (window sums of
per-frame deltas; a steady frame adds nothing to any of the four), then `hvgl_atlas_draws
hvgl_outline_fallbacks` (medians: the PingFang route's atlas-drawn and outline-filled glyphs per
frame; zero off Apple), then `hvgl_variation_mismatches hvgl_variation_unverified` (cumulative
`SceneCompiler` counters, the newest row's value, so a rise between lines is the span's change) and
`hvgl_unavailable` (the frame's `CompiledFrame::hvgl_unavailable_glyphs`, a window median). A
non-zero `staging_busy` or `staging_too_large` counts frames the ring refused, which then took queue
writes. The first frame's `submit` is split on the startup line into `first_submit_pipeline_wait`,
`first_submit_encode` and `first_submit_queue` durations (`frust-shell-common::perf`). On the engine
arms `encode_us` holds the scene copy plus the engine plan (compile, retained-store decisions,
schedule, texture-ceiling checks) and `submit_us` keeps paint resolution, recording, submit and
present (plus the CPU time of a re-plan when `encode_prepared` finds the held plan missing or
stale), so the first-submit breakdown's encode part no longer includes the plan. Acquire
`Timeout`/`Occluded` runs reconfigure the swapchain at `frust_gpu::lifecycle::MAX_TRANSIENT_SKIPS`
(3); count a reconfigure there, not a frozen surface, when reading a stalled-acquire trace.

**Two-phone capture recipe.** Build the protocol profile APK with `--define FRUST_TRACE_RAW=1` (add
`FRUST_NO_RENDER_THREAD=1` for the inline path, a knob's define for an A/B arm), start each phone
unlocked and below 34 C (`run.sh` keeps the screen awake with `svc power stayon true` but cannot
dismiss a keyguard), then run `benchmarks/harness/run.sh <sN> --app frust --device <serial> --runs
12 --duration 30` (S3 `--runs 4 --duration 20`, S7 `--runs 12 --duration 20`), discard the first two
runs (one for S3), and read the enc columns as medians over the kept runs' 60-frame windows, with
clocks unpinned and the charging state noted. The per-device results are in
[PERFORMANCE_BASELINES.md](../PERFORMANCE_BASELINES.md).

**Adaptive-refresh devices can demote an untouched session's refresh class mid-A/B.** An Android
`DisplayModeDirector` can drop an idle/cheap-frame cell to 60 Hz while a heavier arm self-promotes
to its panel's peak rate, so an unpinned tier A/B measures the display-policy decision, not the
render tier — pin `min`/`peak_refresh_rate` for the cell under measurement (`adb shell settings put
system min_refresh_rate <hz>` / `peak_refresh_rate <hz>`, restored after) and verify the
Choreographer period in the raw logs; the measured before/after is in the retired Phase-7 A/B
section of `benchmarks/RESULTS.md` (git history, `git show f64be636:benchmarks/RESULTS.md`).
