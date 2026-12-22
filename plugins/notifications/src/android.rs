//! The Android backend, over the Kotlin `FrustNotificationsHost`.
//!
//! Every call is one static call into the host, answered with a status code. The host
//! class is loaded through the application's classloader, because a plain `FindClass`
//! uses the system loader off the main thread, and is then kept.
//!
//! Taps come the other way, through the `nativeOnTap` export. It works from its own
//! arguments: the tap that starts the process arrives before a surface exists, and only
//! a surface installs `frust_plugin`'s handles. Calls into the host need those handles
//! and fail with [`NotificationError::Platform`] before that.
//!
//! Alarms and the firing of a scheduled notification are Kotlin only.

use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jni::errors::LogErrorAndDefault;
use jni::objects::{JClass, JObject, JString, JValue};
use jni::refs::Global;
use jni::sys::{jint, jlong};
use jni::{Env, EnvUnowned, jni_sig, jni_str};

use crate::{Channel, Importance, Notification, NotificationError, NotificationId, Schedule};

const HOST_CLASS_BINARY: &str = "dev.frust.notifications.FrustNotificationsHost";

// Twins of the constants in `FrustNotificationsHost.kt`.
const OK: jint = 0;
const PERMISSION_DENIED: jint = 1;
const UNKNOWN_CHANNEL: jint = 2;
const INVALID_CHANNEL: jint = 3;

static HOST_CLASS: OnceLock<Global<JClass<'static>>> = OnceLock::new();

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
                "(Landroid/content/Context;ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I"
            ),
            &[
                JValue::Object(context),
                JValue::Int(id.value()),
                JValue::Object(&text.title),
                JValue::Object(&text.body),
                JValue::Object(&text.payload),
                JValue::Object(&text.channel),
                JValue::Object(&text.small_icon),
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
                "(Landroid/content/Context;ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZJ)I"
            ),
            &[
                JValue::Object(context),
                JValue::Int(id.value()),
                JValue::Object(&text.title),
                JValue::Object(&text.body),
                JValue::Object(&text.payload),
                JValue::Object(&text.channel),
                JValue::Object(&text.small_icon),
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

/// No push service is wired on Android yet; a later change may replace this.
pub(crate) fn register_for_push() -> Result<(), NotificationError> {
    Err(NotificationError::Unsupported)
}

/// See [`register_for_push`].
pub(crate) fn unregister_for_push() -> Result<(), NotificationError> {
    Err(NotificationError::Unsupported)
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
}

impl<'local> Text<'local> {
    fn new(env: &mut Env<'local>, notification: &Notification) -> Result<Self, jni::errors::Error> {
        Ok(Self {
            title: env.new_string(&notification.title)?,
            body: env.new_string(&notification.body)?,
            payload: optional(env, notification.payload.as_deref())?,
            channel: optional(env, notification.channel.as_deref())?,
            small_icon: optional(env, notification.small_icon.as_deref())?,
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

/// Run `f` with the host class. No Java exception is left pending.
fn call_host(
    f: impl FnOnce(&mut Env<'_>, &JObject, &Global<JClass<'static>>) -> Result<jint, jni::errors::Error>,
) -> Result<jint, NotificationError> {
    frust_plugin::android::with_jni_env(|env, context| {
        let class = host_class(env, context)?;
        let result = f(env, context, class);
        clear_exception(env);
        result.map_err(|error| NotificationError::Platform(error.to_string()))
    })
    .map_err(|error| NotificationError::Platform(error.to_string()))?
}

fn host_class(
    env: &mut Env<'_>,
    context: &JObject,
) -> Result<&'static Global<JClass<'static>>, NotificationError> {
    if let Some(class) = HOST_CLASS.get() {
        return Ok(class);
    }
    let loaded = load_host_class(env, context);
    if clear_exception(env) {
        return Err(NotificationError::Platform(
            "the plugin's Gradle module is not in this app; add it with `frust plugin add`"
                .to_owned(),
        ));
    }
    let class = loaded.map_err(|error| NotificationError::Platform(error.to_string()))?;
    Ok(HOST_CLASS.get_or_init(|| class))
}

/// `context.getClassLoader().loadClass(..)`, promoted to a global reference.
fn load_host_class(
    env: &mut Env<'_>,
    context: &JObject,
) -> Result<Global<JClass<'static>>, jni::errors::Error> {
    let loader = env
        .call_method(
            context,
            jni_str!("getClassLoader"),
            jni_sig!("()Ljava/lang/ClassLoader;"),
            &[],
        )?
        .l()?;
    let name = env.new_string(HOST_CLASS_BINARY)?;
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
