# Platform Status, Native Runtime and Pins

Per-target ONNX Runtime status, how the runtime is packaged and fetched, and the `ort` and `ureq`
pins.

Owning crates: `plugins/onnx`, `plugins/models`

Read when: changing a target, the runtime packaging, the build-time fetch or bumping `ort`.

## Platform Status

ONNX Runtime is linked statically from a prebuilt archive the `ort` build script fetches, on the
targets that have a prebuilt row; every other target loads the library at run time and the app ships
none, so every session there returns `OnnxError::Runtime`. The per-target table and the packaging
detail are in [plugins/onnx/README.md](../../plugins/onnx/README.md) (Status, Android packaging, iOS
packaging).

| Target | `frust-onnx` runtime | What has run |
|--------|----------------------|--------------|
| Linux (glibc, x86_64/aarch64) | static, plain archive | host tests of both crates; the example's Linux desktop leg is not run |
| Apple-silicon macOS | static, `coreml` archive | built and run on an Apple M4; CoreML has run (`onnx-coreml-unverified`) |
| Windows (MSVC) | static, `directml` archive (DirectML not registered) | never built or run; see [gates.md](gates.md) |
| Android arm64-v8a | static, `nnapi` archive (CPU; NNAPI only when asked for, unmeasured), plus the NDK's `libc++_shared.so` in the APK | the example's Android release leg passed on a phone (`onnx-android-cpu-only`, `onnx-android-binary-size`) |
| Android x86_64, armeabi-v7a | run-time loading, none shipped | compiles only (`onnx-android-arm64-only`) |
| iOS arm64 device and arm64 Simulator | static, `coreml` archive; the app's link adds `-lc++`, CoreML and Foundation; iOS 15.1 or later | CoreML has run on an iPhone (`onnx-ios-arm64-from-15-1`) |
| x86_64 Simulator, Mac Catalyst, Intel macOS | run-time loading, none shipped | Intel macOS not built (`onnx-no-intel-mac-or-x86-ios-sim`) |

`frust-models` is pure Rust on every target; its only platform code is the Apple backup exclusion
and the UI-thread checks (Android Looper, Apple main thread). On Android a release build needs
`android.permission.INTERNET` in the main manifest, which `frust plugin add models` and `frust
plugin add onnx` write (`android-release-internet-from-plugin-only`). Limitation ids above are
entries in [LIMITATIONS.md](../LIMITATIONS.md); its `models-*` and `onnx-*` entries list the
remaining gaps (no free-space check for a size nobody declared,
no `If-Range` where a server sends no validator or the file is
now served from another origin, no split-file join, face detection unverified on a real face).

## Native Runtime and Pins

- **Packaging.** The ONNX Runtime library ships inside the app and is never downloaded at run time;
  models are data and are downloaded, verified, through `frust-models`. On Android arm64 the runtime
  is linked into the app's own `.so`, so the plugin has no Gradle module; its registry entry
  contributes `AndroidLibcxxShared`, which makes the scaffold's `cargoNdkBuild` package the NDK's
  `libc++_shared.so` the archive needs (a hot `frust run --watch` stages it through cargo-ndk's own
  flag). On arm64 iOS the runtime is linked statically too; the entry contributes `-lc++`
  (`IosLibrary`) and the CoreML and Foundation `IosFramework` links, and requires iOS 15.1. The
  convention every plugin shipping a native runtime follows is in
  [PLUGINS_CODE_STANDARDS.md](../PLUGINS_CODE_STANDARDS.md)'s Plugin Conventions.
- **Build-time fetch.** The first build on a machine downloads the prebuilt archive for the target
  and caches it under the user cache directory; `cargo --offline`, `ORT_OFFLINE` and
  `ORT_SKIP_DOWNLOAD` skip the cache too, so an offline first build fails to link
  (`onnx-runtime-build-time-fetch`). Both crates are root-workspace members, so the standard verify
  gate makes that fetch.

| Pin | Why | Tripwire |
|---|---|---|
| `ort =2.0.0-rc.15` exact, frust-owned, `default-features = false` (root `Cargo.toml`) | Binds ONNX Runtime 1.31.0; every desktop target's `ort` feature set equals one prebuilt row exactly (no `lax-feature-matching`). A release candidate (`onnx-ort-release-candidate-pin`) that needs Rust 1.92, so `frust-onnx` carries its own `rust-version = "1.92"` above the workspace's 1.89 (`onnx-needs-rust-1-92`) | the onnx gate suite below, run as one change with the bump |
| `ureq ~3.5`, `default-features = false`, `rustls-no-provider` | `frust-models`' blocking Hub client; the plugin builds its own rustls config on ring with `webpki-roots` (no platform verifier, native-tls or gzip). Tilde, because its TLS connector uses `ureq`'s `unversioned` API, which may change in any minor release. `rustls`, `webpki-roots` and `sha2` ride the rows in [PLUGINS_DEVELOPMENT.md](../PLUGINS_DEVELOPMENT.md)'s Version Pins | `cargo test -p frust-models` plus the ignored live Hub test |

**Bumping `ort`** ([plugins/onnx/README.md](../../plugins/onnx/README.md)'s Pin policy is the full
procedure): move the root pin; check that every prebuilt row `plugins/onnx/Cargo.toml` selects still
exists with the same feature set, and the new release against `api-17` and the crate's
`rust-version`; run the onnx gate suite (host tests on each desktop prebuilt row, the ignored live
tests, the Android and iOS compile gates, and one device smoke per platform that ships a runtime: on
Android a `frust plugin add onnx` app built as a release APK whose `lib/arm64-v8a` passes
`scripts/ci/page-size-check.sh`, started on a phone); then update the README's versions and
measurements.
