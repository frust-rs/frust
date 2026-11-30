# Engine Close-Out per Device

The after-numbers per phone and scene, encode spans, scheduling, first-frame and device-open splits,
and the target list.

Owning crates: `frust-engine`, `frust-render`, `frust-shell-android`, `frust-shell-ios`

Read when: reading what the engine work achieved on a device, or checking a target or an owed
measurement.

## Engine close-out per device

The frust-fast work against the before-rows above, one row per phone and scene: harness total p50 /
p95 and `gpu_main_us` p50 (ms); "after" is the latest split-path capture of that scene that carries
`gpu_main`, at the ref named (`FRUST_TRACE_RAW=1`, 12x30 s, first two runs discarded, S3 4x20). Rows
at c61ee81a and 2acaf544 predate the later levers; the S1 12x30 pairs at 3708c199 carry no
`gpu_main` and sit in the first-frame paragraph. The OnePlus 9 and iPhone SE reference the
2026-09-06 pass in [RESULTS.md](../../benchmarks/RESULTS.md) (OnePlus 9 rows at 78fb0a4d carry their
v0.6.2 before in brackets). Full tables, kill-switch arms, atlas counters, kgsl clocks and thermal
notes stay in the gate records.

| Phone / scene | before (eff23e65) | after | at |
|---|---|---|---|
| Pixel 4a S1 | 33.52 / 35.04, 32.70 | 11.97 / 16.18, 13.89 | 78fb0a4d |
| Pixel 4a S2 | 19.18 / 21.30, 17.00 | 9.95 / 12.47, 10.61 | c61ee81a |
| Pixel 4a S3 | 13.56 / 16.26, 10.35 | 11.68 / 16.20, 3.10 | c61ee81a |
| Pixel 4a S4 | 12.89 / 13.85, 7.21 | 11.68 / 12.42, 2.35 | 78fb0a4d |
| Pixel 4a S5 | 33.31 / 37.01, 26.27 | 13.07 / 14.61, 13.25 | 78fb0a4d |
| Pixel 4a S6 | 13.95 / 17.55, 13.02 | 12.63 / 17.89, 4.90 | c61ee81a |
| Pixel 4 S1 | 14.18 / 16.52, 11.15 | 5.87 / 11.67, 7.34 | c61ee81a |
| Pixel 4 S2 | 8.74 / 9.91, 8.00 | 5.01 / 6.80, 2.69 | c61ee81a |
| Pixel 4 S3 | 6.04 / 11.54, 5.02 | 4.40 / 11.90, 1.09 | c61ee81a |
| Pixel 4 S4 | 4.41 / 4.99, 2.02 | 3.78 / 4.33, 0.90 | 2acaf544 |
| Pixel 4 S5 | 6.32 / 12.60, 8.54 | 6.41 / 7.17, 5.52 | 2acaf544 |
| Pixel 4 S6 | 7.21 / 7.84, 7.32 | 5.01 / 5.70, 1.48 | c61ee81a |
| OnePlus 9 S1 / S4 / S5 | – | 8.20 / 9.38, 3.47 [8.22 / 9.40]; 4.36 / 6.19, 0.46 [4.37 / 6.20]; 6.25 / 7.01, 2.93 [6.27 / 6.99] | 78fb0a4d |
| OnePlus 9 S2 / S3 / S6 | – | 6.41 / 9.52, 1.34; 4.28 / 12.19, 0.53; 4.96 / 5.80, 0.60 | c61ee81a |
| iPhone SE S1 / S2 / S3 / S6 (CPU work = total − acquire) | – | 5.63 / 6.53, 1.94; 6.00 / 6.95, 1.02; 3.81 / 7.94, 0.31; 5.26 / 6.64, 0.46 | c61ee81a |

Encode spans. Split path at c61ee81a: Pixel 4a S1 walk 11536 to 2111 us and glyphs 6570 to 373, S6
enc total 1870; Pixel 4 S1 enc total 3798; OnePlus 9 S1 / S6 4355 / 1548; iPhone SE S1 / S6 4196 /
2844. Uploads and glyph replay, inline-path protocol (`FRUST_NO_RENDER_THREAD=1`), v0.6.2 to
      b6e5a665: Pixel 4a S1 `upload_us` 571 to 216, `replay_us` 1283 to 0.3, enc total 4523 to 2797
      (S6 upload 381 to 62, enc 1714 to 1408); OnePlus 9 S1 upload 358 to 121, replay 1184 to 0.3,
      enc 4103 to 3350 (S6 upload 260 to 47, enc 1489 to 1252); replays / misses / evictions per
      window 51 / 124 / 132 (Pixel 4a) and 49 / 109 / 127 (OnePlus 9) to zero.
      `FRUST_ENGINE_NO_STAGING_RING=1` reproduces the before uploads, so the ring owns the upload
      gain and the sibling-bucket keep owns the replay one. Host (i5-12600, T400), per-lever pairs
      against each lever's parent in the same session: `s6_like` glyphs 1167 to 500 us with glyph
      quads (8683cf25) and 514 to 140 with the resident glyph-run cache (b8b75d4d); `s1_like` glyphs
      96 to 35 (b8b75d4d) and walk 875-922 to 387 with the parallel walk (c61ee81a).

Scheduling and JNI (78fb0a4d, split path): the thread policy is neutral on every S-row
(`FRUST_NO_THREAD_TUNING=1` reproduces the before rows). Idle-page JNI polls fell from 166 to 36 us
(Pixel 4a) and 140 to 30 us (OnePlus 9). `FRUST_ADPF=1` on the OnePlus 9 (API 35): S4 4.22 / 5.91,
S1 8.14 / 9.36, within noise; the inline-path A/B at 0d5c7cb3 (12x30) read S4 p95 +4 % and p99 +12 %
worse with hints, which kept it opt-in (`android-adpf-opt-in-measured` in LIMITATIONS.md).

First frame (S7, `first_frame_presented` spans, split path, a7a5b074 to 3708c199; `run.sh s7 --runs
12 --duration 20` with the blob present; cold = `pm clear`, then launch 1 and launch 2, 3 trials):

| Phone | enc -> presented warm median [min-max] | pipeline wait warm | first_frame_presented warm | cold launch 1 enc -> presented / wait | launch 2 | blob (pipelines) | `am start -W` TotalTime |
|---|---|---|---|---|---|---|---|
| Pixel 4a | 194 [191-200] -> 24 [14-28] | 183.5 -> 12.5 | 396 -> 219 | 193 / 182 -> 177 / 166 | 14 / 4 | 328 B (0) -> 117143 B (18) | 134 (133/134/144; no prior row) |
| OnePlus 9 | 74 [73-96] -> 11 [10-13] | 66 -> 3 | 180.5 -> 118 | 73 / 66 -> 77 / 69 | 11 / 3 | 314 B (0) -> 116758 B (18) | 131 (138/131/130; 2026-09-06: 128) |

`await` and `finish` make the first frame pay the whole list one pipeline at a time (Pixel 4a 86 /
85 ms warm, ~425 cold; OnePlus 9 43 / 42.5 warm, ~187 cold), so `steal` is the default; the
depth-alpha LayerComposite variant (+32 / +5 ms Pixel 4a cold / seeded, +10 / +2 OnePlus 9) is
warmed last. S1 steady state at 3708c199 is unchanged (Pixel 4a 11.24 / 13.56 vs 11.29 / 14.59,
OnePlus 9 8.02 / 8.87 vs 7.94 / 8.77).

Device-open split and fix (S7, 12 launches, medians, 2026-10-19/20; PR #97 stamps; "before" is
`main` at the split, "after" f2-01 `3658806f`, PR #102, shader modules created on first use). Share
= `shader_modules_ms` of the install gap (fresh install); `adapter_ready` is September -> before ->
after:

| Phone | share of gap | `adapter_ready` | `first_frame_presented` | enc -> presented |
|---|---|---|---|---|
| OnePlus 9 | 76 of 82 ms (92 %) | 36 -> 111 -> 32 | 124 -> 67 | 11 -> 32 |
| Pixel 5 | 150 of 167 ms (90 %) | 44 -> 189 -> 40 | 214 -> 108 | 14 -> 54 |
| iPhone SE | 69 of 82 ms (84 %) | 22 -> 82 -> 12 | 169 -> 108.5 | 6 -> 8.5 |

The Android post-encode guard (<= 25 ms) is missed; f2-03's pre-init lever is a NO-GO (OnePlus 9 28
[23-33]) and f2-02's deferred iOS fonts a NO-GO (huddle 112.5 -> 42 ms, with a font swap); the
iPhone first frame stays bound to the font join. The Xiaomi 12 was not re-measured.

Targets. Met: Pixel 4a S1 `gpu_main` <= 16 ms (12.75 at 2acaf544, the paint-class programs alone,
which also took Pixel 4 S1 `gpu_main` from 11.15 to 8.12; the 13.89 of the after row is the kgsl
governor settling at 355 MHz instead of 430 once the walk shortened), walk <= 3000 and glyphs <=
1200 us, S6 enc <= 2000 us; `replay_us` <= 0.1 ms on S1 / S6; `upload_us` <= 0.2 ms except Pixel 4a
S1 (216); warm `first_encode_done` to `first_frame_presented` <= 25 ms median on both phones (the
device-open fix above misses it on the OnePlus 9 and Pixel 5); `am start -W` not worse within noise
(131 vs 128, inside that pass's 126-141 spread); no scene worse on p50 and enc total where a
not-worse bar was set (p95 moved within its spread on Pixel 4a S6 and Pixel 4 S3; the S5 rows beside
their befores, Pixel 4 p50 6.32 to 6.41 and OnePlus 9 p95 7.01 against 6.99, are within noise). Not
met: Pixel 4 S1 `gpu_main` <= 5.0 ms (CPU-bound) and enc <= 3000 us; every iPhone SE target
(`upload` dominates there); S4 `submit - gpu_main` <= 1.0 ms (set for the Pixel 4, not evaluated
there after 2acaf544; inline path at b6e5a665 Pixel 4a 1.39 / OnePlus 9 3.50, split path at
78fb0a4d 1.66 / 3.41); Pixel 4a S4 p95 <= 12 (12.42); OnePlus 9 S4 p50 <= 4.3 / p95 <= 5.0. Every
kill switch's off-arm reproduced its before rows within noise, except the paint-class all-off arm on
the Pixel 4a (16-17 % below: the atlas tier rule and the clear skip have no switch). Owed: Pixel 4
rows after c61ee81a (S4 / S5 after 2acaf544), iPhone SE rows after c61ee81a, split-path S2 / S3 / S6
re-captures on the Pixel 4a and OnePlus 9 after c61ee81a, and the Pixel 5 / Xiaomi 12 matrix.
