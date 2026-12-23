# Notifications

Local notifications, action buttons, remote data and push device tokens behind one
platform-independent API.

Owning crates: `frust-notifications`

Read when: changing `frust-notifications`, its event delivery, headless handler, Android Gradle
modules, iOS delegate or registry features.

## Overview

`notifications` shows, schedules and cancels local notifications on Android and iOS, reports taps,
and hands the app a push device token: APNs on iOS, and Firebase Cloud Messaging (FCM) on Android
with the cargo feature `fcm`. The API is `is_supported`, `show`, `schedule`, `cancel`, `cancel_all`,
`set_badge_count` (Android has no badge count and changes nothing), `create_channel`,
`set_foreground_presentation`, `set_listener`, `take_launch_notification`, `register_for_push`,
`unregister_for_push`, `set_categories` and, with `fcm`, `configure_fcm`, plus the macro
`background_handler!`. It does not request permission: that is
`frust-permissions`' `Permission::Notifications`
([device-services.md](device-services.md)). Platform notes are in the plugin's
[README](../../plugins/notifications/README.md); what has run on a device is in
[notifications-gates.md](notifications-gates.md).

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/notifications` | Shared types, event core and headless handler (`types.rs`, `event.rs`, `background.rs`) over an `apple.rs` (iOS), `android.rs` or `unsupported.rs` backend; macOS, Linux, Windows and web are `Unsupported` |
| `platform/android` | The plugin's Gradle module: Kotlin `FrustNotificationsHost`, an init provider, an alarm receiver and an action receiver |
| `platform/android-fcm` | Optional second Gradle module, the only part that depends on Firebase |

**Android.** A content provider starts the host at process start: it registers Activity lifecycle
callbacks that read a tap from the launcher intent, and re-arms stored schedules, dropping any from
an earlier boot. Neither receiver is exported. Alarms are inexact, schedules, categories and the
install identity persist in app-private preferences files, and the module manifest declares no
permission. The `android-fcm` module adds `firebase-messaging`, a messaging service and its own init
provider; it initialises the default Firebase app by hand from `configure_fcm`'s values (an existing
default app is reused) and takes tokens from `getToken` and `onNewToken`.

**iOS.** The plugin installs its own `UNUserNotificationCenter` delegate from the launch hook
(`frust_notifications::ios_exports!()` in the app crate's root module), or on first use, when the
tap that started the app is already lost. At the same moment it subscribes to the app-delegate
events the shell forwards ([ios-shell.md](../shells/ios-shell.md)) for the raw APNs token and
remote pushes. A remote tap is recognised by its push trigger, and its `userInfo` becomes a JSON
object string.

**Actions and tags.** `set_categories` replaces the whole set of `NotificationCategory`s, each with
`NotificationAction`s flagged `foreground`, `destructive`, `authentication_required` or
`keeps_notification`. An empty id or title, or a repeated id, is `NotificationError::Invalid`. A
notification names a `category`, and may carry a `tag` (a later one with it replaces it) and a
`thread` (grouping). Platform limits are in [LIMITATIONS.md](../LIMITATIONS.md).

## Layer Dependencies

The only Rust `frust-*` dependency is `frust-plugin`: `with_jni_env` on Android,
`frust_plugin::apple` on iOS. The Android Gradle module also depends on the embedding, for
`FrustNativeLibrary`. Android adds `jni`; iOS the `objc2` family (`objc2-user-notifications`,
`objc2-foundation`, `objc2-ui-kit`), `block2` and `dispatch2`. Pins are in
[pins-platform-and-os.md](pins-platform-and-os.md).

The registry entry wires the Cargo dependency, the Gradle module, the `UserNotifications` framework
and the `ios_exports!` line. Its feature `push` adds the iOS `aps-environment` entitlement;
`push-background` adds that and the `remote-notification` background mode; `fcm` adds the cargo
feature and the `android-fcm` Gradle module.

## Data Flow

Both backends report listener events into one event core. A single listener runs on the
plugin-owned thread `frust-notifications-events`, never the UI thread. While no listener is
registered, the latest tap (`Tapped` or `ActionTapped`) is held for the next listener or
`take_launch_notification`, whichever comes first, and the latest push token is held for the next
listener; other events are dropped. `unregister_for_push` drops an undelivered token. On Android a
token that cannot be deleted is reported as
`UnregistrationFailed`.

**Headless handler.** Background actions, and remote pushes that arrive with no UI, go to the one
function `background_handler!` registers, never to the listener. The macro places a `HandlerSlot`
in a link section (`__DATA,__frust_bg` on Apple, `frust_notif_bg` on Android and Linux), so a
process started only to deliver has it. It runs on one plugin thread,
`frust-notifications-background`, one event at a time, with no frust runtime
([substrate-and-charter.md](substrate-and-charter.md)). Waiting time counts against the budget:
`BUDGET_MILLIS` (9 s) in both Android components, `ACTION_BUDGET` (20 s) and `REMOTE_BUDGET`
(22 s) on iOS.

**Android actions.** A background action's button reaches the action receiver, which loads the
library (`FrustNativeLibrary.ensureLoaded`), runs the handler and then cancels the notification,
unless the action keeps it, the handler did not return in time or it re-posted the notification.
A foreground action opens the launcher activity. It is accepted only with this install's token
and an action its category declares as foreground; a plain tap stays untrusted input. Extras do
not distinguish pending intents, so each posted tag or id holds a block of request codes from a
persisted counter. A data-only FCM message is drawn, with buttons, only if it carries the reserved
title or body key (`DATA_KEY_PREFIX`). With no Activity resumed, every data-only message, drawn or
not, goes to the handler.

**iOS responses and pushes.** A button tap is routed by the foreground flags `set_categories`
stores in `NSUserDefaults` (the center is asked only when nothing is stored): to the listener, or
to the handler under a `UIApplication` background task. A second stored flag records that a tag
has been used, after which `cancel` also searches the center's lists by id. A push is silent when
its `aps` has no `alert`, `sound` or `badge`, and is delivered once:

| App state | Silent | Not silent |
|-----------|--------|------------|
| active | listener | listener |
| inactive | headless handler | listener |
| background | headless handler | headless handler |

A non-silent foreground push is reported as the system asks how to present it. For a headless push
the plugin takes the fetch completion only when a handler is registered, and answers new data if
the handler completed, else no data.

## Key Types

| Type | Purpose |
|------|---------|
| `Notification` / `NotificationId` / `Schedule` | What to post, under which id (`NotificationId::REMOTE` marks a remote tap), and when |
| `Channel` / `Importance` / `ForegroundPresentation` | Android channel settings; iOS foreground banner, sound and badge |
| `NotificationCategory` / `NotificationAction` | A named set of buttons and their flags |
| `NotificationEvent` | `Tapped`, `ActionTapped`, `RemoteReceived` (foreground push, never held), `TokenRefreshed`, `RegistrationFailed`, `UnregistrationFailed` |
| `BackgroundEvent` / `BackgroundOutcome` | What the headless handler receives (`ActionTapped`, `RemoteReceived`); how a dispatch ended |
| `ListenerHandle` / `LaunchNotification` | The listener's lifetime; the held tap |
| `PushProvider` / `FcmOptions` | Which service issued a token; the Firebase values the app supplies |
| `NotificationError` | Typed failures, `PermissionDenied`, `UnknownChannel`, `FcmNotConfigured` and `Unsupported` among them |

**Deliberately absent:** exact alarms, rich notifications (no service or content extension),
Firebase on iOS, and any server part.
