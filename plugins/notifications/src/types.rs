//! The platform-independent values of the API.
//!
//! `Debug` on a type that carries notification text, an app payload or a
//! device token prints lengths only: any of them may reach a log.

use std::fmt;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Identifies one notification, for replacing, cancelling and tap events.
///
/// Showing or scheduling under an id that is already in use replaces that
/// notification. Choose non-negative ids yourself: the ids this crate
/// generates are always negative, so the two never collide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NotificationId(i32);

impl NotificationId {
    /// An id chosen by the app.
    #[must_use]
    pub const fn new(value: i32) -> Self {
        Self(value)
    }

    /// The numeric value.
    #[must_use]
    pub const fn value(self) -> i32 {
        self.0
    }

    /// A fresh negative id. The sequence starts at the wall clock, so a later
    /// run of the app is unlikely to reuse the id of a notification still
    /// pending from an earlier one.
    pub(crate) fn generate() -> Self {
        static NEXT: OnceLock<AtomicU32> = OnceLock::new();
        let next = NEXT.get_or_init(|| {
            let millis = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_millis());
            // Truncation is intended: only the low bits seed the sequence.
            AtomicU32::new(millis as u32)
        });
        let value = next.fetch_add(1, Ordering::Relaxed);
        Self((value | 0x8000_0000).cast_signed())
    }
}

/// What to show. Build it with [`Notification::new`] and the builder methods.
///
/// ```
/// use frust_notifications::{Notification, NotificationId};
///
/// let notification = Notification::new("Backup done", "12 files saved")
///     .payload("backup/42")
///     .id(NotificationId::new(1));
/// assert_eq!(notification.payload.as_deref(), Some("backup/42"));
/// ```
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Notification {
    /// The title line.
    pub title: String,
    /// The body text.
    pub body: String,
    /// The app's own data, returned when the notification is tapped.
    pub payload: Option<String>,
    /// The Android channel to post on; ignored elsewhere.
    pub channel: Option<String>,
    /// The id to use; `None` generates one.
    pub id: Option<NotificationId>,
    /// The name of an Android drawable resource for the small icon; `None`
    /// uses the app's own icon. Ignored elsewhere.
    ///
    /// The drawable is looked up by name at run time, so it must survive
    /// resource shrinking: with `shrinkResources` on, list it in a
    /// `res/raw/keep.xml` (`tools:keep="@drawable/<name>"`).
    pub small_icon: Option<String>,
}

impl Notification {
    /// A notification with a title and a body and every option unset.
    #[must_use]
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            payload: None,
            channel: None,
            id: None,
            small_icon: None,
        }
    }

    /// Set [`Notification::payload`].
    #[must_use]
    pub fn payload(mut self, payload: impl Into<String>) -> Self {
        self.payload = Some(payload.into());
        self
    }

    /// Set [`Notification::channel`].
    #[must_use]
    pub fn channel(mut self, channel_id: impl Into<String>) -> Self {
        self.channel = Some(channel_id.into());
        self
    }

    /// Set [`Notification::id`].
    #[must_use]
    pub fn id(mut self, id: NotificationId) -> Self {
        self.id = Some(id);
        self
    }

    /// Set [`Notification::small_icon`].
    #[must_use]
    pub fn small_icon(mut self, resource_name: impl Into<String>) -> Self {
        self.small_icon = Some(resource_name.into());
        self
    }
}

impl fmt::Debug for Notification {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Notification")
            .field("title_len", &self.title.len())
            .field("body_len", &self.body.len())
            .field("payload_len", &self.payload.as_ref().map(String::len))
            .field("channel", &self.channel)
            .field("id", &self.id)
            .field("small_icon", &self.small_icon)
            .finish()
    }
}

/// When a scheduled notification appears.
///
/// Delivery is up to the platform and may be later than asked. A time that has
/// already passed means as soon as possible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Schedule {
    /// This long after the call.
    After(Duration),
    /// At this wall-clock time.
    At(SystemTime),
}

impl Schedule {
    /// How long after `now` the notification is due; zero once it has passed.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "called by the platform backends that schedule")
    )]
    pub(crate) fn delay_from(self, now: SystemTime) -> Duration {
        match self {
            Self::After(delay) => delay,
            Self::At(time) => time.duration_since(now).unwrap_or(Duration::ZERO),
        }
    }
}

/// How prominently an Android channel's notifications appear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Importance {
    /// No sound, and no icon in the status bar.
    Min,
    /// No sound.
    Low,
    /// Makes a sound.
    #[default]
    Default,
    /// Makes a sound and appears as a heads-up banner.
    High,
}

/// An Android notification channel. The user owns its settings once it exists,
/// so creating it again does not raise its importance.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Channel {
    /// The id [`Notification::channel`] refers to.
    pub id: String,
    /// The name shown in the system settings.
    pub name: String,
    /// How prominently its notifications appear.
    pub importance: Importance,
}

impl Channel {
    /// A channel of [`Importance::Default`].
    #[must_use]
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            importance: Importance::Default,
        }
    }

    /// Set [`Channel::importance`].
    #[must_use]
    pub fn importance(mut self, importance: Importance) -> Self {
        self.importance = importance;
        self
    }
}

/// What iOS presents for a notification that arrives while the app is in the
/// foreground. [`ForegroundPresentation::new`] is all off, but until
/// [`set_foreground_presentation`](crate::set_foreground_presentation) is
/// called iOS presents with banner, sound and badge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ForegroundPresentation {
    /// Show the banner.
    pub banner: bool,
    /// Play the sound.
    pub sound: bool,
    /// Apply the badge.
    pub badge: bool,
}

impl ForegroundPresentation {
    /// Present nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            banner: false,
            sound: false,
            badge: false,
        }
    }

    /// Set [`ForegroundPresentation::banner`].
    #[must_use]
    pub const fn banner(mut self, banner: bool) -> Self {
        self.banner = banner;
        self
    }

    /// Set [`ForegroundPresentation::sound`].
    #[must_use]
    pub const fn sound(mut self, sound: bool) -> Self {
        self.sound = sound;
        self
    }

    /// Set [`ForegroundPresentation::badge`].
    #[must_use]
    pub const fn badge(mut self, badge: bool) -> Self {
        self.badge = badge;
        self
    }
}

/// The push service behind a token event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PushProvider {
    /// Apple Push Notification service.
    Apns,
    /// Firebase Cloud Messaging.
    Fcm,
}

/// What the listener receives.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotificationEvent {
    /// The user tapped a notification.
    Tapped {
        /// The tapped notification.
        id: NotificationId,
        /// Its [`Notification::payload`].
        payload: Option<String>,
    },
    /// A push service issued a device token. Nothing emits this yet.
    TokenRefreshed {
        /// The issuing service.
        provider: PushProvider,
        /// The device token; treat it as a secret.
        token: String,
    },
    /// Registering with a push service failed. Nothing emits this yet.
    RegistrationFailed {
        /// The service that refused.
        provider: PushProvider,
        /// Its error description, for a log rather than matching.
        message: String,
    },
}

impl fmt::Debug for NotificationEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tapped { id, payload } => f
                .debug_struct("Tapped")
                .field("id", id)
                .field("payload_len", &payload.as_ref().map(String::len))
                .finish(),
            Self::TokenRefreshed { provider, token } => f
                .debug_struct("TokenRefreshed")
                .field("provider", provider)
                .field("token_len", &token.len())
                .finish(),
            Self::RegistrationFailed { provider, message } => f
                .debug_struct("RegistrationFailed")
                .field("provider", provider)
                .field("message", message)
                .finish(),
        }
    }
}

/// The tap that started the app, from
/// [`take_launch_notification`](crate::take_launch_notification).
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LaunchNotification {
    /// The tapped notification.
    pub id: NotificationId,
    /// Its [`Notification::payload`].
    pub payload: Option<String>,
}

impl fmt::Debug for LaunchNotification {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LaunchNotification")
            .field("id", &self.id)
            .field("payload_len", &self.payload.as_ref().map(String::len))
            .finish()
    }
}

/// Why a call failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum NotificationError {
    /// This platform has no notification backend.
    #[error("notifications are not supported on this platform")]
    Unsupported,

    /// The app may not post notifications. Request
    /// `Permission::Notifications` through `frust-permissions`.
    #[error("notifications: permission not granted")]
    PermissionDenied,

    /// No channel has this id.
    #[error("notifications: unknown channel `{0}`")]
    UnknownChannel(String),

    /// The platform cannot accept a value in the request.
    #[error("notifications: invalid request: {0}")]
    Invalid(String),

    /// A platform failure not covered above.
    #[error("notifications: platform error: {0}")]
    Platform(String),
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    const SECRET: &str = "s3cret-value";

    #[test]
    fn debug_never_prints_text_payload_or_token() {
        let id = NotificationId::new(1);
        let values = [
            format!("{:?}", Notification::new(SECRET, SECRET).payload(SECRET)),
            format!(
                "{:?}",
                NotificationEvent::Tapped {
                    id,
                    payload: Some(SECRET.to_owned()),
                }
            ),
            format!(
                "{:?}",
                NotificationEvent::TokenRefreshed {
                    provider: PushProvider::Fcm,
                    token: SECRET.to_owned(),
                }
            ),
            format!(
                "{:?}",
                LaunchNotification {
                    id,
                    payload: Some(SECRET.to_owned()),
                }
            ),
        ];
        for printed in values {
            assert!(!printed.contains(SECRET), "{printed}");
            assert!(printed.contains("12"), "the length is printed: {printed}");
        }
    }

    #[test]
    fn generated_ids_are_negative_and_unique_across_threads() {
        let threads: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(|| {
                    (0..500)
                        .map(|_| NotificationId::generate())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let ids: Vec<_> = threads
            .into_iter()
            .flat_map(|thread| thread.join().unwrap())
            .collect();
        assert!(ids.iter().all(|id| id.value() < 0));
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len());
    }

    #[test]
    fn a_schedule_resolves_to_a_delay_that_never_goes_negative() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000);
        let minute = Duration::from_secs(60);
        assert_eq!(Schedule::After(minute).delay_from(now), minute);
        assert_eq!(Schedule::At(now + minute).delay_from(now), minute);
        assert_eq!(Schedule::At(now - minute).delay_from(now), Duration::ZERO);
    }
}
