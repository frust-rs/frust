//! The platform-independent values of the API.
//!
//! `Debug` on a type that carries notification text, an app payload or a
//! device token prints lengths only: any of them may reach a log.

#[cfg(any(test, target_os = "ios"))]
use std::collections::BTreeMap;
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
    /// The id every tapped remote notification carries. This crate never
    /// generates it. Cancelling it does nothing, except on Android with the
    /// feature `fcm`, where it removes the message shown in the foreground.
    pub const REMOTE: Self = Self(i32::MIN);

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
        loop {
            let id = Self::from_sequence(next.fetch_add(1, Ordering::Relaxed));
            if id != Self::REMOTE {
                return id;
            }
        }
    }

    /// The negative id for a sequence value; one value in 2^31 is `REMOTE`.
    const fn from_sequence(value: u32) -> Self {
        Self((value | 0x8000_0000).cast_signed())
    }

    /// The identifier of this notification's iOS request.
    #[cfg(any(test, target_os = "ios"))]
    pub(crate) fn request_identifier(self) -> String {
        format!("frust.notifications.{}", self.0)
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

    /// The kind of iOS trigger to use at `now`.
    #[cfg(any(test, target_os = "ios"))]
    pub(crate) fn ios_trigger(self, now: SystemTime) -> IosTrigger {
        let delay = self.delay_from(now);
        match self {
            _ if delay.is_zero() => IosTrigger::Now,
            Self::At(time) if delay >= CALENDAR_TRIGGER_MIN => IosTrigger::Calendar(time),
            Self::At(_) | Self::After(_) => IosTrigger::Interval(delay),
        }
    }
}

/// A calendar trigger has whole-second precision and never fires once its
/// second has begun, so a time closer than this uses an interval instead.
#[cfg(any(test, target_os = "ios"))]
const CALENDAR_TRIGGER_MIN: Duration = Duration::from_secs(2);

/// What [`Schedule::ios_trigger`] chooses.
#[cfg(any(test, target_os = "ios"))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum IosTrigger {
    /// No trigger: the system throws on an interval of zero.
    Now,
    Interval(Duration),
    Calendar(SystemTime),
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

/// The Firebase project [`configure_fcm`](crate::configure_fcm) uses, with the
/// values of the app's `google-services.json`.
///
/// `Debug` leaves the API key out.
#[cfg(feature = "fcm")]
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FcmOptions {
    /// The Android app's id, `1:<number>:android:<hex>` (`mobilesdk_app_id`).
    pub application_id: String,
    /// The Firebase project's id (`project_id`).
    pub project_id: String,
    /// The API key (`current_key`).
    pub api_key: String,
    /// The sender id (`project_number`); `None` uses the number in the
    /// application id.
    pub sender_id: Option<String>,
}

#[cfg(feature = "fcm")]
impl FcmOptions {
    /// Options without a sender id.
    #[must_use]
    pub fn new(
        application_id: impl Into<String>,
        project_id: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Self {
        Self {
            application_id: application_id.into(),
            project_id: project_id.into(),
            api_key: api_key.into(),
            sender_id: None,
        }
    }

    /// Set [`FcmOptions::sender_id`].
    #[must_use]
    pub fn sender_id(mut self, sender_id: impl Into<String>) -> Self {
        self.sender_id = Some(sender_id.into());
        self
    }

    /// Refuse an empty value, which Firebase would refuse later.
    pub(crate) fn check(&self) -> Result<(), NotificationError> {
        let values = [
            ("application id", Some(&self.application_id)),
            ("project id", Some(&self.project_id)),
            ("API key", Some(&self.api_key)),
            ("sender id", self.sender_id.as_ref()),
        ];
        for (name, value) in values {
            if value.is_some_and(|value| value.trim().is_empty()) {
                return Err(NotificationError::Invalid(format!(
                    "the Firebase {name} is empty"
                )));
            }
        }
        Ok(())
    }
}

#[cfg(feature = "fcm")]
impl fmt::Debug for FcmOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FcmOptions")
            .field("application_id", &self.application_id)
            .field("project_id", &self.project_id)
            .field("api_key_len", &self.api_key.len())
            .field("sender_id", &self.sender_id)
            .finish()
    }
}

/// What the listener receives.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotificationEvent {
    /// The user tapped a notification.
    Tapped {
        /// The tapped notification; [`NotificationId::REMOTE`] for a remote one.
        id: NotificationId,
        /// Its [`Notification::payload`]; for a remote notification a JSON
        /// object: on iOS its whole `userInfo`, without values JSON cannot
        /// represent; from Firebase its `data`.
        /// Untrusted input, like a deep link: on Android another app can start
        /// the launcher activity with forged extras.
        payload: Option<String>,
    },
    /// A push service issued a device token, after
    /// [`register_for_push`](crate::register_for_push). iOS, and Android with
    /// the feature `fcm`.
    TokenRefreshed {
        /// The issuing service.
        provider: PushProvider,
        /// The device token; treat it as a secret. From APNs: its bytes in
        /// lower-case hex, of no fixed length. From Firebase: the registration
        /// token as issued.
        token: String,
    },
    /// Registering with a push service failed, after
    /// [`register_for_push`](crate::register_for_push). iOS, and Android with
    /// the feature `fcm`. A token that could not be deleted is
    /// [`UnregistrationFailed`](Self::UnregistrationFailed) instead.
    RegistrationFailed {
        /// The service that refused.
        provider: PushProvider,
        /// Its error description, for a log rather than matching.
        message: String,
    },
    /// The push token could not be deleted, after
    /// [`unregister_for_push`](crate::unregister_for_push), and may still work.
    /// Your server should stop using it; do not register again in response.
    /// Only Android with the feature `fcm` reports this.
    UnregistrationFailed {
        /// The service that holds the token.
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
            Self::UnregistrationFailed { provider, message } => f
                .debug_struct("UnregistrationFailed")
                .field("provider", provider)
                .field("message", message)
                .finish(),
        }
    }
}

/// A tap held while no listener was registered, from
/// [`take_launch_notification`](crate::take_launch_notification).
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LaunchNotification {
    /// The tapped notification; [`NotificationId::REMOTE`] for a remote one.
    pub id: NotificationId,
    /// Its payload, as in [`NotificationEvent::Tapped`]; untrusted input.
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

    /// [`configure_fcm`](crate::configure_fcm) has not been called.
    #[cfg(feature = "fcm")]
    #[error("notifications: call `configure_fcm` before using push on Android")]
    FcmNotConfigured,

    /// A platform failure not covered above.
    #[error("notifications: platform error: {0}")]
    Platform(String),
}

/// `UNErrorCode` values; `apple.rs` checks them against the binding.
#[cfg(any(test, target_os = "ios"))]
pub(crate) mod un_error {
    pub(crate) const NOT_ALLOWED: isize = 1;
    pub(crate) const INVALID_NO_DATE: isize = 1400;
    pub(crate) const INVALID_NO_CONTENT: isize = 1401;
    pub(crate) const BADGE_INPUT_INVALID: isize = 1600;
}

impl NotificationError {
    /// The typed form of a `UNErrorDomain` error.
    #[cfg(any(test, target_os = "ios"))]
    pub(crate) fn from_un_error(code: isize, detail: String) -> Self {
        match code {
            un_error::NOT_ALLOWED => Self::PermissionDenied,
            un_error::INVALID_NO_DATE
            | un_error::INVALID_NO_CONTENT
            | un_error::BADGE_INPUT_INVALID => Self::Invalid(detail),
            _ => Self::Platform(detail),
        }
    }
}

/// `bytes` as lower-case hex.
#[cfg_attr(
    not(any(test, target_os = "ios")),
    allow(dead_code, reason = "called for the iOS backend")
)]
pub(crate) fn token_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `text` as a JSON string.
#[cfg(any(test, target_os = "ios"))]
pub(crate) fn json_string(text: &str) -> String {
    let mut json = String::with_capacity(text.len() + 2);
    json.push('"');
    for c in text.chars() {
        match c {
            '"' => json.push_str("\\\""),
            '\\' => json.push_str("\\\\"),
            c if c < ' ' => json.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => json.push(c),
        }
    }
    json.push('"');
    json
}

/// A JSON array of elements that are JSON already.
#[cfg(any(test, target_os = "ios"))]
pub(crate) fn json_array(elements: &[String]) -> String {
    format!("[{}]", elements.join(","))
}

/// A JSON object of values that are JSON already, in key order.
#[cfg(any(test, target_os = "ios"))]
pub(crate) fn json_object(members: &BTreeMap<String, String>) -> String {
    let members: Vec<_> = members
        .iter()
        .map(|(key, value)| format!("{}:{value}", json_string(key)))
        .collect();
    format!("{{{}}}", members.join(","))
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

    #[cfg(feature = "fcm")]
    #[test]
    fn fcm_options_print_everything_but_the_api_key() {
        let options = FcmOptions::new("app-id", "project-id", SECRET).sender_id("sender-id");
        let printed = format!("{options:?}");
        assert!(!printed.contains(SECRET), "{printed}");
        for shown in ["app-id", "project-id", "sender-id", "api_key_len: 12"] {
            assert!(printed.contains(shown), "{shown} in {printed}");
        }
    }

    #[cfg(feature = "fcm")]
    #[test]
    fn fcm_options_refuse_an_empty_value_and_allow_no_sender_id() {
        assert!(FcmOptions::new("a", "p", "k").check().is_ok());
        for (options, name) in [
            (FcmOptions::new("", "p", "k"), "application id"),
            (FcmOptions::new("a", " ", "k"), "project id"),
            (FcmOptions::new("a", "p", ""), "API key"),
            (FcmOptions::new("a", "p", "k").sender_id(""), "sender id"),
        ] {
            assert!(
                matches!(options.check(), Err(NotificationError::Invalid(detail))
                    if detail.contains(name)),
                "{name}"
            );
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
    fn the_remote_id_is_reachable_only_from_the_sequence_value_that_is_skipped() {
        assert_eq!(NotificationId::from_sequence(0), NotificationId::REMOTE);
        assert_eq!(
            NotificationId::from_sequence(1 << 31),
            NotificationId::REMOTE
        );
        for value in [1, (1 << 31) - 1, (1 << 31) + 1, u32::MAX] {
            assert_ne!(NotificationId::from_sequence(value), NotificationId::REMOTE);
        }
    }

    #[test]
    fn a_token_is_lower_case_hex_with_leading_zeros() {
        assert_eq!(token_hex(&[]), "");
        assert_eq!(token_hex(&[0x00, 0x01, 0xAB, 0xFF]), "0001abff");
    }

    #[test]
    fn json_text_is_escaped_and_nested_values_are_kept() {
        assert_eq!(
            json_string("a\"b\\c\n\u{1}\u{e9}"),
            r#""a\"b\\c\u000a\u0001é""#
        );
        assert_eq!(json_array(&[]), "[]");
        assert_eq!(json_object(&BTreeMap::new()), "{}");
        let list = json_array(&["1".to_owned(), "null".to_owned()]);
        let members = [("b", list), ("a\"", json_string("x"))];
        let members = members.map(|(key, value)| (key.to_owned(), value)).into();
        assert_eq!(json_object(&members), r#"{"a\"":"x","b":[1,null]}"#);
    }

    #[test]
    fn a_schedule_resolves_to_a_delay_that_never_goes_negative() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000);
        let minute = Duration::from_secs(60);
        assert_eq!(Schedule::After(minute).delay_from(now), minute);
        assert_eq!(Schedule::At(now + minute).delay_from(now), minute);
        assert_eq!(Schedule::At(now - minute).delay_from(now), Duration::ZERO);
    }

    #[test]
    fn an_ios_request_identifier_is_distinct_per_id() {
        assert_eq!(
            NotificationId::new(7).request_identifier(),
            "frust.notifications.7"
        );
        assert_eq!(
            NotificationId::new(-7).request_identifier(),
            "frust.notifications.-7"
        );
    }

    #[test]
    fn the_ios_trigger_is_a_calendar_one_only_for_a_time_far_enough_away() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000);
        let near = CALENDAR_TRIGGER_MIN - Duration::from_millis(1);
        let far = CALENDAR_TRIGGER_MIN;
        let cases = [
            (Schedule::After(Duration::ZERO), IosTrigger::Now),
            (Schedule::At(now), IosTrigger::Now),
            (Schedule::At(now - far), IosTrigger::Now),
            (Schedule::After(near), IosTrigger::Interval(near)),
            (Schedule::After(far), IosTrigger::Interval(far)),
            (Schedule::At(now + near), IosTrigger::Interval(near)),
            (Schedule::At(now + far), IosTrigger::Calendar(now + far)),
        ];
        for (schedule, expected) in cases {
            assert_eq!(schedule.ios_trigger(now), expected, "{schedule:?}");
        }
    }

    #[test]
    fn a_un_error_code_becomes_the_typed_error() {
        let from = |code| NotificationError::from_un_error(code, "why".to_owned());
        assert!(matches!(from(1), NotificationError::PermissionDenied));
        for code in [1400, 1401, 1600] {
            assert!(
                matches!(from(code), NotificationError::Invalid(detail) if detail == "why"),
                "{code}"
            );
        }
        for code in [0, 100, 1500] {
            assert!(
                matches!(from(code), NotificationError::Platform(detail) if detail == "why"),
                "{code}"
            );
        }
    }
}
