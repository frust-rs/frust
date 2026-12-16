# Platform-Support Floors

The project-wide minimum platform per OS and why the Android floor is 29.

Owning crates: Gradle modules, `frust-shell-ios`, `frust-drive`, `frust-gpu`

Read when: adding an Android module or iOS target, or changing any platform floor.

## Platform-Support Policy

The minimum supported platform is a **project-wide constant, not a per-module choice**. Every module
must declare the same floor; the numbers are repeated in an in-file comment at each site. **A
mismatch fails in one of two ways, depending on direction** (both verified empirically):

- **App below library → hard build error.** AGP's manifest merger refuses it
  (`uses-sdk:minSdkVersion 24 cannot be smaller than version 29 declared in library
  [:frust-embedding] …`); `:app:processDebugMainManifest` fails and nothing is produced.
- **Library below app → silent behaviour change.** No error; the library just misses APIs it could
  have used, exactly as `IME_FLAG_NO_PERSONALIZED_LEARNING` did (below).

| Platform | Floor | Declared in |
|----------|-------|-------------|
| Android | **`minSdk = 29`** (Android 10) · `compileSdk = 36` | Every frust Gradle file that sets `minSdk`: `crates/frust-shell-android/platform/android/frust-embedding`, each plugin's `plugins/<name>/platform/android`, `crates/frust-drive/templates/app/android.tmpl/app`, the `android/app` of every example and of `benchmarks/frust_bench`, and the external-plugin test fixture (`crates/frust-drive/tests/fixtures/external-plugin`); `benchmarks/flutter_bench` keeps Flutter's `flutter.minSdkVersion` |
| iOS | **15.0** for the embedding package; **15.1** for new apps (the prebuilt ONNX Runtime archive needs it) | `crates/frust-shell-ios/platform/ios/FrustEmbedding/Package.swift` (`.iOS(.v15)`) and each app's `IPHONEOS_DEPLOYMENT_TARGET` (the app template sets 15.1) |
| macOS | **11.0** (`LSMinimumSystemVersion`, `[macos] minimum-system-version` overridable per app) | Three separate literals, none referencing another: `crates/frust-drive/src/manifest.rs`'s private `DEFAULT_MACOS_MINIMUM_SYSTEM_VERSION` (the manifest-parsed default, read back at build time); `crates/frust-drive/src/scaffold/context.rs`'s own `pub` const of the same name (the scaffold-time default that fills `{{ macos_minimum_system_version }}` in `crates/frust-drive/templates/app/macos.tmpl/Info.plist.tmpl`); and a hard-coded `<string>11.0</string>` test literal in `crates/frust-drive/src/scaffold/mod.rs`. This trio needs the same lockstep discipline as the Android table below but none of the three sites carries the in-file lockstep comment yet — treat that as open follow-up work |
| Windows | **10**, de facto — winit itself supports 7+ and only tests 10 regularly | Not an in-repo literal. The floor comes from the Win10-era API `frust-shell-windows` actually drives: winit's `Window::set_theme` (native titlebar light/dark theming) reaches DWM immersive dark-mode support, which requires Windows 10 1809+ |
| Linux | No distro floor; a GPU adapter able to run `frust-engine`'s ordinary (no-compute) render passes | Not declared per-distro anywhere in this repo. `crates/frust-gpu/src/context.rs` requests `Backends::from_env().unwrap_or_default()`, but there is no live GL fallback behind that request: `gles` is deliberately never compiled in for any target (Version-Pin Policy's per-target `wgpu`-backend bullet — Linux routes through the `vulkan`-only arm), so a Vulkan-less host has no backend to fall back to. The WebGL2/GLES3.0 ceiling itself is covered separately, by the engine's downlevel design rehearsing it against a real desktop adapter via `FRUST_ENGINE_DOWNLEVEL` ([RENDER_DEVELOPMENT.md](../RENDER_DEVELOPMENT.md)) — a materially lower bar than the deleted vello-classic tier — and Linux support remains an untested assumption while the desktop runtime gate is owed (see [manual-tests-desktop.md](../shells/manual-tests-desktop.md)) |

**Adding a new Android module?** Copy the floor and the lockstep comment. **Adding a new iOS
target?** `Package.swift`'s `platforms:` must stay **at or below** every consumer's
`IPHONEOS_DEPLOYMENT_TARGET` — a package minimum above the app's is a compile error.

### Why Android is 29

The floor is set by the NDK system-font API (`AFontMatcher`, API 29) that the font oracle uses,
so **lowering it is not a manifest-only change**: the oracle needs a pre-29 fallback first. The NDK
link platform equals minSdk: the scaffold's `cargoNdkBuild` passes `--platform` from `minSdkValue`;
the hot-patch builder's `API_LEVEL` (`crates/frust-drive/src/hotpatch/android.rs`) is a separate 29
— keep the two equal. The IME contract in `crates/frust-core/src/event/ime.rs` holds at 29. No gate
runs Android Lint — wiring `lintDebug` in is open work (*Verifying a floor change* below).

**Recorded follow-ups** the floor now unlocks, none adopted by this change:

- **haptics:** the sub-29 `createOneShot` fallback arms (API 26–28) are now unreachable.
- **secure-storage:** the `NotAvailable(UnsupportedApiLevel)` gate below API 28 is dead code, and
  the API 28–29 auth-validity path needs its own review.
- **native-widgets:** the Android typeface path still writes a cache file;
  `Font.Builder(ByteBuffer)` (API 29) removes that need. `SeekBar.setMin` stays unadopted by design
  (Rust-side range mapping).
