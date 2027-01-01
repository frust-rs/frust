# Device Services: Clipboard, Haptics, Connectivity, Device Info, Permissions, Background Task

The small OS-capability plugins and the background-task backend seam.

Owning crates: `frust-clipboard`, `frust-haptics`, `frust-connectivity`, `frust-device-info`,
`frust-permissions`, `frust-background-task`

Read when: touching one of these plugins, the permission model, the connectivity monitor, the
device-info reads or the background-task guard.

## Overview

`background-task` implements a backend seam rather than a new API: the `BackgroundTaskBackend` trait
and the no-op `frust::BackgroundTask` guard live in `frust-reactive`, and the plugin, which depends
on `frust-reactive` directly, installs the platform backend once at setup. Nothing in a shell
installs one.

The long task uses the same shape: the `LongTaskBackend` seam and the `frust::LongTask` handle are
in `frust-reactive`, and `install()` installs the platform backend: on iOS always, on Android only
when the app includes the second module, `platform/android-long`. The registry feature `long-task`
adds that module, three permission declarations (the two foreground-service types and
`POST_NOTIFICATIONS`; the plugin requests none), the iOS task identifier and the `BackgroundTasks`
framework link. Checked on an iPhone 13 mini (iOS 27.3), 2026-12-24.

`LongTask::on_change` registers the task's one callback (a second call replaces it) for a
`LongTaskChange`: the first stop request, including one made before registration, and each later
change of grant. It runs on the thread that made the change, except that a stop requested before the
registration runs it on the registering thread, before `on_change` returns. No core lock is held
while it runs, and later changes are reported until the task ends. On Android and iOS it may
report progress or text and finish or drop the task; `LongTask::available()` is UI-thread-only, so
it reads `grant()`. It captures a cancel token or a `Weak` to the task, never a strong reference
(that cycle keeps the task alive and defeats finish-on-drop), returns quickly without waiting for
another thread, and never writes a signal: it sends through a `ui_queue` made earlier on the UI
thread. A panic in it is caught and logged where panics unwind; with `panic = "abort"` it still
ends the app.

A `Long` grant keeps the process running but does not get the UI thread's local queue serviced
regularly, so everything the job needs (each step, starting the next one and `finish`) runs off the
UI thread, in `spawn_blocking` or `spawn` (`time-no-firing-while-backgrounded` in
[LIMITATIONS.md](../LIMITATIONS.md)).

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/clipboard` | Synchronous plain-text clipboard over Android `ClipboardManager` (10+ returns nothing to an unfocused reader), iOS `UIPasteboard` (14+ shows a one-time paste banner), or desktop `arboard` (X11 clipboard content dies with the owning process unless a clipboard manager adopts it) |
| `plugins/haptics` | Fire-and-forget haptic effects over Android `Vibrator`/`VibrationEffect` or iOS `UI*FeedbackGenerator`; desktop is unavailable by design (no first-class API to route to) |
| `plugins/connectivity` | Network reachability events (`Available`/`Lost`, a current-path query) over a process-wide monitor: Android `ConnectivityManager.registerDefaultNetworkCallback` (a network counts only with `INTERNET`+`VALIDATED`; Kotlin `FrustConnectivityHost` plus JNI) or Network.framework `nw_path_monitor` called from Rust (`src/apple.rs`); Linux, Windows and web are no-ops |
| `plugins/device-info` | Device-memory query (`DeviceMemory::query()`: total RAM, Android low-RAM flag, system-available memory on Android/Linux/Windows, iOS per-process headroom) over `ActivityManager.getMemoryInfo`/`isLowRamDevice` (plain JNI, no Gradle module), `sysctl hw.memsize` + `os_proc_available_memory` (Apple), `/proc/meminfo`, `GlobalMemoryStatusEx`; web reports nothing. Also `thermal_state()`, `low_power_mode()` and `device_model()` (see *Device-info reads* below): `src/lib.rs` holds the public items and the pure mappers, `src/apple.rs` the `NSProcessInfo` reads (through the `objc2-foundation` bindings) and the `sysctl` reads, `src/android.rs` the JNI reads; `linux.rs`, `windows.rs` and `noop.rs` return `None` for all three |
| `plugins/permissions` | Runtime-permission API (`status` / `request` / `open_settings` over `Permission::{Photos(ReadWrite\|AddOnly), Camera, Microphone, MediaLocation, Notifications}` and `PermissionStatus::{NotDetermined, Granted, Limited, Denied, Blocked, Restricted}`; each permission an opt-in cargo feature, `FeatureDisabled` when off). Android: a Kotlin `FrustPermissionsHost` in the plugin's own Gradle module (no `uses-permission` in the module manifest) launches the prompt through the resumed `ComponentActivity`'s `activityResultRegistry` and answers a request-id keyed relay (one request at a time, 120 s timeout, then re-reads status); Apple: `AVCaptureDevice` for camera/microphone, `PHPhotoLibrary` through `msg_send!` for Photos (no extra crate) and, on iOS, `UNUserNotificationCenter` through `objc2-user-notifications` for notifications (see *Notification permission* below). On Android 13+ Photos read-write checks and requests the subset of `READ_MEDIA_IMAGES` and `READ_MEDIA_VIDEO` the app manifest declares (`NotDeclared` only when neither is), which the `photos-images` / `photos-videos` registry options write. `MediaLocation` is the location already stored in photos, never device position: Android grants it only alongside full photo access (else `Denied`); iOS mirrors Photos read access. `frust-camera`'s own permission flow and `frust-permissions` are independent today; convergence is a later step |
| `plugins/background-task` | Backend for `frust::BackgroundTask` (`install()` -> bool; opt-in via the TUI's Add Plugin dialog): a UIKit background-task assertion per guard on iOS (`end` marshalled to the main queue), one Android `shortService` foreground service through a Kotlin `FrustBackgroundTaskService` in the plugin's own Gradle module (low-priority notification, 150 s watchdog, refused start degrades to the no-op guard), and `false` with no backend on desktop and web. Also backs `frust::LongTask`: a `BGContinuedProcessingTask` on iOS 26+ (else the short assertion), and with the `long-task` feature a `mediaProcessing` (Android 15+) or `dataSync` foreground service with a progress notification and Cancel |

## Device-info reads

`thermal_state()`, `low_power_mode()` and `device_model()` are readings taken when called: nothing
is cached and no event is delivered on a change, so an app calls them before it starts heavy work.
None of them needs a permission.

`thermal_state()` returns `Option<ThermalState>`, ordered coolest first, so
`state >= ThermalState::Serious` works.

| `ThermalState` | iOS, macOS (`NSProcessInfo.thermalState`) | Android (`PowerManager.getCurrentThermalStatus()`) |
|---|---|---|
| `Nominal` | nominal | `THERMAL_STATUS_NONE` |
| `Fair` | fair | `THERMAL_STATUS_LIGHT` |
| `Serious` | serious | `THERMAL_STATUS_MODERATE`, `THERMAL_STATUS_SEVERE` |
| `Critical` | critical | `THERMAL_STATUS_CRITICAL`, `THERMAL_STATUS_EMERGENCY`, `THERMAL_STATUS_SHUTDOWN` |

Linux, Windows, web and other targets return `None`.

`low_power_mode()` returns `Option<bool>`: `NSProcessInfo.lowPowerModeEnabled` on iOS and on macOS
12 and later, `PowerManager.isPowerSaveMode()` (battery saver) on Android, `None` elsewhere.

`device_model()` returns `Option<DeviceModel>`, `None` on Linux, Windows, web and other targets.
The strings are the platform's own, not marketing names; a capability table keyed on them needs a
fallback. The example values show the form of each string.

| `DeviceModel` field | iOS | macOS | Android |
|---|---|---|---|
| `manufacturer` | `"Apple"` | `"Apple"` | `Build.MANUFACTURER`, e.g. `"Google"` |
| `model` | `hw.machine`, e.g. `"iPhone14,4"` | `hw.model`, e.g. `"Mac14,2"` | `Build.MODEL`, e.g. `"Pixel 5"` |
| `soc_manufacturer` | `None` | `None` | `Build.SOC_MANUFACTURER` (API 31+), e.g. `"Qualcomm"` |
| `soc_model` | `None` | `None` | `Build.SOC_MODEL` (API 31+), e.g. `"SM7250"` |

On the iOS Simulator `model` is the simulated model identifier. On Android an empty or `"unknown"`
`Build` value is `None`.

`None` means the platform has no such notion or the read failed; on Android that includes a call
made before the shell has installed the platform handles. It is not a reading: `None` from
`thermal_state()` does not mean the device is cool.

The GPU adapter name is not part of this plugin. An app with the facade's `gpu` feature reads it
with `frust::gpu::with_context(|handle| handle.caps.adapter_name.clone())`, which answers `None`
until a surface exists (the desktop, Android and iOS shells publish their device; the web shell
does not). The text is the driver's and can change between OS versions, so a table keyed on it
needs a fallback.

## Layer Dependencies

`connectivity` has the narrowest edges: Android needs `jni` + `frust-plugin`, Apple needs `block2` +
`dispatch2` (the monitor itself is hand-declared C), and there is no `frust` facade edge. One
process-wide monitor starts once via `OnceLock`. A dedup state machine (`src/state.rs`) folds each
`RawReport` into `Available`/`Lost`; an initial unusable report emits nothing. Delivery runs on a
single plugin-owned `frust-connectivity-events` thread behind a `sync_channel(64)` that drops the
newest event when a listener falls behind.

`permissions` takes `frust-plugin` plus FFI crates only (`jni` on Android, `objc2` on Apple;
`PHPhotoLibrary` is reached by `msg_send!`, so it needs no crate of its own, while notifications
add `objc2-user-notifications` on iOS). The Android relay is keyed by request
id: `request` registers a waiter and the Kotlin host answers through one JNI export, so a late
answer after the timeout is dropped. Each permission's cargo feature is checked before the platform
arm runs, and the registry features enable it together with the app-side manifest permissions,
Info.plist usage strings and framework links.

### Notification permission

`Permission::Notifications` is behind the `notifications` cargo feature, which the registry feature
of the same name enables, adding `POST_NOTIFICATIONS` and the `UserNotifications` framework (there
is no Info.plist usage string).

- iOS: the system answers only through a completion block, so `status` and `request` both return
  `PermissionError::UiThread` on the main thread, decided or not. A request asks for alerts, badges
  and sounds; provisional and ephemeral authorization read as `Granted`. An app that does not link
  the framework gets `PermissionError::Platform`.
- Android 13+: the `POST_NOTIFICATIONS` runtime permission. Earlier releases have no prompt: the
  status reports whether notifications are enabled (`Granted`, else `Denied`), and `request` returns
  it.
- macOS, Linux, Windows and web: `PermissionError::Unsupported`.

## Key Types

| Type | Purpose |
|------|---------|
| `Clipboard` / `ClipboardError` | Synchronous plain-text clipboard entry point and its error enum |
| `Haptics` / `HapticEffect` / `HapticsError` | Haptic-feedback entry point, its closed effect vocabulary, and its error enum |
| `DeviceMemory` | The device-memory snapshot (`total_bytes`, `low_ram_device`, `system_available_bytes`, `process_headroom_bytes`, `system_low`, `#[non_exhaustive]`) returned by `DeviceMemory::query()`; None where the platform cannot report |
| `ThermalState` | How hot the platform rates the device (`Nominal`, `Fair`, `Serious`, `Critical`; ordered, `#[non_exhaustive]`), from `thermal_state()` |
| `DeviceModel` | `manufacturer`, `model`, `soc_manufacturer`, `soc_model`, each `Option<String>` (`#[non_exhaustive]`), from `device_model()` |
