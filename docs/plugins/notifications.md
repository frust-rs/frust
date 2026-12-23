# Notifications

Local notifications and push device tokens behind one platform-independent API.

Owning crates: `frust-notifications`

Read when: changing `frust-notifications`, its event delivery, its Android Gradle modules, its iOS
delegate or its registry features.

## Overview

`notifications` shows, schedules and cancels local notifications on Android and iOS, reports taps,
and hands the app a push device token: APNs on iOS, and Firebase Cloud Messaging (FCM) on Android
with the cargo feature `fcm`. The API is `is_supported`, `show`, `schedule`, `cancel`, `cancel_all`,
`set_badge_count` (Android has no badge count and changes nothing), `create_channel`,
`set_foreground_presentation`, `set_listener`, `take_launch_notification`, `register_for_push`,
`unregister_for_push` and, with `fcm`, `configure_fcm`. It does not request permission: that is
`frust-permissions`' `Permission::Notifications`
([device-services.md](device-services.md)). Platform notes are in the plugin's
[README](../../plugins/notifications/README.md); what has run on a device is in
[notifications-gates.md](notifications-gates.md).

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/notifications` | Shared types and event core (`types.rs`, `event.rs`) over an `apple.rs` (iOS), `android.rs` or `unsupported.rs` backend; macOS, Linux, Windows and web are `Unsupported` |
| `platform/android` | The plugin's Gradle module: Kotlin `FrustNotificationsHost`, an init provider and an alarm receiver |
| `platform/android-fcm` | Optional second Gradle module, the only part that depends on Firebase |

**Android.** A content provider starts the host at process start: it registers Activity lifecycle
callbacks that read a tap from the launcher intent, and re-arms stored schedules, dropping any from
an earlier boot. The receiver, for the module's own alarms, is not exported. Alarms are inexact,
pending schedules persist in an app-private preferences file, and the module manifest declares no
permission. The `android-fcm` module adds `firebase-messaging`, a messaging service and its own init
provider; it initialises the default Firebase app by hand from `configure_fcm`'s values (an existing
default app is reused) and takes tokens from `getToken` and `onNewToken`.

**iOS.** The plugin installs its own `UNUserNotificationCenter` delegate from the launch hook
(`frust_notifications::ios_exports!()` in the app crate's root module), or on first use, when the
tap that started the app is already lost. At the same moment it subscribes to the app-delegate
events the shell forwards ([ios-shell.md](../shells/ios-shell.md)) for the raw APNs token. A remote
tap is recognised by its push trigger, and its `userInfo` becomes a JSON object string.

## Layer Dependencies

The only `frust-*` dependency is `frust-plugin`: `with_jni_env` on Android, `frust_plugin::apple` on
iOS. Android adds `jni`; iOS the `objc2` family (`objc2-user-notifications`, `objc2-foundation`,
`objc2-ui-kit` for the badge below iOS 16), `block2` and `dispatch2`. Pins are in
[pins-platform-and-os.md](pins-platform-and-os.md).

The registry entry wires the Cargo dependency, the Gradle module, the `UserNotifications` framework
and the `ios_exports!` line. Its feature `push` adds the iOS `aps-environment` entitlement; `fcm`
adds the cargo feature and the `android-fcm` Gradle module.

## Data Flow

Both backends report into one event core. A single listener runs on the plugin-owned thread
`frust-notifications-events`, never the UI thread. While no listener is registered, the latest tap
is held for the next listener or `take_launch_notification`, whichever comes first, and the latest
push token is held for the next listener; other events are dropped. `unregister_for_push` drops an
undelivered token. On Android a token that cannot be deleted is reported as
`UnregistrationFailed`.

## Key Types

| Type | Purpose |
|------|---------|
| `Notification` / `NotificationId` / `Schedule` | What to post, under which id (`NotificationId::REMOTE` marks a remote tap), and when |
| `Channel` / `Importance` / `ForegroundPresentation` | Android channel settings; iOS foreground banner, sound and badge |
| `NotificationEvent` | `Tapped`, `TokenRefreshed`, `RegistrationFailed`, `UnregistrationFailed` |
| `ListenerHandle` / `LaunchNotification` | The listener's lifetime; the held tap |
| `PushProvider` / `FcmOptions` | Which service issued a token; the Firebase values the app supplies |
| `NotificationError` | Typed failures, `PermissionDenied`, `UnknownChannel`, `FcmNotConfigured` and `Unsupported` among them |

**Deliberately absent:** background data handling (a silent push reaches no listener), exact
alarms, rich notifications (no service or content extension), Firebase on iOS, and any server part.
