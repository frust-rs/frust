//! `frust-notifications`: local notifications behind one platform-independent
//! API: show, schedule, cancel, the badge count, and an event when the user
//! taps one.
//!
//! This is a **platform plugin**: it depends on `frust-plugin` plus FFI crates
//! only. An app adds it to its own `Cargo.toml` alongside `frust`; the `frust`
//! facade does not re-export it.
//!
//! # Permission
//!
//! This crate does not request permission. Request
//! `Permission::Notifications` through `frust-permissions` before showing or
//! scheduling.
//!
//! # Events and threads
//!
//! [`set_listener`] delivers [`NotificationEvent`]s on one plugin-owned thread,
//! `frust-notifications-events`, in order, **never on the UI thread**. The
//! listener must not block and must not write a signal directly: send the event
//! into a channel, receive it on the UI thread, and return.
//!
//! ```
//! use std::sync::mpsc;
//!
//! let (tx, rx) = mpsc::channel();
//! // Keep the handle: dropping it unregisters the listener.
//! let _handle = frust_notifications::set_listener(Box::new(move |event| {
//!     let _ = tx.send(event);
//! }));
//! # drop(rx);
//! ```
//!
//! On the UI thread, do not block on a receiver: await an async channel in a
//! `frust::spawn_local_scoped` future (the README shows this).
//!
//! # The tap that started the app
//!
//! It is held and delivered exactly once: to [`take_launch_notification`] or to
//! the first listener set, whichever comes first. Later events with no listener
//! are dropped. A platform may report that tap shortly after launch, so a tap
//! arriving while the app is still starting (no listener set yet, no launch tap
//! taken) is held the same way. An app that sets a listener needs no
//! [`take_launch_notification`] call.
//!
//! # Platforms
//!
//! Android and iOS are implemented. Elsewhere [`is_supported`] is `false` and
//! calls return [`NotificationError::Unsupported`], except [`create_channel`]
//! and [`set_foreground_presentation`], which return `Ok`.

mod event;
mod types;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "ios")]
mod apple;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod unsupported;

#[cfg(target_os = "android")]
use android as platform;
#[cfg(target_os = "ios")]
use apple as platform;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use unsupported as platform;

#[cfg(target_os = "ios")]
#[doc(hidden)]
pub use apple::launch as __launch;
pub use event::ListenerHandle;
pub use types::{
    Channel, ForegroundPresentation, Importance, LaunchNotification, Notification,
    NotificationError, NotificationEvent, NotificationId, PushProvider, Schedule,
};

/// Whether this platform can show notifications. It says nothing about
/// permission.
#[must_use]
pub fn is_supported() -> bool {
    platform::is_supported()
}

/// Show `notification` now and return its id.
///
/// iOS: off the main thread this waits up to 5 seconds for the system's answer;
/// on it, it returns `Ok` at once and a later error is only logged. After a
/// timeout error the notification may still appear: retry with an explicit id.
///
/// # Errors
///
/// [`NotificationError`], `Unsupported` on a platform without a backend.
pub fn show(notification: Notification) -> Result<NotificationId, NotificationError> {
    let id = notification.id.unwrap_or_else(NotificationId::generate);
    platform::show(id, &notification)?;
    Ok(id)
}

/// Show `notification` later and return its id.
///
/// iOS: off the main thread this waits up to 5 seconds for the system's answer;
/// on it, it returns `Ok` at once and a later error is only logged. After a
/// timeout error the notification may still appear: retry with an explicit id.
///
/// # Errors
///
/// [`NotificationError`], `Unsupported` on a platform without a backend.
pub fn schedule(
    notification: Notification,
    schedule: Schedule,
) -> Result<NotificationId, NotificationError> {
    let id = notification.id.unwrap_or_else(NotificationId::generate);
    platform::schedule(id, &notification, schedule)?;
    Ok(id)
}

/// Remove the notification `id`, whether pending or already shown.
///
/// # Errors
///
/// [`NotificationError`], `Unsupported` on a platform without a backend.
pub fn cancel(id: NotificationId) -> Result<(), NotificationError> {
    platform::cancel(id)
}

/// Remove every pending and shown notification of this app.
///
/// # Errors
///
/// [`NotificationError`], `Unsupported` on a platform without a backend.
pub fn cancel_all() -> Result<(), NotificationError> {
    platform::cancel_all()
}

/// Set the app icon's badge count; `None` clears it.
///
/// iOS: off the main thread this waits up to 5 seconds for the system's answer;
/// on it, it returns `Ok` at once and a later error is only logged. After a
/// timeout error the count may still change.
///
/// # Errors
///
/// [`NotificationError`], `Unsupported` on a platform without a backend.
pub fn set_badge_count(count: Option<u32>) -> Result<(), NotificationError> {
    platform::set_badge_count(count)
}

/// Create an Android notification channel. Does nothing, successfully, on
/// every other platform.
///
/// # Errors
///
/// [`NotificationError`] from the Android backend.
pub fn create_channel(channel: Channel) -> Result<(), NotificationError> {
    #[cfg(target_os = "android")]
    {
        platform::create_channel(&channel)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = channel;
        Ok(())
    }
}

/// Choose what iOS presents while the app is in the foreground. Does nothing,
/// successfully, on every other platform.
///
/// # Errors
///
/// [`NotificationError`] from the iOS backend.
pub fn set_foreground_presentation(
    presentation: ForegroundPresentation,
) -> Result<(), NotificationError> {
    #[cfg(target_os = "ios")]
    {
        platform::set_foreground_presentation(presentation)
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = presentation;
        Ok(())
    }
}

/// Make `listener` the one listener, replacing any earlier one, and return the
/// handle that keeps it registered. It receives the held launch tap, if any,
/// then every later event, on the plugin's delivery thread (crate docs).
///
/// **Dropping the [`ListenerHandle`] unregisters the listener.**
pub fn set_listener(listener: Box<dyn Fn(NotificationEvent) + Send + Sync>) -> ListenerHandle {
    let handle = event::register(listener);
    platform::start();
    handle
}

/// The tap that started the app, once; `None` if there is none, if it has
/// already been taken, or if a listener received it.
#[must_use = "the launch notification is handed over only once"]
pub fn take_launch_notification() -> Option<LaunchNotification> {
    platform::start();
    event::take()
}

#[cfg(all(test, not(any(target_os = "android", target_os = "ios"))))]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_unsupported_arm_refuses_what_needs_a_backend() {
        let id = NotificationId::new(1);
        let note = || Notification::new("title", "body");
        let results = [
            show(note()).map(drop),
            schedule(note(), Schedule::After(Duration::from_secs(1))).map(drop),
            cancel(id),
            cancel_all(),
            set_badge_count(Some(1)),
            set_badge_count(None),
        ];
        assert!(!is_supported());
        for result in results {
            assert!(matches!(result, Err(NotificationError::Unsupported)));
        }
    }

    #[test]
    fn platform_specific_settings_succeed_elsewhere() {
        assert!(create_channel(Channel::new("news", "News")).is_ok());
        let presentation = ForegroundPresentation::new().banner(true);
        assert!(set_foreground_presentation(presentation).is_ok());
    }

    #[test]
    fn the_public_listener_api_receives_a_held_launch_tap() {
        let _guard = event::test_guard();
        event::tap(NotificationId::new(7), None);
        let (tx, rx) = std::sync::mpsc::channel();
        let _handle = set_listener(Box::new(move |event| tx.send(event).unwrap()));
        event::flush();
        assert_eq!(rx.try_iter().count(), 1);
        assert_eq!(take_launch_notification(), None);
    }
}
