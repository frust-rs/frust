# Lifecycle, Window Metrics and Host Signal Plumbing

App lifecycle and memory-pressure pushes, window metrics and insets, Android edge-to-edge,
surface-mode resolution, the devtools hop and the kill switches.

Owning crates: `frust-shell-common`, `frust-shell-android`, `frust-shell-ios`,
`frust-shell-desktop`, `frust-shell-web`

Read when: changing `push_app_lifecycle`, `push_memory_pressure`, `request_app_exit`,
`WindowMetricsPublisher` inputs, the edge-to-edge setup or a frame-pipeline kill switch.

## Data Flow

### Cross-cutting host signals

- **App lifecycle:** shells push `AppLifecycleState` (`push_app_lifecycle`) and `MemoryPressure`
  (`push_memory_pressure`, never moves the state; [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md) §
  App Lifecycle):

  | Shell | Push site | Mapping |
  |---|---|---|
  | Android | `lifecycle.rs` `LifecycleFlags::target`, driven by `jni_glue` `native_on_start/stop/resume/pause/window_focus_changed` | `native_on_destroy`→Detached; !started→Paused; started+resumed+focused→Resumed; else Inactive (the unfocused half of split-screen stays resumed on Android 10+, so it reads Inactive and keeps drawing). Memory: `FrustActivity.onTrimMemory`/`onLowMemory`→`native_on_trim_memory`→`trim_level_to_pressure`: RUNNING_MODERATE, RUNNING_LOW, BACKGROUND, MODERATE→Moderate; RUNNING_CRITICAL, COMPLETE+→Critical (pushes the event, then trims the render caches; iOS trims first); UI_HIDDEN/unknown→none. The OS refuses COMPLETE for a foreground process, and API 34+ itself sends only UI_HIDDEN and BACKGROUND |
  | iOS | `ffi_glue` pause/resume plus `frust_did_enter_background`/`frust_will_enter_foreground` | willResignActive→Inactive; didEnterBackground→Paused; willEnterForeground→Inactive; didBecomeActive→Resumed; never Detached; `didReceiveMemoryWarning`→`frust_memory_warning`→`TrimMemory` (render caches, any phase), then pushes Critical (iOS has one warning level) |
  | Desktop | `app_handler.rs` `sync_app_lifecycle` | `suspended`→Hidden; else window focused→Resumed; else occluded or minimized→Hidden; else Inactive; never Paused/Detached. Memory (macOS only, `frust-shell-macos`): a libdispatch memory-pressure source installed in `on_window_created` (WARN→Moderate, CRITICAL→Critical) merges into an atomic slot drained in `pump`; reports only, trims no render caches. Windows, Linux and web report none |
  | Web | `frust-shell-web` `app_handler.rs` | document hidden→Hidden; window focused→Resumed; else Inactive. Hidden tabs throttle timers (`frust-shell-web` `pacing.rs`) |

  **Cancelable exit** (`request_app_exit`): desktop `handle_close_requested` asks only when
  `resolve_close_action` yields `CloseAction::Exit`; macOS app-menu Quit is the frust item
  `frust.app.quit` (`QUIT_ID`); Windows menu Quit posts `WM_CLOSE`. Not asked: macOS Dock Quit,
  logout/shutdown, force quit, Android, iOS, web.
- **Window metrics** (logical size, scale, derived orientation, insets snapshot) are published where
  the window's shape changes, guarded by `WindowMetricsPublisher` (see
  [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md)); desktop seeds default insets (winit 0.30 has no
  cross-platform safe-area accessor). On iOS 26+, `FrustViewController` also pushes four
  **physical** window-control corner sizes through `frust_set_corner_insets` (beside
  `frust_set_insets`). On iOS 27.1+ it also pushes the view's reserved regions
  (`frust_set_display_features`) and the system's vertical-bar edge (`frust_set_vertical_bar_edge`).
  The regions are read inside `updateConstraints()`, UIKit's only signal for a fold going active or
  inactive, and again from `viewDidLayoutSubviews`; a pose change can push transitional lists before
  the final one. The four calls are independently pushed halves of one `WindowInsets`: the merge
  functions in `frust-shell-common`'s `ffi_support.rs` let each writer replace only its own half.
  Android pushes edges and display features (below); a half no shell call fills stays zero, empty or
  `None`. The Swift reads sit behind a compile-time `#if compiler(>=6.4.2)` guard, so a package
  built by an older Xcode pushes nothing. An app's `FrustSceneDelegate` subclass owns
  `preferredWindowingControlStyle(for:)` and `windowScene.sizeRestrictions`; it stores the surface
  as `frustViewController` and roots the window at `makeWindowRootViewController(hosting:)`
  (default: that controller; a plugin may re-root).
- **Android display features:** `FrustActivity` listens to Jetpack WindowManager from `onStart` to
  `onStop` and hands the folds to `FrustSurfaceView`; cutouts are the window insets' cutout
  rectangles, which also stay in `view_padding`. The view moves both from window coordinates into
  its own (they differ when native app chrome pads the root) and calls `nativeOnDisplayFeatures`
  when the pack differs from the last one sent: after new insets, new folds, a layout that moved the
  view, or surface creation. A feature is ten floats in physical px (rectangle, margins, kind,
  active); Android margins are always zero. A fold is active only while the device is half open: a
  flat one is reported inactive and may be zero-thick. Folds come first. Kotlin sends at most five
  features and Rust keeps four (`DisplayFeatures::MAX`), logging the drop.
- **Android edge-to-edge:** `FrustActivity`, not the manifest theme, owns edge-to-edge — `onCreate`
  calls androidx `enableEdgeToEdge` with transparent `SystemBarStyle`s, then on API < 35 adds
  `FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS` and (API 29+) clears the bar contrast scrim, so transparent
  bars and real insets arrive whatever the manifest theme; API 35+ enforces it. A legacy theme (no
  `windowDrawsSystemBarBackgrounds`) works but logs one warning naming the migration
  ([SHELLS_DEVELOPMENT.md](../SHELLS_DEVELOPMENT.md)).

- **Surface-mode resolution:** each mobile shell resolves the host's declared translucency mode
  against actual surface capabilities at configure time and republishes the verdict every frame.
- **Devtools UI-thread hop** (feature-gated): a backend call needing live app state queues onto a
  process-wide request each shell drains once per frame — desktop wakes via its winit proxy, the
  mobile shells pump at the top of every tick (their display loop runs continuously while resumed).
  An injected event dispatches through the shell's real input path. `FRUST_DEVTOOLS=0` is the one
  security-relevant kill switch — it skips starting the service even in a `devtools` build. Detail
  in [DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md).
- **Kill switches:** a set of additive, off-by-default env vars (`FRUST_NO_RENDER_THREAD`,
  `FRUST_NO_FRAME_GATE`, `FRUST_NO_ANIM_PACING`, `FRUST_NO_RESAMPLE`) each revert one frame-pipeline
  seam independently.
