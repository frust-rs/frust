//! The Android `frust::LongTask` backend, over the optional Gradle module's
//! `FrustLongTaskHost`: a typed foreground service with a progress notification.
//!
//! An app without that module has no such class, and then no backend is installed. The
//! state lock is never held across a JNI call: the host's callbacks arrive on the main
//! thread, and the app may report progress and finish from any thread.
//!
//! This module holds no `unsafe` block; both exports run under
//! [`jni::EnvUnowned::with_env`], which catches an unwind.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use frust_reactive::{
    LongTaskBackend, LongTaskGrant, LongTaskRequest, LongTaskState, LongTaskStop,
    install_long_task_backend,
};
use jni::errors::LogErrorAndDefault;
use jni::objects::{JClass, JObject, JString, JValue};
use jni::refs::Global;
use jni::sys::{jint, jlong};
use jni::{Env, EnvUnowned, jni_sig, jni_str};

use crate::android::load_host_class;

const HOST_CLASS_BINARY: &str = "dev.frust.backgroundtask.FrustLongTaskHost";

/// `FrustLongTaskHost.available`'s answer when the app may run the service.
const GRANT_LONG: jint = 1;

/// The `reason` values of `nativeOnLongTaskStop`.
const STOP_USER_CANCELLED: jint = 1;
const STOP_EXPIRED: jint = 2;

/// Pinned once by [`install`]; every other call only reads it.
static HOST_CLASS: OnceLock<Global<JClass<'static>>> = OnceLock::new();

/// The installed backend, reachable from the free-function JNI exports.
static TASKS: OnceLock<Arc<AndroidLongTasks>> = OnceLock::new();

static ABSENCE_LOGGED: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
pub(crate) struct AndroidLongTasks {
    last_id: AtomicU64,
    /// The task the host runs. The core allows one live task per process.
    live: Mutex<Option<(u64, Arc<LongTaskState>)>>,
}

impl AndroidLongTasks {
    fn live(&self) -> MutexGuard<'_, Option<(u64, Arc<LongTaskState>)>> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn get(&self, id: u64) -> Option<Arc<LongTaskState>> {
        let live = self.live();
        live.as_ref()
            .filter(|(live_id, _)| *live_id == id)
            .map(|(_, state)| state.clone())
    }

    fn take(&self, id: u64) -> Option<Arc<LongTaskState>> {
        self.live()
            .take_if(|(live_id, _)| *live_id == id)
            .map(|(_, state)| state)
    }
}

impl LongTaskBackend for AndroidLongTasks {
    fn available(&self) -> LongTaskGrant {
        let answer = call_host("available", |env, context, class| {
            env.call_static_method(
                class,
                jni_str!("available"),
                jni_sig!("(Landroid/content/Context;)I"),
                &[JValue::Object(context)],
            )?
            .i()
        });
        match answer {
            Some(GRANT_LONG) => LongTaskGrant::Long,
            _ => LongTaskGrant::None,
        }
    }

    fn begin(&self, request: &LongTaskRequest, state: &Arc<LongTaskState>) -> u64 {
        let id = self.last_id.fetch_add(1, Ordering::Relaxed) + 1;
        // Before the call, so the host's callbacks always find the state.
        *self.live() = Some((id, state.clone()));
        state.set_grant(LongTaskGrant::Long);
        let accepted = call_host("begin", |env, context, class| {
            let title = env.new_string(request.title())?;
            let subtitle = optional_string(env, request.subtitle_text())?;
            env.call_static_method(
                class,
                jni_str!("begin"),
                jni_sig!("(Landroid/content/Context;JLjava/lang/String;Ljava/lang/String;)Z"),
                &[
                    JValue::Object(context),
                    JValue::Long(id as jlong),
                    JValue::Object(&title),
                    JValue::Object(&subtitle),
                ],
            )?
            .z()
        });
        if accepted == Some(true) {
            return id;
        }
        self.take(id);
        state.set_grant(LongTaskGrant::None);
        log::warn!(
            "frust-background-task: long task {:?} was refused and runs unprotected",
            request.name()
        );
        0
    }

    fn set_progress(&self, id: u64, done: u64, total: u64) {
        if self.get(id).is_none() {
            return;
        }
        call_host("setProgress", |env, _context, class| {
            env.call_static_method(
                class,
                jni_str!("setProgress"),
                jni_sig!("(JJJ)V"),
                &[
                    JValue::Long(id as jlong),
                    JValue::Long(saturating_jlong(done)),
                    JValue::Long(saturating_jlong(total)),
                ],
            )
            .map(drop)
        });
    }

    fn set_text(&self, id: u64, title: &str, subtitle: Option<&str>) {
        if self.get(id).is_none() {
            return;
        }
        call_host("setText", |env, _context, class| {
            let title = env.new_string(title)?;
            let subtitle = optional_string(env, subtitle)?;
            env.call_static_method(
                class,
                jni_str!("setText"),
                jni_sig!("(JLjava/lang/String;Ljava/lang/String;)V"),
                &[
                    JValue::Long(id as jlong),
                    JValue::Object(&title),
                    JValue::Object(&subtitle),
                ],
            )
            .map(drop)
        });
    }

    fn finish(&self, id: u64, success: bool, _state: &Arc<LongTaskState>) {
        // A refused, late-refused or expired task has nothing left to stop.
        if self.take(id).is_none() {
            return;
        }
        call_host("finish", |env, context, class| {
            env.call_static_method(
                class,
                jni_str!("finish"),
                jni_sig!("(Landroid/content/Context;JZ)V"),
                &[
                    JValue::Object(context),
                    JValue::Long(id as jlong),
                    JValue::Bool(success),
                ],
            )
            .map(drop)
        });
    }
}

/// Install the backend if the app includes the long-task module; without it, log once.
pub(crate) fn install() {
    if let Err(reason) = pin_host_class() {
        if !ABSENCE_LOGGED.swap(true, Ordering::Relaxed) {
            log::debug!("frust-background-task: no long-task backend: {reason}");
        }
        return;
    }
    install_long_task_backend(TASKS.get_or_init(Arc::default).clone());
}

fn pin_host_class() -> Result<(), String> {
    if HOST_CLASS.get().is_some() {
        return Ok(());
    }
    let class = frust_plugin::android::with_jni_env(|env, context| {
        let loaded = load_host_class(env, context, HOST_CLASS_BINARY);
        if env.exception_check() {
            env.exception_clear();
            return Err("the optional long-task module is not in this app".to_string());
        }
        loaded.map_err(|e| format!("loading {HOST_CLASS_BINARY}: {e}"))
    })
    .map_err(|e| format!("Android platform handle error: {e}"))??;
    HOST_CLASS.get_or_init(|| class);
    Ok(())
}

/// Run `call` against the pinned host class, from any thread. Every failure is `None`: no
/// class, no attach, a JNI error, or an exception the host let through, which is cleared.
fn call_host<R>(
    what: &str,
    call: impl FnOnce(&mut Env<'_>, &JObject, &Global<JClass<'static>>) -> jni::errors::Result<R>,
) -> Option<R> {
    let class = HOST_CLASS.get()?;
    let result = frust_plugin::android::with_jni_env(|env, context| {
        let result = call(env, context, class);
        if env.exception_check() {
            env.exception_clear();
            return None;
        }
        result.ok()
    });
    let value = result.ok().flatten();
    if value.is_none() {
        log::debug!("frust-background-task: long-task call {what} failed");
    }
    value
}

/// A Java string, or a null reference for `None`.
fn optional_string<'local>(
    env: &mut Env<'local>,
    text: Option<&str>,
) -> jni::errors::Result<JString<'local>> {
    match text {
        Some(text) => env.new_string(text),
        None => Ok(JString::null()),
    }
}

fn saturating_jlong(value: u64) -> jlong {
    jlong::try_from(value).unwrap_or(jlong::MAX)
}

/// The user pressed Cancel, or the system's time for the service ran out. Main thread.
///
/// A cancelled task keeps its service until the app finishes it. On expiry the host has
/// already forgotten the task and stops the service, so the end is claimed here.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_frust_backgroundtask_FrustLongTaskHost_nativeOnLongTaskStop<
    'local,
>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    id: jlong,
    reason: jint,
) {
    env.with_env(|_env| {
        let id = id as u64;
        if let Some(tasks) = TASKS.get() {
            match reason {
                STOP_USER_CANCELLED => {
                    if let Some(state) = tasks.get(id) {
                        state.request_stop(LongTaskStop::UserCancelled);
                    }
                }
                STOP_EXPIRED => {
                    if let Some(state) = tasks.take(id) {
                        state.request_stop(LongTaskStop::Expired);
                        state.mark_ended();
                    }
                }
                _ => log::debug!("frust-background-task: unknown long-task stop {reason}"),
            }
        }
        Ok::<(), jni::errors::Error>(())
    })
    .resolve::<LogErrorAndDefault>();
}

/// The system refused the service after `begin` was accepted. The host has already
/// forgotten the task and stops the service; the work goes on unprotected. Main thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_frust_backgroundtask_FrustLongTaskHost_nativeOnLongTaskRefused<
    'local,
>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    id: jlong,
) {
    env.with_env(|_env| {
        if let Some(state) = TASKS.get().and_then(|tasks| tasks.take(id as u64)) {
            state.set_grant(LongTaskGrant::None);
            state.mark_ended();
        }
        Ok::<(), jni::errors::Error>(())
    })
    .resolve::<LogErrorAndDefault>();
}
