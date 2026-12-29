# Release Profile, Link Flags, Measuring and Release Artifacts

The hand-synced release profile, the Android linker flags, the size-measurement scripts and the
release-build notes.

Owning crates: workspace-wide; `scripts/size-report.sh`, `.cargo/config.toml`, `crates/frust-drive`
templates

Read when: touching a `[profile.release]` manifest, an Android linker flag, R8 or release-lean mode,
or running the size report.

## Release profile

**Release-profile hardening.** `[profile.release]` (`lto = "fat"`, `codegen-units = 1`, `strip =
"symbols"`, `panic = "abort"`, the global `opt-level` left at its default 3) is hand-synced
across the manifests `crates/frust-cli/tests/profile_sync.rs` lists: root,
`crates/frust-drive/templates/app/Cargo.toml.tmpl`, the examples `huddle`, `glyph-catalog`,
`material3-demo`, `beui-demo`, `onnx-vision`, `playground`, `shadertoy`, `native-widgets-demo`,
`showcase` and `web-gallery`, and `benchmarks/frust_bench`. Every one of them that builds an Android
artifact (all but the wasm-only `web-gallery`) additionally carries an identical
`[profile.release.package.<crate>] opt-level = "z"` **cold set**: `naga`, `codespan-reporting`,
`ash`, `gpu-allocator`, `serde_json`, `fontique`, `mio`, `image`, `png`.
`frust-engine`, `frust-gpu`, `frust-render`, `frust-text`, `harfrust`, `skrifa`, `read-fonts` and
`zune-jpeg` stay at 3. `jni` stays at 3 too: its IME, clipboard-drain and system-UI polls (once per
frame, from `FrustSurfaceView.kt`'s `doFrame`) run in separate JNI entries after `nativeOnFrame`
returns, outside every span the benchmark's `total_us` sums, so the bar cannot measure it.
`wgpu-core` and `wgpu-types` stay at 3 too: `wgpu-core` sits on the per-frame queue-write/submit
path and its `z` build cost about 0.2 ms of S5's `submit` p50 (see
[RESULTS.md](../../benchmarks/RESULTS.md)'s S5 attribution note), and `z` made `wgpu-types` larger,
not smaller. `tokio`, `accesskit`, `accesskit_consumer` and `accesskit_android` stay at 3 too,
settled by microbench instead of the frame-span bar (see [RESULTS.md](../../benchmarks/RESULTS.md)'s
tokio/accesskit microbench note): accesskit's publish failed the cold set's CPU rule at `z` on a
little core (at a 2,000-node tree), and `z` saved `tokio` no size. `wgpu-hal` is excluded by
measurement — on the submit path, it cost consistent per-frame CPU for 0.55% of the `.so`. Measured
on the benchmark app's lean arm64 release against the original cold set — `jni`, `tokio`, the three
`accesskit` crates, `wgpu-core` and `wgpu-types` still in it (at 3, `jni` alone added 0.44% to the
`.so`): stripped `.so` −9.2%, `.text` −17.9%, profile APK −7.4%. `jni` leaving the set later added
back +30,184 B lean; `tokio` and the three `accesskit` crates leaving added +21,944 B lean;
`wgpu-core` and `wgpu-types` leaving added +237,104 B lean (each its own per-lever row — RESULTS.md
never sums them); `[profile.profile]` inherits the overrides, so a benchmark build measures the
shipping configuration. The global `opt-level` stays 3 because a whole-binary `"s"`/`"z"` never
cleared the 5% bar against a render-stack CPU-perf carve-out (*Measuring* below); the cold set is
gated on that same bar and clears it on a OnePlus 9 for the frame's own spans (see
[RESULTS.md](../../benchmarks/RESULTS.md)'s cold-set note). `cargo test -p frust-cli --test
profile_sync` keeps every mirror identical — three lists (the dev overrides, the
`[profile.release]` identity and the Android cold set) — and asserts the template's
`.cargo/config.toml` `[target.*]` tables match the root's structurally (its extra `[build]` table is
covered in *Build Output Layout* in [DEVELOPMENT.md](../DEVELOPMENT.md)).

## Android link flags

The repo-root `.cargo/config.toml` adds three linker flags on all four Android targets: `-C
link-arg=-Wl,--pack-dyn-relocs=relr` (RELR packed relative relocations; with `-C
link-arg=-Wl,--use-android-relr-tags` lld writes the Android-private tags DT_ANDROID_RELR, API 28+,
under the Android floor of 29 that every Gradle file sets — the standard DT_RELR tags are read by
bionic only from API 30 and must not be used until the floor is 30; on the huddle lean arm64 `.so`
the relative relocations moved from a 52,420 B `.rela.dyn` to a 5,248 B `.relr.dyn` plus 72 B of
residual `.rela.dyn`, −48,064 B on the `.so` with the Android tags — the earlier
`--pack-dyn-relocs=android` form (Bionic's packed RELA format, API 23+) had taken the benchmark
`.so`'s `.rela.dyn` from 308 KB to 40 KB, and was retired at the floor-29 change, g-03b) and `-C
link-arg=-Wl,--icf=all` (identical-code folding — `all` over the conservative `safe` for a further
~203 KB, accepting a risk class, function-pointer/vtable identity comparison, that this codebase
does not rely on). Cargo merges config files from every ancestor directory of the build `cwd`, so
that one file governs every nested workspace built inside the checkout;
`crates/frust-drive/templates/app/.cargo/config.toml` carries the same `[target.*]` rustflags tables
(a verbatim `template_manifest.json` entry, kept structurally identical by `profile_sync`) so a
scaffold keeps the flags once it leaves the checkout — plus its own `[build]` table the root
deliberately lacks (*Build Output Layout* in [DEVELOPMENT.md](../DEVELOPMENT.md)). A caller's
`RUSTFLAGS`/`CARGO_ENCODED_RUSTFLAGS` replaces the table entirely. **Unwind tables stay:** `-C
force-unwind-tables=no` measures ~9% off the lean arm64 `.so` (`.eh_frame` −72%) but destroys native
tombstone/`ndk-stack` frame resolution past the panic-abort entry, and `-C force-frame-pointers=yes`
does not restore it.

## Measuring

`scripts/size-report.sh [--app <dir>]` (default `examples/huddle`) builds the arm64-v8a release
`.so` via `cargo ndk` and reports unstripped/stripped size, `cargo bloat` breakdowns, and the
APK/AAB per-ABI `.so` + dex breakdown when Gradle output exists (missing tools degrade to a note);
`benchmarks/harness/size_attribute.py` attributes an unstripped Android release `.so` to crates and
ELF sections via the NDK's `llvm-readelf`/`llvm-nm`. Build time: `cargo clean -p <crate> --release`,
then a timed `cargo build --release -p <crate>` rebuild (warm dependency cache, median of 3, bash
`time`); the baselines below are in the table.

## Release artifacts

**Android release minification.** A generated app's `release`/`profile` Gradle build type runs R8
(`isMinifyEnabled`/`isShrinkResources = true`) against `proguard-rules.pro` (keeping the Frust JNI
surface and the vendored `accesskit_android` delegate); `--debug` is unaffected. NDK r27+ already
16KB-aligns `.so` LOAD segments, so Android 15's page-size rule needs no linker-flag
change. **Release-lean mode.** `--release` also compiles out all `perf-trace` instrumentation and
enables the app's `lean` feature (`log/release_max_level_warn`), matching Flutter's release
log-level parity; `scripts/release-lean-check.sh` is the manual strings-absence gate. **The no-`db`
`frust_bench` size-matrix APK is a debug-signed measurement artifact, not a release** — built via
cargo-ndk + `gradlew assembleRelease`, not `frust build apk --release` (which refuses without
signing material); never distribute what `benchmarks/harness/app_size.sh` measures.
