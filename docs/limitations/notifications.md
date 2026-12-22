# Limitations: Notifications

Local notifications, and remote-notification forwarding and launch hooks on iOS.

Owning crates: `frust-notifications`, `frust-shell-ios`, `frust-plugin`

Read when: using local notifications, handling a remote notification, registering a launch hook or
changing `FrustAppDelegate`.

### `notifications-ios-fetch-completion-immediate` — a remote-notification subscriber gets no background time

**Observed**: the iOS shell calls the remote-notification fetch completion handler with `.noData` as soon as the subscribers return, whether or not anything subscribed. A subscriber cannot take over the completion or report new data, and work it starts for later has no background time from this callback.

**Applies to**: iOS.

**Workaround**: do only quick work in the subscriber. An app that needs the background time overrides `application(_:didReceiveRemoteNotification:fetchCompletionHandler:)`, calls `super` with a closure that ignores its argument, and calls the real handler itself when done.

**Why accepted**: subscribers are synchronous callbacks with no completion of their own, and a handler that is never called is worse than an early one.

**Trigger for removal**: `frust_plugin::apple` gives a subscriber a way to hold the completion.

**Evidence**: `crates/frust-shell-ios/platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustAppDelegate.swift` (`didReceiveRemoteNotification`); `crates/frust-plugin/src/apple.rs` (`subscribe_app_delegate`).

### `notifications-ios-delegate-methods-always-implemented` — every iOS app implements the remote-notification delegate methods

**Observed**: every iOS app built on the shell implements the three remote-notification application-delegate methods through `FrustAppDelegate`, whether or not it uses notifications. This may produce a UIKit console notice in an app without the `remote-notification` background mode, and an App Store notice about a missing push-notification entitlement. Neither has been observed or ruled out in this repository.

**Applies to**: iOS.

**Workaround**: none in the shell. An app that receives either notice and uses push adds the background mode or the entitlement it names.

**Why accepted**: UIKit delivers these callbacks only to the application delegate, which the shell owns, and no plugin can add a method to it from Rust.

**Trigger for removal**: the methods are added only to apps that use notifications, or a store upload and a device console log show that neither notice appears.

**Evidence**: `crates/frust-shell-ios/platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustAppDelegate.swift`.

### `notifications-ios-launch-hook-rules` — launch hooks register at the app crate root, in no defined order

**Observed**: `launch_hook!` is rejected only outside a crate root. It compiles at any crate's root, including a plugin's, where its entry may silently not be linked, so a plugin cannot reliably register its own hook: the app invokes the plugin's wrapper macro in its own root module. The order between hooks is fixed per build but unspecified. A panicking hook does not stop the others in a debug build; a release build (`panic = "abort"`) aborts the app at launch. The shell logs how many hooks it ran, zero included, only at debug level.

**Applies to**: iOS.

**Workaround**: invoke each hook macro in the app crate's root module, check the logged count with `FRUST_LOG=debug`, keep hooks independent of one another, and let no hook panic.

**Why accepted**: the linker takes only the objects of a static library that define a needed symbol, so an entry placed outside the app crate's root may not be linked; linker-section entries carry no ordering.

**Trigger for removal**: a registration mechanism that links a plugin's own entry and defines an order.

**Evidence**: `crates/frust-plugin/src/apple.rs` (module doc *Launch hooks*, `launch_hook!`, `run_launch_hooks`); `crates/frust-shell-ios/src/ffi_glue.rs` (`did_finish_launching`).

### `notifications-ios-forwarding-not-device-run` — launch hooks and app-delegate forwarding have not run on iOS

**Observed**: neither the launch hooks nor the app-delegate forwarding has been run on a device or a simulator. They are verified by build, link inspection and source-contract tests only.

**Applies to**: iOS.

**Workaround**: check the path on a device before relying on it.

**Why accepted**: the code is verified as far as a host can verify it, and the first consumer of the events exercises the rest.

**Trigger for removal**: a recorded device run covering a launch hook, the token callback and a received remote notification.

**Evidence**: `crates/frust-shell-ios/tests/swift_contract.rs`; `crates/frust-plugin/src/apple.rs` (tests).

### `notifications-local-not-device-run` — local notifications have not run on a device or a simulator

**Observed**: neither backend of `frust-notifications` has been run on a device or a simulator. Verification so far is host tests of the shared core, source-contract tests, target clippy and check, and the Kotlin compile.

**Applies to**: Android and iOS.

**Workaround**: check the paths an app relies on, on a device, before shipping.

**Why accepted**: the code is verified as far as a host can verify it; the device behavior waits for a manual gate.

**Trigger for removal**: a recorded manual device gate covering a cold-start tap, a warm tap, a scheduled delivery with the app not running, cancel and the badge.

**Evidence**: `plugins/notifications/src/event.rs` (tests); `plugins/notifications/tests/kotlin_contract.rs`.

### `notifications-android-schedules-inexact` — Android schedules are inexact and do not survive a restart

**Observed**: a scheduled notification uses an inexact alarm, so Android may deliver it late. A device restart loses it: nothing runs at boot, and the next process start discards the stored schedule. A force stop also clears the alarms; they are set again at the next process start, and one that came due meanwhile fires then.

**Applies to**: Android.

**Workaround**: schedule again when the app starts, and do not use a schedule where the exact time matters.

**Why accepted**: inexact alarms need no exact-alarm permission, and the module declares no permission.

**Trigger for removal**: the plugin offers exact alarms and re-arms pending schedules after a restart.

**Evidence**: `plugins/notifications/platform/android/src/main/kotlin/dev/frust/notifications/FrustNotificationsHost.kt` (`arm`, `rearm`); `plugins/notifications/platform/android/src/main/AndroidManifest.xml`.

### `notifications-ios-delegate-and-main-thread-errors` — iOS takes the notification delegate, and main-thread calls report no late error

**Observed**: the plugin installs its own `UNUserNotificationCenter` delegate, which replaces one set earlier by other code. On the main thread `show`, `schedule` and `set_badge_count` return `Ok` before the system answers, and a later failure is only logged. Off the main thread they wait up to 5 seconds and return the error. Below iOS 16 `set_badge_count` reports no system error on any thread.

**Applies to**: iOS.

**Workaround**: handle notification-center callbacks through the plugin's events rather than a second delegate, and call these functions from `frust::spawn_blocking` to see the error.

**Why accepted**: the center holds a single delegate, and waiting for its answer on the main thread would block the UI.

**Trigger for removal**: the plugin forwards to a delegate set by other code, and its API reports a late failure to a main-thread caller.

**Evidence**: `plugins/notifications/src/apple.rs` (module doc, `install`, `submit`, `set_badge_count`).

### `notifications-android-plaintext-schedules-forgeable-taps` — scheduled text is stored in plaintext, and a tap's extras can be forged

**Observed**: a scheduled notification's title, body and payload are stored in plaintext in an app-private preferences file, which is eligible for backup (the app template sets `android:allowBackup="true"`). A tap arrives as extras on the launcher activity, which other apps can start, so another app can forge a tap with any id and payload.

**Applies to**: Android.

**Workaround**: put no secret in a scheduled notification, treat a tap's payload as untrusted input like a deep link, and exclude the `frust.notifications` preferences file from backup if it must not leave the device.

**Why accepted**: the alarm outlives the process, so what it posts must be on disk, and the launcher activity has to stay exported.

**Trigger for removal**: the stored schedules are encrypted or excluded from backup, and the plugin can tell its own tap intents from another app's.

**Evidence**: `plugins/notifications/platform/android/src/main/kotlin/dev/frust/notifications/FrustNotificationsHost.kt` (`encode`, `prefs`, `contentIntent`, `deliverTap`).

### `notifications-pending-caps-not-surfaced` — the platform's cap on pending schedules is not part of the API

**Observed**: the API has no way to read the platform's limit on pending schedules or how many are pending. iOS keeps at most 64 pending requests, and the plugin does not report one that is left out. Android limits concurrent alarms per app; a `schedule` the system refuses returns a generic `NotificationError::Platform`, not a typed limit error. The limits are the platforms' own and have not been exercised in this repository.

**Applies to**: Android and iOS.

**Workaround**: keep only a small number of schedules pending, and top them up when the app runs.

**Why accepted**: the limits belong to the platforms, and the plugin keeps no queue of its own beyond them.

**Trigger for removal**: the plugin reports the limit with a typed error or a pending-schedule query.

**Evidence**: `plugins/notifications/src/apple.rs` (`add`); `plugins/notifications/platform/android/src/main/kotlin/dev/frust/notifications/FrustNotificationsHost.kt` (`schedule`, `guarded`).
