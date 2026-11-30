# Engine Encode and GPU on Two Phones

The before-numbers captured on a Pixel 4a class and a Pixel 4 class phone for the S1-S7 scenarios.

Owning crates: `frust-engine`, `frust-render`, `benchmarks/harness`

Read when: comparing an encode, upload or first-frame change against the original per-phone tables.

## Engine encode and GPU on two phones

Before-numbers for the frust-fast plan, captured 2026-10-13 from `feature/frust-fast-p0` (eff23e65)
with the protocol profile APK (`FRUST_TRACE_RAW=1`), `benchmarks/harness/run.sh <sN> --runs
12 --duration 30` (first two runs discarded; S3 at 4x20). Columns: harness total p50 / p95,
`submit_us` p50, `gpu_main_us` p50 / p95 (ms); enc medians over the kept 60-frame windows for walk /
glyphs / upload / replay / instances (us); draws / strips / alphas. Airplane mode off and USB
charging on both phones (identical across rows).

Pixel 4a class (Adreno 618, 1080x2340 @ 60 Hz):

| Scenario | total p50 / p95 | submit p50 | gpu_main p50 / p95 | walk / glyphs / upload / replay / instances | draws / strips / alphas |
|---|---|---|---|---|---|
| S1 | 33.52 / 35.04 | 16.16 | 32.70 / 33.16 | 11536 / 6570 / 649 / 1016 / 362 | 536 / 14,788 / 494,448 |
| S2 | 19.18 / 21.30 | 7.08 | 17.00 / 17.42 | 3480 / 2783 / 456 / 0.7 / 293 | 797 / 11,736 / 283,920 |
| S3 | 13.56 / 16.26 | 5.97 | 10.35 / 11.03 | 1874 / 1640 / 399 / 0.8 / 130 | 356 / 4,981 / 115,744 |
| S4 | 12.89 / 13.85 | 5.18 | 7.21 / 7.78 | 695 / 315 / 311 / 0.8 / 43 | 46 / 1,056 / 26,832 |
| S5 | 33.31 / 37.01 | 6.05 | 26.27 / 26.68 | 1889 / 183 / 470 / 0.9 / 102 | 31 / 3,050 / 84,512 |
| S6 | 13.95 / 17.55 | 7.28 | 13.02 / 14.46 | 3382 / 3072 / 380 / 0.8 / 268 | 512 / 8,925 / 216,120 |

Pixel 4 class (Adreno 640, 1080x2280 @ 90 Hz; S1 ran warm — the phone sat at 38.8-39.6 C past the
gate's 120 s wait and its per-run frame count fell from 2650 to 2050, so the cool-phone S1 figure is
the spike's 10.96):

| Scenario | total p50 / p95 | submit p50 | gpu_main p50 / p95 | walk / glyphs / upload / replay / instances | draws / strips / alphas |
|---|---|---|---|---|---|
| S1 | 14.18 / 16.52 | 13.77 | 11.15 / 11.38 | 10978 / 8804 / 316 / 1036 / 166 | 525 / 14,076 / 474,320 |
| S2 | 8.74 / 9.91 | 6.15 | 8.00 / 9.24 | 2669 / 2126 / 399 / 0.3 / 224 | 796 / 11,336 / 281,336 |
| S3 | 6.04 / 11.54 | 4.99 | 5.02 / 5.91 | 1691 / 1490 / 296 / 0.4 / 122 | 355 / 4,993 / 113,856 |
| S4 | 4.41 / 4.99 | 3.88 | 2.02 / 2.21 | 624 / 297 / 244 / 0.3 / 39 | 45 / 1,025 / 27,696 |
| S5 | 6.32 / 12.60 | 4.92 | 8.54 / 8.82 | 1840 / 129 / 586 / 0.3 / 72 | 30 / 3,001 / 92,448 |
| S6 | 7.21 / 7.84 | 5.90 | 7.32 / 9.46 | 2373 / 2192 / 347 / 0.2 / 187 | 508 / 8,918 / 224,352 |

Cold start (S7, `first_frame_presented` medians): Pixel 4a 211 ms of which
`first_submit_pipeline_wait` 118, encode 6, queue 3; Pixel 4 172 ms of which pipeline wait 92,
encode 5, queue 2. On both phones the pipeline cache is persisted at 328 B about 70 ms after surface
install with zero warm-up pipelines finished, and the second launch loads the same 328 B (the
after-warm-up blob is in the close-out section). S1's atlas (re-captured at 9e510235 with
`glyph_misses` on the production path, 6x30 s, first two runs discarded): every drawn glyph is
atlas-resident (`glyph_draws == atlas_glyphs`: 466 on the Pixel 4a, 458 on the Pixel 4), yet per
60-frame window the Pixel 4a replays on 37 frames with 66 misses and 69 evictions and the Pixel 4 on
40 frames with 81 misses and 93 evictions, and nothing is refused. Replay is gated on misses, so the
miss count is the number to beat (1.8-2.1 per replaying frame, roughly equal to evictions). The
misses were sibling subpixel buckets of on-screen glyphs aging out and being re-rasterised; keeping
the siblings took them to zero (close-out section). Pixel 4 S1 re-captured cool (32.7 C start):
p50 11.66 / p95 15.44 ms, drifting to 35 C by run 6. Thread sample during S1: main, `RenderThread`
and both `frust-reactive` threads at nice -10, `frust-render` at nice -4.
