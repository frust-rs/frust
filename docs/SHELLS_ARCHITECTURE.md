# Frust - SHELLS Architecture

## Overview

SHELLS is the seam between the platform-agnostic core+scene+render+text+theme+reactive stack and
each concrete host. `frust-shell-common` is the platform-free plumbing every shell shares: a
type-erased app driver, the frame-gate pacing decision, the render-thread split vocabulary, the
platform-view differ, and a handful of signal-poll seams. Above it sit four host tiers:

- **Desktop** — `frust-shell-desktop` is the shared winit core (event loop, frame pipeline,
  input/IME/theme translation, accessibility) for *every* desktop host, plus the
  `DesktopExtensions` seam and the `DesktopConfig`/`MenuSpec` vocabulary. Three thin per-OS
  crates — `frust-shell-macos`, `frust-shell-windows`, `frust-shell-linux` — implement that seam
  with native integration the core neither knows nor should know about.
- **Android** and **iOS** — `frust-shell-android` and `frust-shell-ios` are FFI/frame-callback
  integration points that own their host's lifecycle end to end.
- **Web** — `frust-shell-web` (`crates/frust-shell-web`) is a winit host like Desktop, but not a
  *desktop* host, so it sits directly on `frust-shell-common` — the way the two mobile shells do —
  rather than depending on `frust-shell-desktop`, whose core is entangled with `accesskit_winit`,
  `pollster::block_on` bring-up, a render thread and `frust-paths` cache I/O, none of which exist on
  `wasm32-unknown-unknown`. It carries its own copy of that core's winit-*generic* halves (input
  mapping, the reactive-owner event wrap, the `WindowMetrics` publish, brightness-follow) under a
  must-not-diverge contract (`crates/frust-shell-web/src/app_handler.rs`'s header).

Every concrete shell drives rebuild → layout → paint → encode → present and translates platform
input/lifecycle/theme/insets/IME/deep-link/back/platform-view signals into the framework's vocabulary.

See [ARCHITECTURE.md](ARCHITECTURE.md) for how SHELLS relates to the other units.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-shell-common::app_tree` | Type-erased `AppTree` driver letting a native shell own and drive any app's rebuild/layout/paint/event/semantics cycle without generics |
| `frust-shell-common::frame_gate` | Shared run/skip frame decision and pacing used by both continuous-loop mobile shells; `LayoutKnobs::resolve(no_skip, audit, no_retained)` takes one `KnobSource { compile, runtime }` per knob (`FRUST_NO_LAYOUT_SKIP`, `FRUST_LAYOUT_AUDIT`, `FRUST_NO_RETAINED_LAYERS`) |
| `frust-shell-common::render_split` | UI-thread/render-thread split vocabulary (scene handoff, lifecycle commands, completion barrier) every shell's default frame path uses. `FrameMeta.paint_serial` travels with the `SceneFrame` and every encode site calls `SurfaceRenderer::note_scene_serial` first; the helper `publish_resident_pages(frame, pages)` is what each shell's one-line bridge calls to publish the ledger after a committed scene |
| `frust-shell-common::platform_view` | Differ turning per-paint platform-view frames into an idempotent create/update/dispose backlog for embedding native views |
| `frust-shell-common::resample` | `PointerResampler` — one lane per `PointerId`, emitting a frame-boundary-interpolated `Move` per contact while passing `Down`/`Up`/`Cancel` through losslessly; shared by both mobile shells |
| `frust-shell-common` (signal-poll seams) | Small process-global slot-plus-poll seams (surface mode, theme override, fonts, system UI) drained once per frame — surface mode and system UI on mobile only; theme override, fonts and the default locale on every shell, desktop included: a per-frame `LocaleDefaultWatcher`, polled beside `ThemeOverrideWatcher`, reports a change of `frust_text::default_locale_generation`, and the shell re-pushes the active theme so a layout + paint pass re-faces untagged text. `locale_default` also holds `BackgroundFlush` (atomic, one trigger per background transition, re-armed on foreground) and the `FontCacheFlush` trait `TextContext` implements, which flush the persisted font-oracle cache (`flush_font_cache`) once per lifecycle `Hidden` edge, never at focus loss or a pause that stays visible: iOS `frust_did_enter_background` after the `Paused` push (re-armed by `will_enter_foreground`/`frust_resume`), Android `native_on_stop` after the `Paused` push (re-armed by `native_on_start`/`native_on_resume` and by `native_sync_lifecycle` when the replayed facts say started), desktop `sync_app_lifecycle` when the derived target is `Hidden` (every window minimized or occluded, or suspended; re-armed on `Inactive`/`Resumed`) plus a separate once-per-exit flush (close `Exit` arm and `exiting()`, so menu Quit is covered); web flushes nothing (no persistent cache). The latch absorbs a repeated `Hidden` report; a report whose every flush failed leaves it unarmed so the next hide retries, and `went_to_background_outcome` returns the per-context `BackgroundFlushOutcome` (the first failure a hook sees logs at warn, later ones at debug). Also the process-global retained-ledger slot (`publish_retained_ledger`/`latest_retained_ledger`: `try_lock`, never blocks the UI thread, one-frame-stale by design) and the repaint-owed flag (`request_retained_repaint`/`take_retained_repaint`; Android/iOS frame gates OR it in, desktop/web redraw instead) |
| `frust-shell-common::pressed_keys` | `PressedKeys<P>`, the winit-free pairing of each held physical key with the logical key reported at its press (64 at most, the oldest dropped past that), so a release names the key that went down; it also hands back the keys pressed under Meta for a host that sends them no release. Desktop and web use it directly, the mobile shells through `hardware_key` (see Cross-cutting host signals) |
| `frust-shell-common::hardware_key` | The hardware-keyboard router both mobile shells call from their FFI glue, which holds no mapping of its own: Android key codes and USB HID usages to `NamedKey` (`named_from_android_keycode`/`named_from_hid_usage`), meta state and `UIKeyModifierFlags` to `Modifiers`, `resolve_key` (a named key wins; a Ctrl or Meta chord reads the unmodified character, so `Ctrl+C` is `c`; control characters, `UIKeyInput*` strings and text over 16 bytes give no key), `route_press` (the table under Cross-cutting host signals) and `HardwareKeys::dispatch`, which pushes the chord (`AppTree::set_modifiers`), pairs each release with its delivered press, releases everything on a cancel (`AppTree::cancel_held_keys`) and answers a `KeyVerdict`. `KeyAction` (0 down, 1 up, 2 modifiers only, 3 cancel) and `KeyVerdict` (0 not delivered, 1 delivered, 2 handled) are a numeric ABI shared with the Kotlin view and `frust_ffi.h` |
| `frust-shell-common::devtools` (feature `devtools`) | Shell-side `DevtoolsBackend` implementation plus the per-frame UI-thread hop and pump each shell drives; see [DEVTOOLS_ARCHITECTURE.md](DEVTOOLS_ARCHITECTURE.md) |
| `frust-shell-common::gpu` (feature `gpu`) | Replaceable, generation-tagged slot a shell publishes its live GPU device handle into through an RAII `GpuPublisher` (last writer wins; republishing the same generation is a no-op; `withdraw`/`Drop` compare-and-clear, so an older owner dying late never clears a newer device), read with `with_gpu_handle` (lock released before the closure runs) and `gpu_handle_generation`, and surfaced as `frust::gpu::with_context` (see [RENDER_ARCHITECTURE.md](RENDER_ARCHITECTURE.md)'s GPU Seam). Desktop, Android and iOS each publish after every successful surface install and withdraw when their render owner exits, so an Android Activity recreate publishes a new generation; on the mobile inline path a device-rebuilding re-install publishes on the next frame. The Android load-time pre-init device is never published before the first install, and is kept only if it already has every feature requested through `frust::gpu::request_optional_features` that its adapter offers, else rebuilt synchronously (`gpu-feature-request-forfeits-android-preinit`) |
| `frust-shell-common::overlay` | The platform-neutral overlay core every overlay host shares: `OverlayTable<L, S>` (per overlay id a layer plus its surface; see Native-view hosting), the `OverlaySwitch` parser for `FRUST_OVERLAYS` (first non-blank source wins: runtime then compile-time `FRUST_OVERLAYS`, then the `FRUST_OVERLAY_SPIKE` alias the same way, so a runtime `FRUST_OVERLAY_SPIKE=0` switches off a baked-in alias), the `FrameRequest` latch, `assemble_overlay_cuts` and the `SkewWindow` present-skew report. Generic over layer and surface, no GPU or platform type, no `unsafe` |
| `frust-shell-desktop` | The shared winit core: event loop, UI-thread/render-thread surface split, accessibility adapter, paced wake, pipeline-cache and window-state persistence — plus the `DesktopExtensions` seam and the `DesktopConfig`/`MenuSpec` vocabulary the per-OS crates read. Also the zero-config dev-preview entry point |
| `frust-shell-desktop::platform_view` | The OS-neutral desktop platform-view host: owns the shared differ, ingesting each paint's frames right after `RenderRoot::paint` and draining the batch to the per-OS hook right after the frame is submitted, then acknowledging it; plus the two lifecycle resets (replay on surface re-create, drop-everything on suspend) |
| `frust-shell-macos` | AppKit integration: the native menu bar (a standard application menu plus the app's own spec, qualifying chords as key equivalents), hide-on-close and Dock-reopen lifecycle, the reopen observer in its `appkit_glue` unsafe zone, and the platform-view host below |
| `frust-shell-macos::platform_view` | The AppKit (Mode A) native-view host: resolves a slot's `view_type` to a plugin factory, parents the returned `NSView` above winit's content view, and places/shows/disposes it from every later command. Its slot bookkeeping, geometry mapping and retain accounting sit behind a `NativeViewOps` seam and compile on every host; only the AppKit implementation is `cfg(target_os = "macos")` |
| `frust-shell-windows` | Win32 integration: taskbar identity, window/taskbar icons, an `HMENU` menu bar with chord accelerators, and titlebar brightness — every `unsafe` and every `windows-sys` call confined to `win32_glue` |
| `frust-shell-linux` | Wayland `app_id`/X11 `WM_CLASS` plus the X11 window icon, through winit's own cross-platform API. Deliberately thin: no GTK/X11 binding, no native menu bar (menu chords fire through the core's key path), no `unsafe`, one hook implemented |
| `frust-shell-android` | Sanctioned-unsafe JNI FFI boundary, app-binding macro, and Choreographer-synced frame pipeline; carries the theme precedence ladder and the conformance-pinned resolved-surface-mode publish site; hosts the host-testable `overlay_state` (`OverlayLedger`, `OverlayMode`, `pair_cuts`) and segmented render tail (see Native-view hosting) and calls `frust_render::native_import::install` first in `render_scene`; the logger initialisation that runs first in `JNI_OnLoad` also installs, once, a panic hook (`panic_hook`) that logs one error-priority line under the `frust` tag with the panic location, thread name and message (cut at 1024 bytes, logged in every build mode), then chains to the previous hook, so `panic=abort` and the unwind guard are unchanged; an app's later `std::panic::set_hook` replaces it |
| Render-thread scheduling (`schedule_render_thread`, Android and iOS) | Each mobile `render_loop` starts by putting its thread in `frust_reactive::thread_policy`'s `Frame` class (Android: nice `min(inherited, -4)`, so the UI thread's inherited -10 is kept; iOS: `QOS_CLASS_USER_INTERACTIVE`); Android logs `thread_policy::runtime_policy_summary()` there. The background runtime keeps tokio's blocking-pool size (no cap, no thread-start hook) and lowers only blocking-pool threads, once each on their first job, inside the `spawn_blocking` facade (`Background`: nice reference + 10 / `QOS_CLASS_UTILITY`; idle keep-alive `BLOCKING_KEEP_ALIVE`, 10 s); its async workers keep what they inherit. `FRUST_NO_THREAD_TUNING` restores the fixed render-thread priority (Android's -4 written over the inherited value) and tokio's defaults; desktop and web schedule nothing |
| `frust-shell-android` pipeline-cache persistence (`jni_glue::CachePersistence`) | The split render thread persists the Vulkan pipeline-cache blob once per surface after the warm-up is done (checked after each frame), again on `SurfaceDestroyed` after the ack and on a stray `Pause`, only when it differs from the bytes the file holds — a slot a writer updates only after its write succeeded. Writers run detached (`frust pipeline-cache writer`) with a generation ticket taken on the reading thread, so writes serialize and an older blob never lands over a newer one; a persisted blob also seeds the process's next install, and a writer thread the OS refuses is retried on the next frame. Log lines: `pipeline cache persisting N B <after warm-up\|on surface destroy\|on pause> (<n> pipelines)`, then `pipeline cache written N B <moment> to <path>`, or `… (unchanged, not rewritten; …)`. The inline `FRUST_NO_RENDER_THREAD` path persists once at install (`… at install`); iOS has no blob (Metal lacks `PIPELINE_CACHE`) |
| `frust-shell-android::adpf` | The opt-in performance-hint (ADPF) session, off unless `FRUST_ADPF` is set to a non-`"0"` value (otherwise the render thread logs `ADPF off (default; set FRUST_ADPF=1 to opt in)`): one session per process over the UI and render threads, owned by the render thread's `RenderHint` (`RenderHint::open(ui_tid)` in `render_loop`) and parked in a process-wide slot; opened on the first rendered frame of a continuous loop while a surface is installed and the activity resumed, closed on pause (`suspend`, from the UI thread, until `resume`), on surface destroy and when the render thread exits; target = the display period from recent Choreographer deltas, actual = the frame's UI spans plus its encode span, one report per frame (API 35+ through `AWorkDuration`, 33-34 the basic call). Its NDK entry points are `dlsym`-resolved from `libandroid.so` in the Android-only `platform` submodule, so a missing symbol (below API 33) leaves it off; the session logic is host-tested in `tests/adpf.rs`. Measured and kept opt-in (`android-adpf-opt-in-measured` in LIMITATIONS.md) |
| `frust-shell-android` frame sync (`ffi_support::FrameSyncLatch`) | One JNI crossing per `doFrame`, `nativeFrameSync(handle) -> Long`, answers which of Kotlin's polls have anything to report: bit 0 IME surface changed (or an IME-side input arrived), 1 clipboard write pending, 2 paste request pending, 3 system-UI generation advanced, 4 app brightness flipped; Kotlin then makes only the `nativeImeState`/`nativeTakeClipboardWrite`/`nativeTakePasteRequest`/`nativeSystemUiState`/`nativeAppIsDark` calls whose bit is set, while the platform-view command poll stays per frame by design (its peek acknowledges the last batch). The latch holds a drained clipboard value until the matching `nativeTake*` call and records the IME and brightness baselines Kotlin last read, including reads outside a sync (`native_ime_state`, `native_app_is_dark`); it is one latch per process, reset when a different handle syncs. `FRUST_NO_FRAME_SYNC` (any non-`"0"` value) answers `FRAME_SYNC_ALL_BITS` (`0x1F`) without syncing, so every poll runs. A `perf-trace` build arms Kotlin's poll timers through the additive `nativePerfTrace` export and logs one `frust-perf jni ticks= sum_us= sync_us= polls_us= timer_overhead_ns=` line per 120 frames; `tests/frame_sync.rs` covers the latch |
| `frust-shell-ios` | Sanctioned-unsafe C-ABI FFI boundary, app-binding macro, and CADisplayLink-driven frame pipeline, with optional present-sync gating against platform-view geometry. `FrustSceneDelegate` forwards a web-browsing `NSUserActivity` (a universal link) through the same `handleDeepLink` path as a custom-scheme link, cold start and running; each mobile shell holds ONE pending link until the Rust side is ready (Android forwards any intent data URI the same way) |
| `frust-shell-web::app_handler` | Winit-generic host-signal translation ported from `frust-shell-desktop` (input mapping, the reactive-owner event wrap, theme delivery, window-metrics publish) plus, gated to `wasm32`, the `browser_loop` submodule owning the canvas-bound event loop and frame turn (`spawn_app`/`run_app`) |
| `frust-shell-web::pacing` | Pure paced-wake decision logic composing the browser's two wake mechanisms (`requestAnimationFrame` redraws, `ControlFlow::WaitUntil` deadlines) |
| `frust-shell-web::render` | The single-thread inline frame executor (`WebFrameExecutor`) over the wgpu surface: swapchain reconciliation, encode/acquire/submit, and the cold-page adapter-retry bring-up |
| `frust-shell-web::input` | `TouchTracker` — maps every winit touch `id` to a per-sequence slot and emits `InputEvent::PointerContact` for each contact, the mobile shells' multi-contact model; the one input mapping with no `frust-shell-desktop` twin |
| `frust-shell-web::ime` | The hidden-`<input>` overlay bridging real browser composition into `ImeEvent::Compose`/`Commit`, and the canvas re-dispatch that keeps plain typing on winit's existing key path — see Cross-cutting host signals below |
| `frust-shell-web::logging` | Routes the `log` facade to the browser console (`console_log`/`console_error_panic_hook`), idempotent against the facade's own install, plus a `?log=` query-param level knob |

The Android (`platform/android/frust-embedding`), iOS (`platform/ios/FrustEmbedding`) and web
(`platform/web`) embeddings ship inside their shell crates, so a project reaches them wherever cargo
resolves those crates. `frust-drive`'s `packages::locate` finds the directory and
`platform_wiring::sync` records it per host: Android's `frust.embedding.dir` key in the gitignored
`local.properties`, the iOS `ios/FrustEmbedding` symlink, and for web a build-time lookup by
`web_build` (see [CLI_ARCHITECTURE.md](CLI_ARCHITECTURE.md)).

## Layer Dependencies

Every concrete shell depends on `frust-core` (`RenderRoot`, widget tree, input, insets, semantics), `frust-scene`
(renderer-agnostic `Scene`/`SceneBuilder`), `frust-text` (a `TextContext` threaded through layout), `frust-theme` (theme delivery,
brightness/design-language state), `frust-render` (`SurfaceRenderer`, encode/present, pipeline cache) and `frust-reactive`
(`ReactiveRuntime`, `deep_link`, `back`, `menu`, `task`). Desktop and Android also depend on `frust-paths` for cache-dir
persistence, and Android on `frust-plugin` to install the JavaVM/Context handle plugins read — the same `nativeInitPlatform` call
first installs the app's files/cache directories into `frust-paths` (`install_android_dirs`), so `data_dir()`/`cache_dir()`
resolve there.

`frust-shell-common` is a hard platform-free leaf: no `jni`/`ndk`/`winit` dependency, no unsafe code, and no reactive dependency
in its shipped surface, so every concrete shell can share it unconditionally. Platform FFI lives only in the concrete shells —
`winit` + `accesskit_winit` in `frust-shell-desktop`, `jni`/`ndk`/`accesskit_android` in `frust-shell-android`,
`objc2`/`accesskit_ios` in `frust-shell-ios`, `winit` alone (no AccessKit — there is no web adapter) in `frust-shell-web`, and the
per-OS desktop bindings below.

**The three per-OS desktop crates depend only on `frust-shell-desktop`** plus `winit`, whatever narrow seam they push into or are
handed (`frust-reactive` for macOS memory pressure and Quit, `frust-theme` for the Windows brightness hook, and on macOS
`frust-shell-common` for the `ViewCommand` vocabulary its platform-view hook receives) and their own native bindings — never on
each other, and nothing in the shared core depends on them.

`frust-shell-macos` additionally depends on `frust-plugin`, to resolve a slot's `view_type` through the desktop view-factory
registry: the **second shell → substrate edge** after `frust-shell-android`'s, for the same reason — a shell reads the leaf
substrate to host a plugin's native view without depending on any plugin (see [PLUGINS_ARCHITECTURE.md](PLUGINS_ARCHITECTURE.md)).
That edge and the `frust-shell-common` one are unconditional, so the OS-neutral core is compiled and unit-tested on every build
host.

**`frust-shell-web` depends only on `frust-shell-common`**, never on `frust-shell-desktop`, for the Overview's reasons. Its
`winit` edge rides the desktop tier's workspace pin — a second `winit` identity would be a resolution hazard.

**Hot patching is an opt-in feature chain, never default.** `frust`'s `hotpatch` forwards to `hotpatch` on `frust-core`,
`frust-shell-common`, `frust-shell-desktop`, `frust-shell-android` and `frust-shell-ios`; each shell's own `hotpatch` implies
`devtools`. The shared leaf's feature carries the in-app apply (chunk decode, the unix loopback patch-file hand-off, a safe entry
into `frust-hotpatch`) over the devtools transport ([DEVTOOLS_ARCHITECTURE.md](DEVTOOLS_ARCHITECTURE.md)); absent it
`frust-hotpatch` is not in the graph. Each shell registers one `frust_core::set_patch_listener` callback that only signals:
desktop sends `ShellUserEvent::HotPatched` through its winit proxy, Android and iOS raise their frame gate's signals-dirty input
(`request_patch_frame`). The seam, layout witness and `__frust_hotpatch_anchor` are CORE's
([CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md)).

### Target gating

The `frust` facade is the only place that names a per-OS or per-tier shell crate. It gates each dependency and the matching
extension-selection/entry-point arm under the identical `cfg(target_os = …)` — or `cfg(target_arch = "wasm32")` for the browser
tier, whose own target table carries `frust-shell-web` where the non-mobile, non-wasm table carries `frust-shell-desktop`.

| Target | Shell composition |
|--------|-------------------|
| macOS / Windows / Linux | shared desktop core + that OS's extension crate |
| other desktop hosts (BSDs) | shared desktop core + the whole-set no-op extensions — window, input, theme and accessibility all work; only native identity and a native menu bar are absent (menu chords still fire through the core's key path) |
| Android | `frust-shell-android` only; the desktop core is excluded (winit's `android-activity` edge does not build there and the app is JNI-driven) |
| iOS | `frust-shell-ios` only; the desktop core is excluded, keeping winit and `accesskit_winit` out of an iOS build entirely. The `app!` macro still emits a `__frust_main` **stub** on iOS, because the generated `main.rs` binary target Xcode builds calls it — it logs and exits non-zero rather than looking like an app that started and vanished |
| Web (`wasm32-unknown-unknown`) | `frust-shell-web` only; the desktop core is excluded (see the Overview, and `crates/frust-shell-web/Cargo.toml`'s own header). `frust::web_app!` mirrors `android_app!`/`ios_app!`: an unconditional, self-gating invocation whose generated `#[wasm_bindgen(start)]` shim expands to nothing off `wasm32`, and `app!` emits it under the identical gate |

Hot patching is available on the desktop shells (macOS, Linux, Windows x64 MSVC), the Android shell (arm64) and the iOS shell on
the simulator; a physical iOS device is refused when the builder parses the target triple, and the web shell at compile time
(`frust-hotpatch` is a `compile_error!` on `wasm32`) — see `no-hot-reload-restart-is-a-rebuild` in
[LIMITATIONS.md](LIMITATIONS.md).

### Sanctioned-unsafe zones

Each concrete shell confines all unsafe/FFI code to one named module — `jni_glue` on Android, `ffi_glue` on iOS, `appkit_glue` on
macOS, `win32_glue` on Windows — so each platform boundary is auditable as a single surface. The exceptions: on iOS
`accessibility`'s `IosA11yAdapter::new` holds one block and each `ios_app!` wrapper forwards into `ffi_glue` from one `unsafe`
block; `frust-shell-desktop` holds one macOS-only block (`render.rs`'s `build_overlay_surface`); macOS has a second zone,
`title_buttons`' `cfg(macos)` AppKit section; Android's other `unsafe` modules are `adpf::platform` (`dlsym`, `gettid`) and
debug-only `tls_keys`, a pthread-key scan logged at load and after the first presented frame. `frust-shell-common` and
`frust-shell-linux` hold none, hot-patch code included (its loader's `unsafe` lives in `frust-hotpatch`); render-thread scheduling
goes through `frust-reactive::thread_policy`, with a bare `libc` call only for `FRUST_NO_THREAD_TUNING`. Android's and iOS's zones
also hold their one `OverlaySurface::new` call (and iOS the overlay exports). The register of what each zone may do, and the `#
Safety`/no-unwind rules, live in [CODE_STANDARDS.md](CODE_STANDARDS.md) § Language Idioms.

`surface_mode`'s writer set is pinned by a source-scan conformance test: exactly one call site per platform may publish a resolved
surface mode, a single-writer contract that keeps the signal-poll seam race-free without a lock.

## The Desktop Extension Seam

`DesktopExtensions` is an eleven-hook trait, every method defaulted to a no-op, invoked where a
native integration has something to say. `NoExtensions` implements none and is what the zero-config
preview installs, so that path pays nothing for the seam.

| Hook | When | Motivating use |
|------|------|----------------|
| `on_event_loop_builder` | before the loop is built | builder-only winit extensions — the Windows accelerator message hook |
| `on_window_attributes` | before the window is created | attributes winit accepts only at creation: Linux's `with_name`, a window icon |
| `on_window_created(&Arc<Window>)` | once, after creation, before the window is shown | attaching a native menu to the live handle; retaining the window |
| `native_accelerator(&Chord) -> bool` | once per menu item chord, after `on_window_created`, as the core builds its menu table | saying the native menu consumes that chord, so the core leaves its key to the menu |
| `pump` | once per frame, at the top of the redraw pass | draining the extension's own queue so what it delivers is visible to *this* frame's rebuild |
| `take_menu_activation() -> Option<MenuActivation>` | once per frame, right after `pump` | handing the core one native activation (item id plus `MenuTrigger`) to route |
| `on_theme_brightness_changed` | whenever the resolved brightness actually moves | Windows titlebar theming |
| `on_platform_view_commands(&Arc<Window>, scale, &[ViewCommand])` | once per frame, right after the frame is submitted | placing plugin-provided native views — macOS's AppKit host |
| `on_platform_views_suspended` | the window or its surface is going away | removing every hosted native view before it is orphaned |
| `on_close_requested() -> CloseAction` | on a close request | macOS hide-instead-of-quit |
| `window_maximized(&Window) -> Option<bool>` | wherever the core reads maximized: each resize-driven publish and the persistence snapshot | a macOS undecorated window reads it from its frame, so winit's `is_maximized` does not cancel AppKit's edge resize |

Two contracts shape it. **Static dispatch, not `dyn`:** the builder hook hands out a
`DesktopEventLoopBuilder` that a platform crate extends through winit's own `EventLoopBuilderExt*`
traits (object safety would bite); there is one extension per binary anyway. **Only three hooks
receive the window:** `on_window_created` (an `&Arc` the extension retains if a later hook needs it),
`on_platform_view_commands` (fires in the frame path and must parent into that exact window), and
`window_maximized` (a borrowed `&Window`). The other eight stay unit-testable with no live loop.

`CloseAction::Exit` (the default) exits the loop, running the real shutdown path: `run_app`
returns, the frame executor drops, the render thread joins after a final present and its
best-effort cache persist. `CloseAction::KeepRunning` leaves the eventual exit to the extension.

### Configuration vocabulary

`DesktopConfig` (app name, reverse-DNS id, window icon, menu spec, last-window-close policy,
initial/min/max window size, opt-in window-state persistence, `decorations` (`Full`/`None`/`NoTitleBar`,
creation-time only), macOS `title_buttons`) and the `MenuSpec`/`MenuItemSpec`/`MenuRole` tree are
plain data defined in `frust-shell-desktop` — the lowest crate both the core and the per-OS shells
(which build a native menu from the spec) share. They cannot live in the facade, which depends on
the shell crates and never the reverse; the facade **re-exports** them instead. `IconData` is re-exported *renamed* as `DesktopIconData`, because the facade
already carries `frust-widgets`' `IconData` (an in-UI vector icon).

An app item's shortcut is a `Chord` in the shortcut grammar (`MenuItemSpec::with_shortcut("Mod+O")`,
which panics on a spec that does not parse, or `with_chord`); `MenuSpec::app_items` lists the app
items depth-first and `accelerator_shorthand` spells a chord for muda. A per-OS shell installs
natively only the chords its menu can take without stealing typed keys — macOS a Command or Control
chord or a function key; Windows Ctrl plus a letter, digit, Space or named key (no Win key, Ctrl+Alt
or symbol key), or a function key other than bare F10 and Alt+F4. Every other chord (all of them on
Linux, the BSDs and the zero-config preview) stays on the core's key path, with no menu shortcut shown.

The core consumes the title, geometry and `decorations` fields (`window_state` persists size,
position and maximized state; precedence, file and clamp: [SHELLS_DEVELOPMENT.md](SHELLS_DEVELOPMENT.md)
§ Desktop window geometry; `decorations` is applied in `window_attributes` before the extension's
pre-create hook); the rest, `title_buttons` included, is carried for the per-OS shells, and `DesktopConfig::default()`
reproduces the zero-config preview window exactly. An icon is a decoded, tightly-packed RGBA8 buffer
whose dimensions are checked at construction — this tier carries no image decoder (decoding is the
tooling tier's job, see [CLI_ARCHITECTURE.md](CLI_ARCHITECTURE.md)).

### Menu activations

Menus are built with `muda` — an `NSMenu` tree on macOS, an `HMENU` on Windows — and activations
travel a **push bridge**, not a poll: the dirty-driven core takes an activation only in a redraw,
so draining muda's channel alone would leave one sitting until an unrelated event produced a frame
(Windows accelerators are the sharp case: winit sees no event to wake on). Each per-OS crate
installs muda's handler, filters the activation against its own spec's ids, tags its `MenuTrigger`
(macOS: AppKit's current event is a key press; Windows: `TranslateAcceleratorW` is running), queues
it (bounded, oldest dropped) and requests a redraw through a `MenuWaker`; `take_menu_activation`
hands out one per frame and re-wakes while more remain. macOS and Windows keep separate copies of
this strategy — each owns its platform's menu vocabulary — and must not diverge in behavior.

**The desktop core is the single producer of `menu_events()`.** At window creation it installs
every app item into the root (`RenderRoot::set_menu_commands`, `native` from `native_accelerator`),
so with no native menu a chord still fires its item once the focus path and the app's shortcuts
decline the key ([CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md)'s Keyboard Shortcuts and Traversal).
It routes a native activation through `RenderRoot::activate_menu_item` (an accelerator is replayed
down the focus path first, a click runs the item's handlers directly), queues the fired ids (64,
oldest dropped) and pushes exactly one per frame to `frust_reactive::push_menu_event`: the menu
source is a single-slot signal, so a batch would coalesce. App code reads the facade's
`menu_events()` (compiled on **every** target): a `MenuEvent` is the item id plus a monotonic
sequence, so the same item twice reads as two. The spec is read once, at window creation, so an
item's label, chord and enabled state are fixed, and an item stays selectable while a modal pod is
open (reported, with the main tree's handlers masked).

### Per-OS desktop integration

| Concern | macOS | Windows | Linux |
|---------|-------|---------|-------|
| App identity | resolved app name titles the application menu (configured name → bundle display name → executable stem → default) | `app_id` becomes the process AppUserModelID, claimed before the first window exists so the taskbar honors it | `app_id` becomes the Wayland `app_id` and X11 `WM_CLASS`, via winit's `with_name` |
| Icon | not attached (macOS wants an application icon, which the bundle carries) | both `ICON_SMALL` (titlebar/alt-tab) and `ICON_BIG` (taskbar) | X11 window icon; Wayland has no window-icon protocol and sources it from the `.desktop` entry instead |
| Menu | always builds the standard application menu (About/Hide/Hide Others/Show All/Quit) and appends the app's spec after it, so even a menu-less app gets a conventional bar with a working ⌘Q; qualifying chords become key equivalents | builds only the app's own spec, qualifying chords becoming `TranslateAcceleratorW` accelerators; a role this platform cannot perform is dropped rather than faked, and the quit role is realized by the shell itself (an owned item mapped to `WM_CLOSE` — muda's predefined quit is inert under winit) | no native menu bar; every app item's chord fires through the core's key path |
| Theme | winit handles it | titlebar brightness follows the app's resolved theme through winit's `Window::set_theme`, re-issued on every change the core signals; a resolution arriving before the window exists is held pending | winit handles it |
| Close / quit | `quit_on_last_window_closed = false` hides the window and keeps the loop running; a Dock re-activation brings it back | default exit-on-close | default exit-on-close |
| Activation policy | winit's, deliberately: it sets `NSApplicationActivationPolicy` while launching, so a competing call here could only disagree with it | n/a | n/a |
| Decorations | `None`: borderless + resizable; `NoTitleBar`: transparent title bar + full-size content view, traffic lights kept and placed from `TitleButtons` via `NSWindow` (skipped in fullscreen) | frame removed by winit's `WM_NCCALCSIZE`; the shell adds the undecorated DWM shadow | X11 Motif hints / Wayland client-side mode; nothing shell-side |
| Window commands | the `frust-core` queue is drained after each dispatch and per frame: `BeginMove`/`BeginResize` become `drag_window`/`drag_resize_window` (macOS `BeginResize` is a no-op), `RequestClose` takes `on_close_requested`; `WindowState` is republished on seed/`Resized`/`Focused`/`Occluded`/after commands | same | same |

Two macOS shapes are load-bearing. **Reopen** is observed through
`NSApplicationDidBecomeActiveNotification` on a notification observer registered beside winit's
delegate, because winit owns `NSApplication`'s delegate and `applicationShouldHandleReopen:` is
therefore unreachable. **Quit** is a frust-owned item answered synchronously on the main thread (so it works while the
window is hidden and no frames are produced) that ends in AppKit's `terminate:`, which skips the
whole handler `Drop` chain. Both carry accepted limitations
(`desktop-macos-reopen-gap-already-active`, `desktop-macos-quit-skips-executor-drop`,
and `desktop-macos-app-menu-title-process-name` for the unbundled menu title) in
[LIMITATIONS.md](LIMITATIONS.md).

Every per-OS crate compiles **inert off its own target**: native bindings sit in a
`cfg(target_os)` dependency table and each native entry point pairs its real body with a
do-nothing stand-in, so the workspace builds on any host while only the platform-free halves (menu planning, the
titlebar latch, the lifecycle state machine) stay host-testable. Failure is always degradation: a
refused menu install or unattachable icon logs and the app runs without it; a chord the menu cannot take stays on the key path.

## Data Flow

### Desktop frame path

winit events drive `AppTree`'s rebuild → layout → paint, then hand the scene across the render-split channel for the render thread
to encode and present (or run the tail inline, under the `FRUST_NO_RENDER_THREAD` kill switch). The loop is dirty-driven, not
continuous: a frame runs when something asks for one, and a paced request resolves its next wake from that paint's outcome.

The desktop shell persists a pipeline cache through `frust-paths` after each surface install, so later launches skip pipeline
compilation on adapters that advertise `PIPELINE_CACHE` (in wgpu 30.0.1 any Vulkan adapter, never Metal or DX12); loading is
best-effort, reading through to a legacy macOS cache base. See [CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md).

### Mobile frame path

Both mobile shells gather an identical `FrameInputs` OR-list each tick — input-for-input comparable across platforms — and consult
the shared `frame_gate` for a run/skip decision before rebuild → layout → paint → present. Android drives it from a Choreographer
callback, iOS from a CADisplayLink tick. Every shell gates layout on the drained change flags or a force (first layout, surface
size/scale change, iOS surface reinstall); the frame gate alone decides whether a frame runs.

`focus_or_ime_changed` is an *edge* (from a focus/IME generation counter, cached per handle,
committed only on a frame that actually runs), not a level: a steady focus session neither forces
a frame every tick nor blocks pacing, so a paced (`CosmeticLoop`) frame like a blinking caret
throttles to the theme's `cosmetic_loop_rate` even while focused, while a focus/IME transition
forces exactly one frame. `deferred_callbacks_pending` is the other run-forcing input, a peek at
CORE's pending-result-flush flag so a Housekeeping flush owed with nothing else dirty still runs.
`repaint_owed` (from the required `AppTree::repaint_pending`, gathered before the gate decides) is a run-forcing input too, and a disqualifier for `is_paced_only_frame`, so a repaint request is never held to the paced interval; `take_repaint_owed` drains once the frame is committed to run. When it is the sole input (`is_repaint_only_frame`) and no layout is forced, both shells run a **paint-only frame**: no tracked rebuild, change-flag drain, layout or pre-paint semantics publish, while presented-frames, the retained ledger, paint, the `needs_frame` latches and platform-view ingest still run, and semantics publish after paint whenever paint moved the semantics generation. There is no wake hook on mobile: the Choreographer/CADisplayLink tick every active frame.

**Per-request paced interval:** a paced request may name its own cadence (`PaintOutcome::paced_interval`, core's MIN-fold over the
pass). Each mobile shell latches it for the *next* tick's pre-paint decision; desktop reads it straight into its next wake. Both
resolve it through `max(cap, requested)`: the theme's `cosmetic_loop_rate` is a **ceiling, not a target**. The mobile pacing
anchor re-anchors to `now` when the interval changes, so a flip cannot double-fire, and a tick carrying the focus/IME edge
tightens pacing back to the bare theme cap (see [LIMITATIONS.md](LIMITATIONS.md)).

### iOS render-thread split

`frust-shell-ios`'s default (split) executor overlaps startup: the render thread is spawned and starts GPU bring-up
(adapter/device/renderer-ready) *before* the UI thread joins the background font-preinit thread, so the two longest serial
stretches of cold start run concurrently. Both share one startup-span recorder (`SharedStartupSpans`) that locks only for its own
record/take, never across the blocking GPU tail (drawable acquire plus submit), a UIKit watchdog hazard; after the first present
the render thread drops to a lock-free handle. The threads race onto one startup line, so read each span's own delta, not its
position.

Frame pacing is unchanged (two frames in flight, `crates/frust-gpu/src/surface.rs`); pre-acquiring a drawable was rejected, as one
parked across a `Pause` is a watchdog hazard. A `perf-trace`-only `FRUST_PACE_TRACE` dial emits one `frust-perf ios-pace` line per
rendered frame (wake/idle/acquire/ submit/loop time plus `p2p_us`, the submit-to-submit cadence). `FramePasses::total` sums the UI
and render threads' concurrent spans, so it is a cost, not an interval to read a dropped vsync out of.

### Web frame path

The single-thread inline executor (`WebFrameExecutor`, `crates/frust-shell-web/src/render.rs`) — mirroring the desktop core's
`FrameExecutor::Inline` encode→acquire→submit tail — is this tier's **first-class** path, not a fallback: `wasm32-unknown-unknown`
has no OS threads and wgpu's handle types are not `Send`/`Sync` there. Redraws ride `requestAnimationFrame`; a paced wake rides
winit's `ControlFlow::WaitUntil`, serviced by the browser's Prioritized Task Scheduling API (falling back to `setTimeout`) rather
than a heavily-clamped bare-`setTimeout` chain, every deadline computed on `web_time::Instant`
(`crates/frust-shell-web/src/pacing.rs`), the type winit itself uses there. The swapchain is reconciled against the canvas's real
size every frame, because winit reports `inner_size` as 0x0 until its `ResizeObserver` has fired. Surface bring-up is `async` out
to the caller (no `pollster::block_on`, which would block the page's one JS thread) and retries a cold page's `requestAdapter()`,
which can spuriously answer `null` (a GPU-process warm-up race). There is no pipeline-cache I/O: a page has no filesystem, so the
renderer starts on an empty cache.

The tier's gate vehicle is the standalone [examples/web-gallery](../examples/web-gallery) workspace
(`frust::web_app!`: input, theme-follow, resize/DPR, repaint); its README holds the evidence.

### Native-view hosting

Paint-time view frames feed the `platform_view` differ, an idempotent create/update/dispose backlog (plus overlay commands,
below). The two mobile shells **poll** it across their FFI boundary and apply it frame-paired against present, converting each
rect to physical px. Desktop has neither boundary nor poller: ingest after paint, then **push** the batch to
`DesktopExtensions::on_platform_view_commands` after the frame is submitted, acknowledged as the hook returns, rects in **logical
points** (plus the scale factor). A hosted view can lead its surroundings by **at most one frame**
(`desktop-platform-view-frame-lead` in [LIMITATIONS.md](LIMITATIONS.md)); pairing would need a presented-frame id the desktop
executor does not publish. A suspend removes every hosted view; every surface bring-up replays `Create` + `Update` per live slot.

Mode A is an opaque frust surface with hosted views above it (frust content cannot paint over a
view); Mode B is a translucent surface with the views below, hole-punched.

Android never re-parents the `FrustSurfaceView`'s root `FrameLayout` (`surfaceDestroyed` would fire
inside a frame): plugins add siblings in `android.R.id.content` and pad the root (native-widgets chrome).

| Platform | Mode | Overlays (frust paint above a Mode A view) |
|----------|------|--------------------------------------------|
| macOS | A: plugin `NSView` above winit's content view, nothing forwarded into it, the frust slot behind it covered | shipped behind `FRUST_OVERLAYS` (default off; verified in both paint orders) |
| iOS | A or B per the host's `translucentSurface`; a refused translucent surface degrades to A | shipped behind `FRUST_OVERLAYS` (default off), Mode A only; device-verified |
| Android | A by default, B on host opt-in; a refused translucent surface degrades to A | shipped behind `FRUST_OVERLAYS` (default off; Pixel 5 passed) |
| Windows, Linux, web | none | none |

**One overlay table.** Android, iOS and macOS drive the same `OverlayTable<L, S>`: the render side takes the live surfaces out for
the length of a frame and lands them afterwards, so a withdraw or layer replacement that meets a surface in flight never blocks.
The hand-back is deferred: a layer comes back only after its surface dropped (the land that drops it), and no UI thread waits for
that. The table gives ordering and leak-freedom, not memory safety (wgpu-hal retains a `CAMetalLayer` itself; an Android window
dies at `surfaceDestroyed` regardless).

**Android overlay host.** `ingest_scene` (the UI thread's call in `app/frame.rs`) cuts the frame's command list at the visible
slots; each cut is an overlay, announced by two JSON ops additive to the frozen create/update/updateParams/dispose set: `overlay`
{overlay, aboveSlot, rect `[x,y,w,h]` physical px, rangeStart, rangeEnd} and `disposeOverlay` {overlay}. Kotlin `FrustViewHost`
stacks one input-transparent translucent `SurfaceView` above the slot's view (hidden with the slot) — Mode A only; Mode B
acknowledges and ignores the ops. Each view reports through `nativeOverlaySurfaceChanged`/`nativeOverlaySurfaceDestroyed`, and
`nativeOverlayMode` reads the knob; `media` selects `setZOrderMediaOverlay` (an A/B arm). With the knob **off** (the default) the
frame path is byte-identical. Rust side: the shared table plus host-testable `overlay_state` (wire helpers stay in `ffi_support`);
its `OverlayLedger` pairs cut ranges with the drawn frame id (16 kept). The overlay lock is never held across the main-surface
acquire or a present, and `surfaceDestroyed` never waits: an idle overlay's surface and window are released before it returns, one
out for a frame at that frame's land, so that frame may present into a destroyed window (the present fails; the table's
`ANativeWindow` reference keeps the object valid — `android-overlay-withdraw-after-return`). The render tail presents main, then
overlays; a `frust-overlay skew` line logs every 120 frames. On-top overlays sit above every native view, so frust content
interleaved between two slots covers the later one (`android-overlays-cover-later-slots`). **Apple overlay hosts.** The differ,
the `overlay`/`disposeOverlay` ops (byte-identical to Android's) and the `FRUST_OVERLAYS` resolution are shared; Android's `media`
value means plain on. Ranges travel in the frame (`PaintedScene.overlay_cuts`); overlays present bottom to top after main. Each
overlay view sits directly above its own slot's view, so interleaved content stays under a later native control.
- **iOS:** one `FrustOverlayView` per overlay (own non-opaque `CAMetalLayer`, user interaction off, `presentsWithTransaction`
  mirroring the main layer), Mode A only (Mode B logs and ignores the ops), on the render-thread split; the layer is a sublayer of
  the view, sized on the main thread, and the render thread leaves `drawableSize` alone. Four additive C exports
  (`frust_overlay_mode`, `frust_overlay_attach`, `frust_overlay_detach`, `frust_overlay_take_released`, emitted by `ios_app!`,
  declared in `frust_ffi.h`) hand layers across: detach never waits, and `FrustViewHost` keeps a detached view hidden until it
  drains `frust_overlay_take_released`. With present-sync armed the UI thread presents the parked frame, main then overlays,
  inside one `CATransaction` (present before poll); otherwise the render thread presents them back to back. The handoff waits up
  to 50 ms for the UI thread, then drops the parked frame before any acquire or resize; surface change/create/destroy, self-heal,
  pause and detach clear it first, and a withdrawn overlay's parked present is dropped before its surface. An attached or resized
  overlay layer requests a frame.
- **macOS:** `FrustOverlaySurfaceView` (non-opaque `CAMetalLayer`, `hitTest` nil) is added above its slot's view at the command's
  rect. The seam is `extensions::overlays_enabled()` (macOS only) plus the `#[doc(hidden)]` `publish_overlay_layer(id, layer, w,
  h) -> bool` and `withdraw_overlay_layer(id)` (never waits). A withdrawn view is hidden at once and removed on
  `ShellUserEvent::OverlaysReleased` or the next drain; `on_platform_view_commands` may therefore be called with an empty batch
  while releases are pending or after a scale change, and `NativeViewOps::sync_overlay_scale` re-applies the backing scale so
  overlays stay sharp across 2x/1x moves. The main layer is a sublayer of winit's view, so hosted views and overlays sit above it.

**Texture wake.** A texture-sink push owes a frame (`frust::texture::request_frame`; see
[RENDER_ARCHITECTURE.md](RENDER_ARCHITECTURE.md)): mobile frame gates OR `texture_bus::take_frame_owed`
beside `take_retained_repaint`, desktop's `set_frame_request_hook` posts `ShellUserEvent::TextureFrameOwed`
(one shell per process assumed), and web does not poll it yet.

**Repaint wake.** `frust_core::request_repaint` (see [CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md)) is woken the same way: desktop and web install `set_repaint_hook` posting `ShellUserEvent::RepaintOwed` (desktop clears it beside the texture hook), and `take_repaint_owed` runs at the top of the frame. Desktop pushes semantics again after paint on every frame whose paint moved the semantics generation, and runs a frame paint-only (no rebuild, IME re-sync, change-flag drain, layout or pre-paint semantics push) exactly when `FrameCauses::paint_only` holds: a repaint pending and no other cause — no window or user event other than the repaint wake, nor self-requested redraw, since the last completed frame (`other_frame_cause`), tracked scope clean, no pending change flags or result flush, the last paint asked for no further frame, layout current. Web wakes on it but its rebuild stays unconditional.

Apple limits (full-window overlay per cut, creation-order stacking, a transparent overlay above a
hidden slot) are in [LIMITATIONS.md](LIMITATIONS.md) § `apple-overlay-limits`.

### Cross-cutting host signals

- **Event pass under root owner:** every shell routes input through `AppTree::event` inside a reactive
  `Owner.with` wrap (`frust-reactive`, a leaf, cannot wrap itself), so handlers see root-level contexts
  (`Theme`, `WindowMetrics`, root-component `init`-installed values) and, through `ComponentWidget::event`,
  their component's (see [CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md)). The pass is deliberately **not
  tracked** — entering a tracked scope resets dependencies and clears the dirty flag, which would
  unsubscribe the frame loop from pending wakes. Desktop forwards the secondary mouse button
  as `PointerButton::Secondary` through a delivery-latched gate — an Up dispatches iff its Down did —
  guaranteeing every Down/Up pair reaches `AppTree` paired even under pointer capture.
- **Touch contacts and resampling:** each mobile shell maps its platform's per-finger id onto a gesture-local
  `PointerId` slot (a gesture's first contact is always slot `0`) and delivers every contact as
  `InputEvent::PointerContact`, direct or `PointerResampler`-buffered (a `RawPointerSample` carries the same
  `pointer_id`; one resampler lane per contact). Every shell uses the same **lowest-currently-free-slot** rule — taken
  on `Down`, freed on `Up`/`Cancel`, never renumbering a live slot — implemented independently by Android's
  `TouchSlotMap` (`frust-shell-android::ffi_support`), iOS `FrustView`'s `freeSlots` and the web `TouchTracker`'s
  `free_slots`. Entries: `nativeOnTouch` (Android), `frust_dispatch_touch` (iOS); web has no resampler.
- **Desktop scale gestures:** ctrl+wheel (Linux/Windows) or ⌘+wheel (macOS) maps to `InputEvent::Scale` at the cursor,
  `scale_delta = exp(WHEEL_SCALE_RATE_PER_LINE × lines)` (0.1, ~10% per notch), so a widget never sees that chord as `Scroll`;
  a plain, Alt or Shift wheel stays `Scroll`. Winit's `PinchGesture` (macOS only at this pin) maps to the same stream with
  `scale_delta = 1.0 + delta`; see `desktop-pinch-linux-windows-unavailable` in [LIMITATIONS.md](LIMITATIONS.md).
- **Modifiers:** desktop and web push the chord to the root on every `ModifiersChanged` (`RenderRoot::set_modifiers`, read as
  `EventCtx::modifiers`) and clear it on window focus loss; the mobile shells push it with each hardware key and, when it changed,
  ahead of a touch (so a Shift- or Command-tap reads it), and reset it on a key cancel. Regaining focus pushes nothing, so a modifier
  still down on return reads as not held until the OS reports a change (seen on macOS after a Cmd-Tab round trip). macOS itself
  turns a Shift plus notch wheel horizontal (`Lines(n, 0)` with Shift held); a Shift pixel scroll is not swapped.
- **Key release:** every shell records each delivered press's logical key under its physical key (`pressed_keys`; on mobile the
  Android key code or HID usage) and sends `InputEvent::KeyUp` with that key when the same physical key lifts, so a release names
  the key that went down whatever its own text says; a release with no recorded press (unmapped, composing-suppressed, pressed
  before focus, kept by the platform) sends nothing. Window focus loss forgets the pairings and calls `RenderRoot::cancel_held_keys`;
  web does so on the window `blur` and on page hide, not on the canvas's `Focused(false)`, which fires whenever the IME overlay
  takes DOM focus while typing continues. Safari and UIKit may send no release for a key pressed under Meta, so on a Meta lift web
  and iOS release every key still recorded under it: late, never lost (macOS desktop sends it while Cmd is still held). A source
  with no release path sends the press then its release at once: the Android and iOS soft-keyboard action (Enter), web's
  DOM-carried keys and devtools-injected text.
- **Hardware keyboard (Android, iOS):** each platform key callback crosses once (`nativeOnKey`, a hand-written JNI export taking
  only the handle; `frust_key`, emitted by `ios_app!`) into `hardware_key`, and its verdict decides whether the platform still acts
  on the key. Typed text never reaches a focused editable as a key event; it stays on IME state sync. With no editable focused
  every mapped press is a key event; with one focused, `route_press` leaves these to the platform:

  | Press, editable focused | Android | iOS |
  |---|---|---|
  | A character without Ctrl or Meta (Alt alone types text) | platform | platform |
  | Enter, Backspace, Delete, under any modifiers | platform | platform |
  | The clipboard and select-all letters C/X/V/A | platform under Ctrl | platform under bare Command |
  | Arrows, Home/End, PageUp/PageDown | key event | platform |
  | Tab, Escape, function keys, Insert, every other chord | key event | key event |

  So a modified Enter, Backspace or Delete never reaches the app from a focused field. A bare Escape with a field focused answers
  handled even when declined, so the platform never also acts on it (Android would read Back); a handled press's release is kept
  from the platform too.
  **Android** (`FrustSurfaceView`): with no field focused a key is offered before the IME (`onKeyPreIme`), so an IME that eats
  hardware letters cannot swallow a bare-letter shortcut; with one focused the IME goes first and `onKeyDown`/`onKeyUp` offer it,
  after the Enter (editor action) and Ctrl edit-chord branches. Each event is offered once. A post-IME key the framework did not
  deliver to a focused field is typed or deleted through the input connection (the text fallback), so it cannot double-insert.
  Never offered: system and gamepad keys, a cancelled event other than the up of an offered down (so that key is still released),
  and a never-intercept set of system, media, telephony and assistant keys (back, home, volume, power among them). A dead key
  carries no character. The view takes key focus, when nothing in its window holds it, at surface creation, window focus
  and touch. **iOS** (`FrustViewController`): `FrustView` is first responder only while a field is focused, so the controller,
  above it in the responder chain, overrides `pressesBegan`/`Ended`/`Cancelled` and offers every press. It claims first responder
  whenever nothing holds keys (view appear, IME focus edges, app active, a touch-down on frust content) and never takes it from
  `FrustView` or a hosted text input, whose presses go to `super` unoffered; every press not handled goes on to `super`. UIKit sends
  no repeated `pressesBegan`, so a held key never repeats; `pressesCancelled` releases every held key. **Release edges:** Android
  cancels held keys at `onPause`/`onStop` and on view or window focus loss; iOS at resign-active, background and key-window loss
  (its own window only). The mapping tables and UIKit flag bits are unverified on hardware (Verification State).
- **Desktop file drop:** winit's `HoveredFile`/`DroppedFile`/`HoveredFileCancelled` events map onto `InputEvent::FileDrop`'s
  three `FileDropPhase`s. Files arrive one event each with no "that's everything" signal, so only a hover's first arrival
  dispatches (`Hover`, empty `paths`) and a `FileDropAccumulator` batches one drop's files into a single `Drop`. `position` is
  the last known cursor position (a `FileHoverLatch` re-dispatches `Hover` on each `CursorMoved`); `HoveredFileCancelled`,
  `CursorLeft` and any real mouse button each unlatch and dispatch one `Cancel` (`CursorLeft` then clears hover, see Cursor).
- **App lifecycle:** shells push `AppLifecycleState` (`push_app_lifecycle`) and `MemoryPressure`
  (`push_memory_pressure`, never moves the state; [CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md) § App Lifecycle):

  | Shell | Push site | Mapping |
  |---|---|---|
  | Android | `lifecycle.rs` `LifecycleFlags::target`, driven by `jni_glue` `native_on_start/stop/resume/pause/window_focus_changed` | `native_on_destroy`→Detached; !started→Paused; started+resumed+focused→Resumed; else Inactive. Memory: `FrustActivity.onTrimMemory`/`onLowMemory`→`native_on_trim_memory`→`trim_level_to_pressure`: RUNNING_MODERATE, RUNNING_LOW, BACKGROUND, MODERATE→Moderate; RUNNING_CRITICAL, COMPLETE+→Critical (pushes the event, then trims the render caches; iOS trims first); UI_HIDDEN/unknown→none. The OS refuses COMPLETE for a foreground process, and API 34+ itself sends only UI_HIDDEN and BACKGROUND |
  | iOS | `ffi_glue` pause/resume plus `frust_did_enter_background`/`frust_will_enter_foreground` | willResignActive→Inactive; didEnterBackground→Paused; willEnterForeground→Inactive; didBecomeActive→Resumed; never Detached; `didReceiveMemoryWarning`→`frust_memory_warning`→`TrimMemory` (render caches, any phase), then pushes Critical (iOS has one warning level) |
  | Desktop | `app_handler.rs` `sync_app_lifecycle` | any window focused→Resumed; all occluded/minimized or `suspended`→Hidden; else Inactive; never Paused/Detached. Memory (macOS only): a libdispatch memory-pressure source installed in `on_window_created` (WARN→Moderate, CRITICAL→Critical) merges into an atomic slot drained in `pump`; reports only, trims no render caches. Windows, Linux and web report none |
  | Web | `frust-shell-web` `app_handler.rs` | document hidden→Hidden; window focused→Resumed; else Inactive. Hidden tabs throttle timers (`frust-shell-web` `pacing.rs`) |

  **Cancelable exit** (`request_app_exit`): desktop `handle_close_requested` asks only when `resolve_close_action` yields
  `CloseAction::Exit`; macOS app-menu Quit is the frust item `frust.app.quit` (`QUIT_ID`); Windows menu Quit posts
  `WM_CLOSE`. Not asked: macOS Dock Quit, logout/shutdown, force quit, Android, iOS, web.
- **Window metrics** (logical size, scale, derived orientation, insets snapshot) are published where the window's
  shape changes, guarded by `WindowMetricsPublisher` (see [CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md)); desktop
  seeds default insets (winit 0.30 has no cross-platform safe-area accessor). On iOS 26+,
  `FrustViewController` also pushes four **physical** window-control corner sizes through
  `frust_set_corner_insets` (beside `frust_set_insets`); the Rust handle merges both calls into one
  `WindowInsets` (zero elsewhere and below iOS 26). An app's `FrustSceneDelegate` subclass owns
  `preferredWindowingControlStyle(for:)` and `windowScene.sizeRestrictions`; it stores the surface as `frustViewController` and roots the
  window at `makeWindowRootViewController(hosting:)` (default: that controller; a plugin may re-root).
- **Android edge-to-edge:** `FrustActivity`, not the manifest theme, owns edge-to-edge — `onCreate` calls androidx
  `enableEdgeToEdge` with transparent `SystemBarStyle`s, then on API < 35 adds `FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS` and (API 29+)
  clears the bar contrast scrim, so transparent bars and real insets arrive whatever the manifest theme; API 35+ enforces it.
  A legacy theme (no `windowDrawsSystemBarBackgrounds`) works but logs one warning naming the migration ([SHELLS_DEVELOPMENT.md](SHELLS_DEVELOPMENT.md)).
- **Theme and brightness** reach widgets through `RenderRoot::set_theme` and app code through a re-provide under the root
  owner; on desktop a third path fires the per-OS brightness hook only when the resolved brightness moves (one dark theme
  swapped for another fires nothing). Android also reads the resolved brightness back over JNI after every appearance change
  and on any frame whose `nativeFrameSync` word reports a flip, so a Rust-forced theme reaches the status bar.
- **Accessibility:** semantics `bounds` are logical, accesskit wants physical: all three shells push one assembly
  (`build_tree_update` / `tree_update_from_parts`) whose root carries `Affine::scale(sanitize_scale(scale))` (none at 1.0) —
  window scale factor on desktop, display scale on iOS, the frame's density on Android. Each queues a platform `ActionRequest`
  whole and drains the queue into `AppTree::perform_accessibility_action(target, action, data)` with no rebuild between requests.
  On macOS only, the desktop shell clears the string value of a node with Increment or Decrement and a numeric value: published
  as `AXValue`, that string leaves VoiceOver sending no decrement, so VoiceOver speaks such a control as a percent of its range.
- **Reduced motion** has its own sensor: Android watches the animator duration scale (`ContentObserver` plus an
  `onResume` re-read), iOS the UIKit notification plus an activation re-read, desktop nothing. Delivery bypasses the
  theme-override path (which would latch an override and pin brightness): each shell edits the motion field directly
  and marks appearance dirty so the gate cannot skip the tick.
- **OS text scale** follows that shape. Android pushes the effective scale at body size (16sp through `displayMetrics` /
  16dp, so Android 14+ nonlinear curves count) after `nativeInit`, in `onResume` and `onConfigurationChanged` (`fontScale` in
  `android:configChanges` keeps the activity). iOS pushes the `UIFontMetrics` body ratio (`scaledValue(for: 17)/17`) at the
  surface seed, on `appDidBecomeActive` and `UIContentSizeCategory.didChangeNotification`. Desktop and web report none (1.0).
  Both mobile shells compose `Theme::with_text_scale` over `Theme::authored_type_scale`, dedupe on their stored, clamped
  `os_text_scale`, and re-apply it on every whole-theme install beside the reduce-motion floor.
- **IME content type:** each focused widget publishes a content type (Normal/Password/ NoSuggestions/Terminal) and
  each shell destructures the editing state into its platform's payload — Android into `EditorInfo` input-type and IME
  flags (restarting the connection when the type changes on a steady-focused field), iOS into the `UITextInputTraits`
  matrix over its shared responder (every managed trait assigned in every arm), desktop into winit's `ImePurpose`, a
  cosmetic hint on Wayland only and never a secure-text-entry boundary. Both mobile shells reconcile the platform's
  IME mirror on a per-frame poll behind a divergence guard. The iOS text-input view reports no text to accessibility (the
  field's node, masked for a password, is the source). The Swift half is device-checked for password-field traits and a
  programmatic focus move; a Return-key focus move is not — [LIMITATIONS.md](LIMITATIONS.md) `ime-ios-content-type-unverified`.
- **Cursor:** desktop and web read `RenderRoot::cursor()` after every dispatch (`sync_cursor`, beside `sync_ime`) and push it
  through winit's `Window::set_cursor` (web: the canvas's CSS `cursor`) only on change, `winit_cursor_for` mapping each shape;
  mobile never reads it. On `CursorLeft` (web: a non-touch canvas `pointerout`) both call `RenderRoot::pointer_left`, re-sync
  the cursor and redraw if a hover ended. See [CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md)'s Hover and Cursor section.
- **Clipboard:** the framework side is two one-shot slots plus one inbound verb —
  `AppTree::take_clipboard_write`/`take_paste_request`, drained after a dispatch, and
  `InputEvent::EditCommand`, dispatched back. [CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md) owns
  those slots and the rule an asynchronous read inherits (bind the answer to the session recorded
  when the paste request is drained). Desktop and Android read asynchronously; iOS synchronously.
  **Desktop** serialises both operations on one lazily spawned worker thread owning the process's
  single `arboard::Clipboard`, because on X11/Wayland a read can block for as long as the selection's
  owner takes to answer; a finished read returns through the event-loop proxy as a fresh dispatch,
  and an outstanding read absorbs a later request. **Web** cannot go through winit (a browser grants
  clipboard access only to the focused editable), so the hidden IME overlay (see Web IME bridge)
  carries the `copy`/`cut`/`paste` listeners; an app- or toolbar-driven access uses
  `navigator.clipboard`, undefined outside a secure context (warns once). **Android** owns the
  clipboard on the JVM side: the Kotlin view drains the slots on frames `nativeFrameSync` flags and
  pushes verbs back through two host routes gated on a focused editable, the IME's context-menu action and hardware
  `Ctrl+C`/`X`/`V`/`A` (the one key route that becomes an edit command; see Hardware keyboard; quirks in
  [LIMITATIONS.md](LIMITATIONS.md)). **iOS** locks the `Native` toolbar policy at start-up (a later
  `set_selection_toolbar_policy` is refused) because `UIPasteboard.general.string`'s paste-notice exemption applies only to a
  system-initiated read from UIKit's own edit menu, for which the framework's view is the single responder (hardware bare
  `Cmd+C`/`X`/`V`/`A` too, which the key router leaves on that route); its read runs inside `paste(_:)`. Both mobile clipboard
  paths are device-unverified.
- **Web IME bridge:** winit's web backend never emits `WindowEvent::Ime` (upstream issue 4424 is open), so
  `frust-shell-web::ime` bypasses it with one hidden `<input id="frust-ime-overlay">` under `document.body`, opened
  when the focused widget publishes an active `ImeState` and removed when it stops. Its attributes come from the
  field's `ImeContentType` (a secret field gets `type="password"`); a hint that moves rebuilds the element, since a
  browser reads `type` only when it first classifies one. Composition is an explicit three-state session, because an
  *empty* `compositionend` is not reliably a cancel: the preedit is held one signal longer and resolved as a commit
  when an `input` follows, as a clear otherwise. winit's key listeners stay on the canvas, so the overlay
  re-dispatches each plain keystroke there — except an `Unidentified` `keydown` (a mobile soft keyboard), whose edit
  is taken from the `input` behind it. A soft keyboard's Backspace is the known gap. The same element is the page's
  clipboard surface. Device-unverified — see [LIMITATIONS.md](LIMITATIONS.md) `web-ime-residual-gaps`.
- **Web host signals with no browser counterpart:** accessibility (AccessKit ships no web adapter) and the in-app
  devtools UI-thread hop (a `wasm32` build has no sockets, so `frust-shell-web` forwards no `devtools` feature) are
  each a documented no-op (`push_semantics`/`pump_devtools` in `crates/frust-shell-web/src/app_handler.rs`). See
  [LIMITATIONS.md](LIMITATIONS.md) `web-a11y-devtools`.
- **Surface-mode resolution:** each mobile shell resolves the host's declared translucency mode
  against actual surface capabilities at configure time and republishes the verdict every frame.
- **Devtools UI-thread hop** (feature-gated): a backend call needing live app state queues onto a process-wide request
  each shell drains once per frame — desktop wakes via its winit proxy, the mobile shells pump at the top of every
  tick (their display loop runs continuously while resumed). An injected event dispatches through the shell's real
  input path. `FRUST_DEVTOOLS=0` is the one security-relevant kill switch — it skips starting the service even in a
  `devtools` build. Detail in [DEVTOOLS_ARCHITECTURE.md](DEVTOOLS_ARCHITECTURE.md).
- **Kill switches:** a set of additive, off-by-default env vars (`FRUST_NO_RENDER_THREAD`, `FRUST_NO_FRAME_GATE`,
  `FRUST_NO_ANIM_PACING`, `FRUST_NO_RESAMPLE`) each revert one frame-pipeline seam independently.

## Key Types

| Type | Purpose |
|------|---------|
| `AppTree` / `new_boxed_app` / `new_boxed_app_with` | Type-erased app driver each shell's FFI/event-loop layer owns and calls into for every lifecycle callback. Beside the lifecycle passes it carries the host-signal drains a shell polls: `take_clipboard_write()`/`take_paste_request()` (destructive, one-shot) and `selection_toolbar()`/`selection_toolbar_generation()` (a level plus a counter to diff), and the key-state pushes `set_modifiers`/`cancel_held_keys`, each delegating to the matching `RenderRoot` method |
| `FrameGate` / `FrameInputs` / `FrameDecision` | Shared run/skip decision the continuous-loop mobile shells consult every tick |
| `RenderCommand` / `Ack` / `AckWaiter` / `SceneFrame` | UI-thread↔render-thread lifecycle and scene-handoff vocabulary underlying each shell's default split frame path |
| `PlatformViewState` / `ViewCommand` | Generation-stamped native-sibling create/update/dispose backlog — polled by a mobile shell's embedding module, pushed by the desktop shell to its per-OS host |
| `SurfaceMode` / `ResolvedSurfaceMode` / `SurfaceModeWatcher` | Host translucency declaration latch plus per-frame resolved-mode publication |
| `WindowMetricsPublisher` | Shared, change-guarded path every shell drives to provide window-shape context without per-frame re-provides (see [CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md)) |
| `DesktopExtensions` / `NoExtensions` / `CloseAction` / `DesktopEventLoopBuilder` / `MenuActivation` | The per-OS desktop seam: its eleven hooks — including `on_platform_view_commands` (the per-frame native-view batch), `on_platform_views_suspended` (remove every hosted view) and the `native_accelerator`/`take_menu_activation` menu hand-off — the whole-set no-op, the close verdict, the builder type a platform crate extends, and one native activation (item id plus `MenuTrigger`, re-exported from `frust-core`) |
| `DesktopConfig` / `MenuSpec` / `MenuItemSpec` / `MenuRole` / `IconData` | Platform-independent desktop identity and native-menu vocabulary (an item's shortcut a `Chord`; `MenuSpec::app_items`, `accelerator_shorthand`), re-exported by the facade (`IconData` as `DesktopIconData`) |
| `MacosExtensions` / `WindowsExtensions` / `LinuxExtensions` | The three per-OS implementations, each built from a borrowed `DesktopConfig` and installed by the facade under its own target `cfg` |
| `android_app!` / `ios_app!` / `web_app!` / `app!` | Facade macros binding a generated app's state/logic to the fixed JNI / C-ABI export set, the wasm-bindgen start shim, and the desktop entry point |

## Verification State

The desktop tier is unevenly proven, and the gap is tracked rather than assumed closed:

| OS | Proven |
|---|---|
| **macOS** | Runtime-verified on hardware: real windows, the app-named menu bar, ⌘Q by both menu and accelerator, Hide/Show All, and close-then-Dock-click reopen. Menu chords, with synthetic input (macOS 27.2.1, Apple M4): a key equivalent runs its handler once per press and repeats while held; ⌘C in a focused field with a selection copies and fires no item, while a click on the item runs it; an item chosen with the arrows and Return runs directly; a key-path `?` item loses to the app's own `?` binding and fires by click. Keyboard access to the menu bar (Ctrl+F2) is unverified |
| **Windows** | Runtime-verified on hardware: titlebar/taskbar icon, AppUserModelID identity, titlebar theming, menu-bar activation delivery, accelerators, and quit. An accelerator enters the `HACCEL` only if its submenu is attached before the item is appended (documented at its `menu.rs` site). The chord-accelerator policy, trigger tagging and core routing are host-tested only: no Windows gate has run them |
| **Linux** | Proven by cross-target compilation only, plus every native call site read against its vendored source. Menu chords on the key path are host-tested only. Owed: a non-headless `app_id`/icon pass. See [LIMITATIONS.md](LIMITATIONS.md) `desktop-shells-runtime-unverified` |
| **Mobile hardware keyboard** | Compile, link and source-scan only: both shells' contract tests, the Android `cargo ndk` check and Kotlin compile, the iOS device and simulator checks, and an Xcode build of the playground for a device and a simulator. Android was run once with a physical Bluetooth keyboard (Xiaomi 12, 2026-11-30: key codes, both offer stages and the release edges behaved). No key has been pressed on an iPhone or iPad, so the HID table, the UIKit flag bits and the iOS responder claim are unverified on hardware (SHELLS_DEVELOPMENT.md § Hardware keyboard manual test) |
| **Decorations / window commands** | Linux (X11, Wayland), Windows and macOS gates all passed (SHELLS_DEVELOPMENT.md § Decorations and window commands); open: `desktop-windows-menu-bar-undecorated-unverified` |

Multi-window is out of scope: every desktop shell manages exactly one window (`desktop-single-window`).

## See Also

- [SHELLS_DEVELOPMENT.md](SHELLS_DEVELOPMENT.md) — device gates and this unit's version pins
- [CODE_STANDARDS.md](CODE_STANDARDS.md) — sanctioned-unsafe register, no-unwind-across-FFI rule
- [LIMITATIONS.md](LIMITATIONS.md) — the accepted-limitation entries referenced above
