//! The Android backend, over the Kotlin `FrustNotificationsHost`.
//!
//! Every call is one static call into the host, answered with a status code. The host
//! class is loaded through the application's classloader, because a plain `FindClass`
//! uses the system loader off the main thread, and is then kept.
//!
//! Taps and actions come the other way, through the `nativeOn*` exports. Each works from
//! its own arguments: what starts a process arrives before a surface or a frust runtime
//! exists, and there may be no Activity at all. Calls into the host need
//! `frust_plugin`'s handles, which a surface or `FrustNativeLibrary.ensureLoaded`
//! installs, and fail with [`NotificationError::Platform`] before that.
//!
//! A foreground action is reported to the listener by the Activity it opened. A
//! background action, from `FrustNotificationsActionReceiver`, runs the app's
//! [`background_handler!`](crate::background_handler) on the calling thread's time.
//!
//! With the feature `fcm`, the module `fcm` does the same over a second host,
//! `FrustNotificationsFcm`, which is in a Gradle module of its own.
//!
//! Alarms, the firing of a scheduled notification and the drawing of action buttons are
//! Kotlin only.

use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jni::errors::LogErrorAndDefault;
use jni::objects::{JClass, JObject, JString, JValue};
use jni::refs::Global;
use jni::sys::{jboolean, jint, jlong};
use jni::{Env, EnvUnowned, jni_sig, jni_str};

use crate::background::{BackgroundEvent, BackgroundOutcome, dispatch_background};
use crate::{
    Channel, Importance, Notification, NotificationCategory, NotificationError, NotificationId,
    Schedule,
};

const HOST_CLASS_BINARY: &str = "dev.frust.notifications.FrustNotificationsHost";

// Twins of the constants in `FrustNotificationsHost.kt`.
const OK: jint = 0;
const PERMISSION_DENIED: jint = 1;
const UNKNOWN_CHANNEL: jint = 2;
const INVALID_CHANNEL: jint = 3;

/// A Kotlin host object and, once loaded, its class.
struct Host {
    binary_name: &'static str,
    /// The command that adds its Gradle module.
    added_by: &'static str,
    class: OnceLock<Global<JClass<'static>>>,
}

static HOST: Host = Host {
    binary_name: HOST_CLASS_BINARY,
    added_by: "frust plugin add notifications",
    class: OnceLock::new(),
};

/// Nothing to start: the module's init provider observes taps from process start.
pub(crate) fn start() {}

pub(crate) fn is_supported() -> bool {
    true
}

pub(crate) fn show(
    id: NotificationId,
    notification: &Notification,
) -> Result<(), NotificationError> {
    let status = call_host(|env, context, class| {
        let text = Text::new(env, notification)?;
        env.call_static_method(
            class,
            jni_str!("show"),
            jni_sig!(
                "(Landroid/content/Context;ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I"
            ),
            &[
                JValue::Object(context),
                JValue::Int(id.value()),
                JValue::Object(&text.title),
                JValue::Object(&text.body),
                JValue::Object(&text.payload),
                JValue::Object(&text.channel),
                JValue::Object(&text.small_icon),
                JValue::Object(&text.category),
                JValue::Object(&text.tag),
                JValue::Object(&text.thread),
            ],
        )?
        .i()
    })?;
    outcome(status, notification.channel.as_deref())
}

pub(crate) fn schedule(
    id: NotificationId,
    notification: &Notification,
    schedule: Schedule,
) -> Result<(), NotificationError> {
    let (wall_clock, millis) = trigger(schedule);
    let status = call_host(|env, context, class| {
        let text = Text::new(env, notification)?;
        env.call_static_method(
            class,
            jni_str!("schedule"),
            jni_sig!(
                "(Landroid/content/Context;ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZJ)I"
            ),
            &[
                JValue::Object(context),
                JValue::Int(id.value()),
                JValue::Object(&text.title),
                JValue::Object(&text.body),
                JValue::Object(&text.payload),
                JValue::Object(&text.channel),
                JValue::Object(&text.small_icon),
                JValue::Object(&text.category),
                JValue::Object(&text.tag),
                JValue::Object(&text.thread),
                JValue::Bool(wall_clock),
                JValue::Long(millis),
            ],
        )?
        .i()
    })?;
    outcome(status, notification.channel.as_deref())
}

pub(crate) fn cancel(id: NotificationId) -> Result<(), NotificationError> {
    let status = call_host(|env, context, class| {
        env.call_static_method(
            class,
            jni_str!("cancel"),
            jni_sig!("(Landroid/content/Context;I)I"),
            &[JValue::Object(context), JValue::Int(id.value())],
        )?
        .i()
    })?;
    outcome(status, None)
}

pub(crate) fn cancel_all() -> Result<(), NotificationError> {
    let status = call_host(|env, context, class| {
        env.call_static_method(
            class,
            jni_str!("cancelAll"),
            jni_sig!("(Landroid/content/Context;)I"),
            &[JValue::Object(context)],
        )?
        .i()
    })?;
    outcome(status, None)
}

/// Android has no badge API: launchers draw one from the shown notifications.
pub(crate) fn set_badge_count(_: Option<u32>) -> Result<(), NotificationError> {
    Ok(())
}

#[cfg(feature = "fcm")]
pub(crate) use fcm::{configure_fcm, register_for_push, unregister_for_push};

/// Without the feature `fcm` there is no push service on Android.
#[cfg(not(feature = "fcm"))]
pub(crate) fn register_for_push() -> Result<(), NotificationError> {
    Err(NotificationError::Unsupported)
}

/// See [`register_for_push`].
#[cfg(not(feature = "fcm"))]
pub(crate) fn unregister_for_push() -> Result<(), NotificationError> {
    Err(NotificationError::Unsupported)
}

impl crate::Backend {
    /// Store the categories in the host, where a process with no UI reads them.
    pub(crate) fn set_categories(
        categories: &[NotificationCategory],
    ) -> Result<(), NotificationError> {
        let json = categories_json(categories);
        let status = call_host(|env, context, class| {
            let json = env.new_string(&json)?;
            env.call_static_method(
                class,
                jni_str!("setCategories"),
                jni_sig!("(Landroid/content/Context;Ljava/lang/String;)I"),
                &[JValue::Object(context), JValue::Object(&json)],
            )?
            .i()
        })?;
        outcome(status, None)
    }
}

/// The host's form of the categories. Android has no destructive button style, so that
/// flag is not sent.
fn categories_json(categories: &[NotificationCategory]) -> String {
    let list = |items: Vec<String>| format!("[{}]", items.join(","));
    list(
        categories
            .iter()
            .map(|category| {
                let actions = category.actions.iter().map(|action| {
                    format!(
                        r#"{{"id":{},"title":{},"foreground":{},"authentication":{},"keeps":{}}}"#,
                        json_string(&action.id),
                        json_string(&action.title),
                        action.foreground,
                        action.authentication_required,
                        action.keeps_notification,
                    )
                });
                format!(
                    r#"{{"id":{},"actions":{}}}"#,
                    json_string(&category.id),
                    list(actions.collect()),
                )
            })
            .collect(),
    )
}

fn json_string(text: &str) -> String {
    let mut json = String::from('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => json.extend(['\\', c]),
            c if c < ' ' => json.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => json.push(c),
        }
    }
    json.push('"');
    json
}

pub(crate) fn create_channel(channel: &Channel) -> Result<(), NotificationError> {
    // `NotificationManager.IMPORTANCE_*`.
    let importance = match channel.importance {
        Importance::Min => 1,
        Importance::Low => 2,
        Importance::Default => 3,
        Importance::High => 4,
    };
    let status = call_host(|env, context, class| {
        let id = env.new_string(&channel.id)?;
        let name = env.new_string(&channel.name)?;
        env.call_static_method(
            class,
            jni_str!("createChannel"),
            jni_sig!("(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;I)I"),
            &[
                JValue::Object(context),
                JValue::Object(&id),
                JValue::Object(&name),
                JValue::Int(importance),
            ],
        )?
        .i()
    })?;
    outcome(status, None)
}

/// The notification's fields as Java strings; an absent one is null.
struct Text<'local> {
    title: JString<'local>,
    body: JString<'local>,
    payload: JObject<'local>,
    channel: JObject<'local>,
    small_icon: JObject<'local>,
    category: JObject<'local>,
    tag: JObject<'local>,
    thread: JObject<'local>,
}

impl<'local> Text<'local> {
    fn new(env: &mut Env<'local>, notification: &Notification) -> Result<Self, jni::errors::Error> {
        Ok(Self {
            title: env.new_string(&notification.title)?,
            body: env.new_string(&notification.body)?,
            payload: optional(env, notification.payload.as_deref())?,
            channel: optional(env, notification.channel.as_deref())?,
            small_icon: optional(env, notification.small_icon.as_deref())?,
            category: optional(env, notification.category.as_deref())?,
            tag: optional(env, notification.tag.as_deref())?,
            thread: optional(env, notification.thread.as_deref())?,
        })
    }
}

fn optional<'local>(
    env: &mut Env<'local>,
    text: Option<&str>,
) -> Result<JObject<'local>, jni::errors::Error> {
    text.map_or(Ok(JObject::null()), |text| {
        env.new_string(text).map(Into::into)
    })
}

/// The host's `(wallClock, millis)`: epoch milliseconds, or a delay. A wall-clock time
/// stays one, so that the alarm follows a corrected clock.
fn trigger(schedule: Schedule) -> (bool, jlong) {
    let millis = |span: Duration| jlong::try_from(span.as_millis()).unwrap_or(jlong::MAX);
    match schedule {
        Schedule::After(delay) => (false, millis(delay)),
        Schedule::At(time) => (true, millis(since_epoch(time))),
    }
}

fn since_epoch(time: SystemTime) -> Duration {
    time.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO)
}

fn outcome(status: jint, channel: Option<&str>) -> Result<(), NotificationError> {
    match status {
        OK => Ok(()),
        PERMISSION_DENIED => Err(NotificationError::PermissionDenied),
        UNKNOWN_CHANNEL => Err(NotificationError::UnknownChannel(
            channel.unwrap_or_default().to_owned(),
        )),
        INVALID_CHANNEL => Err(NotificationError::Invalid(
            "a channel needs an id and a name".to_owned(),
        )),
        _ => Err(NotificationError::Platform(
            "the Android host failed; logcat has the reason under the tag `frust`".to_owned(),
        )),
    }
}

/// Run `f` with the class of [`HOST`]. No Java exception is left pending.
fn call_host(
    f: impl FnOnce(&mut Env<'_>, &JObject, &Global<JClass<'static>>) -> Result<jint, jni::errors::Error>,
) -> Result<jint, NotificationError> {
    HOST.call(f)
}

impl Host {
    fn call(
        &'static self,
        f: impl FnOnce(
            &mut Env<'_>,
            &JObject,
            &Global<JClass<'static>>,
        ) -> Result<jint, jni::errors::Error>,
    ) -> Result<jint, NotificationError> {
        frust_plugin::android::with_jni_env(|env, context| {
            let class = self.class(env, context)?;
            let result = f(env, context, class);
            clear_exception(env);
            result.map_err(|error| NotificationError::Platform(error.to_string()))
        })
        .map_err(|error| NotificationError::Platform(error.to_string()))?
    }

    fn class(
        &'static self,
        env: &mut Env<'_>,
        context: &JObject,
    ) -> Result<&'static Global<JClass<'static>>, NotificationError> {
        if let Some(class) = self.class.get() {
            return Ok(class);
        }
        let loaded = load_class(env, context, self.binary_name);
        if clear_exception(env) {
            return Err(NotificationError::Platform(format!(
                "the plugin's Gradle module is not in this app; add it with `{}`",
                self.added_by
            )));
        }
        let class = loaded.map_err(|error| NotificationError::Platform(error.to_string()))?;
        Ok(self.class.get_or_init(|| class))
    }
}

/// `context.getClassLoader().loadClass(..)`, promoted to a global reference.
fn load_class(
    env: &mut Env<'_>,
    context: &JObject,
    binary_name: &str,
) -> Result<Global<JClass<'static>>, jni::errors::Error> {
    let loader = env
        .call_method(
            context,
            jni_str!("getClassLoader"),
            jni_sig!("()Ljava/lang/ClassLoader;"),
            &[],
        )?
        .l()?;
    let name = env.new_string(binary_name)?;
    let class = env
        .call_method(
            &loader,
            jni_str!("loadClass"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
            &[JValue::Object(&name)],
        )?
        .l()?;
    let class = env.cast_local::<JClass>(class)?;
    env.new_global_ref(class)
}

/// Whether an exception was pending.
fn clear_exception(env: &mut Env<'_>) -> bool {
    let pending = env.exception_check();
    if pending {
        env.exception_clear();
    }
    pending
}

/// `FrustNotificationsHost.nativeOnTap`, on the main thread, once per tap.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_frust_notifications_FrustNotificationsHost_nativeOnTap<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    id: jint,
    payload: JString<'local>,
) {
    env.with_env(|env| {
        let payload = if payload.is_null() {
            None
        } else {
            Some(payload.try_to_string(env)?)
        };
        crate::event::tap(NotificationId::new(id), payload);
        Ok::<(), jni::errors::Error>(())
    })
    .resolve::<LogErrorAndDefault>();
}

/// `FrustNotificationsHost.nativeOnActionTap`, on the main thread, once per tap on a
/// foreground action.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_frust_notifications_FrustNotificationsHost_nativeOnActionTap<
    'local,
>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    id: jint,
    action_id: JString<'local>,
    payload: JString<'local>,
) {
    env.with_env(|env| {
        let action_id = action_id.try_to_string(env)?;
        let payload = nullable(env, &payload)?;
        crate::event::action_tap(NotificationId::new(id), action_id, payload);
        Ok::<(), jni::errors::Error>(())
    })
    .resolve::<LogErrorAndDefault>();
}

/// `FrustNotificationsHost.nativeOnBackgroundAction`, on a thread of the action receiver,
/// which it blocks for up to `budget_millis`. True if the handler returned in that time,
/// which is when the host cancels the notification.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_frust_notifications_FrustNotificationsHost_nativeOnBackgroundAction<
    'local,
>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    id: jint,
    action_id: JString<'local>,
    payload: JString<'local>,
    budget_millis: jlong,
) -> jboolean {
    env.with_env(|env| {
        let id = NotificationId::new(id);
        let action_id = action_id.try_to_string(env)?;
        let payload = nullable(env, &payload)?;
        let data = match &payload {
            Some(json) if id == NotificationId::REMOTE => crate::types::remote_data(json, false),
            _ => Default::default(),
        };
        let event = BackgroundEvent::ActionTapped {
            id,
            action_id,
            payload,
            data,
        };
        Ok::<jboolean, jni::errors::Error>(run_background(event, budget_millis))
    })
    .resolve::<LogErrorAndDefault>()
}

/// A Java string that may be null.
fn nullable(env: &mut Env<'_>, text: &JString) -> Result<Option<String>, jni::errors::Error> {
    if text.is_null() {
        Ok(None)
    } else {
        text.try_to_string(env).map(Some)
    }
}

/// Run the app's handler, waiting at most the time the component has left. True if it
/// returned in that time; every other outcome is logged once.
fn run_background(event: BackgroundEvent, budget_millis: jlong) -> bool {
    let budget = Duration::from_millis(u64::try_from(budget_millis).unwrap_or(0));
    let outcome = dispatch_background(event, budget);
    match outcome {
        BackgroundOutcome::NoHandler => {
            log::warn!("frust-notifications: the app registered no background handler");
        }
        BackgroundOutcome::TimedOut => {
            log::warn!("frust-notifications: the background handler did not return in time");
        }
        // A panic is logged where it is caught.
        BackgroundOutcome::Completed | BackgroundOutcome::Panicked => {}
    }
    outcome == BackgroundOutcome::Completed
}

/// Firebase Cloud Messaging, over the Kotlin `FrustNotificationsFcm`.
///
/// The exports work from their own arguments, like `nativeOnTap`: Firebase may call
/// before a surface exists.
#[cfg(feature = "fcm")]
mod fcm {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use super::*;
    use crate::FcmOptions;

    const FCM_HOST_CLASS_BINARY: &str = "dev.frust.notifications.fcm.FrustNotificationsFcm";

    static FCM_HOST: Host = Host {
        binary_name: FCM_HOST_CLASS_BINARY,
        added_by: "frust plugin add notifications --feature fcm",
        class: OnceLock::new(),
    };

    static OPTIONS: Mutex<Option<FcmOptions>> = Mutex::new(None);

    /// Held by a push call from marking the token gate until the Kotlin host has
    /// the request, so that both agree on the latest call. The natives that the
    /// host calls, also from inside that request, never take it.
    fn push_calls() -> MutexGuard<'static, ()> {
        static PUSH_CALLS: Mutex<()> = Mutex::new(());
        PUSH_CALLS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn configure_fcm(options: FcmOptions) {
        *OPTIONS.lock().unwrap_or_else(PoisonError::into_inner) = Some(options);
    }

    pub(crate) fn register_for_push() -> Result<(), NotificationError> {
        initialise()?;
        let _calls = push_calls();
        // Before the host, which may report a token while it takes the request.
        crate::event::mark_registered();
        let status = FCM_HOST.call(|env, context, class| {
            env.call_static_method(
                class,
                jni_str!("requestToken"),
                jni_sig!("(Landroid/content/Context;)I"),
                &[JValue::Object(context)],
            )?
            .i()
        })?;
        outcome(status, None)
    }

    pub(crate) fn unregister_for_push() -> Result<(), NotificationError> {
        initialise()?;
        let _calls = push_calls();
        // Before the host: the app gave the token up even if the call fails.
        crate::event::mark_unregistered();
        let status = FCM_HOST.call(|env, context, class| {
            env.call_static_method(
                class,
                jni_str!("deleteToken"),
                jni_sig!("(Landroid/content/Context;)I"),
                &[JValue::Object(context)],
            )?
            .i()
        })?;
        outcome(status, None)
    }

    /// Create the Firebase app from the configured options, unless it exists.
    fn initialise() -> Result<(), NotificationError> {
        let options = OPTIONS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or(NotificationError::FcmNotConfigured)?;
        let status = FCM_HOST.call(|env, context, class| {
            let application_id = env.new_string(&options.application_id)?;
            let project_id = env.new_string(&options.project_id)?;
            let api_key = env.new_string(&options.api_key)?;
            let sender_id = optional(env, options.sender_id.as_deref())?;
            env.call_static_method(
                class,
                jni_str!("configure"),
                jni_sig!(
                    "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I"
                ),
                &[
                    JValue::Object(context),
                    JValue::Object(&application_id),
                    JValue::Object(&project_id),
                    JValue::Object(&api_key),
                    JValue::Object(&sender_id),
                ],
            )?
            .i()
        })?;
        outcome(status, None)
    }

    /// Pass the text a Kotlin host sent to `report`.
    fn receive<'local>(
        mut env: EnvUnowned<'local>,
        text: JString<'local>,
        report: impl FnOnce(String),
    ) {
        env.with_env(|env| {
            report(text.try_to_string(env)?);
            Ok::<(), jni::errors::Error>(())
        })
        .resolve::<LogErrorAndDefault>();
    }

    /// `FrustNotificationsFcm.nativeOnToken`, on a Firebase thread.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_frust_notifications_fcm_FrustNotificationsFcm_nativeOnToken<
        'local,
    >(
        env: EnvUnowned<'local>,
        _class: JClass<'local>,
        token: JString<'local>,
    ) {
        receive(env, token, crate::event::fcm_token);
    }

    /// `FrustNotificationsFcm.nativeOnFailure`, on a Firebase thread.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_frust_notifications_fcm_FrustNotificationsFcm_nativeOnFailure<
        'local,
    >(
        env: EnvUnowned<'local>,
        _class: JClass<'local>,
        message: JString<'local>,
    ) {
        receive(env, message, crate::event::fcm_failed);
    }

    /// `FrustNotificationsFcm.nativeOnTap`, on the main thread, once per tap.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_frust_notifications_fcm_FrustNotificationsFcm_nativeOnTap<
        'local,
    >(
        env: EnvUnowned<'local>,
        _class: JClass<'local>,
        payload: JString<'local>,
    ) {
        receive(env, payload, |payload| {
            crate::event::tap(NotificationId::REMOTE, Some(payload));
        });
    }

    /// `FrustNotificationsMessagingService.nativeOnRemoteReceived`, on a Firebase thread,
    /// for a message that arrived with the app in the foreground.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_frust_notifications_fcm_FrustNotificationsMessagingService_nativeOnRemoteReceived<
        'local,
    >(
        mut env: EnvUnowned<'local>,
        _service: JObject<'local>,
        data: JString<'local>,
        title: JString<'local>,
        body: JString<'local>,
    ) {
        env.with_env(|env| {
            let data = crate::types::remote_data(&data.try_to_string(env)?, false);
            let title = nullable(env, &title)?;
            let body = nullable(env, &body)?;
            crate::event::remote_received(data, title, body);
            Ok::<(), jni::errors::Error>(())
        })
        .resolve::<LogErrorAndDefault>();
    }

    /// `FrustNotificationsMessagingService.nativeOnBackgroundRemote`, on a Firebase
    /// thread, which it blocks for up to `budget_millis`. For a data-only message.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_frust_notifications_fcm_FrustNotificationsMessagingService_nativeOnBackgroundRemote<
        'local,
    >(
        mut env: EnvUnowned<'local>,
        _service: JObject<'local>,
        data: JString<'local>,
        budget_millis: jlong,
    ) {
        env.with_env(|env| {
            let data = crate::types::remote_data(&data.try_to_string(env)?, false);
            let event = BackgroundEvent::RemoteReceived {
                data,
                title: None,
                body: None,
            };
            run_background(event, budget_millis);
            Ok::<(), jni::errors::Error>(())
        })
        .resolve::<LogErrorAndDefault>();
    }
}
