# frust-notifications

Local notifications for Frust apps: show one now or later, cancel it, set the
badge count, and learn when the user taps one.

More about Frust: <https://frust.dev> and <https://github.com/frust-rs/frust>.

**Status:** the API and its event delivery are in place, but no platform is
implemented yet. `is_supported()` is `false`, and the calls that need a backend
return `NotificationError::Unsupported`.

## Setup

Like every frust **platform plugin**, this crate is added to your app's own
`Cargo.toml` alongside `frust`, at the same version; the `frust` facade does not
re-export it.

## Permission

This crate does not ask for permission. Request `Permission::Notifications`
with [`frust-permissions`](https://crates.io/crates/frust-permissions) before
you show or schedule anything.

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

**Android small icon.** The default is the app's own icon.
`Notification::small_icon` names a drawable resource instead. It is looked up by
name at run time, so it must survive resource shrinking: with `shrinkResources`
on, keep it in `res/raw/keep.xml` (`tools:keep="@drawable/<name>"`).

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
