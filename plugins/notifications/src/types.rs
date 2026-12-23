//! The platform-independent values of the API.
//!
//! `Debug` on a type that carries notification text, an app payload or a
//! device token prints lengths only: any of them may reach a log.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::iter::Peekable;
use std::str::Chars;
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
    /// The id of the [`NotificationCategory`] whose action buttons it shows.
    pub category: Option<String>,
    /// A later notification with the same tag replaces this one.
    pub tag: Option<String>,
    /// Notifications with the same thread are grouped.
    pub thread: Option<String>,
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
            category: None,
            tag: None,
            thread: None,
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

    /// Set [`Notification::category`]. The category is one given to
    /// [`set_categories`](crate::set_categories).
    #[must_use]
    pub fn category(mut self, category_id: impl Into<String>) -> Self {
        self.category = Some(category_id.into());
        self
    }

    /// Set [`Notification::tag`].
    #[must_use]
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    /// Set [`Notification::thread`].
    #[must_use]
    pub fn thread(mut self, thread: impl Into<String>) -> Self {
        self.thread = Some(thread.into());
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
            .field("category", &self.category)
            .field("tag_len", &self.tag.as_ref().map(String::len))
            .field("thread_len", &self.thread.as_ref().map(String::len))
            .finish()
    }
}

/// One button of a [`NotificationCategory`].
///
/// By default an action runs in the background, through the handler of
/// [`background_handler!`](crate::background_handler), and the notification is
/// cancelled when it is tapped.
///
/// ```
/// use frust_notifications::NotificationAction;
///
/// let delete = NotificationAction::new("delete", "Delete")
///     .destructive()
///     .authentication_required();
/// assert!(delete.destructive && !delete.foreground);
/// ```
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct NotificationAction {
    /// What the events report as `action_id`.
    pub id: String,
    /// The button's text.
    pub title: String,
    /// The action opens the app and reports
    /// [`NotificationEvent::ActionTapped`].
    pub foreground: bool,
    /// The button is shown as destructive, where the OS has such a style.
    pub destructive: bool,
    /// The device must be unlocked before the action runs; honoured where the
    /// OS supports it, so it is not a security boundary.
    pub authentication_required: bool,
    /// The notification stays when the action is tapped. Android only: iOS
    /// removes a notification when one of its buttons is tapped, and this has no
    /// effect there.
    pub keeps_notification: bool,
}

impl NotificationAction {
    /// A background action with every flag off.
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            foreground: false,
            destructive: false,
            authentication_required: false,
            keeps_notification: false,
        }
    }

    /// Set [`NotificationAction::foreground`].
    #[must_use]
    pub fn foreground(mut self) -> Self {
        self.foreground = true;
        self
    }

    /// Set [`NotificationAction::destructive`].
    #[must_use]
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// Set [`NotificationAction::authentication_required`].
    #[must_use]
    pub fn authentication_required(mut self) -> Self {
        self.authentication_required = true;
        self
    }

    /// Set [`NotificationAction::keeps_notification`]; no effect on iOS.
    #[must_use]
    pub fn keeps_notification(mut self) -> Self {
        self.keeps_notification = true;
        self
    }
}

impl fmt::Debug for NotificationAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NotificationAction")
            .field("id", &self.id)
            .field("title_len", &self.title.len())
            .field("foreground", &self.foreground)
            .field("destructive", &self.destructive)
            .field("authentication_required", &self.authentication_required)
            .field("keeps_notification", &self.keeps_notification)
            .finish()
    }
}

/// A named set of actions, chosen with [`Notification::category`].
///
/// ```
/// use frust_notifications::{NotificationAction, NotificationCategory};
///
/// let message = NotificationCategory::new("message")
///     .action(NotificationAction::new("open", "Open").foreground())
///     .action(NotificationAction::new("read", "Mark read"));
/// assert_eq!(message.actions.len(), 2);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct NotificationCategory {
    /// The id [`Notification::category`] refers to.
    pub id: String,
    /// The buttons, in order. The OS may show only the first few.
    pub actions: Vec<NotificationAction>,
}

impl NotificationCategory {
    /// A category without actions.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            actions: Vec::new(),
        }
    }

    /// Append one action.
    #[must_use]
    pub fn action(mut self, action: NotificationAction) -> Self {
        self.actions.push(action);
        self
    }
}

/// Refuse what a platform could not tell apart or show: an empty id or title,
/// and an id used twice.
pub(crate) fn check_categories(
    categories: &[NotificationCategory],
) -> Result<(), NotificationError> {
    let invalid = |detail: &str| Err(NotificationError::Invalid(detail.to_owned()));
    let mut categories_seen = HashSet::new();
    for category in categories {
        if category.id.trim().is_empty() {
            return invalid("a category id is empty");
        }
        if !categories_seen.insert(category.id.as_str()) {
            return invalid("two categories have the same id");
        }
        let mut actions_seen = HashSet::new();
        for action in &category.actions {
            if action.id.trim().is_empty() {
                return invalid("an action id is empty");
            }
            if action.title.trim().is_empty() {
                return invalid("an action title is empty");
            }
            if !actions_seen.insert(action.id.as_str()) {
                return invalid("two actions of a category have the same id");
            }
        }
    }
    Ok(())
}

/// The start of every reserved key of a data-only push message. On Android a
/// remote notification has action buttons only when the plugin draws it from
/// such a message.
pub const DATA_KEY_PREFIX: &str = "frust.notifications.";
/// Reserved data key: the title line.
pub const DATA_KEY_TITLE: &str = "frust.notifications.title";
/// Reserved data key: the body text.
pub const DATA_KEY_BODY: &str = "frust.notifications.body";
/// Reserved data key: the [`NotificationCategory`] id.
pub const DATA_KEY_CATEGORY: &str = "frust.notifications.category";
/// Reserved data key: as [`Notification::tag`].
pub const DATA_KEY_TAG: &str = "frust.notifications.tag";
/// Reserved data key: as [`Notification::channel`].
pub const DATA_KEY_CHANNEL: &str = "frust.notifications.channel";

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
        /// For a remote notification, the string values of its data: on iOS the
        /// top-level `userInfo` keys other than `aps`, on Android the FCM data
        /// map. Values that are not strings, nested ones included, are left
        /// out. Empty for a local notification. Untrusted, like `payload`.
        data: BTreeMap<String, String>,
    },
    /// The user tapped a [`foreground`](NotificationAction::foreground) action.
    /// Held like [`Tapped`](Self::Tapped) while no listener is registered. A
    /// background action goes to the
    /// [`background_handler!`](crate::background_handler) handler instead.
    ActionTapped {
        /// The notification; [`NotificationId::REMOTE`] for a remote one.
        id: NotificationId,
        /// The [`NotificationAction::id`]; untrusted input.
        action_id: String,
        /// As in [`Tapped`](Self::Tapped).
        payload: Option<String>,
        /// As in [`Tapped`](Self::Tapped).
        data: BTreeMap<String, String>,
    },
    /// A remote push arrived while the app is in the foreground. Not held: with
    /// no listener it is dropped. Every field is untrusted input.
    RemoteReceived {
        /// As in [`Tapped`](Self::Tapped).
        data: BTreeMap<String, String>,
        /// The message's title, if it carries one.
        title: Option<String>,
        /// The message's body, if it carries one.
        body: Option<String>,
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
            Self::Tapped { id, payload, data } => f
                .debug_struct("Tapped")
                .field("id", id)
                .field("payload_len", &payload.as_ref().map(String::len))
                .field("data_len", &data.len())
                .finish(),
            Self::ActionTapped {
                id,
                action_id,
                payload,
                data,
            } => f
                .debug_struct("ActionTapped")
                .field("id", id)
                .field("action_id_len", &action_id.len())
                .field("payload_len", &payload.as_ref().map(String::len))
                .field("data_len", &data.len())
                .finish(),
            Self::RemoteReceived { data, title, body } => f
                .debug_struct("RemoteReceived")
                .field("data_len", &data.len())
                .field("title_len", &title.as_ref().map(String::len))
                .field("body_len", &body.as_ref().map(String::len))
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
    /// The action that was tapped, as in [`NotificationEvent::ActionTapped`];
    /// `None` when the notification itself was.
    pub action_id: Option<String>,
    /// As in [`NotificationEvent::Tapped`]; untrusted input.
    pub data: BTreeMap<String, String>,
}

impl fmt::Debug for LaunchNotification {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LaunchNotification")
            .field("id", &self.id)
            .field("payload_len", &self.payload.as_ref().map(String::len))
            .field("action_id_len", &self.action_id.as_ref().map(String::len))
            .field("data_len", &self.data.len())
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

/// The `data` of a remote notification: the top-level string members of the JSON
/// object `json`. Every other value is left out, and text that is not an object
/// gives an empty map. `apns` also leaves out `aps`, which is Apple's.
///
/// The input is untrusted: nothing here recurses.
pub(crate) fn remote_data(json: &str, apns: bool) -> BTreeMap<String, String> {
    let mut data = string_members(json).unwrap_or_default();
    if apns {
        data.remove("aps");
    }
    data
}

/// [`remote_data`] before the platform's rule; `None` if `json` is not an object.
fn string_members(json: &str) -> Option<BTreeMap<String, String>> {
    let chars = &mut json.chars().peekable();
    let mut members = BTreeMap::new();
    (next_token(chars)? == '{').then_some(())?;
    loop {
        match next_token(chars)? {
            '}' => break,
            '"' => {}
            _ => return None,
        }
        let key = string_rest(chars)?;
        (next_token(chars)? == ':').then_some(())?;
        skip_space(chars);
        // A repeated key: the last value counts, whatever its type.
        match *chars.peek()? {
            '"' => {
                chars.next();
                members.insert(key, string_rest(chars)?);
            }
            '{' | '[' => {
                skip_container(chars)?;
                members.remove(&key);
            }
            _ => {
                while chars.next_if(|c| !matches!(c, ',' | '}')).is_some() {}
                members.remove(&key);
            }
        }
        match next_token(chars)? {
            ',' => {}
            '}' => break,
            _ => return None,
        }
    }
    skip_space(chars);
    chars.peek().is_none().then_some(members)
}

fn skip_space(chars: &mut Peekable<Chars<'_>>) {
    while chars.next_if(char::is_ascii_whitespace).is_some() {}
}

fn next_token(chars: &mut Peekable<Chars<'_>>) -> Option<char> {
    skip_space(chars);
    chars.next()
}

/// Consume the object or array that starts here, by counting brackets.
fn skip_container(chars: &mut Peekable<Chars<'_>>) -> Option<()> {
    let mut depth = 0_usize;
    loop {
        match chars.next()? {
            '"' => drop(string_rest(chars)?),
            '{' | '[' => depth += 1,
            '}' | ']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(());
                }
            }
            _ => {}
        }
    }
}

/// A JSON string whose opening quote has been consumed.
fn string_rest(chars: &mut Peekable<Chars<'_>>) -> Option<String> {
    let mut text = String::new();
    // UTF-16 units from `\u` escapes, decoded together so that pairs join.
    let mut units = Vec::new();
    loop {
        let c = chars.next()?;
        let escaped = match c {
            '\\' => Some(chars.next()?),
            _ => None,
        };
        if escaped == Some('u') {
            let mut unit = 0;
            for _ in 0..4 {
                unit = unit * 16 + chars.next()?.to_digit(16)?;
            }
            // Four hex digits fit.
            units.push(u16::try_from(unit).ok()?);
            continue;
        }
        text.extend(
            char::decode_utf16(units.drain(..))
                .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER)),
        );
        text.push(match (c, escaped) {
            ('"', _) => return Some(text),
            (_, Some(c @ ('"' | '\\' | '/'))) => c,
            (_, Some('b')) => '\u{8}',
            (_, Some('f')) => '\u{c}',
            (_, Some('n')) => '\n',
            (_, Some('r')) => '\r',
            (_, Some('t')) => '\t',
            (_, Some(_)) => return None,
            (c, None) => c,
        });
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

    fn secret_data() -> BTreeMap<String, String> {
        [(SECRET.to_owned(), SECRET.to_owned())].into()
    }

    fn map(members: &[(&str, &str)]) -> BTreeMap<String, String> {
        members
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn the_new_builders_set_one_thing_each() {
        let plain = Notification::new("t", "b");
        assert_eq!(
            (&plain.category, &plain.tag, &plain.thread),
            (&None, &None, &None)
        );
        let note = plain.category("c").tag("g").thread("h");
        assert_eq!(note.category.as_deref(), Some("c"));
        assert_eq!(note.tag.as_deref(), Some("g"));
        assert_eq!(note.thread.as_deref(), Some("h"));

        let flags = |a: &NotificationAction| {
            [
                a.foreground,
                a.destructive,
                a.authentication_required,
                a.keeps_notification,
            ]
        };
        let action = || NotificationAction::new("id", "Title");
        assert_eq!(flags(&action()), [false; 4]);
        assert_eq!(flags(&action().foreground()), [true, false, false, false]);
        assert_eq!(flags(&action().destructive()), [false, true, false, false]);
        assert_eq!(
            flags(&action().authentication_required()),
            [false, false, true, false]
        );
        assert_eq!(
            flags(&action().keeps_notification()),
            [false, false, false, true]
        );

        let category = NotificationCategory::new("c")
            .action(action())
            .action(NotificationAction::new("other", "Other"));
        let ids: Vec<_> = category.actions.iter().map(|a| a.id.as_str()).collect();
        assert_eq!((category.id.as_str(), ids), ("c", vec!["id", "other"]));
    }

    #[test]
    fn categories_need_distinct_ids_and_titles() {
        let action = || NotificationAction::new("a", "A");
        let category = || NotificationCategory::new("c").action(action());
        let other = NotificationCategory::new("d").action(action());
        assert!(check_categories(&[]).is_ok());
        assert!(check_categories(&[category(), other]).is_ok());
        for categories in [
            vec![NotificationCategory::new(" ")],
            vec![category(), category()],
            vec![category().action(action())],
            vec![NotificationCategory::new("c").action(NotificationAction::new("", "A"))],
            vec![NotificationCategory::new("c").action(NotificationAction::new("a", ""))],
        ] {
            assert!(
                matches!(
                    check_categories(&categories),
                    Err(NotificationError::Invalid(_))
                ),
                "{categories:?}"
            );
        }
    }

    #[test]
    fn every_reserved_data_key_starts_with_the_prefix() {
        for (key, name) in [
            (DATA_KEY_TITLE, "title"),
            (DATA_KEY_BODY, "body"),
            (DATA_KEY_CATEGORY, "category"),
            (DATA_KEY_TAG, "tag"),
            (DATA_KEY_CHANNEL, "channel"),
        ] {
            assert_eq!(key, format!("{DATA_KEY_PREFIX}{name}"));
        }
    }

    #[test]
    fn remote_data_keeps_the_top_level_strings_only() {
        let json = r#" { "a" : "1", "n": 2, "t": true, "z": null,
            "o": {"a": "nested", "s": "}]"}, "l": ["x", {"y": "}"}], "b": "" } "#;
        assert_eq!(remote_data(json, false), map(&[("a", "1"), ("b", "")]));
        assert_eq!(remote_data("{}", false), map(&[]));
        assert_eq!(remote_data(r#"{"a":"1","a":2}"#, false), map(&[]));
        assert_eq!(remote_data(r#"{"a":2,"a":"1"}"#, false), map(&[("a", "1")]));
    }

    #[test]
    fn remote_data_leaves_aps_out_for_apns_only() {
        let json = r#"{"aps":"x","k":"v"}"#;
        assert_eq!(remote_data(json, true), map(&[("k", "v")]));
        assert_eq!(remote_data(json, false), map(&[("aps", "x"), ("k", "v")]));
    }

    #[test]
    fn remote_data_decodes_escapes() {
        let json = r#"{"k\"":"a\\b\/c\n\t\r\b\f\u00e9\ud83d\ude00\ud800.é"}"#;
        assert_eq!(
            remote_data(json, false),
            map(&[("k\"", "a\\b/c\n\t\r\u{8}\u{c}é\u{1f600}\u{fffd}.é")])
        );
        // What `json_object` writes reads back.
        let text = "q\" \\ \u{1} é";
        let written = json_object(&[("k".to_owned(), json_string(text))].into());
        assert_eq!(remote_data(&written, false), map(&[("k", text)]));
    }

    #[test]
    fn remote_data_of_anything_but_an_object_is_empty() {
        let deep = format!(r#"{{"a":"1","d":{}"#, "[".repeat(100_000));
        for json in [
            "",
            "text",
            r#""a""#,
            r#"["a"]"#,
            "{",
            r#"{"a":"1""#,
            r#"{"a":"1"} x"#,
            r#"{"a":"\x"}"#,
            r#"{"a":"\u12"}"#,
            r#"{a:"1"}"#,
            &deep,
        ] {
            assert_eq!(remote_data(json, false), map(&[]), "{}", json.len());
        }
    }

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
                    data: secret_data(),
                }
            ),
            format!(
                "{:?}",
                NotificationEvent::ActionTapped {
                    id,
                    action_id: SECRET.to_owned(),
                    payload: Some(SECRET.to_owned()),
                    data: secret_data(),
                }
            ),
            format!(
                "{:?}",
                NotificationEvent::RemoteReceived {
                    data: secret_data(),
                    title: Some(SECRET.to_owned()),
                    body: Some(SECRET.to_owned()),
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
                    action_id: Some(SECRET.to_owned()),
                    data: secret_data(),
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
