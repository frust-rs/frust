# Limitations: System services

Connectivity, device info, app lifecycle, permissions, background tasks, timers and accessibility wrappers.

### `connectivity-background-delivery` — no connectivity events arrive while the app is suspended

**Observed**: while the app is suspended (iOS) or frozen or cached (Android), the OS delivers no network callbacks, so a network change made then produces no `ConnectivityEvent`. A loss followed by a regain while suspended can produce no event at all, and the first event after the app returns may already describe a newer network than the last one the app saw.

**Applies to**: iOS and Android.

**Workaround**: register `AppLifecycleListener` `on_restart` and `on_resume` callbacks and re-read `Connectivity::current()` in them, as the crate docs prescribe, instead of trusting the last event.

**Why accepted**: the OS withholds network callbacks from a suspended process, and the crate cannot receive them then.

**Evidence**: `plugins/connectivity/src/lib.rs` (*No events in the background*); `plugins/connectivity/src/apple.rs` (*Suspension, entitlements, linking*).

### `connectivity-apple-synthetic-network-id` — two Wi-Fi networks on one interface look like one network

**Observed**: Network.framework exposes no stable network identity, so on iOS and macOS `NetworkId` is synthetic: the preferred interface's index with its interface type. Two Wi-Fi networks on the same interface share an id and a transport, so a move from one access point to another emits no `Available`, unless the path goes unusable in between. `current()` then keeps the previous `NetworkPath`, with only its `expensive` and `constrained` flags refreshed. This is derived from the translation and dedup code and has not been measured on a device.

**Applies to**: iOS and macOS. Android's `NetworkId` is the platform's `networkHandle`, which is per network.

**Workaround**: none in the crate. An app that must notice an access-point change treats the connectivity state as a hint and checks reachability itself.

**Why accepted**: Apple publishes no per-network identifier to key on, and the interface is the only stable handle the framework offers.

**Evidence**: `plugins/connectivity/src/apple.rs` (*Translation*); `plugins/connectivity/src/state.rs` (*Rules*).

### `connectivity-vpn-transport-other` — a VPN hides the link beneath it as `Transport::Other`

**Observed**: the Android host checks `TRANSPORT_VPN` before any other transport, so a VPN network is reported as `Transport::Other`, and the Wi-Fi or cellular link beneath it is not reported. On Apple, a path that uses no Wi-Fi, cellular or wired interface (a VPN-only or loopback path) is `Other` too.

**Applies to**: Android, and Apple paths of that kind. Any transport the platform does not name also maps to `Other`.

**Workaround**: `NetworkPath::expensive` and `constrained` still describe the default network. An app that needs the underlying link type under a VPN cannot read it through this crate.

**Why accepted**: the VPN is the default network the OS reports, and the crate reports that network as the platform names it rather than guessing the link beneath it.

**Evidence**: `plugins/connectivity/platform/android/src/main/kotlin/dev/frust/connectivity/FrustConnectivityHost.kt` (the `TRANSPORT_VPN` check); `plugins/connectivity/src/apple.rs` (*Translation*).

### `connectivity-android-validated-only` — a network Android has not validated reads as no network

**Observed**: on Android a network is usable only with both `INTERNET` and `VALIDATED`. A Wi-Fi network that is connected but not yet validated, or one that never validates (a captive portal, say), produces no `Available`, and `Connectivity::current()` answers `None`, the same answer as offline.

**Applies to**: Android only. Apple paths count as usable on Network.framework's `satisfied` status instead.

**Workaround**: treat `None` as "no validated network", not "offline", and run the app's own reachability check before a network-dependent step on a captive network.

**Why accepted**: `VALIDATED` is the OS's own verdict on whether the network reaches the internet. The crate reports that verdict rather than running a second probe.

**Evidence**: `plugins/connectivity/src/android.rs` (*What the host reports*); `plugins/connectivity/src/lib.rs` (*What it reports*).

### `device-info-desktop-headroom-unavailable` — desktop reports no per-process memory headroom

**Observed**: on macOS, Linux and Windows `DeviceMemory::process_headroom_bytes` is `None`. Only iOS exposes a process memory limit (`os_proc_available_memory`, unavailable on macOS). macOS also reports no `system_available_bytes`, because `host_statistics64` would need hand-written Mach FFI (deferred); Linux (`MemAvailable`) and Windows (`ullAvailPhys`) do report it. On Linux `total_bytes` and `system_available_bytes` come from `/proc/meminfo`, which inside a container, a systemd slice or WSL under a cgroup memory limit reports the host's memory rather than the process's ceiling, so apps there should treat both figures as an upper bound.

**Applies to**: macOS, Linux and Windows.

**Workaround**: use `total_bytes` (all desktop targets) and, on Linux/Windows, `system_available_bytes` as the budget signal.

**Why accepted**: desktop processes have no OS-imposed memory ceiling to report, and the macOS available-memory figure is not worth the unsafe Mach bindings.

**Evidence**: `plugins/device-info/src/apple.rs` (`headroom()` cfg arms); `plugins/device-info/src/linux.rs`; `plugins/device-info/src/windows.rs`.

### `device-info-web-unsupported` — `DeviceMemory::query()` returns None on web

**Observed**: on wasm32 `DeviceMemory::query()` always returns `None`.

**Applies to**: web (wasm32) and every target without a backend.

**Workaround**: none; treat `None` as "unknown" and fall back to a conservative budget.

**Why accepted**: `navigator.deviceMemory` is Chromium-only, a coarse power-of-two GiB bucket, and secure-context-gated, so it is not a reliable figure.

**Evidence**: `plugins/device-info/src/noop.rs`.

### `app-lifecycle-exit-request-desktop-only` — the exit request is asked only for a desktop close and the macOS and Windows Quit

**Observed**: `on_exit_requested` is asked for a desktop window close (including `WindowCommand::RequestClose`) and for the macOS and Windows menu Quit. It is never asked on Android, iOS or web. It is also not asked for a macOS Dock Quit, logout or shutdown, or a force quit: those reach the platform's application delegate, which does not route through the request. The answer is synchronous, unlike Flutter's `Future`.

**Applies to**: desktop only.

**Workaround**: on desktop, an app-initiated quit sends `WindowCommand::RequestClose`, which takes the close path and asks first. On mobile and web there is no cancelable exit to call.

**Why accepted**: Android and iOS exits are the OS's to decide and are not cancelable (`lifecycle.rs`, `ffi_glue.rs`), and a Dock, logout or force quit belongs to the OS. The request covers the exits frust owns.

**Evidence**: `crates/frust-shell-desktop/src/app_handler.rs` (`resolve_close_action`); `crates/frust-shell-macos/src/menu.rs` (*Quit is the exception*); `crates/frust-shell-windows/src/win32_glue.rs` (`post_close`); `crates/frust-core/src/window_control.rs` (`WindowCommand::RequestClose`).

### `app-lifecycle-no-exit-application` — the app cannot end the process itself

**Observed**: Flutter's `exitApplication(AppExitType)` has no frust counterpart. No `frust::` API lets app code end the process or the activity. The only app-initiated close is `WindowCommand::RequestClose` on desktop, which closes a window through the normal close path.

**Applies to**: every platform.

**Workaround**: on desktop, call `push_window_command(WindowCommand::RequestClose)`, which asks `on_exit_requested` first. On mobile, return control to the OS.

**Why accepted**: no mobile shell exposes an app-driven exit, and a desktop exit that skipped the close path would also skip the cancelable answer `on_exit_requested` exists to give.

**Evidence**: `crates/frust/src/lib.rs` (`push_window_command` and `WindowCommand::RequestClose` docs); `crates/frust-reactive/src/app_lifecycle.rs` (module docs).

### `app-lifecycle-ios-no-detached` — iOS never reaches `Detached`

**Observed**: the iOS shell pushes `Inactive`, `Paused` and `Resumed`, with `Hidden` synthesized between them. It never pushes `Detached`, so `on_detach` and an `on_state_change` for `Detached` never fire on iOS. The last state an iOS app is told about is `Paused`, the last state iOS announces before it may end the process.

**Applies to**: iOS only. Android pushes `Detached` from `onDestroy`.

**Workaround**: do teardown in `on_pause`, not in `on_detach`.

**Why accepted**: iOS gives the shell no notice before a process is ended, so there is no event to derive `Detached` from.

**Evidence**: `crates/frust-shell-ios/src/ffi_glue.rs` (the `pause` lifecycle mapping doc); `crates/frust-shell-android/src/lifecycle.rs` (`LifecycleFlags::target`); `crates/frust-shell-android/src/jni_glue.rs` (`destroyed` set in the `onDestroy` path).

### `permissions-android-asked-flag-local` — Android's "never asked" state is a flag the plugin keeps, not one the system reports

**Observed**: Android has no never-asked state: an unasked permission and one refused for good both read as not granted with no rationale. `frust-permissions` tells `NotDetermined` from `Blocked` with its own flag, a boolean per Android permission in the `frust.permissions` `SharedPreferences` file (key `frust.permissions.asked.<permission>`). Granted and Limited always come from `checkSelfPermission`; the flag is only a never-asked hint. It lives in app data, so clearing the data or reinstalling resets it while the system's own record may differ (a permission refused earlier then reads `NotDetermined` until the next ask). A prompt dismissed without an answer, which Android 11+ does not count, is recognised only by inference: a first denial with no rationale before or after the request, answered after more than 500 ms, leaves the flag unset. Other requesters (another plugin such as `frust-camera`, the app) may not write the flag, so two rules recover from that: a permission that shows a rationale reads `Denied` and gets its flag written; a denial the system answers within 500 ms (`AUTO_DENY_MS`) with no rationale is taken as a system refusal and the flag is written, so the status reads `Blocked` after one request. The 500 ms rule is a heuristic in both directions: a person who dismisses the dialog faster than 500 ms reads `Blocked` although nothing was refused for good, and a system refusal slower than 500 ms (a cold permission-controller start on a slow or loaded device; measured at about 90 ms on a Pixel 5, Android 14) is taken as a dismissal, so the permission keeps reading `NotDetermined`. Media location is excluded from it.

**Applies to**: Android.

**Workaround**: treat `NotDetermined` after a data clear as "ask again"; the prompt then either appears or the system answers at once. An app or plugin that requests a runtime permission itself should write the documented key; the recovery rules cover it when it does not. A `Blocked` that follows a very fast dismissal is cleared from system settings.

**Why accepted**: the platform exposes no query for "has this app ever asked", and the flag is the standard way to tell the two cases apart; a lost flag only makes a refused permission read `NotDetermined` until the next ask; it never grants anything.

**Trigger for removal**: Android reports a never-asked state. Until then, a slower-device gate leg should confirm the 500 ms threshold.

**Evidence**: (2026-11-08) `plugins/permissions/platform/android/src/main/kotlin/dev/frust/permissions/FrustPermissionsHost.kt` (*The asked flag*); device run on a Pixel 5 (Android 14): Denied, then Blocked with no dialog; `pm clear` returns every row to `NotDetermined`; the recovery rules are `currentCode` and `isSystemRefusal` in the same file, with the re-check steps in `docs/PLUGINS_DEVELOPMENT.md` (*Permissions manual test*).

### `permissions-request-lost-on-process-death` — a permission prompt answered after the process died is lost

**Observed**: `request` launches the system dialog through the resumed Activity's `activityResultRegistry`, keyed by request id. If the process is killed while the dialog is up, the callback dies with it. A call still waiting in a surviving process gives up after 120 s and re-reads the status; a restarted process has no waiting call, so the answer is applied by the system but never delivered, and the next `status` call reports it. Rotation does not trigger this (the embedding handles `configChanges`, and the answer still arrived in the gate).

**Applies to**: Android.

**Workaround**: re-read `status` on resume, as for any permission that can change while the app is away.

**Why accepted**: a plugin cannot subclass the app's Activity to receive `onRequestPermissionsResult` after recreation, and a status re-read after the fact is complete.

**Trigger for removal**: a persisted request registry that survives process death.

**Evidence**: (2026-11-08) `plugins/permissions/platform/android/src/main/kotlin/dev/frust/permissions/FrustPermissionsHost.kt` (*Delivering the answer*); `plugins/permissions/src/android.rs` (`REQUEST_TIMEOUT`); Pixel 5 device run (rotation with a dialog up delivered the answer). Process death with a dialog up is derived from the code and has not been run on a device.

### `permissions-photos-macos-unsupported` — Photos permissions answer `Unsupported` on macOS

**Observed**: on macOS `Permission::Photos` (both access levels) returns `PermissionError::Unsupported` from `status` and `request`; camera and microphone work. `open_settings` works. The plugin's Apple arm reaches `PHPhotoLibrary` only on iOS.

**Applies to**: macOS (Linux, Windows and web answer `Unsupported` for every permission).

**Workaround**: none in the crate. A macOS app that reads photos goes through the system open panel instead.

**Why accepted**: the plugin's Photos support targets mobile; a macOS Photos library needs its own entitlement and sandbox review that no app has asked for.

**Trigger for removal**: a macOS Photos arm with its entitlement and a device gate.

**Evidence**: (2026-11-08) `plugins/permissions/src/apple.rs` (Photos and `MediaLocation` arms on macOS); the macOS host test `photos_and_media_location_are_unsupported_on_macos`; a Mac device run (Photos and Media location rows read `Unsupported`).

### `permissions-read-external-storage-no-maxsdk` — the registry declares `READ_EXTERNAL_STORAGE` without `maxSdkVersion`

**Observed**: the `photos` registry feature (and `photo-library`'s `library` feature, which adds the same `READ_MEDIA_*` set) writes `android.permission.READ_EXTERNAL_STORAGE` into the app manifest with no `maxSdkVersion` attribute, because `Contribution::ManifestPermission` carries only the permission name. Android 13+ ignores it for media (the `READ_MEDIA_*` permissions apply), and the plugin requests it only on API 29-32. A store scan of the manifest may still list the broad storage permission. The API 30 path (`READ_EXTERNAL_STORAGE` as the only photo permission) has not been run on a device.

**Applies to**: Android apps that add the `photos` registry feature (`frust-drive`'s `permissions` plugin entry; its `photos-images` and `photos-videos` variants write the same line too) or `photo-library`'s `library` feature (and `library-images`).

**Workaround**: edit the added manifest line to `android:maxSdkVersion="32"`.

**Why accepted**: the contribution model has no attribute slot, and the permission is inert on API 33+.

**Trigger for removal**: `ManifestPermission` gains a `maxSdkVersion` field and the registry sets it, and the API 30 emulator leg passes.

**Evidence**: (2026-11-08) `crates/frust-drive/src/plugin/registry.rs` (`PERMISSIONS_PHOTOS`, `PHOTO_LIBRARY_LIBRARY`); `plugins/permissions/src/codes.rs` (the photos permission lists); the API 30 emulator run is not yet done.

### `permissions-media-location-android-only` — `MediaLocation` needs full photo access on Android and is not a permission elsewhere

**Observed**: `Permission::MediaLocation` is the right to read the location already stored inside photos (`ACCESS_MEDIA_LOCATION`), never the device position. Android grants it only alongside full photo access: with "Allow all" it was granted with no dialog of its own; with partial access ("Select photos") or none, the system refuses it silently (the permission screen opens and closes in about 90 ms, nothing is granted), so the plugin reads `Denied` unless Photos read access is fully granted. It never becomes `Blocked` while Photos is not fully granted; with Photos fully granted the plugin does not short-circuit it, so a `MediaLocation` that is not granted can then read `Blocked` after an ask (`currentCode`, `mediaLocationCode`). It cannot be requested usefully until the user grants full access through the Photos request or system settings. On iOS it has no prompt of its own: it mirrors the Photos read-write status, so it reads `NotDetermined` until Photos is asked, then follows that answer. On macOS it answers `Unsupported`.

**Applies to**: all platforms; the refusal under partial access is Android 14+.

**Workaround**: ask for Photos first, offer `open_settings()` when `MediaLocation` reads `Denied` while Photos is not fully granted, and treat the location as absent otherwise.

**Why accepted**: the platform ties the grant to full photo access, and the plugin reports the system's answer rather than hiding it.

**Trigger for removal**: Android grants `ACCESS_MEDIA_LOCATION` under partial access, or the API adds a way to read photo location without it.

**Evidence**: (2026-11-08) `plugins/permissions/src/codes.rs` (`MEDIA_LOCATION`); `plugins/permissions/src/apple.rs` (`media_location`); `plugins/permissions/platform/android/src/main/kotlin/dev/frust/permissions/FrustPermissionsHost.kt` (*Media location*); device runs: Pixel 5 (full access Granted with no dialog; Limited access reports `Denied`); iPhone 13 mini (Granted, no prompt; recorded before `MediaLocation` was made to mirror Photos, not re-checked since); Mac (`Unsupported`).

### `permissions-android-status-needs-activity` — Android tells `Denied` from `Blocked` only while an Activity is resumed

**Observed**: the rationale that separates `Denied` from `Blocked` is read against the resumed Activity. With none (the app in the background, between Activities), a permission that was asked and is not granted reads `Denied`, even one that is blocked. `Granted`, `Limited` and `NotDetermined` do not depend on an Activity.

**Applies to**: Android.

**Workaround**: read `status` after the app resumes, and offer `open_settings()` for `Denied` as well when the status was read in the background.

**Why accepted**: the platform exposes the rationale only through an Activity; `Denied` is the safe answer, since a request on a blocked permission returns at once.

**Trigger for removal**: the platform reports a blocked state without an Activity.

**Evidence**: (2026-11-08) `plugins/permissions/platform/android/src/main/kotlin/dev/frust/permissions/FrustPermissionsHost.kt` (*Denied and Blocked need a resumed Activity*, `currentCode`); Pixel 5 device run (Blocked read with the app resumed). The no-Activity read is derived from the code and has not been run on a device.

### `time-no-firing-while-backgrounded` — timers, UI-thread futures and effects are not serviced regularly while the app is backgrounded (Android, iOS)

**Observed**: Android removes its frame callback at `onPause`; iOS pauses its display link at `willResignActive`.
The UI thread's local queue is then pumped only at some entry points (iOS `didEnterBackground` and memory
warnings, Android trim-memory), so a `spawn_local` or `spawn_local_scoped` future, a signal-driven effect, a
`ui_queue` update or a due `Timer` can stall until the app returns, though it may run earlier in one of those
pumps; do not rely on either. Work that must advance belongs on `spawn_blocking` or `spawn`, under a
`LongTask` grant too. `flush_on_background` runs a timer's callback synchronously at the first of Resumed to
Inactive or Inactive to Hidden (a timer armed while already Inactive runs at the Hidden edge: Android
`onStop`, iOS `didEnterBackground`), so it also fires on focus loss with no foreground exit: losing window
focus on desktop and web, the notification shade, a system dialog or unfocused split-screen on Android,
Control Center or a call on iOS. It is one-shot and consumed, so do not flag a timer whose delay must be
honoured while the app stays visible. Only synchronous work in the callback is sure to complete before
suspension; only a `BackgroundTask` with the plugin installed extends work it spawns (best effort on
Android). A desktop window that lost focus keeps running, so a plain timer fires on time.

**Applies to**: Android, iOS.

**Why accepted**: the shells' wakers are no-ops by design because the display tick already pumps;
background execution belongs to OS work managers.

**Trigger for removal**: both mobile shells pump the local queue regularly while backgrounded.

**Evidence**: (2026-11-09) device gate on a Pixel 5 and an iPhone 13 mini: a plain 10 s timer stayed
silent in the background and fired on resume (16744 ms on the Pixel 5, 17557 ms on the iPhone); a flagged
timer's marker file written at backgrounding survived killing the process about 2 s later on both. On
desktop a plain timer fired on time (10001 ms measured). `examples/playground/src/pages/network.rs`
(Timers block).

### `background-task-no-op-platforms` — `BackgroundTask` protects work only with the plugin, on iOS and Android

**Observed**: without the `frust-background-task` plugin installed, `frust::BackgroundTask` is a no-op on every platform
that reports itself granted and unexpired, so a write begun when the app leaves the foreground races process death.
With the plugin it is real on iOS and Android and still a no-op on desktop and web (`install()` returns `false`);
`spawn_blocking` panics on web, so the flush pattern does not apply there. On iOS Apple documents no numeric budget
(about 30 s per Apple DTS), and the system may revoke the assertion early; `expired()` reports that loss, and also a refusal.
Android limits are in `background-task-android-refusal-cases`.

**Applies to**: all platforms without the plugin; desktop, web (no protection even with it); iOS (unspecified, revocable budget).

**Workaround**: install the plugin, keep the guarded write short, write it atomically (`frust::paths`' atomic write), and
check `expired()` when the work can be abandoned or retried.

**Why accepted**: only iOS and Android offer an in-process mechanism of this kind; background execution elsewhere belongs
to OS work managers.

**Evidence**: (2026-11-09) device gate on an iPhone SE and a Pixel 5: a 200 ms database write begun from a flush
callback finished and survived killing the process about 5 s after backgrounding, on the iPhone with the guard and with
no `task expired`. A control without the guard also survived, because a write this short fits the normal suspension
delay, so the gate shows the guard works rather than that this write needed it. (2026-11-10) iPhone SE with the plugin: a
40 s guarded write begun at Home read `task expired` and finished only when the app resumed at about 48 s, so the budget
ended before 40 s; the unguarded twin also finished only on resume. `examples/playground/src/pages/network.rs` (Timers
block); `plugins/background-task`.

### `background-task-android-refusal-cases` — Android refuses or limits the `BackgroundTask` foreground service

**Observed**: the Android backend is a `shortService` foreground service. A flush-on-background callback normally runs at
the Inactive edge (`onPause`, app still visible), where a start was allowed. A timer armed while already Inactive, or
armed by an Inactive flush, runs at the Hidden edge (`onStop`); a start there right after leaving the foreground was also
allowed, under the system's `ACTIVITY_VISIBILITY_GRACE_PERIOD`. Later than that a start is expected to be refused on
targetSdk 31+ (not exercised); `begin` then reports `is_granted() == false`, never throws, and the work proceeds
unprotected. API 29-33 have no system `onTimeout`, so only the plugin's watchdog (about
150 s) ends the service there. On Android 12+ a short guard normally shows no notification (display may be deferred up to
10 s, not guaranteed); on API 29-30 a brief one may flash. Apps targeting Android 14+ must declare the foreground service
type in the Play Console.

**Applies to**: Android (start refusal on targetSdk 31+; watchdog-only on API 29-33; Play declaration on targetSdk 34+).

**Workaround**: begin the guard while the app is still visible (the Resumed-to-Inactive edge), check `is_granted()` and
`expired()`, and keep the guarded work short and atomic.

**Why accepted**: the restrictions are platform policy; the plugin degrades to the no-op guard rather than failing the app.

**Evidence**: (2026-11-10) Pixel 5, Android 14, targetSdk 36, debug and profile builds. A 40 s write begun in `onPause`
was granted and finished with the service foreground (`types=0x800`). A begin in `onStop` was granted. Twenty 25 ms
save-shaped legs plus twenty rapid ones and ten shade pulls were all granted, with no `ForegroundServiceDidNotStartInTime`,
`RemoteServiceException` or ANR. `begin` took p50 3.6 ms, max 17.1 ms in profile. A 200 s write expired at 150.04 s, the
service stopped, no ANR. `am force-stop`, `cmd activity stop-app` and `kill -9` during an in-transaction hold left
`integrity_check` ok and no row. Unguarded, 20 of 20 25 ms writes and a 40 s write also landed on this phone, so the sample
shows the guard works, not that it was needed. Notification display was not observed: the test app does not declare
`POST_NOTIFICATIONS`, so none can appear on API 33+. API 29-33 and a start after the grace period were not exercised.
`plugins/background-task`.

### `long-task-ios-short-grace-before-26` — before iOS 26 a `LongTask` gets only a short grace

**Observed**: on iOS before 26 a `frust::LongTask` holds only a UIKit background assertion and reports `LongTaskGrant::ShortGrace`: an unspecified short time after backgrounding, then `Expired`. iOS 26+ falls back the same way when the identifier is not permitted, `BackgroundTasks` is not linked, or the system refuses the task or does not start it within 3 seconds (a late start while the task is still live makes it `Long`). Seen on an iPhone 13 mini (iOS 27.3) without the identifier: `Expired` 26.5 s after backgrounding.

**Applies to**: iOS.

**Workaround**: read `grant()`, keep the work resumable, and stop on `stop_requested()`.

**Why accepted**: continued processing tasks exist from iOS 26 only.

**Trigger for removal**: iOS 26 becomes the minimum, which leaves only the refusal cases.

**Evidence**: `plugins/background-task/src/apple_long.rs` and its host tests; iPhone 13 mini (iOS 27.3), 2026-12-24.

### `long-task-ios-stop-reason-merged` — iOS does not say who stopped a long task

**Observed**: iOS does not say whether the user or the system stopped a `Long` task, so `stop_requested()` returns `CancelledOrExpired`. The `ShortGrace` fallback reports `Expired`. Seen on an iPhone 13 mini (iOS 27.3): the system row's stop button gave `CancelledOrExpired`.

**Applies to**: iOS.

**Workaround**: treat every value as "stop, then `finish(false)`", and do not tell the user they cancelled.

**Why accepted**: the system's expiration handler carries no reason.

**Trigger for removal**: iOS reports the reason.

**Evidence**: (2026-12-24) probe app on an iPhone 13 mini, iOS 27.3: a user stop and a stall expiry reached the app the same way; `plugins/background-task/src/apple_long.rs` (`watch_expiry`).

### `long-task-one-per-process` — one `LongTask` is live per process

**Observed**: a `LongTask::begin` while another task is live returns one with `LongTaskGrant::None`. It never reaches the platform, shows nothing, and nothing queues it.

**Applies to**: all platforms.

**Workaround**: run several pieces of work under one task, or begin the next after the first ends.

**Why accepted**: iOS silently drops a request submitted while a task is live, and the Android backend runs one service and one notification.

**Trigger for removal**: every backend can show and stop tasks independently.

**Evidence**: (2026-12-24) `crates/frust-reactive/src/long_task.rs` (`a_second_task_is_refused_until_the_first_ends`); Android device checks: a second job got `None`.

### `long-task-android-budget-and-declaration` — Android limits, declares and may hide a long task

**Observed**: on Android 15+ the system allows each service type 6 hours in 24, shared across the app's services of that type; then the task reports `Expired`. With the limit shortened for a test, it did not count while the app was on top. Start a task only while the app is in the foreground. Play requires a declaration for both types, `mediaProcessing` and `dataSync`. Without the notification permission the progress notification is not in the drawer, the task shows only under quick settings' "Active apps", and the app's own end notification is not posted either.

**Applies to**: Android (time limit on 15+; Play declaration on targetSdk 34+; notification permission on 13+).

**Workaround**: begin from a user action, request the notification permission, and keep the work resumable.

**Why accepted**: these are platform policy.

**Trigger for removal**: Android lifts the limit and the declaration, and shows the notification without the permission.

**Evidence**: (2026-12-24) OnePlus 9 (Android 15) and Pixel 4 (Android 13), debug build on USB power; expiry on the OnePlus 9 only. Not exercised: a background start, a phone on battery in deep Doze, a denied-permission job in the background. The `dataSync` type is not confirmed directly on Android 13, whose system dump does not print it. `plugins/background-task/README.md`.

### `a11y-click-is-positional` — an accessibility tap action lands at the centre of the node for widgets that do not answer it

**Observed**: a click action from a screen reader (an activate on TalkBack or VoiceOver) is offered to the publishing widget first as a routed `Semantics(Click)`; it is positional, a pointer tap at the centre of the node's bounds, only when no widget answers it (or the node does not advertise it, is disabled, or sits outside the open modal). A tappable child that does not cover the node's centre, or a node whose centre is covered by another view, then receives no tap. Focus is synthesized the same way.

**Applies to**: `tappable`/`button` wrappers on `semantics(child)` without `on_click`; `draggable`; catalog widgets that push several Click nodes sharing the widget's bounds (a design-pass script flagged about 60 such sites, mostly in beUI, as leads, not verified bugs); nodes inside a non-modal floated pod whose widget has no routed handler (the beUI select, tooltip and popover, the shadcn tooltip and hover card).

**Workaround**: `semantics(child).on_click(..)`, or answer `Click` in the widget at its slot; otherwise make the tappable child cover the node's centre.

**Why accepted**: a click that nothing answers still goes through the same hit-testing path as a finger, so a tappable widget works with no action handling of its own; each remaining widget is moved to the routed path as it is found. The baseline `Button`, `checkbox`, `radio`, `icon_button`, `rich_text` links and a click-accepting `drag_target` already answer it; the selection toolbar's items now answer it too, since a shown float is sent a plain routed action.

**Trigger for removal**: every in-tree Click node, including those in floats, answers the routed Click or has bounds of its own.

**Evidence**: `crates/frust-core/src/app/semantics.rs` (click delivery) and `crates/frust-widgets/src/semantics.rs` (`on_click`, `tappable`); the "A11y activation" rows of the gate table in `examples/playground/README.md` (TalkBack on an Android device, VoiceOver on an iPhone and on macOS: "Arrow up" answers the activation, "Plain tile" falls back to a tap).
