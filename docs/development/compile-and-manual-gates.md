# Test: Compile Gates and Manual or Ignored Tests

Per-target compile gates (Android, iOS, wasm, Windows, macOS, Linux) and the ignored or
hardware-bound tests.

Owning crates: workspace root, `frust-cli`, `frust-shell-*`

Read when: adding a platform crate, checking a target compiles, or running an `--ignored` test.

## Test

```bash
# frust-database / frust-network-image / frust-models / frust-onnx Android gates: C builds (bindgen, ring) need cargo-ndk's
# CC_*/AR_* passthrough, which plain `cargo check --target` lacks (plain works only with
# `-p frust-network-image --no-default-features`); playground links ring (same form); iOS gate needs xcrun (macOS-only): rusqlite's `bundled` SQLite and ring compile C against the iOS SDK; `frust-onnx` links ONNX Runtime statically on arm64 iOS.
cargo ndk -t arm64-v8a check -p frust-database -p frust-models -p frust-onnx
cargo ndk -t arm64-v8a -P 29 check -p frust-network-image
cargo check -p frust-database -p frust-models -p frust-onnx --target aarch64-apple-ios
```

**Manual/gated tests** (outside `cargo test --workspace` — each needs local hardware or is slow, and
is marked `#[ignore]` with a reason):

```bash
# GPU smoke test (frust-render): needs a real Metal/Vulkan device.
cargo test -p frust-render -- --ignored

# Scaffold e2e (frust-cli): compiles a generated project's full graph (winit/wgpu), ~30s cold.
cargo test -p frust-cli --test create_e2e -- --ignored

# iOS scaffold (frust-cli): `xcodebuild -list` + `plutil -lint` on the generated Xcode
# project (parse-only; needs Xcode on macOS).
cargo test -p frust-cli --test create_ios -- --ignored

# Build pipeline e2e (frust-cli): scaffolds a project, generates a throwaway keystore, runs
# `build apk --release` through a real Gradle build — needs Android SDK/NDK; minutes of wall-clock on a cold machine (see the test's doc comment).
cargo test -p frust-cli --test build_e2e -- --ignored

# Macro-diagnostics compile-fail suite (frust-i18n): a generated trybuild project compiled
# against the crate's full default graph in its own target dir (regenerate expectations with
# TRYBUILD=overwrite).
cargo test -p frust-i18n --no-default-features --test macro_diagnostics -- --ignored

# Android compile gate (no device needed): the whole facade graph must compile for Android.
cargo check --target aarch64-linux-android \
  -p frust-ui -p frust-plugin -p frust-shared-preferences -p frust-secure-storage \
  -p frust-camera -p frust-native-widgets -p frust-clipboard -p frust-haptics -p frust-iap -p frust-i18n -p frust-video-player \
  -p frust-share -p frust-url-launcher -p frust-auth-session -p frust-device-info -p frust-permissions -p frust-photo-library -p frust-background-task
cargo check --target aarch64-linux-android -p frust-native-widgets --features demo-components

# --all-targets also compiles cfg(test), which the plain checks above skip:
cargo check --all-targets --target aarch64-linux-android -p frust-shell-android -p frust-iap

# iOS compile gate (type-check only, needs macOS: the C build scripts above need xcrun): the facade graph must compile for the
# Simulator target (frust-secure-storage also gates the device target).
cargo check --target aarch64-apple-ios-sim \
  -p frust-ui -p frust-shared-preferences -p frust-secure-storage -p frust-camera -p frust-network-image \
  -p frust-native-widgets -p frust-clipboard -p frust-haptics -p frust-iap -p frust-i18n -p frust-video-player \
  -p frust-share -p frust-url-launcher -p frust-auth-session -p frust-device-info -p frust-permissions -p frust-photo-library -p frust-background-task
cargo check --target aarch64-apple-ios -p frust-secure-storage -p frust-share
cargo check --target aarch64-apple-ios-sim -p frust-native-widgets --features demo-components

# Same --all-targets rationale as Android above:
cargo check --all-targets --target aarch64-apple-ios-sim  -p frust-shell-ios -p frust-iap
cargo clippy -p frust-shell-ios --target aarch64-apple-ios --all-targets -- -D warnings
cargo clippy -p frust-shell-ios --target aarch64-apple-ios-sim --all-targets -- -D warnings  # CI `clippy-ios` (macOS, advisory, sim only, not in `ci-ok`)

# wasm compile gate (no browser): the facade graph + web_app!, the web shell and gallery registry.
cargo check --target wasm32-unknown-unknown -p frust-ui --tests
cargo check --target wasm32-unknown-unknown -p frust-shell-web -p frust-gallery
# wasm clock gate (std clock reads panic on wasm32; use web_time, see CODE_STANDARDS.md):
scripts/ci/wasm-time-check.sh [--self-test]
# browser boot smoke, web-gallery in headless Chrome (wasm-bindgen-cli exactly 0.2.128;
# FRUST_WEB_SMOKE_REQUIRE_SURFACE=1, set in CI, also requires the render surface):
scripts/ci/web-smoke.sh

# Windows compile gate (host-side with mingw-w64 + the rustup target, else the containerized
# recipe below): shell+facade must compile, and the other two per-OS shells inert off-target.
cargo check --target x86_64-pc-windows-gnu \
  -p frust-ui -p frust-shell-windows -p frust-shell-macos -p frust-shell-linux

# macOS compile gate (cross-check from a non-macOS host, no Apple SDK). Same coverage as Windows.
cargo check --target aarch64-apple-darwin \
  -p frust-ui -p frust-shell-macos -p frust-shell-windows -p frust-shell-linux
cargo check --target aarch64-apple-darwin -p frust-native-widgets --features demo-components
# macOS-only local gate (run on a macOS host; CI does not run it): the AppKit arm without
# default features.
cargo clippy -p frust-native-widgets --no-default-features --all-targets -- -D warnings

# Linux: the standard `cargo check --workspace` gate above is native and green on a Linux
# host; on a macOS host run it inside the containerized recipe below instead — a bare Mac
# host fails by construction (`yeslogic-fontconfig-sys` needs a pkg-config sysroot).
```

**Containerized recipe** for the two cross-checks above on a host without mingw-w64 (e.g. devbox):
`docker run --rm -v "$PWD":/src -w /src rust:1-bookworm bash -c 'apt-get update && apt-get
install -y gcc-mingw-w64-x86-64 && rustup target add x86_64-pc-windows-gnu aarch64-apple-darwin &&
<the two cargo check commands above>'`.

The iOS compile gate above is also the only check of the `accesskit_ios` adapter today;
screen-reader verification (TalkBack/VoiceOver) needs a device/Simulator and stays unverified on a
headless host. **Running an iOS test, not just type-checking it,** needs a booted Simulator as the
runner: `CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUNNER="xcrun simctl spawn booted" cargo test --target
aarch64-apple-ios-sim -p <crate> [--lib | --test <name>]` — `frust-iap` (`--lib`) and the engine's
Simulator gate (`-p frust-testing --test ios_sim`) use it.

**Neither compile gate above touches Kotlin or Swift.** `cargo check --target
aarch64-linux-android`/`aarch64-apple-ios*` type-checks the Rust `frust-*` graph only. Kotlin
compiles in a real Gradle build (`frust build apk --debug`, the ignored `build_e2e`/scaffold tests
above) and in `scripts/ci/kotlin-compile.sh` (the embedding plus every built-in plugin's Android
module; CI's `kotlin-compile` job, outside `ci-ok`); compiling Swift needs an Xcode build (macOS
only).

### Per-unit device gates

Every person-driven check against an installed app or a real browser lives in its unit spoke (the
table at the top of this guide routes them); none rides the gate chain above.
