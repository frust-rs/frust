# Performance Baselines

What is measured: release `.so` size and clean-rebuild build time, plus the Dev Loop and benchmark
suites. How: `scripts/size-report.sh`, `benchmarks/harness/size_attribute.py`, and a timed `cargo
clean -p <crate> --release` rebuild (warm cache, median of 3, bash `time`). Host class: an i5-12600
Linux desktop; Android is arm64-v8a via `cargo ndk` with `ANDROID_HOME`/`ANDROID_NDK_HOME` set.
Reference commit for the pre-erasure comparison: main 79686b68. The numbers are data points for the
release notes, not a gate. Build, run and test commands live in [DEVELOPMENT.md](DEVELOPMENT.md).

The recorded sections live in topic files under `docs/performance/`; each opens with its purpose,
owning crates and a "Read when" line.

## Release profile

- [release-profile-and-link-flags.md](performance/release-profile-and-link-flags.md) — the hand-synced `[profile.release]` and its measured effect. Read when editing a release profile.

## Android link flags

- [release-profile-and-link-flags.md](performance/release-profile-and-link-flags.md) — the RELR, ICF and related linker flags with numbers. Read when changing `.cargo/config.toml` linker flags.

## Measuring

- [release-profile-and-link-flags.md](performance/release-profile-and-link-flags.md) — `scripts/size-report.sh` and what it reports. Read when measuring size.

## Recorded baselines

- [size-and-build-time-records.md](performance/size-and-build-time-records.md) — dated size and build-time rows, and the `rfd` cost. Read when comparing against a prior measurement.

## Engine bench scenes

- [engine-bench-scenes.md](performance/engine-bench-scenes.md) — the three bench scenes, commands and host rows. Read when running the engine benches.

## Engine encode and GPU on two phones

- [engine-two-phones.md](performance/engine-two-phones.md) — the before-tables for a Pixel 4a class and a Pixel 4 class phone. Read when comparing an encode or upload change.

## Engine close-out per device

- [engine-close-out.md](performance/engine-close-out.md) — after-numbers per phone and scene, first-frame splits, targets. Read when reading the engine results or an owed measurement.

## Dev loop

- [dev-loop-and-benchmarks.md](performance/dev-loop-and-benchmarks.md) — the measured incremental-build and first-frame baseline. Read when changing the dev-loop recipe.

## Release artifacts

- [release-profile-and-link-flags.md](performance/release-profile-and-link-flags.md) — R8, 16 KB alignment, release-lean mode, the size-matrix APK. Read when changing release packaging.

## Benchmarks

- [dev-loop-and-benchmarks.md](performance/dev-loop-and-benchmarks.md) — the paired Frust-vs-Flutter suite layout. Read when running the benchmark harness.
