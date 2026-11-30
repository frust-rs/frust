# Recorded Size and Build-Time Baselines

The dated release `.so` size and clean-rebuild time rows, and the `frust-file-dialogs` (`rfd`) cost.

Owning crates: workspace-wide; `plugins/file-dialogs`, `crates/frust-text`

Read when: comparing a size or build-time change against a prior row, or adding a dated measurement.

## Recorded baselines

| Date | Ref | Host | App | Stripped .so | Unstripped .so | Clean release rebuild (median of 3) |
|------|-----|------|-----|--------------|----------------|-------------------------------------|
| 2026-10-06 | 0.6 erasure-at-the-API-boundary migration (main f79b739c) | i5-12600 Linux | huddle | 9,069,848 B | 9,070,176 B | frust-gallery 13.6 s (+0.12 % size / +3.4 % build time vs main 79686b68; bars ≤ 2 % / ≤ 10 %) |
| 2026-10-06 | main 79686b68 → f79b739c | i5-12600 Linux | material3-demo | 14,593,400 B → 14,642,912 B (+49,512 B = +0.34 %; bar ≤ 2 %) | 14,593,728 B → 14,643,240 B | – |
| 2026-10-06 | main 79686b68 → f79b739c | i5-12600 Linux | frust-gallery + material3demo (lib + bin, `cargo build --timings`) | – | – | frust-gallery 13.71 s → 13.94 s (+1.6 %; runs 13.793 / 13.713 / 13.479 s → 14.488 / 13.936 / 13.740 s; unit 13.51 s → 13.73 s); material3demo 127.86 s → 124.18 s (−2.9 %; runs 125.669 / 127.858 / 128.037 s → 124.101 / 124.269 / 124.183 s; unit 127.65 s (lib ≈ 45.5 s + bin ≈ 82 s) → 123.97 s); bar ≤ 10 % |
| 2026-10-07 | 0.7 erasure-free app code: main 721ab1e0 → feature/erasure-free-apps b2a41334 | i5-12600 Linux | material3-demo | 14,643,024 B → 14,658,576 B (+15,552 B = +0.11 %; bar ≤ 2 %) | 14,643,352 B → 14,658,904 B | – |
| 2026-10-07 | main 721ab1e0 → b2a41334 | i5-12600 Linux | frust-gallery + material3demo (lib + bin, `cargo build --timings`) | – | – | frust-gallery 14.42 s → 13.74 s (−4.7 %; runs 17.687 / 14.333 / 14.421 s → 13.749 / 13.740 / 13.725 s; unit 14.22 s → 13.54 s); material3demo 129.02 s → 125.77 s (−2.5 %; runs 128.554 / 131.012 / 129.016 s → 128.826 / 125.771 / 124.955 s; unit 128.81 s → 125.55 s); bar ≤ 10 % |
| 2026-10-26 | `--pack-dyn-relocs=android` → `relr` + `--use-android-relr-tags` (DT_ANDROID_RELR, API 28+; 395c4a41 → task/g-03b, tags fixed in task/g-04; `cd examples/huddle && cargo ndk -t arm64-v8a build --release --features lean`, size by `wc -c` of `build/rust/aarch64-linux-android/release/libhuddle.so`; one run each, build time not measured) | MacBook (arm64, NDK 28.2.13676358) | huddle, lean arm64-v8a | 9,456,544 B → 9,408,480 B (−48,064 B = −0.51 %) | same file (`strip = "symbols"`) | – |
| 2026-10-27 | text-stack size swap (parley removed; frust oracle + layout + editor over `parley_engine`; main f8163117 → the Phase 5 branch, numbers owed by c-04) | – | – | – | – | – (placeholder: c-04 supplies the stripped/unstripped size and clean-rebuild numbers) |
| 2026-11-05 | `parley_engine` `complex-scripts` (dictionary line/word segmentation; feature off vs on at 115fe9ff, detached worktrees; huddle `cargo ndk -t arm64-v8a build --release --features lean` and `cargo build --release --features lean --lib --target aarch64-apple-ios`; web-gallery raw `wasm32` release `.wasm` before `wasm-opt`: 16,601,387 B → 20,390,407 B, +22.8 %; recorded, not gated) | MacBook (arm64, NDK 28.2.13676358, Xcode 27.0) | huddle, lean arm64-v8a / iOS arm64 `.dylib` | 9,624,696 B → 12,683,048 B (+3,058,352 B = +31.8 %); iOS 8,623,088 B → 11,670,592 B (+35.3 %) | same file (`strip = "symbols"`) | – |

The 2026-10-07 rows were taken with the host otherwise idle except for the first frust-gallery run
on each side, which overlapped the tail of a preceding gate run (1-min load 7.97 base / 5.93 head at
that run, 1.1–2.1 for the material3demo runs); medians are unaffected by the one slow outlier. Sizes
come from separate detached worktrees and `CARGO_TARGET_DIR`s
(`target-size-base`/`target-size-head`). The 2 % size and 10 % build-time figures are report
thresholds — data points that trigger a note to the approver, not gates.

The unstripped figure is within 328 B of the stripped one because `strip = "symbols"` already strips
the release profile. Each side was built in its own detached worktree and target dir (rustc 1.98.1,
cargo-ndk 4.1.2, NDK 28.2.13676358; wall time by bash `time`, unit time from `--timings`).

### frust-file-dialogs (rfd) cost

2026-10-18, i5-12600 Linux, rfd 0.17.2 default features (`xdg-portal`, `wayland`), rustc warm: a
scratch `bin` linking `frust-file-dialogs` (`.open_file()` kept live behind an impossible runtime
branch) against an empty `fn main() {}`, both with the workspace `[profile.release]` (`lto = "fat"`,
`codegen-units = 1`, `strip = "symbols"`, `panic = "abort"`, opt 3). Stripped size 301,712 B →
564,344 B (**+262,632 B**, +87 %); clean `cargo build --release` 4.80 s → 63.02 s (**+58.2 s**; one
run each, bash timestamps, per-side target dir). The delta is a desktop-only plugin cost; Android,
iOS and web never compile `rfd`.
