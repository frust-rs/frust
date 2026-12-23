# Limitations: Notifications

Local notifications, actions, the headless handler, push tokens, and remote-notification forwarding and launch hooks on iOS.

### `notifications-ios-fetch-completion-immediate` — an untaken fetch completion is answered at once

**Observed**: a subscriber gets background time for a remote notification only by taking the fetch completion (`AppDelegateEvent::take_completion`) inside its callback. When none does, the iOS shell answers `.noData` as soon as the subscribers return. Only one subscriber can take it, the first in subscription order, and it has 25 seconds before the token answers `.noData` for it. `frust-notifications` takes it when it routes a push to a registered headless handler.

**Applies to**: iOS.

**Workaround**: take the completion before starting work for later, and complete it within the cap. An app that needs another arrangement overrides `application(_:didReceiveRemoteNotification:fetchCompletionHandler:)`, calls `super` with a closure that ignores its argument, and calls the real handler itself when done.

**Why accepted**: UIKit gives one handler per notification, and a handler that is never called is worse than an early answer.

**Trigger for removal**: several subscribers can each hold the completion, which is answered when the last of them finishes.

**Evidence**: `crates/frust-plugin/src/apple.rs` (`take_completion`, `CompletionToken`, `BACKGROUND_COMPLETION_CAP`); `crates/frust-shell-ios/platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustAppDelegate.swift` (`didReceiveRemoteNotification`); `plugins/notifications/src/apple.rs` (`remote_arrived`).

### `notifications-ios-delegate-methods-always-implemented` — every iOS app implements the remote-notification registration methods

**Observed**: every iOS app built on the shell implements the two remote-notification registration methods of the application delegate through `FrustAppDelegate`, whether or not it uses notifications. This may produce an App Store notice about a missing push-notification entitlement, which has been neither observed nor ruled out in this repository. The third method, the background callback, is hidden from UIKit unless the app lists `remote-notification` in `UIBackgroundModes`.

**Applies to**: iOS.

**Workaround**: none in the shell. An app that receives the notice and uses push adds the entitlement it names.

**Why accepted**: UIKit delivers these callbacks only to the application delegate, which the shell owns, and no plugin can add a method to it from Rust.

**Trigger for removal**: the methods are added only to apps that use notifications, or a store upload shows that no notice appears.

**Evidence**: `crates/frust-shell-ios/platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustAppDelegate.swift`.

### `notifications-ios-launch-hook-rules` — launch hooks register at the app crate root, in no defined order

**Observed**: `launch_hook!` is rejected only outside a crate root. It compiles at any crate's root, including a plugin's, where its entry may silently not be linked, so a plugin cannot reliably register its own hook: the app invokes the plugin's wrapper macro in its own root module. The order between hooks is fixed per build but unspecified. A panicking hook does not stop the others in a debug build; a release build (`panic = "abort"`) aborts the app at launch. The shell logs how many hooks it ran, zero included, only at debug level.

**Applies to**: iOS.

**Workaround**: invoke each hook macro in the app crate's root module, check the logged count with `FRUST_LOG=debug`, keep hooks independent of one another, and let no hook panic.

**Why accepted**: the linker takes only the objects of a static library that define a needed symbol, so an entry placed outside the app crate's root may not be linked; linker-section entries carry no ordering.

**Trigger for removal**: a registration mechanism that links a plugin's own entry and defines an order.

**Evidence**: `crates/frust-plugin/src/apple.rs` (module doc *Launch hooks*, `launch_hook!`, `run_launch_hooks`); `crates/frust-shell-ios/src/ffi_glue.rs` (`did_finish_launching`).

### `notifications-ios-forwarding-not-device-run` — app-delegate forwarding of remote-notification events has not run on iOS

**Observed**: the launch hooks ran in a debug build on an iPhone and on the Simulator, but none of the three forwarded app-delegate events (token, registration failure, received remote notification) has a recorded run. They are verified by build and source-contract tests only.

**Applies to**: iOS.

**Workaround**: check the path on a device before relying on it.

**Why accepted**: a run needs a push-capable signing profile or an app that declares the background mode, which the gate's playground run did not record.

**Trigger for removal**: a recorded run covering the token callback, the failure callback and a received remote notification in the background callback.

**Evidence**: `docs/plugins/notifications-gates.md`; `crates/frust-shell-ios/tests/swift_contract.rs`; `crates/frust-plugin/src/apple.rs` (tests).

### `notifications-local-not-device-run` — some local-notification paths have not run on a device

**Observed**: local notifications ran on an iPhone, a Pixel 5, a Simulator and an emulator in a debug build, but these have not run: the badge number on the app icon (the calls returned `Ok`), an Android tap after the Activity was destroyed while the process stayed alive, an app built without the plugin, a reboot on a physical phone, and any release build.

**Applies to**: Android and iOS.

**Workaround**: check the paths an app relies on, on a device and in a release build, before shipping.

**Why accepted**: the main paths passed the manual gate; these rows were not part of the run.

**Trigger for removal**: a recorded result for each: the badge on the icon, a tap after a restart in a surviving process, a build without the plugin, a reboot on a phone and a release build.

**Evidence**: `docs/plugins/notifications-gates.md`.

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

**Trigger for removal**: the stored schedules are encrypted or excluded from backup, and a plain tap is accepted only from the plugin's own intent (a foreground action already is).

**Evidence**: `plugins/notifications/platform/android/src/main/kotlin/dev/frust/notifications/FrustNotificationsHost.kt` (`encode`, `prefs`, `contentIntent`, `deliverTap`).

### `notifications-pending-caps-not-surfaced` — the platform's cap on pending schedules is not part of the API

**Observed**: the API has no way to read the platform's limit on pending schedules or how many are pending. iOS keeps at most 64 pending requests, and the plugin does not report one that is left out. Android limits concurrent alarms per app; a `schedule` the system refuses returns a generic `NotificationError::Platform`, not a typed limit error. The limits are the platforms' own and have not been exercised in this repository.

**Applies to**: Android and iOS.

**Workaround**: keep only a small number of schedules pending, and top them up when the app runs.

**Why accepted**: the limits belong to the platforms, and the plugin keeps no queue of its own beyond them.

**Trigger for removal**: the plugin reports the limit with a typed error or a pending-schedule query.

**Evidence**: `plugins/notifications/src/apple.rs` (`add`); `plugins/notifications/platform/android/src/main/kotlin/dev/frust/notifications/FrustNotificationsHost.kt` (`schedule`, `guarded`).

### `notifications-apns-not-run` — an APNs token and a real remote push have never run

**Observed**: no APNs device token has been obtained and no real remote push has been received. Only simulated remote notifications, on the Simulator, have run.

**Applies to**: iOS.

**Workaround**: check registration, delivery and the tap on a device before shipping push.

**Why accepted**: it needs a push-capable signing profile and a server, which the plugin does not ship.

**Trigger for removal**: a recorded result from an app that uses it.

**Evidence**: `docs/plugins/notifications-gates.md`; `plugins/notifications/README.md`.

### `notifications-fcm-not-run` — the Firebase path has never run

**Observed**: the `fcm` feature has not been run against a Firebase project or on a device: no token, message delivery or tray tap has been observed. It compiles, and source-contract tests cover its JNI surface.

**Applies to**: Android, with the feature `fcm`.

**Workaround**: check the whole path in the app's own Firebase project before shipping.

**Why accepted**: it needs a real Firebase project, which this repository does not have.

**Trigger for removal**: a recorded result from an app that uses it.

**Evidence**: `docs/plugins/notifications-gates.md`; `plugins/notifications/tests/kotlin_contract.rs`.

### `notifications-push-feature-without-ios-partial-write` — adding the `push` feature to an app without `ios/` fails after writing

**Observed**: `frust plugin add notifications --feature push` or `--feature push-background` in an app without an `ios/` directory fails at an iOS step (the entitlement, or for `push-background` the Info.plist entry), after the base plugin was already written.

**Applies to**: `frust plugin add` in a project without `ios/`.

**Workaround**: leave out both features until the app has an iOS project; review the files the failed run changed.

**Why accepted**: the preflight plans an entitlement only when `ios/` exists and leaves the missing-project case to the applier.

**Trigger for removal**: the applier validates all operations before writing.

**Evidence**: `crates/frust-drive/src/plugin/apply.rs` (`prepare_add`, `add_entry_with`).

### `notifications-actions-headless-not-device-run` — some action, remote-data and headless paths have not run on a device

**Observed**: action buttons, tags and the headless handler ran on an iPhone and a Pixel 5 in debug builds, and remote data only as simulated pushes on the iOS Simulator. These have not run: an `authentication_required` action on a locked device, an app built without the plugin, a silent `content-available` push, notification threads (grouping), a release build, the action and remote-data rows on the Android emulator, and every real remote path (an APNs or Firebase token, a real push in any app state, an app force-stopped on Android).

**Applies to**: Android and iOS.

**Workaround**: check each such path an app relies on, on a device and in a release build, before shipping.

**Why accepted**: the main paths passed the device gate. The Pixel has no secure lock and the test driver cannot lock and unlock the iPhone, `simctl` refuses a push with no visible content, and the other rows were not part of the run.

**Trigger for removal**: a recorded result for each path listed.

**Evidence**: `docs/plugins/notifications-gates.md`; `plugins/notifications/README.md`.

### `notifications-android-action-limits` — Android shows three actions, no group summary, and no unlock requirement below API 31

**Observed**: only the first three actions of a category become buttons. A thread sets the notification's group key, and the plugin posts no group summary. `authentication_required` is not enforced below API 31: the action runs on a locked device.

**Applies to**: Android.

**Workaround**: put the three important actions first, and treat no action as protected by the lock screen.

**Why accepted**: the button count is Android's, the unlock requirement exists only from API 31, and a summary needs content the API does not take.

**Trigger for removal**: the plugin posts a group summary and enforces or refuses `authentication_required` below API 31.

**Evidence**: `plugins/notifications/platform/android/src/main/kotlin/dev/frust/notifications/FrustNotificationsHost.kt` (`MAX_ACTIONS`, `buttons`, `post`).

### `notifications-android-untokened-actions-ignored` — action buttons posted without the install token do nothing

**Observed**: an action is believed only from an intent that carries this install's token. A button on a notification posted by a build that did not write the token is ignored after an upgrade. Only development builds of the plugin posted such buttons; no release has.

**Applies to**: Android.

**Workaround**: cancel or re-post notifications with buttons after upgrading from such a build.

**Why accepted**: the launcher activity is exported, so an action without the token cannot be told from a forged one.

**Trigger for removal**: no install can still show a notification posted without the token.

**Evidence**: `plugins/notifications/platform/android/src/main/kotlin/dev/frust/notifications/FrustNotificationsHost.kt` (`EXTRA_TOKEN`, `isAction`, `deliverTap`).

### `notifications-ios-keeps-notification-ignored` — `keeps_notification` has no effect on iOS

**Observed**: iOS removes a notification when one of its buttons is tapped; `NotificationAction::keeps_notification` changes nothing.

**Applies to**: iOS.

**Workaround**: post the notification again from the handler or the listener.

**Why accepted**: iOS offers no option for it.

**Trigger for removal**: the plugin re-posts the notification itself, or iOS offers the option.

**Evidence**: `plugins/notifications/src/apple.rs` (`action_flags`).

### `notifications-headless-queue-and-listener` — one hung background handler stalls later events, and a listener never sees background actions

**Observed**: the headless handler runs on one plugin thread, one event at a time. A handler that does not return is not stopped, so every later headless event waits behind it and times out. A background action goes to the handler only, never to a listener, even while the app is open.

**Applies to**: Android and iOS.

**Workaround**: bound every wait inside the handler, write what an action changed to the app's own storage, and refresh from storage on resume.

**Why accepted**: a thread cannot be stopped safely, and the handler must work in a process with no runtime to deliver to.

**Trigger for removal**: a hung handler no longer delays later events, and a running app is told of a background action.

**Evidence**: `plugins/notifications/src/background.rs` (`queue`, `dispatch_background`); `plugins/notifications/src/apple.rs` (`deliver_action`); `plugins/notifications/src/android.rs` (`nativeOnBackgroundAction`).

### `notifications-ios-routing-tests-not-in-ci` — the iOS routing and never-twice tests do not run in CI

**Observed**: the tests of the iOS backend, including where a remote push goes and that one push is not delivered twice, compile only for iOS. No CI job runs them; they run only on a Simulator, by hand.

**Applies to**: changes to `frust-notifications` on iOS.

**Workaround**: run the crate's tests on a Simulator after changing `apple.rs`.

**Why accepted**: CI runs tests on Linux only.

**Trigger for removal**: a CI job runs the crate's tests on an iOS Simulator.

**Evidence**: `plugins/notifications/src/apple.rs` (tests); `plugins/notifications/src/lib.rs` (`mod apple`); `.github/workflows/ci.yml`.

### `notifications-push-background-plist-untouched` — `push-background` does not extend an existing `UIBackgroundModes`

**Observed**: when the app's Info.plist already has a `UIBackgroundModes` key, adding the feature leaves it as it is, so `remote-notification` is not added. Without it iOS never calls the app for a silent push.

**Applies to**: `frust plugin add notifications --feature push-background`, iOS.

**Workaround**: add `<string>remote-notification</string>` to the array by hand.

**Why accepted**: the Info.plist editor never merges into an existing key.

**Trigger for removal**: the applier merges array values into an existing key.

**Evidence**: `crates/frust-drive/src/plugin/apply.rs` (`apply_plist_array_entry`); `crates/frust-drive/src/plugin/registry.rs` (`NOTIFICATIONS_PUSH_BACKGROUND`).

### `notifications-ios-privacy-manifest-missing` — the plugin contributes no privacy manifest entry for `NSUserDefaults`

**Observed**: the iOS backend stores flags in `NSUserDefaults`, an Apple required-reason API. The plugin contributes no privacy manifest entry for it.

**Applies to**: iOS.

**Workaround**: declare `NSPrivacyAccessedAPICategoryUserDefaults` with reason `CA92.1` in the app's own `PrivacyInfo.xcprivacy`.

**Why accepted**: the manifest belongs to the app, and no plugin contribution writes one.

**Trigger for removal**: `frust plugin add` or the plugin itself contributes the entry.

**Evidence**: `plugins/notifications/src/apple.rs` (`defaults`); `crates/frust-drive/src/plugin/registry.rs` (`NOTIFICATIONS_BASE`).
