//! `frust-notifications`: local notifications behind one platform-independent
//! API: show, schedule, cancel, the badge count, action buttons, an event for a
//! tap, and a handler for what runs without the app's UI. Also
//! push device tokens and taps on remote notifications: APNs on iOS, and Firebase
//! on Android with the feature `fcm`.
//!
//! This is a **platform plugin**: an app adds it to its own `Cargo.toml`
//! alongside `frust`; the facade does not re-export it. It does not request
//! permission: request `Permission::Notifications` through `frust-permissions`
//! before showing or scheduling. The README has the notes for each platform.
//!
//! # Threads
//!
//! [`set_listener`] delivers [`NotificationEvent`]s in order on one
//! plugin-owned thread, **never on the UI thread**. The listener must not block
//! or write a signal: send the event into a channel that a
//! `frust::spawn_local_scoped` future awaits (the README shows this).
//!
//! On Android every call crosses JNI on the caller's thread, and scheduling,
//! cancelling, [`set_categories`] and showing a tagged notification write a
//! small file synchronously: call them off the UI thread when that matters. iOS waits only off the main thread (see [`show`]).
//!
//! # Actions and the headless handler
//!
//! [`set_categories`] names sets of action buttons; Android shows at most the
//! first three of a category. A foreground action arrives as
//! [`NotificationEvent::ActionTapped`]; a background action goes to the function
//! given to [`background_handler!`], which also receives remote pushes while no
//! UI runs ([`BackgroundEvent`]). That macro goes in the app crate's root module,
//! beside `ios_exports!` on iOS. A process started only for the handler finds
//! the library on Android through the manifest's `dev.frust.nativeLibrary`
//! `<meta-data>`, and the handler has about 9 seconds there, and on iOS 20 for
//! an action and 22 for a remote push. Which Info.plist keys and entitlements
//! each capability needs on iOS, and where a remote push goes, are in the README.
//!
//! The action and headless paths ran on an iPhone and a Pixel in debug builds;
//! remote data ran only as simulated pushes. The README lists what did not run.
//!
//! # Platforms
//!
//! Android and iOS. Elsewhere [`is_supported`] is `false` and calls return
//! [`NotificationError::Unsupported`], except [`create_channel`] and
//! [`set_foreground_presentation`], which return `Ok`. [`register_for_push`] and
//! [`unregister_for_push`] work on iOS, and on Android with the feature `fcm`.

mod background;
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
/// What [`background_handler!`] expands to, and the dispatcher the platform
/// backends call; not public API. Public for the macro and this crate's tests.
#[doc(hidden)]
pub mod __background {
    pub use crate::background::{
        BackgroundOutcome, HandlerSlot, dispatch_background, is_crate_root,
    };
}
pub use background::BackgroundEvent;
pub use event::ListenerHandle;
#[cfg(feature = "fcm")]
pub use types::FcmOptions;
pub use types::{
    Channel, DATA_KEY_BODY, DATA_KEY_CATEGORY, DATA_KEY_CHANNEL, DATA_KEY_PREFIX, DATA_KEY_TAG,
    DATA_KEY_TITLE, ForegroundPresentation, Importance, LaunchNotification, Notification,
    NotificationAction, NotificationCategory, NotificationError, NotificationEvent, NotificationId,
    PushProvider, Schedule,
};

/// The backend calls that have a default. A platform backend replaces one with
/// an inherent `impl crate::Backend` method of the same name, which method
/// resolution prefers over the trait's.
struct Backend;

#[allow(dead_code, reason = "a default is unused where a backend replaces it")]
trait BackendDefaults {
    fn set_categories(_: &[NotificationCategory]) -> Result<(), NotificationError> {
        Err(NotificationError::Unsupported)
    }
}

impl BackendDefaults for Backend {}

/// Whether this target has a backend, decided at compile time.
const HAS_BACKEND: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// The id to post under. Fails first without a backend: generating an id reads
/// the clock, which panics on `wasm32-unknown-unknown`.
fn id_for(notification: &Notification) -> Result<NotificationId, NotificationError> {
    id_from(notification, NotificationId::generate)
}

/// [`id_for`] with the generator as a parameter, so a test can see it unused.
fn id_from(
    notification: &Notification,
    generate: impl FnOnce() -> NotificationId,
) -> Result<NotificationId, NotificationError> {
    if !HAS_BACKEND {
        return Err(NotificationError::Unsupported);
    }
    Ok(notification.id.unwrap_or_else(generate))
}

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
    let id = id_for(&notification)?;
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
    let id = id_for(&notification)?;
    platform::schedule(id, &notification, schedule)?;
    Ok(id)
}

/// Remove the notification `id`, whether pending or already shown.
///
/// iOS files a tagged notification under its tag, so once this install has used
/// a tag this also searches the pending and delivered notifications for `id`:
/// off the main thread it waits for the system's lists, on it the removal
/// happens later.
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

/// Replace the whole set of notification categories; an empty one removes all.
/// Call it before the first notification that names a category, at every start,
/// and again whenever the set changes. The set is stored (on iOS by the system,
/// on Android in the app's preferences) and persists across launches, so a
/// process started in the background has it.
///
/// Android shows at most the first three actions of a category and has no
/// destructive style;
/// [`authentication_required`](NotificationAction::authentication_required) is
/// not enforced there below API 31.
///
/// # Errors
///
/// [`NotificationError::Invalid`], on every platform, for an empty id or title
/// or an id used twice; else `Unsupported` on a platform without a backend, and
/// `Platform` if the platform fails.
pub fn set_categories(categories: Vec<NotificationCategory>) -> Result<(), NotificationError> {
    types::check_categories(&categories)?;
    Backend::set_categories(&categories)
}

/// Set the app icon's badge count; `None` clears it.
///
/// iOS: off the main thread this waits up to 5 seconds for the system's answer;
/// on it, it returns `Ok` at once and a later error is only logged. After a
/// timeout error the count may still change. Below iOS 16 the count is set
/// through the application object on the main queue, and the call returns `Ok`
/// without waiting. Android has no badge count: `Ok`, and nothing changes.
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

/// Set the Firebase project [`register_for_push`] uses on Android. Call it once,
/// when the app starts. It only stores the options: Firebase is initialised by
/// the first [`register_for_push`] or [`unregister_for_push`], unless the app
/// has initialised it already, in which case that Firebase app is used and these
/// options are not.
///
/// Does nothing, successfully, on every other platform.
///
/// # Errors
///
/// [`NotificationError::Invalid`] if a value is empty, on every platform.
#[cfg(feature = "fcm")]
pub fn configure_fcm(options: FcmOptions) -> Result<(), NotificationError> {
    options.check()?;
    #[cfg(target_os = "android")]
    platform::configure_fcm(options);
    Ok(())
}

/// Register this device for remote notifications.
///
/// `Ok` means the request was made: the answer comes later, with
/// [`NotificationEvent::TokenRefreshed`] or
/// [`NotificationEvent::RegistrationFailed`]. A failure is reported only to a
/// listener already set. Callable from any thread, without waiting. Call it on
/// every launch, because the token can change, and send the token to your server.
///
/// iOS: the app needs the `aps-environment` entitlement, which
/// `frust plugin add notifications --feature push` adds. Android: it needs the
/// feature `fcm`, which `frust plugin add notifications --feature fcm` adds, and
/// `configure_fcm` first. Showing a remote notification also needs the user's
/// permission; the token does not.
///
/// # Errors
///
/// [`NotificationError`]: `FcmNotConfigured` on Android before `configure_fcm`;
/// `Unsupported` on Android without the feature `fcm`, and elsewhere but iOS.
pub fn register_for_push() -> Result<(), NotificationError> {
    platform::register_for_push()
}

/// Stop receiving remote notifications on this device. No push token is
/// delivered after this returns `Ok`, until the next [`register_for_push`],
/// except by a delivery already under way. Callable from any thread, without
/// waiting.
///
/// On Android this deletes the Firebase token. If that fails, the listener gets
/// a [`NotificationEvent::UnregistrationFailed`]: your server should stop using
/// the token, and the app must not register again in response.
///
/// # Errors
///
/// Those of [`register_for_push`].
pub fn unregister_for_push() -> Result<(), NotificationError> {
    platform::unregister_for_push()
}

/// Make `listener` the one listener, replacing any earlier one. It receives the
/// held tap and push token, if any, then every later event, on the plugin's
/// delivery thread.
///
/// **Dropping the [`ListenerHandle`] unregisters the listener.** While none is
/// registered, the latest tap and the latest token are held for the next one.
/// ```
/// let (tx, rx) = std::sync::mpsc::channel();
/// let handle = frust_notifications::set_listener(Box::new(move |event| {
///     let _ = tx.send(event);
/// }));
/// # drop((handle, rx));
/// ```
pub fn set_listener(listener: Box<dyn Fn(NotificationEvent) + Send + Sync>) -> ListenerHandle {
    let handle = event::register(listener);
    platform::start();
    handle
}

/// Take the held tap: the latest one that arrived while no listener was
/// registered, which at start-up is the tap that started the app. A tap on a
/// foreground action counts, and is told apart by
/// [`LaunchNotification::action_id`]. Each tap is handed over once, here or to a
/// listener, whichever comes first.
///
/// This is a convenience for start-up. A listener is the reliable way to receive
/// taps, because the platform may report the launch tap shortly after the app
/// starts: `None` can mean "not yet". Without a listener, a tap that arrives
/// while the app runs waits for the next call.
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
            register_for_push(),
            unregister_for_push(),
            set_categories(Vec::new()),
            set_categories(vec![NotificationCategory::new("c")]),
        ];
        assert!(!is_supported());
        for result in results {
            assert!(matches!(result, Err(NotificationError::Unsupported)));
        }
    }

    /// `id_for` is the only user of `NotificationId::generate`, the only clock
    /// read of this arm.
    #[test]
    fn the_unsupported_arm_refuses_before_an_id_is_generated() {
        for note in [
            Notification::new("title", "body"),
            Notification::new("title", "body").id(NotificationId::new(1)),
        ] {
            let result = id_from(&note, || panic!("an id was generated"));
            assert!(matches!(result, Err(NotificationError::Unsupported)));
        }
    }

    #[test]
    fn categories_are_checked_before_the_backend() {
        let result = set_categories(vec![NotificationCategory::new("")]);
        assert!(matches!(result, Err(NotificationError::Invalid(_))));
    }

    #[test]
    fn platform_specific_settings_succeed_elsewhere() {
        assert!(create_channel(Channel::new("news", "News")).is_ok());
        let presentation = ForegroundPresentation::new().banner(true);
        assert!(set_foreground_presentation(presentation).is_ok());
    }

    #[cfg(feature = "fcm")]
    #[test]
    fn configuring_fcm_checks_the_options_and_does_nothing_else_elsewhere() {
        assert!(configure_fcm(FcmOptions::new("a", "p", "k")).is_ok());
        assert!(matches!(
            configure_fcm(FcmOptions::new("a", "p", "")),
            Err(NotificationError::Invalid(_))
        ));
        assert!(matches!(
            register_for_push(),
            Err(NotificationError::Unsupported)
        ));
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
