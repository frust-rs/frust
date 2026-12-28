# Test Tiers, Host-Dependent Tests and the Windows Host

The T0-T8 tier table, how a host-dependent test skips, and the manual Windows x64 workspace run.

Owning crates: workspace-wide; `frust-text` (oracle and emoji tests), `frust-hotpatch`,
`frust-drive`

Read when: choosing which tier owns a behaviour, writing a test that needs a host facility, or
running the suite on Windows.

## Test Tiers

| Tier | Environment | Primary ownership | Default cadence |
|---|---|---|---|
| T0 | Pure host process | Math, state machines, parsing, reconciliation, layout invariants; the hot-patch builder's object/DWARF/PDB parsers, workspace graph and replay (`frust-drive`'s `hotpatch` modules) and `frust-hotpatch`'s jump table | Every change |
| T1 | Headless `RenderRoot`, no rasterizer | View/widget behavior, input, semantics, scene command construction | Every change |
| T2 | `vello_cpu`, no GPU | Deterministic raster goldens and reference output | Every visual change |
| T3 | Native Vulkan/Metal GPU, no display | Real `frust-engine`/wgpu encode, shader, texture, and readback behavior | GPU runner; every visual/render change |
| T4 | Desktop window or virtual display | Surface lifecycle, DPI, IME, wake/redraw, presentation | Relevant changes; scheduled smoke |
| T5 | Android emulator | APK/ABI/JNI, `ANativeWindow`, Vulkan/gfxstream, lifecycle, input, screenshots | Relevant changes; run by hand (the smoke workflow is manual only and has not yet passed, see the emulator lab) |
| T6 | Physical Android/iOS | Driver/OEM behavior, biometrics, accessibility, refresh rate, thermal/performance | Release candidate and platform changes |
| T7 | Tooling and packaging | CLI, drive cores, TUI, scaffolds, Gradle/Xcode, plugin mutation; the hot-patch feature gate and canary (`scripts/ci/hotpatch-{feature-gate,canary}.sh`, fixture `testing/hotpatch-canary`) | Every relevant change |
| T8 | Non-functional | Performance, startup, memory, fuzzing, sanitizers, coverage, dependency policy | Scheduled and release gates |

T0-T1 tests should make visual failures diagnosable. A golden should not be the only proof that a
button fires, a route pops, an IME state reconciles, or a surface-loss transition is legal.

### Host-dependent tests

A test that needs a host facility (macOS CoreText, a system emoji font; the `apple_raster` emoji
tests run on iOS via the simulator runner and are ignored on macOS) checks its real precondition,
not just the OS, and when it is missing prints one `SKIPPED (n): <missing precondition>` line and
passes. The macOS oracle tests in `crates/frust-text/src/oracle/apple.rs` check that the PingFang
collection is present and that CoreText resolves the named face, and a summary test reads the
`skips()` counter so a fully skipped run is visible. The system-fallback test in
`crates/frust-text/tests/emoji.rs` uses the same counted-skip precondition (`host_ready`, a `SKIPS`
counter and a `zz_skip_summary` test that prints `SKIP SUMMARY`): it skips with `SKIPPED (1)` on a
host with no emoji font (e.g. a bare Linux install) and panics on macOS, which must resolve one. A
host-independent test registers the bundled `testing/fonts/NotoEmoji-COLRv1-Subset.ttf` through
`TextContext::register_fonts`, so the emoji path is always exercised, and checks that the served
face is that subset by font-data identity. This differs from `#[ignore]`, which marks GPU or slow
tests that never run by default and are opted into with `--ignored`; a counted skip runs everywhere
and reports what it did not cover.

The system Han font cases on macOS print `skipped: <why>` and pass: those in `frust-coretext` and
the engine's `hvgl` unit tests when the PingFang collection gives them no face, those in
`frust-text-raster` when the face the system chooses is not `hvgl`-only. An `hvgl`-only choice that
is not a PingFang fails the `frust-text-raster` cases. `FRUST_REQUIRE_SYSTEM_HAN=1` turns each of
these skips into a failure; CI does not set it.

The advisory `text-oracle-macos` and `text-oracle-windows` CI legs (`.github/workflows/ci.yml`; not
in `ci-ok`) run `cargo test -p frust-text --locked`. The macOS leg also runs the `frust-coretext`
tests, the `frust-text-raster` `every_machine`, `apple_system_han` and `hvgl` unit tests, and the
engine's `hvgl_provider` and `hvgl` unit tests. A leg runs only when a change touches `Cargo.lock`,
`Cargo.toml`, `rust-toolchain.toml`, `frust-text`, `frust-engine`, `frust-coretext`, `frust-scene`,
`frust-paths`, `frust-gpu`, `testing/fonts`, `crates/frust-text/tests/fonts` or `ci.yml` (the macOS
leg also `frust-text-raster`). A leg that does not run writes `SKIPPED (scope: <reason>)` to the job
summary.

### Windows x64 host

A full `cargo test --workspace` on a Windows x64 MSVC host passes (the root workspace; the
standalone workspaces keep their own gates). CI covers Windows only through `hotpatch-windows` and
`text-oracle-windows`, so this run is manual. It surfaced 18 failures in 8 suites, since fixed:

- 11 tests carried Unix assumptions: path separators, the `\\?\` verbatim prefix, Java-properties
  colon escaping, JSON-escaped paths in fake `cargo metadata`, case-insensitive environment names,
  the response-file dialect. Expectations are built from the product's own encoders, not literals.
- Tests that need a Unix toolchain are `cfg`-gated: the Android hot-patch tests that fake an NDK
  with `#!/bin/sh` scripts (Android hot patch is refused on a Windows host) to macOS/Linux, and the
  `xcodebuild` test to macOS.
- `frust-hotpatch`'s `real_patch_library` expects a slide of 0 on Windows (fixed-base, no ASLR, by
  design) and uses wrapping arithmetic.
- The run also exposed two product bugs, fixed in the same change: DirectWrite generic families, and
  the height of an empty-label checkbox/radio.

Run it with `cargo test --workspace --no-fail-fast`. Setting
`CARGO_PROFILE_DEV_DEBUG=line-tables-only` and `CARGO_PROFILE_TEST_DEBUG=line-tables-only` keeps the
target directory small. When filtering, use one `cargo test` per suite: `--lib` cannot be repeated
in a single invocation. The persistent font cache is per test-executable stem and invalidated only
by crate version, so after a resolver change move `%LOCALAPPDATA%\<test-exe-stem>` aside before
rerunning.
