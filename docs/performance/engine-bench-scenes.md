# Engine Bench Scenes

The three phone-shaped `frust-engine` bench scenes, their commands and the recorded host numbers.

Owning crates: `frust-engine`, `frust-text`, `frust-scene`

Read when: running `cargo bench -p frust-engine`, or comparing an encode or compile change against
the host rows.

## Engine bench scenes

`crates/frust-engine/benches/` carries three phone-shaped scenes recorded straight through
`frust_scene::SceneBuilder` (never the bench app) and compiled at 1080x2340 by a long-lived
`SceneCompiler`: `s1_like` (60 radial-gradient circles at 0.7 to 0.3 alpha with a 0.6-alpha 2 px
stroke, moved every iteration, plus 120 short glyph runs), `s6_like_cached` (one 2,009-glyph
paragraph at 18 px, laid out once, re-emitted unchanged) and `s6_like_rebreak` (the same paragraph,
wrap width alternating between 1000 and 760 px per iteration, re-break untimed), `s5_like` (nine
256x256 RGBA images magnified into 1064x256 rows under a rect clip, same images every iteration).
Text is shaped once with `frust-text` through a `TextContext` whose fallback chain is the host's
font collection: the bundled `testing/fonts` Latin subset covers only `H e l o`, space, comma and
`é`, so the `s6_like` paragraph shapes most of its glyphs against a host fallback face and those two
rows are host-dependent, not a best-case atlas (`s1_like`'s short runs stay on the subset).
Commands: `cargo bench -p frust-engine -- --quick` times `scenes_compile/*` (compile only) and
`scenes_encode/*` (compile, upload and submit against an offscreen target on the host GPU; skipped
with a note when no adapter exists or `FRUST_BENCH_NO_GPU` is set); add `--features perf-trace` for
the span rows below (medians of warm 60-frame `frust-perf enc` windows over 180 untimed frames, plus
the compile spans).

| Ref | Host | Scene | Compile p50 (ms) | walk / glyphs (us) | upload (us) | replay (us) | draws / strips / alphas / glyph_draws |
|-----|------|-------|------------------|--------------------|-------------|-------------|----------------------------------------|
| feature/frust-fast-p0 eff23e65 | i5-12600 Linux, NVIDIA T400 (Vulkan) | `s1_like` | 1.17 | 1152 / 250 | 241 | 0.1 | 637 / 9,560 / 296,448 / 516 |
| same | same | `s6_like_cached` | 1.18 | 1090 / 1057 | 293 | 0.1 | 1,710 / 12,295 / 273,872 / 1,709 |
| same | same | `s6_like_rebreak` | 1.18 | 1096 / 1064 | 294 | 0.1 | 1,710 / 12,295 / 273,872 / 1,709 |
| same | same | `s5_like` | 0.158 | 157 / 0 | 64 | 0.1 | 10 / 2,326 / 71,104 / 0 |

Compile p50 is the encode's `compile_us`; the `scenes_encode` criterion mean (CPU wall of encode,
submit and `end_frame`) was 1.37 / 1.66 / 1.66 / 0.32 ms for the four rows, and `scenes_compile`
alone 1.16 / 1.04 / 1.04 / 0.051 ms. Measured on an otherwise idle host (1-minute load about 3 on 12
threads) with `cargo bench -p frust-engine --features perf-trace -- scenes --warm-up-time
2 --measurement-time 5`; a run taken while other builds were active moved the upload and `s5_like`
figures by up to 2x, so read before/after pairs from back-to-back runs on a quiet host. Replay is
near zero because every glyph is atlas-resident after the warm-up frames; the six atlas counts
appended to the enc line (`replays`, `dirty_pages`, `atlas_refused`, `glyph_misses`,
`glyph_evicted`, `run_keys`) read 0 / 0 / 0 / 0 / 0 / 2 for the text scenes (re-verified at
9e510235, where `glyph_misses` first counted the production path's misses).
