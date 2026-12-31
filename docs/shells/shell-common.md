# Shell Common: Plumbing Every Shell Shares

The platform-free `frust-shell-common` modules (app driver, frame gate, render split, resampler,
signal-poll seams, devtools and GPU seams) and the key types and macros every shell is built on.

Owning crates: `frust-shell-common`, `frust` (facade macros)

Read when: changing the app driver, the frame gate inputs, the render-thread split vocabulary, a
signal-poll seam or the GPU handle slot.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-shell-common::app_tree` | Type-erased `AppTree` driver letting a native shell own and drive any app's rebuild/layout/paint/event/semantics cycle without generics |
| `frust-shell-common::frame_gate` | Shared run/skip frame decision and pacing used by both continuous-loop mobile shells; `LayoutKnobs::resolve(no_skip, audit, no_retained)` takes one `KnobSource { compile, runtime }` per knob (`FRUST_NO_LAYOUT_SKIP`, `FRUST_LAYOUT_AUDIT`, `FRUST_NO_RETAINED_LAYERS`) |
| `frust-shell-common::render_split` | UI-thread/render-thread split vocabulary (scene handoff, lifecycle commands, completion barrier) every shell's default frame path uses. `FrameMeta.paint_serial` travels with the `SceneFrame` and every encode site calls `SurfaceRenderer::note_scene_serial` first; the helper `publish_resident_pages(frame, pages)` is what each shell's one-line bridge calls to publish the ledger after a committed scene |
| `frust-shell-common::resample` | `PointerResampler` — one lane per `PointerId`, emitting a frame-boundary-interpolated `Move` per contact while passing `Down`/`Up`/`Cancel` through losslessly (`flush` drains every lane early, unresampled); shared by both mobile shells |
| `frust-shell-common` (signal-poll seams) | Small process-global slot-plus-poll seams (surface mode, theme override, fonts, system UI) drained once per frame — surface mode and system UI on mobile only; theme override, fonts and the default locale on every shell, desktop included: a per-frame `LocaleDefaultWatcher`, polled beside `ThemeOverrideWatcher` (whose `poll` returns `Option<OverridePoll>`: `Pinned(theme)`, `Following(theme)` or `Cleared`), reports a change of `frust_text::default_locale_generation`, and the shell re-pushes the active theme so a layout + paint pass re-faces untagged text. `locale_default` also holds `BackgroundFlush` (atomic, one trigger per background transition, re-armed on foreground) and the `FontCacheFlush` trait `TextContext` implements, which flush the persisted font-oracle cache (`flush_font_cache`) once per lifecycle `Hidden` edge, never at focus loss or a pause that stays visible: iOS `frust_did_enter_background` after the `Paused` push (re-armed by `will_enter_foreground`/`frust_resume`), Android `native_on_stop` after the `Paused` push (re-armed by `native_on_start`/`native_on_resume` and by `native_sync_lifecycle` when the replayed facts say started), desktop `sync_app_lifecycle` when the derived target is `Hidden` (every window minimized or occluded, or suspended; re-armed on `Inactive`/`Resumed`) plus a separate once-per-exit flush (close `Exit` arm and `exiting()`, so menu Quit is covered); web flushes nothing (no persistent cache). The latch absorbs a repeated `Hidden` report; a report whose every flush failed leaves it unarmed so the next hide retries, and `went_to_background_outcome` returns the per-context `BackgroundFlushOutcome` (the first failure a hook sees logs at warn, later ones at debug). Also the process-global retained-ledger slot (`publish_retained_ledger`/`latest_retained_ledger`: `try_lock`, never blocks the UI thread, one-frame-stale by design) and the repaint-owed flag (`request_retained_repaint`/`take_retained_repaint`; Android/iOS frame gates OR it in, desktop/web redraw instead) |
| `frust-shell-common` display-feature packs (`ffi_support`) | The ten-float-per-feature wire (`DISPLAY_FEATURE_STRIDE`) both mobile shells send folds and cutouts in: `display_features_from_pack` decodes a logical pack, skips malformed features and returns how many it dropped over `DisplayFeatures::MAX`; `scale_display_feature_pack` turns Android's physical px into logical first; `physical_display_feature_pack` recovers the physical pack from stored features, so a density change needs no second copy; `merge_display_features` replaces only that half of the insets and answers `None` for no change |
| `frust-shell-common::devtools` (feature `devtools`) | Shell-side `DevtoolsBackend` implementation plus the per-frame UI-thread hop and pump each shell drives; see [DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md) |
| `frust-shell-common::gpu` (feature `gpu`) | Replaceable, generation-tagged slot a shell publishes its live GPU device handle into through an RAII `GpuPublisher` (last writer wins; republishing the same generation is a no-op; `withdraw`/`Drop` compare-and-clear, so an older owner dying late never clears a newer device), read with `with_gpu_handle` (lock released before the closure runs) and `gpu_handle_generation`, and surfaced as `frust::gpu::with_context` (see [RENDER_ARCHITECTURE.md](../RENDER_ARCHITECTURE.md)'s GPU Seam). Desktop, Android and iOS each publish after every successful surface install and withdraw when their render owner exits, so an Android Activity recreate publishes a new generation; on the mobile inline path a device-rebuilding re-install publishes on the next frame. The Android load-time pre-init device is never published before the first install, and is kept only if it already has every feature requested through `frust::gpu::request_optional_features` that its adapter offers, else rebuilt synchronously (`gpu-feature-request-forfeits-android-preinit`) |

The Android (`platform/android/frust-embedding`), iOS (`platform/ios/FrustEmbedding`) and web
(`platform/web`) embeddings ship inside their shell crates, so a project reaches them wherever cargo
resolves those crates. `frust-drive`'s `packages::locate` finds the directory and
`platform_wiring::sync` records it per host: Android's `frust.embedding.dir` key in the gitignored
`local.properties`, the iOS `ios/FrustEmbedding` symlink, and for web a build-time lookup by
`web_build` (see [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)).

## Panics at the Boundary

`guard` (`ffi_support`) catches a panic at an FFI entry point and logs
`frust-shell: panic caught at FFI boundary in {what}: {message}`: the payload when it is a `&str`
or `String`, else a placeholder, with newlines as a literal `\n`, cut at 1024 bytes. User data in a
panic message therefore reaches the log. `run_guarded_thread` ends its line with the same text.

The Android and iOS create paths run the first rebuild through `contain_first_rebuild`. If that
rebuild panics and `AppTree::rebuild_failure` shows a poisoned root, it logs `panic caught in the
first rebuild` and keeps the app handle, so the first frame's rebuild shows the notice; otherwise
it resumes the panic for the outer `guard`. After a later rebuild panic caught by `guard`, the
frame loop continues and the next rebuild installs the notice. The root's side is in
[view-and-component.md](../core/view-and-component.md). The desktop shell has no unwind boundary
around rebuild, a web panic traps, and release profiles abort, so no notice appears there.

## Key Types

| Type | Purpose |
|------|---------|
| `AppTree` / `new_boxed_app` / `new_boxed_app_with` | Type-erased app driver each shell's FFI/event-loop layer owns and calls into for every lifecycle callback. Beside the lifecycle passes it carries the host-signal drains a shell polls: `take_clipboard_write()`/`take_paste_request()` (destructive, one-shot) and `selection_toolbar()`/`selection_toolbar_generation()` (a level plus a counter to diff), and the key-state pushes `set_modifiers`/`cancel_held_keys` and the host signal `set_platform_text_input` (Android or iOS, read back as `EventCtx::platform_text_input()`) with its readback `key_left_to_platform` (the last key press or release a widget left to the platform text system), each delegating to the matching `RenderRoot` method; `advance_input_time(now)` reports the shell's clock at input receipt (the clock it passes to `paint`) to `RenderRoot::advance_input_time`, defaulting to a no-op; `hosted_surface_frames` and `report_hosted_surface` expose the hosted-surface records and handshake (see [native-view-hosting.md](native-view-hosting.md)); a host MUST report again on `ViewCommand::HostedSurface` with size `None` and drawable false for an id it already holds, which is re-sent whenever the marker instance for an id changes |
| `FrameGate` / `FrameInputs` / `FrameDecision` | Shared run/skip decision the continuous-loop mobile shells consult every tick |
| `RenderCommand` / `Ack` / `AckWaiter` / `SceneFrame` | UI-thread↔render-thread lifecycle and scene-handoff vocabulary underlying each shell's default split frame path |
| `SurfaceMode` / `ResolvedSurfaceMode` / `SurfaceModeWatcher` | Host translucency declaration latch plus per-frame resolved-mode publication |
| `WindowMetricsPublisher` | Shared, change-guarded path every shell drives to provide window-shape context without per-frame re-provides (see [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md)) |
| `android_app!` / `ios_app!` / `web_app!` / `app!` | Facade macros binding a generated app's state/logic to the fixed JNI / C-ABI export set, the wasm-bindgen start shim, and the desktop entry point |
