# Prerequisites, Build and Build Output Layout

Toolchain and host prerequisites, the workspace build command and lockfile rule, profile overrides,
and where build output lands.

Owning crates: workspace root, `frust-drive`, `frust-cli`

Read when: setting up a machine, changing a profile override, or touching where a build writes
output.

## Prerequisites

- Rust 1.89+ (workspace `rust-version`; `frust-onnx` needs 1.92, and its first build on a machine
  fetches ONNX Runtime, so an offline first build fails to link:
  [AI_ARCHITECTURE.md](../AI_ARCHITECTURE.md)), edition 2024.
- A real Metal or Vulkan adapter for the GPU smoke gate (`frust-render`'s `--ignored` test);
  headless Vulkan needs no display server. Other hosts build and run the non-GPU suite.
- **Android** (only for `frust run`/`build`/`create`'s Android output): `rustup target add
  aarch64-linux-android armv7-linux-androideabi x86_64-linux-android` (the three `frust doctor`
  requires); `cargo install cargo-ndk`; JDK 17+ on `JAVA_HOME` (Android Studio's bundled JBR
  auto-detected on macOS); `ANDROID_HOME`/`ANDROID_SDK_ROOT`, the pinned NDK `28.2.13676358` under
  the SDK (`FRUST_ANDROID_NDK_VERSION` names another) — `frust doctor` checks all of these. It
  checks the Android Rust targets on every host and the iOS Rust targets on macOS hosts only.
- **iOS** (only for `frust run`/`build`/`create`'s iOS output; macOS host only): Xcode 15 or newer
  resolved by `xcode-select -p` (`frust doctor` fails below 15; the recorded device and benchmark
  runs used Xcode 26); `rustup target add aarch64-apple-ios-sim aarch64-apple-ios`. A booted
  Simulator suffices for a debug `frust run`; a signed build needs a codesigning identity (`frust`
  auto-detects `DEVELOPMENT_TEAM`, or set `FRUST_IOS_TEAM`/`[ios] team`), and a physical iPhone run
  needs iOS 17+, unlocked/paired/trusted with Developer Mode on.
- **Web** (only needed for browser output): `rustup target add wasm32-unknown-unknown` (no RUSTFLAGS
  needed on the `wgpu` 30.0.1 pin). Packaging needs host `wasm-bindgen-cli` 0.2.128 (must equal the
  `wasm-bindgen` pin) and `wasm-opt` — see `examples/web-gallery/README.md` § Build. The browser
  smoke below also needs Chrome/Chromium on `PATH` (or `CHROME=`).
- **clean-signals-rs**: not required to build — `clean-signals` is a crates.io dependency
  (*Version-Pin Policy*), so a sibling checkout (`../clean-signals-rs`) only helps local
  `[patch]`-override iteration on `clean-signals` itself.
- **`frust-database --features engine-turso`**: needs libclang on the host (pulls
  `bindgen`/`clang-sys`). The default (`engine-sqlite`) build does not — `rusqlite`'s `bundled`
  feature only needs a `cc`-compatible C toolchain.
- **`plugins/llm`** (a standalone workspace, under a feasibility gate): CMake, a C++17 compiler
  (plus Xcode for iOS or the NDK for Android) and its git submodule, from the repository root
  `git submodule update --init --checkout --depth 1 plugins/llm/sys/llama.cpp`. The root
  `cargo build --workspace` needs none of these and works with the submodule uninitialised (it is
  marked `update = none`, so cargo and recursive clones skip it). Its gates run from
  `plugins/llm` ([README](../../plugins/llm/README.md) § Tests). The llama.cpp tag is a frust-owned
  pin: it moves only through `plugins/llm/scripts/bump.sh` and the crate's own tests
  ([sys/README.md](../../plugins/llm/sys/README.md) § Moving the pin).

## Build

```bash
cargo build --workspace --locked
```

`--locked` must always pass — it is part of the verify gate below and is how manifest/lockfile drift
is caught. It is not this workspace's rule alone: seventeen lockfiles are held to it — this root
plus the sixteen standalone workspaces (`benchmarks/frust_bench`, `testing/hotpatch-canary`,
`plugins/clean-signals-frust`, and thirteen under `examples/`: `beui-demo`, `design-system-sample`,
`glyph-catalog`, `hotpatch-spike`, `huddle`, `material3-demo`, `native-widgets-demo`, `onnx-vision`,
`playground`, `shadertoy`, `showcase`, `web-gallery`, `web-spike`) a pin move keeps current — and
such a move regenerates all seventeen lockfiles with targeted per-crate updates rather than a blind
re-resolve (see *Version-Pin Policy*). `plugins/llm/Cargo.lock` is outside the seventeen, as no job
in `.github/workflows/ci.yml` builds that workspace (`scripts/ci/advisories.sh` still checks it).
**Dev-profile shader-stack overrides.** Seven of the manifests the
`profile_sync` tripwire checks (root `Cargo.toml`,
`crates/frust-drive/templates/app/Cargo.toml.tmpl`, `examples/huddle/Cargo.toml`,
`examples/glyph-catalog/Cargo.toml`, `examples/material3-demo/Cargo.toml`,
`examples/beui-demo/Cargo.toml`, `examples/onnx-vision/Cargo.toml`) each carry a
`[profile.dev.package.*]` override (`opt-level = 2`) for the shader/render crates: debug-profile
(`opt-level = 0`) shader compilation/translation is slow enough on mobile CPUs to trip the iOS
launch watchdog. They stay hand-synced via that tripwire (`cargo test -p frust-cli --test
profile_sync`); a `[profile.dev.package."*"]` wildcard (`opt-level = 1`) widens every other
dependency's debug optimization the same way. Release-profile hardening, Android link flags, the
paired Frust-vs-Flutter benchmark suite and the recorded size/build-time baselines live in
[PERFORMANCE_BASELINES.md](../PERFORMANCE_BASELINES.md).

**No design-system cargo features.** `frust` carries `default = ["complex-scripts"]` (dictionary
text segmentation; the tooling opt-ins `perf-trace`/`devtools` are off by default). The built-in
design systems (`frust-glyph`/`frust-material`/ `frust-cupertino`) are ordinary sibling plugin
crates an app depends on beside `frust`, each installed via its own `install()` call (see *Run*'s
design-system-install gate below). Some of these crates carry features of their own: `frust-glyph`,
`frust-material` and `frust-shadcn` each have `bundled-fonts`, default on — with `default-features =
false` no font bytes are compiled in and `install()` registers none, so text falls back to the
platform's system faces through the font oracle (Roboto on Android). `frust-glyph` also has the
non-default `chat` feature (`frust_glyph::chat`), and `frust-beui` the non-default `gpu-effects`;
`frust-cupertino` has none. **Widget-authoring test fixtures.** `frust-widgets`' non-default
`test-support` feature compiles in GPU-free container fixtures (`frust_widgets::test_support`) so an
out-of-tree design system can test its own containers; the facade's `test-support` forwards
`frust-core`'s (`PaintCtx::for_test`) and exposes `frust::testing`. Both are off in a normal app
build.

### Build Output Layout

All generated/compiled output for a Frust app lands under one project-relative root, `build/` —
never scattered under `android/`, a bare `dist/`, or a project-root `windows/icon.ico` (the
pre-migration legacy layout *Migrating an already-scaffolded app to the build/ layout* below
replaces):

| Path | Contents |
|---|---|
| `build/rust` | Cargo's target dir (default only — see the `CARGO_TARGET_DIR` note below) |
| `build/android/{app,frust-embedding,<plugin>}` | Each Gradle module's redirected output: `:app`, `:frust-embedding`, one `:frust-<plugin>` per installed plugin |
| `build/android/jniLibs` | Native libs `cargo ndk` stages for Gradle to package |
| `build/android/.gradle` | Project-local Gradle cache (`--project-cache-dir`) |
| `build/ios` | `xcodebuild` derived-data/archive output |
| `build/web` | Browser build output (`wasm-bindgen`/`wasm-opt`) |
| `build/desktop/<macos\|windows\|linux>` | Per-OS bundle; Windows also writes `build/desktop/windows/icon.ico` |

`CARGO_TARGET_DIR` (env) always wins over the scaffold's `.cargo/config.toml` `[build] target-dir =
"build/rust"`. Under an override, `build/rust` stays empty by design — every Frust tool resolves the
real directory via `cargo metadata` rather than assuming the default.
