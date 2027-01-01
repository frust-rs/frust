# Limitations: Device, connectivity and permissions

The connectivity, device-info and permissions plugins.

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

### `device-info-thermal-power-model-mobile-and-mac-only` — thermal state, low-power mode and device model are read only on Android, iOS and macOS

**Observed**: `thermal_state()`, `low_power_mode()` and `device_model()` of `frust-device-info` return `None` on Linux, Windows, web and every other target without a backend. `low_power_mode()` also returns `None` on macOS before 12, where the property it reads does not exist. `None` is not a reading: it does not say that the device is cool or that low-power mode is off.

**Applies to**: Linux, Windows, web (wasm32) and every other target without a backend; macOS before 12 for `low_power_mode()` only.

**Workaround**: treat `None` as "unknown" and choose a conservative default before heavy work.

**Why accepted**: the plugin has no read for these on those targets, and it answers `None` rather than guess a value.

**Trigger for removal**: the Linux, Windows and web backends read them. The macOS gap goes when macOS 12 is the oldest version supported.

**Evidence**: `plugins/device-info/src/linux.rs`, `plugins/device-info/src/windows.rs` and `plugins/device-info/src/noop.rs` (`thermal_state`, `low_power_mode`, `device_model`); `plugins/device-info/src/apple.rs` (`low_power_mode`); `docs/plugins/device-services.md`.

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
