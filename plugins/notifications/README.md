# frust-notifications

Local notifications for Frust apps: show one now or later, cancel it, set the
badge count, and learn when the user taps one, with an API for
[action buttons](#categories-and-actions) and a
[headless handler](#the-headless-handler). It also hands your app a push
device token: from [APNs on iOS](#push-notifications-ios) and, with an optional
feature, from [Firebase on Android](#push-notifications-android-with-firebase).

More about Frust: <https://frust.dev> and <https://github.com/frust-rs/frust>.

**Platforms:** Android and iOS are implemented. On every other platform
`is_supported()` is `false` and the calls return
`NotificationError::Unsupported`, except `create_channel` and
`set_foreground_presentation`, which succeed and do nothing. `register_for_push`
and `unregister_for_push` return `Unsupported` on Android too, unless the feature
`fcm` is on.

## Setup

Like every frust **platform plugin**, this crate is added to your app's own
`Cargo.toml` alongside `frust`, at the same version; the `frust` facade does not
re-export it.

`frust plugin add notifications` adds the dependency and the native pieces: the
Android Gradle module, the iOS `UserNotifications` framework, and the
`ios_exports!` line described under [iOS](#ios).

## Permission

This crate does not ask for permission. Request `Permission::Notifications`
with [`frust-permissions`](https://crates.io/crates/frust-permissions) before
you show or schedule anything. This plugin does not declare Android's
`POST_NOTIFICATIONS` permission; adding the permissions plugin with its
`notifications` feature does:

```sh
frust plugin add permissions --feature notifications
```

## Use it

```rust
use std::time::Duration;
use frust_notifications::{Channel, Importance, Notification, Schedule};

// Android channels; succeeds and does nothing elsewhere.
frust_notifications::create_channel(
    Channel::new("reminders", "Reminders").importance(Importance::High),
)?;

let note = Notification::new("Stand up", "You have been sitting for an hour")
    .channel("reminders")
    .payload("reminder/stand-up");
let id = frust_notifications::schedule(note, Schedule::After(Duration::from_secs(3600)))?;

// Later, if it is no longer wanted:
frust_notifications::cancel(id)?;
```

| Function | What it does |
|---|---|
| `is_supported()` | whether this platform can show notifications |
| `show`, `schedule` | post now, or at `Schedule::After` / `Schedule::At`; returns the id |
| `cancel`, `cancel_all` | remove pending and shown notifications |
| `set_badge_count` | set or clear the app icon's badge |
| `create_channel` | Android channel; `Ok` elsewhere |
| `set_foreground_presentation` | iOS banner, sound and badge in the foreground; `Ok` elsewhere |
| `register_for_push`, `unregister_for_push` | start and stop remote notifications: iOS, and Android with `fcm`; `Unsupported` elsewhere |
| `configure_fcm` | feature `fcm`: the Firebase project to use on Android; `Ok` elsewhere |
| `set_categories` | replace the set of action buttons ([not on a device yet](#categories-and-actions)) |
| `background_handler!` | register the function that runs with no UI ([not called yet](#the-headless-handler)) |
| `set_listener` | receive events |
| `take_launch_notification` | take the tap that started the app, once |

Choose non-negative ids with `NotificationId::new` to replace or cancel a
notification across app launches. Generated ids are always negative. One
negative id, `NotificationId::REMOTE`, is reserved for tapped remote
notifications and is never generated.

## Android

**Scheduling.** Scheduled notifications use inexact alarms, so the app needs no
exact-alarm permission. Android may deliver one late, by several minutes or more
while the device is idle. They are lost when the device restarts: schedule them
again when the app next starts. After a force stop they are set again the next
time the app starts. Android limits the alarms an app may have at once (500 on
current releases); past that `schedule` returns an error.

**Stored text.** The title, body and payload of a scheduled notification are
kept in a private preferences file until it is shown or cancelled. The file is
plain text and an Android backup may copy it, so do not put secrets in a
scheduled notification.

**Threading.** Every call crosses JNI on the caller's thread, and `schedule`,
`cancel` and `cancel_all` write that file synchronously. Call them off the UI
thread, for example with `frust::spawn_blocking`, when that matters.

**Channel.** A notification that names no channel is posted on a default channel
called "Notifications". A named channel must be created first, or the call
returns `NotificationError::UnknownChannel`.

**Small icon.** Android draws it from the alpha channel only, so a full-colour
launcher icon appears as a solid shape. Supply a white-on-transparent drawable
and name it with `Notification::small_icon`. If no drawable has that name, or
none is named, the app's own icon is used. The drawable is looked up by name at
run time, so it must survive resource shrinking: with `shrinkResources` on, keep
it in `res/raw/keep.xml` (`tools:keep="@drawable/<name>"`).

**Badge.** Android has no badge count API, so `set_badge_count` succeeds and
does nothing.

**Taps.** A tap brings the launcher activity to the front and closes activities
above it. Treat a tap's id and payload as untrusted input, like a deep link:
another app can start the launcher activity with forged extras.

## iOS

**The launch hook.** Invoke the macro in the app crate's root module
(`src/lib.rs`); `frust plugin add notifications` writes it:

```rust
#[cfg(target_os = "ios")]
frust_notifications::ios_exports!();
```

The macro is rejected at compile time only outside a crate root. Invoked at the
root of another crate, such as a library the app uses, it compiles but may
silently not be linked.

It installs the plugin's notification delegate while the app launches. Without
it everything works except that a tap which launched the app is lost, because
the delegate is then installed on the first call into the plugin. The plugin's
delegate replaces a `UNUserNotificationCenter` delegate set earlier by other
code.

**Threading.** Called off the main thread, `show`, `schedule` and
`set_badge_count` wait for the system (up to 5 seconds) and return its error.
Called on the main thread they return `Ok` at once, and a later failure is only
logged. Use `frust::spawn_blocking` to see the error. After a timeout error the
system may still post the notification, so pass an explicit id if you retry.

**Without permission**, `show` and `schedule` return
`NotificationError::PermissionDenied` on both Android and iOS. On iOS a call
made on the main thread returns `Ok` and logs the denial.

**Badge.** Below iOS 16 `set_badge_count` sets the badge through the application
object on the main queue, and returns `Ok` without waiting.

**Foreground presentation.** A notification that arrives while the app is in the
foreground shows with banner, sound and badge until
`set_foreground_presentation` is called.

**Scheduling.** `Schedule::At` is rounded up to a whole second. iOS keeps at
most 64 pending notifications per app and drops the rest.

## Push notifications (iOS)

The plugin obtains the **raw APNs device token**. Your app sends it to your own
server, and your server talks to APNs. The push path has not been run on a
device in this repository: check it on one before you ship.

**Set up.** Add the entitlement APNs requires:

```sh
frust plugin add notifications --feature push
```

It writes `aps-environment` with the value `development` to the Runner target's
entitlements file. Xcode sets the final value from the provisioning profile, so a
distribution build carries `production`. Once the entitlement is present, a build
signed without a push-capable profile **fails to sign**: enable the Push
Notifications capability for every bundle identifier the app is signed with.

**Register.** Set the listener first, then register, on every launch:

```rust
use frust_notifications::NotificationEvent;

let handle = frust_notifications::set_listener(Box::new(|event| match event {
    NotificationEvent::TokenRefreshed { token, .. } => { /* send it to your server */ }
    NotificationEvent::RegistrationFailed { message, .. } => { /* log it, retry later */ }
    _ => {}
}));
frust_notifications::register_for_push()?;
```

`Ok` means only that the request was made; the answer is one of the two events.
The token is the device-token bytes in lower-case hex. It has no fixed length and
can change, so store what you receive last. Treat it as a secret: the plugin never
logs it. The token needs no user permission, but showing an alert does (see
[Permission](#permission)).

**A token with no listener.** The latest token is kept in memory and delivered
once, to the next listener set. A token some listener has already received is not
repeated: call `register_for_push()` again to get it again. A registration failure
is not kept. `unregister_for_push()` drops a token not yet delivered, and one that
still arrives is ignored until you register again.

**Taps.** A tapped remote notification arrives as the same `Tapped` event as a
local one, also when it started the app. Its id is always
`NotificationId::REMOTE`, and its payload is the notification's whole `userInfo`,
`aps` included, as a JSON object string. Values JSON cannot represent are left
out, as is anything nested more than 128 levels deep.

**Not provided:**

- a server library, or anything else that talks to APNs;
- a notification service or content extension (rich notifications);
- Firebase on iOS: the token is an APNs token, not an FCM one;
- background data handling: only the tap is reported, and a silent push reaches
  no listener and no [headless handler](#the-headless-handler).

## Push notifications (Android, with Firebase)

The optional feature `fcm` obtains a **Firebase Cloud Messaging (FCM)
registration token**, without the `google-services` Gradle plugin and without a
`google-services.json` in the app.

**This path has not been run against a real Firebase project or on a device in
this repository.** It compiles, and is written from Firebase's documentation and
library code. Statements marked *(unproven)* below are expectations nobody has
observed here: check them, and the whole path, before you ship.

**Set up.**

```sh
frust plugin add notifications --feature fcm
```

It turns on the crate's `fcm` feature and adds a second Gradle module, the only
part that depends on Firebase (`firebase-messaging` 26.0.3). Without the feature
the app contains no Firebase library.

**Configure, then register.** Register your Android app in the
[Firebase console](https://console.firebase.google.com) and copy four values,
from the console's project settings or from the `google-services.json` it offers:

| `FcmOptions` | In `google-services.json` | Looks like |
|---|---|---|
| `application_id` | `mobilesdk_app_id` | `1:<project number>:android:<hex>` |
| `project_id` | `project_id` | `my-project` |
| `api_key` | `current_key` | |
| `sender_id` (optional) | `project_number` | digits; if unset, taken from the application id |

```rust
use frust_notifications::{FcmOptions, NotificationEvent};

// Once, when the app starts. Does nothing on iOS.
frust_notifications::configure_fcm(
    FcmOptions::new("YOUR_APPLICATION_ID", "YOUR_PROJECT_ID", "YOUR_API_KEY")
        .sender_id("YOUR_PROJECT_NUMBER"),
)?;
let handle = frust_notifications::set_listener(Box::new(|event| match event {
    NotificationEvent::TokenRefreshed { provider, token } => { /* send both to your server */ }
    NotificationEvent::RegistrationFailed { message, .. } => { /* log it, retry later */ }
    NotificationEvent::UnregistrationFailed { .. } => { /* server: stop using the token */ }
    _ => {}
}));
frust_notifications::register_for_push()?;
```

The rules for events and held tokens are those described for iOS above. On
Android `register_for_push()` before `configure_fcm` returns
`NotificationError::FcmNotConfigured`. That a token is issued after this kind of
initialisation is *(unproven)*.

**Unregister.** `unregister_for_push()` deletes the token in the background. If
that fails, for example without a network, the listener gets
`UnregistrationFailed` with `PushProvider::Fcm`. The token may then still work,
so your own server should stop using it. Do not call `register_for_push()` in
response: that would take the token back into use.

**The token.** It belongs to one Firebase project: only a server with that
project's credentials can send to it. Your app sends the token to your own
server; this plugin contains no server part. It is a registration token, not a
Firebase installation id. Firebase's newer `register()` call yields the latter,
so if your manifest sets `firebase_messaging_installation_id_enabled`,
registration here fails.

**Requirements.** The device needs Google Play services. Without them you should
get `RegistrationFailed` with a message that says so *(unproven)*. If the API key
is restricted, it must allow the Firebase Installations API and the FCM
Registration API.

**Messages.**

- *App in the foreground:* a message with a notification block is posted like
  `show` does, on the block's channel if the app has created it, else on the
  default one. Every such message uses the id `NotificationId::REMOTE`, so a newer
  one replaces the one still shown. A title or body sent as a localisation key is
  left empty. The block's icon is used if it names a drawable of your app in
  lower-case letters, digits and underscores, else the app's own icon. After
  `unregister_for_push()` nothing is posted until the app registers again or
  restarts.
- *App in the background:* the Firebase library displays the notification itself.
- *A message with data alone* is ignored, and reaches no listener.
- *A tap* on either arrives as `Tapped` with `NotificationId::REMOTE` and the
  message's `data` as a JSON object string, `{}` if there is none *(unproven for
  a notification Firebase displayed)*. Treat it as untrusted input, like any tap.

Showing notifications needs the user's permission (see [Permission](#permission));
the token does not.

**What the Firebase library adds to your app.**

- Permissions in the merged manifest: `INTERNET`, `ACCESS_NETWORK_STATE`,
  `POST_NOTIFICATIONS`, `WAKE_LOCK` and `com.google.android.c2dm.permission.RECEIVE`.
- An exported receiver, `FirebaseInstanceIdReceiver`, and Firebase's own messaging
  service. This plugin's service has the higher intent-filter priority and should
  be the one that is used *(unproven)*. If your app declares a
  `FirebaseMessagingService` of its own, only one of the two receives messages.
- Two log lines at every process start: a warning from `FirebaseApp` ("Default
  FirebaseApp failed to initialize because no default options were found...") and
  an info line from `FirebaseInitProvider`. They are expected, because Firebase
  finds no generated resources. To avoid them, remove the provider in your app's
  own manifest, whose root element must declare `xmlns:tools`:

  ```xml
  <provider
      android:name="com.google.firebase.provider.FirebaseInitProvider"
      android:authorities="${applicationId}.firebaseinitprovider"
      tools:node="remove" />
  ```

**An app that already uses Firebase** through the `google-services` plugin keeps
its default Firebase app: this plugin reuses it, and the values given to
`configure_fcm`, which is still required, are not used. In that case do not
remove the provider. The plugin does not change Firebase's automatic
initialisation, so Firebase may create a new token by itself after
`unregister_for_push()`; the plugin does not report one until the app registers
again or restarts.

## Categories and actions

A category is a named set of buttons. A notification chooses one with
`Notification::category`.

**Status:** the API and its platform-independent core are here, but neither
Android nor iOS shows action buttons yet: `set_categories` returns
`NotificationError::Unsupported`, `category`, `tag` and `thread` are ignored, and
no `ActionTapped` arrives. The rest of this section is how the API behaves.

```rust
use frust_notifications::{Notification, NotificationAction, NotificationCategory};

// At every start, and again whenever the set changes. It replaces the whole set.
frust_notifications::set_categories(vec![
    NotificationCategory::new("message")
        .action(NotificationAction::new("open", "Reply").foreground())
        .action(NotificationAction::new("read", "Mark read"))
        .action(
            NotificationAction::new("delete", "Delete")
                .destructive()
                .authentication_required(),
        ),
])?;

let note = Notification::new("Ada", "Are we still on?")
    .category("message")
    .tag("chat/ada") // a later one with this tag replaces it
    .thread("chats"); // grouped with others of this thread
frust_notifications::show(note)?;
```

| Builder | Effect |
|---|---|
| none | the action runs in the background, in the [headless handler](#the-headless-handler) |
| `.foreground()` | the app opens, and the listener gets `ActionTapped` |
| `.destructive()` | shown as destructive, where the OS has such a style |
| `.authentication_required()` | the device must be unlocked first, where the OS supports that; not a security boundary |
| `.keeps_notification()` | the notification stays; by default it is cancelled when the action is tapped |

An empty id or title, or an id used twice, is `NotificationError::Invalid`.

A foreground action is held like a tap while no listener is registered, and
`take_launch_notification()` reports it with `action_id` set, so an app can tell
which button started it.

**Remote pushes on Android.** A remote notification gets buttons only when the
plugin draws it itself, from a **data-only** message that carries these reserved
keys. A message with a notification block is drawn by Firebase while the app is
in the background, without buttons. (Drawing from data is not implemented yet: a
data-only message is still ignored.) Each key is a constant in the crate, and all
start with `DATA_KEY_PREFIX`, `frust.notifications.`:

| Constant | Key | Meaning |
|---|---|---|
| `DATA_KEY_TITLE` | `frust.notifications.title` | the title line |
| `DATA_KEY_BODY` | `frust.notifications.body` | the body text |
| `DATA_KEY_CATEGORY` | `frust.notifications.category` | the category id |
| `DATA_KEY_TAG` | `frust.notifications.tag` | as `Notification::tag` |
| `DATA_KEY_CHANNEL` | `frust.notifications.channel` | as `Notification::channel` |

## Remote data

`Tapped`, `ActionTapped` and `RemoteReceived` carry the data of a remote
notification as `data: BTreeMap<String, String>`:

- only **string values** are kept: numbers, booleans, `null`, objects and arrays
  are left out;
- on iOS these are the top-level `userInfo` keys other than `aps`;
- on Android this is the FCM data map, reserved keys included.

A local notification has an empty `data`. `Tapped` still has the whole JSON
object in `payload`. All of it is untrusted input.

`NotificationEvent::RemoteReceived { data, title, body }` is for a push that
arrives while the app is in the foreground. It is not held: with no listener it
is dropped. **Neither platform reports it yet.**

## The headless handler

Background actions, and remote pushes that arrive with no UI, go to one function
of your app. Register it in the app crate's root module (`src/lib.rs`), once:

```rust
use frust_notifications::BackgroundEvent;

fn on_background(event: BackgroundEvent) {
    match event {
        BackgroundEvent::ActionTapped { action_id, data, .. } => {
            if action_id == "read" {
                if let Some(message) = data.get("message_id") {
                    // Write it to the app's own storage, or send it to a server.
                    let _ = message;
                }
            }
        }
        BackgroundEvent::RemoteReceived { data, .. } => {
            // Sync what the push announced, with a timeout on every request.
            let _ = data;
        }
        _ => {}
    }
}

frust_notifications::background_handler!(on_background);
```

**Status:** the macro and the dispatcher work, but no platform code calls them
yet.

The macro registers the function at link time, so it exists before any app code
runs, also in a process the system started only to deliver. A second invocation
in one binary does not build. It works on Apple targets, Android and Linux;
elsewhere it compiles and nothing calls it.

The handler runs on a plugin-owned thread, never the UI thread, one event at a
time, in order. Its limits:

- **no frust runtime, no signals, no UI**, and no promise that other frust plugins
  work; `std`, networking and the app's own storage are fine;
- it must return within the platform's budget: about 9 seconds on Android; on iOS
  at most 20 seconds for an action and under 30 for a remote push. The time spent
  waiting behind an earlier event counts. A handler that is too slow is not
  stopped, but the system may suspend or end the process;
- a panic is caught, except in a build with `panic = "abort"`;
- delivery to an app that is not running is **best-effort**: the system may delay
  or drop it, for example after a force stop. Treat a push as a hint to sync, not
  as the only copy of anything.

## Events and the delivery thread

The listener runs on one plugin-owned thread, `frust-notifications-events`, in
the order the events happened, **never on the UI thread**. There is one
listener: setting another replaces it, and dropping the `ListenerHandle`
unregisters it. The listener must not block; hand the event to the UI thread.
One way, with `tokio`'s `sync` feature, from the root component's `init`:

```rust
use frust_notifications::NotificationEvent;

let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
let handle = frust_notifications::set_listener(Box::new(move |event| {
    let _ = tx.send(event);
}));
frust::spawn_local_scoped(async move {
    while let Some(event) = rx.recv().await {
        // On the UI thread: signals may be written here.
        if let NotificationEvent::Tapped { payload, .. } = event {
            opened.set(payload);
        }
    }
});
// Store `handle` in the component's state.
```

## Taps with no listener, and the tap that started the app

While no listener is registered, the plugin holds the latest tap, on a
notification (`Tapped`) or on a foreground action (`ActionTapped`). It is
delivered exactly once: to the next listener set, or to
`take_launch_notification()`, whichever comes first. A newer tap replaces the
held one. The latest push token is held for the next listener in the same way,
and events of any other kind are dropped. If the plugin's event queue is full when
a listener is set, the tap or token stays held instead.

Events arrive in order, with one exception: a tap held again because its
listener went away while it was queued, or kept because the queue was full, can
reach a later listener after newer events that were still queued.

The tap that starts the app is held this way, because it arrives before the app
can set a listener. That includes Android starting the app again in a process
that is still alive: when the old app instance ends, its `ListenerHandle` is
dropped and taps are held again. So keep the handle in component state, not in a
`static`. Replacing a listener while it is registered holds nothing and loses
nothing.

A listener is the reliable way to receive taps, and an app that sets one needs
nothing else. `take_launch_notification()` is a convenience for start-up: the
platform may report the launch tap shortly after the app starts, so `None` can
mean "not yet". In an app that never sets a listener, a tap that arrives while
the app runs is held until the next `take_launch_notification()` call, even one
made by a later app instance in the same process.

## Tested platforms

| Platform | Result |
|---|---|
| iPhone 13 mini, iOS 27 | passed: permission, show in the foreground, tap from the background, tap that starts the app, schedule and cancel |
| iPhone Simulator, iOS 27 | passed: a simulated remote notification, tapped from the background and as the tap that starts the app |
| Pixel 5, Android 14 | passed: permission, show, channels, tap from the background, tap that starts the app, schedule and cancel |
| Android emulator, API 36 | passed: the same rows, and a pending schedule is lost on reboot as documented |
| macOS, Linux, Windows, web | every call returns `Unsupported` (host tests) |

Not run on any device: an APNs token and a real remote push, the whole Firebase
path, the badge number on the app icon, and a tap delivered after Android
destroyed the Activity while the process stayed alive.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
