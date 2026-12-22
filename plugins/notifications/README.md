# frust-notifications

Local notifications for Frust apps: show one now or later, cancel it, set the
badge count, and learn when the user taps one.

More about Frust: <https://frust.dev> and <https://github.com/frust-rs/frust>.

**Platforms:** Android and iOS are implemented. On every other platform
`is_supported()` is `false` and the calls return
`NotificationError::Unsupported`, except `create_channel` and
`set_foreground_presentation`, which succeed and do nothing.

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
| `set_listener` | receive events |
| `take_launch_notification` | the tap that started the app |

Choose non-negative ids with `NotificationId::new` to replace or cancel a
notification across app launches. Generated ids are always negative.

## Android

**Scheduling.** Scheduled notifications use inexact alarms, so the app needs no
exact-alarm permission. Android may deliver one late, by several minutes or more
while the device is idle. They are lost when the device restarts: schedule them
again when the app next starts. After a force stop they are set again the next
time the app starts.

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
above it. Treat a tap's payload as untrusted input, like a deep link: another
app can start the launcher activity with forged extras.

## iOS

**The launch hook.** Invoke the macro in the app crate's root module
(`src/lib.rs`); `frust plugin add notifications` writes it:

```rust
#[cfg(target_os = "ios")]
frust_notifications::ios_exports!();
```

It installs the plugin's notification delegate while the app launches. Without
it everything works except that a tap which launched the app is lost, because
the delegate is then installed on the first call into the plugin. The plugin's
delegate replaces a `UNUserNotificationCenter` delegate set earlier by other
code.

**Threading.** Called off the main thread, `show`, `schedule` and
`set_badge_count` wait for the system (up to 5 seconds) and return its error,
for example `NotificationError::PermissionDenied`. Called on the main thread
they return `Ok` at once, and a later failure is only logged. Use
`frust::spawn_blocking` to see the error. After a timeout error the system may
still post the notification, so pass an explicit id if you retry.

**Foreground presentation.** A notification that arrives while the app is in the
foreground shows with banner, sound and badge until
`set_foreground_presentation` is called.

**Scheduling.** `Schedule::At` is rounded up to a whole second.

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

## The tap that started the app

That tap is held and delivered exactly once: to `take_launch_notification()` or
to the first listener set, whichever comes first. Later events with no listener
are dropped. A platform may report the tap shortly after launch, so a tap that
arrives while the app is still starting (no listener yet, no launch tap taken)
is held the same way. An app that sets a listener does not need
`take_launch_notification()`.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
