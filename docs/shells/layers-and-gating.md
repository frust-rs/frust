# Host Tiers, Layer Dependencies and Unsafe Zones

The shell tiers, what every shell depends on, how the facade selects a shell per target, and where
each shell confines its unsafe code.

Owning crates: all `frust-shell-*` crates

Read when: adding a dependency to a shell crate, changing target gating or the facade selection, or
touching a sanctioned-unsafe zone.

## Overview

SHELLS is the seam between the platform-agnostic core+scene+render+text+theme+reactive stack and
each concrete host. `frust-shell-common` is the platform-free plumbing every shell shares: a
type-erased app driver, the frame-gate pacing decision, the render-thread split vocabulary, the
platform-view differ, and a handful of signal-poll seams. Above it sit four host tiers:

- **Desktop** — `frust-shell-desktop` is the shared winit core (event loop, frame pipeline,
  input/IME/theme translation, accessibility) for *every* desktop host, plus the `DesktopExtensions`
  seam and the `DesktopConfig`/`MenuSpec` vocabulary. Three thin per-OS crates —
  `frust-shell-macos`, `frust-shell-windows`, `frust-shell-linux` — implement that seam with native
  integration the core neither knows nor should know about.
- **Android** and **iOS** — `frust-shell-android` and `frust-shell-ios` are FFI/frame-callback
  integration points that own their host's lifecycle end to end.
- **Web** — `frust-shell-web` (`crates/frust-shell-web`) is a winit host like Desktop, but not
  a *desktop* host, so it sits directly on `frust-shell-common` — the way the two mobile shells do —
  rather than depending on `frust-shell-desktop`, whose core is entangled with `accesskit_winit`,
  `pollster::block_on` bring-up, a render thread and `frust-paths` cache I/O, none of which exist on
  `wasm32-unknown-unknown`. It carries its own copy of that core's winit-*generic* halves (input
  mapping, the reactive-owner event wrap, the `WindowMetrics` publish, brightness-follow) under a
  must-not-diverge contract (`crates/frust-shell-web/src/app_handler.rs`'s header).

Every concrete shell drives rebuild → layout → paint → encode → present and translates platform
input/lifecycle/theme/insets/IME/deep-link/back/platform-view signals into the framework's
vocabulary.

## Layer Dependencies

Every concrete shell depends on `frust-core` (`RenderRoot`, widget tree, input, insets, semantics),
`frust-scene` (renderer-agnostic `Scene`/`SceneBuilder`), `frust-text` (a `TextContext` threaded
through layout), `frust-theme` (theme delivery, brightness/design-language state), `frust-render`
(`SurfaceRenderer`, encode/present, pipeline cache) and `frust-reactive` (`ReactiveRuntime`,
`deep_link`, `back`, `menu`, `task`). Desktop and Android also depend on `frust-paths` for cache-dir
persistence, and Android on `frust-plugin` to install the JavaVM/Context handle plugins read and on
`frust-assets` to install the asset manager — the
same `nativeInitPlatform` call first installs the app's files/cache directories into `frust-paths`
(`install_android_dirs`), so `data_dir()`/`cache_dir()` resolve there. iOS depends on
`frust-plugin` too (in its `cfg(target_os = "ios")` table), to dispatch app-delegate events and run
launch hooks through `frust_plugin::apple`.

`frust-shell-common` is a hard platform-free leaf: no `jni`/`ndk`/`winit` dependency, no unsafe
code, and no reactive dependency in its shipped surface, so every concrete shell can share it
unconditionally. Platform FFI lives only in the concrete shells — `winit` + `accesskit_winit` in
`frust-shell-desktop`, `jni`/`ndk`/`accesskit_android` in `frust-shell-android`,
`objc2`/`accesskit_ios` in `frust-shell-ios`, `winit` alone (no AccessKit — there is no web adapter)
in `frust-shell-web`, and the per-OS desktop bindings below.

**The three per-OS desktop crates depend only on `frust-shell-desktop`** plus `winit`, whatever
narrow seam they push into or are handed (`frust-reactive` for macOS memory pressure and Quit, and
declared but unused by Windows, `frust-theme` for the Windows brightness hook, and on macOS
`frust-shell-common` for the `ViewCommand` vocabulary its platform-view hook receives) and their own
native bindings — never on each other, and nothing in the shared core depends on them.

`frust-shell-macos` additionally depends on `frust-plugin`, to resolve a slot's `view_type` through
the desktop view-factory registry: one of **three shell → substrate edges**, beside
`frust-shell-android`'s and `frust-shell-ios`'s. In each a shell meets plugins at the leaf substrate
without depending on any plugin (see [PLUGINS_ARCHITECTURE.md](../PLUGINS_ARCHITECTURE.md)). The
macOS edge and its `frust-shell-common` one are unconditional, so the OS-neutral core is compiled
and unit-tested on every build host.

**`frust-shell-web` depends only on `frust-shell-common`**, never on `frust-shell-desktop`, for the
Overview's reasons. Its `winit` edge rides the desktop tier's workspace pin — a second `winit`
identity would be a resolution hazard.

**Hot patching is an opt-in feature chain, never default.** `frust`'s `hotpatch` forwards to
`hotpatch` on `frust-core`, `frust-shell-common`, `frust-shell-desktop`, `frust-shell-android` and
`frust-shell-ios`; each shell's own `hotpatch` implies `devtools`. The shared leaf's feature carries
the in-app apply (chunk decode, the unix loopback patch-file hand-off, a safe entry into
`frust-hotpatch`) over the devtools transport
([DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md)); absent it `frust-hotpatch` is not in the
graph. Each shell registers one `frust_core::set_patch_listener` callback that only signals: desktop
sends `ShellUserEvent::HotPatched` through its winit proxy, Android and iOS raise their frame gate's
signals-dirty input (`request_patch_frame`). The seam, layout witness and `__frust_hotpatch_anchor`
are CORE's ([CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md)).

### Target gating

The `frust` facade is the only place that names a per-OS or per-tier shell crate. It gates each
dependency and the matching extension-selection/entry-point arm under the identical `cfg(target_os =
…)` — or `cfg(target_arch = "wasm32")` for the browser tier, whose own target table carries
`frust-shell-web` where the non-mobile, non-wasm table carries `frust-shell-desktop`.

| Target | Shell composition |
|--------|-------------------|
| macOS / Windows / Linux | shared desktop core + that OS's extension crate |
| other desktop hosts (BSDs) | shared desktop core + the whole-set no-op extensions — window, input, theme and accessibility all work; only native identity and a native menu bar are absent (menu chords still fire through the core's key path) |
| Android | `frust-shell-android` only; the desktop core is excluded (winit's `android-activity` edge does not build there and the app is JNI-driven) |
| iOS | `frust-shell-ios` only; the desktop core is excluded, keeping winit and `accesskit_winit` out of an iOS build entirely. The `app!` macro still emits a `__frust_main` **stub** on iOS, because the generated `main.rs` binary target Xcode builds calls it — it logs and exits non-zero rather than looking like an app that started and vanished |
| Web (`wasm32-unknown-unknown`) | `frust-shell-web` only; the desktop core is excluded (see the Overview, and `crates/frust-shell-web/Cargo.toml`'s own header). `frust::web_app!` mirrors `android_app!`/`ios_app!`: an unconditional, self-gating invocation whose generated `#[wasm_bindgen(start)]` shim expands to nothing off `wasm32`, and `app!` emits it under the identical gate |

Hot patching is available on the desktop shells (macOS, Linux, Windows x64 MSVC), the Android shell
(arm64) and the iOS shell on the simulator; a physical iOS device is refused when the builder parses
the target triple, and the web shell at compile time (`frust-hotpatch` is a `compile_error!` on
`wasm32`) — see `no-hot-reload-restart-is-a-rebuild` in [LIMITATIONS.md](../LIMITATIONS.md).

### Sanctioned-unsafe zones

Each concrete shell confines all unsafe/FFI code to one named module — `jni_glue` on Android,
`ffi_glue` on iOS, `appkit_glue` on macOS, `win32_glue` on Windows — so each platform boundary is
auditable as a single surface. The exceptions: on iOS `accessibility`'s `IosA11yAdapter::new` holds
one block and each `ios_app!` wrapper forwards into `ffi_glue` from one `unsafe` block;
`frust-shell-desktop` holds one macOS-only block (`render.rs`'s `build_overlay_surface`); macOS has
a second zone, `title_buttons`' `cfg(macos)` AppKit section; Android's other `unsafe` modules are
`adpf::platform` (`dlsym`, `gettid`) and debug-only `tls_keys`, a pthread-key scan logged at load
and after the first presented frame. `frust-shell-common` and `frust-shell-linux` hold none,
hot-patch code included (its loader's `unsafe` lives in `frust-hotpatch`); render-thread scheduling
goes through `frust-reactive::thread_policy`, with a bare `libc` call only for
`FRUST_NO_THREAD_TUNING`. Android's and iOS's zones also hold their one `OverlaySurface::new` call
(and iOS the overlay exports). The register of what each zone may do, and the `# Safety`/no-unwind
rules, live in [CODE_STANDARDS.md](../CODE_STANDARDS.md) § Language Idioms.

`surface_mode`'s writer set is pinned by a source-scan conformance test: exactly one call site per
platform may publish a resolved surface mode, a single-writer contract that keeps the signal-poll
seam race-free without a lock.
