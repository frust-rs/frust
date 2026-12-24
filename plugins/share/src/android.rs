//! The Android backend: `Intent(ACTION_SEND)` wrapped in
//! `Intent.createChooser`, started with `Context.startActivity`; plain JNI.
//! Files, and any share that reports its result, go through the Kotlin
//! `FrustShareHost`, which answers a result by request id through
//! `nativeOnShareResult`; `requests` in the crate root keeps those ids.
//!
//! The shell hands us the *application* `Context`, so the chooser carries
//! `FLAG_ACTIVITY_NEW_TASK` (mandatory, same reason as `frust-url-launcher`).
//! Exceptions are mapped to the exception class name only: messages can echo
//! the intent extras, i.e. the shared payload.

use std::path::PathBuf;

use jni::errors::LogErrorAndDefault;
use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::{jint, jlong};
use jni::{Env, EnvUnowned, jni_sig, jni_str};

use crate::oneshot::Sender;
use crate::requests::{host_error, outcome, request, resolve};
use crate::{ShareAnchor, ShareError, ShareOutcome};

/// `android.content.Intent.ACTION_SEND`.
const ACTION_SEND: &str = "android.intent.action.SEND";
/// `Intent.EXTRA_TEXT`.
const EXTRA_TEXT: &str = "android.intent.extra.TEXT";
/// `Intent.EXTRA_SUBJECT`.
const EXTRA_SUBJECT: &str = "android.intent.extra.SUBJECT";
/// `Intent.FLAG_ACTIVITY_NEW_TASK` (= `0x1000_0000`).
const FLAG_ACTIVITY_NEW_TASK: i32 = 0x1000_0000;

/// Hand-written JNI signature strings (also asserted by a unit test, since
/// `jni_sig!` needs literals).
#[cfg(test)]
const SIGNATURES: &[&str] = &[
    "(Ljava/lang/String;)V",
    "(Ljava/lang/String;)Landroid/content/Intent;",
    "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
    "(I)Landroid/content/Intent;",
    "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;",
    "(Landroid/content/Intent;)V",
    SHARE_FILES_SIG,
    SHARE_FILES_FOR_RESULT_SIG,
    SHARE_TEXT_FOR_RESULT_SIG,
    "(Ljava/lang/String;)Ljava/lang/Class;",
];

fn with_context<T>(
    f: impl FnOnce(&mut Env, &JObject) -> Result<T, ShareError>,
) -> Result<T, ShareError> {
    match frust_plugin::android::with_jni_env(f) {
        Ok(inner) => inner,
        Err(frust_plugin::PlatformHandleError::NotInitialized) => {
            Err(ShareError::PlatformNotInitialized)
        }
        Err(other) => Err(ShareError::Platform(format!(
            "Android platform handle error: {other}"
        ))),
    }
}

/// Run JNI calls, mapping a pending exception to its class name only.
fn run_jni<'local, T>(
    env: &mut Env<'local>,
    f: impl FnOnce(&mut Env<'local>) -> Result<T, jni::errors::Error>,
) -> Result<T, ShareError> {
    let result = f(env);
    if env.exception_check() {
        let outcome = match env.exception_occurred() {
            Some(throwable) => {
                env.exception_clear();
                if env.exception_check() {
                    env.exception_clear();
                }
                let class_name = env
                    .get_object_class(&throwable)
                    .ok()
                    .and_then(|class| class.get_name(env).ok())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "<unknown exception class>".to_string());
                Err(ShareError::Platform(format!(
                    "Android JNI exception: {class_name}"
                )))
            }
            None => {
                env.exception_clear();
                Err(ShareError::Platform(
                    "Android JNI reported an exception with no throwable".to_string(),
                ))
            }
        };
        return outcome;
    }
    result.map_err(|e| ShareError::Platform(format!("Android Intent JNI error: {e}")))
}

/// Build the `ACTION_SEND` chooser and start it.
pub(crate) fn share(text: &str, subject: Option<&str>) -> Result<ShareOutcome, ShareError> {
    with_context(|env, context| {
        run_jni(env, |env| {
            let action = env.new_string(ACTION_SEND)?;
            let intent = env.new_object(
                jni_str!("android/content/Intent"),
                jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(&action)],
            )?;
            let mime = env.new_string("text/plain")?;
            env.call_method(
                &intent,
                jni_str!("setType"),
                jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
                &[JValue::Object(&mime)],
            )?;
            let key = env.new_string(EXTRA_TEXT)?;
            let value = env.new_string(text)?;
            env.call_method(
                &intent,
                jni_str!("putExtra"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;"),
                &[JValue::Object(&key), JValue::Object(&value)],
            )?;
            if let Some(subject) = subject {
                let key = env.new_string(EXTRA_SUBJECT)?;
                let value = env.new_string(subject)?;
                env.call_method(
                    &intent,
                    jni_str!("putExtra"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;"),
                    &[JValue::Object(&key), JValue::Object(&value)],
                )?;
            }
            let chooser = env
                .call_static_method(
                    jni_str!("android/content/Intent"),
                    jni_str!("createChooser"),
                    jni_sig!(
                        "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;"
                    ),
                    &[JValue::Object(&intent), JValue::Object(&JObject::null())],
                )?
                .l()?;
            env.call_method(
                &chooser,
                jni_str!("addFlags"),
                jni_sig!("(I)Landroid/content/Intent;"),
                &[JValue::Int(FLAG_ACTIVITY_NEW_TASK)],
            )?;
            env.call_method(
                context,
                jni_str!("startActivity"),
                jni_sig!("(Landroid/content/Intent;)V"),
                &[JValue::Object(&chooser)],
            )?;
            Ok(ShareOutcome::Presented)
        })
    })
}

/// Binary name of the Kotlin host in the plugin's Gradle module.
const HOST_CLASS_BINARY: &str = "dev.frust.share.FrustShareHost";
/// `shareFiles(Context, String[], String): Int`; asserted by a unit test, since
/// `jni_sig!` needs literals.
#[cfg(test)]
const SHARE_FILES_SIG: &str = "(Landroid/content/Context;[Ljava/lang/String;Ljava/lang/String;)I";

/// `shareFilesForResult(Context, Long, String[], String): Int`.
#[cfg(test)]
const SHARE_FILES_FOR_RESULT_SIG: &str =
    "(Landroid/content/Context;J[Ljava/lang/String;Ljava/lang/String;)I";
/// `shareTextForResult(Context, Long, String): Int`.
#[cfg(test)]
const SHARE_TEXT_FOR_RESULT_SIG: &str = "(Landroid/content/Context;JLjava/lang/String;)I";

/// Shown when the host class is absent (an app scaffolded before the module).
const NOT_WIRED: &str = "frust-share Android module not wired; re-run Add Plugin";

/// Load `FrustShareHost` through the application's class loader. A missing
/// class means the Gradle module is not wired into the app.
fn host_class<'local>(
    env: &mut Env<'local>,
    context: &JObject,
) -> Result<JClass<'local>, ShareError> {
    let loader = run_jni(env, |env| {
        env.call_method(
            context,
            jni_str!("getClassLoader"),
            jni_sig!("()Ljava/lang/ClassLoader;"),
            &[],
        )?
        .l()
    })?;
    let class = match run_jni(env, |env| {
        let name = env.new_string(HOST_CLASS_BINARY)?;
        env.call_method(
            &loader,
            jni_str!("loadClass"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
            &[JValue::Object(&name)],
        )?
        .l()
    }) {
        Ok(class) => class,
        Err(ShareError::Platform(message))
            if message.ends_with("java.lang.ClassNotFoundException") =>
        {
            return Err(ShareError::Platform(NOT_WIRED.to_string()));
        }
        Err(other) => return Err(other),
    };
    run_jni(env, |env| env.cast_local::<JClass>(class))
}

/// Run one host call; a status code other than 0 is an error of `operation`.
fn with_host(
    operation: &str,
    call: impl FnOnce(&mut Env, &JObject, &JClass) -> Result<jint, jni::errors::Error>,
) -> Result<(), ShareError> {
    with_context(|env, context| {
        let class = host_class(env, context)?;
        match run_jni(env, |env| call(env, context, &class))? {
            0 => Ok(()),
            code => Err(host_error(operation, code)),
        }
    })
}

/// `paths` as a `String[]`.
fn path_array<'local>(
    env: &mut Env<'local>,
    paths: &[PathBuf],
) -> Result<JObject<'local>, jni::errors::Error> {
    let string_class = env.find_class(jni_str!("java/lang/String"))?;
    let array = env.new_object_array(
        i32::try_from(paths.len()).unwrap_or(i32::MAX),
        &string_class,
        JObject::null(),
    )?;
    for (index, path) in paths.iter().enumerate() {
        let value = env.new_string(path.to_string_lossy())?;
        array.set_element(env, index, &value)?;
    }
    Ok(array.into())
}

/// `text` as a `String`, or null.
fn nullable_string<'local>(
    env: &mut Env<'local>,
    text: Option<&str>,
) -> Result<JObject<'local>, jni::errors::Error> {
    Ok(match text {
        Some(text) => env.new_string(text)?.into(),
        None => JObject::null(),
    })
}

/// Share `paths` through `FrustShareHost`, which validates them and returns at
/// once; a background thread then copies them into the cache, grants read
/// access via the module's `FileProvider` and starts the chooser. `Presented`
/// therefore means enqueued: a later staging or launch failure is logged under
/// tag `FrustShare` and shows no chooser, and a launch Android refuses because
/// the app went to the background shows no chooser and logs nothing.
/// Exceptions map to the class name only.
pub(crate) fn share_files(
    paths: &[PathBuf],
    subject: Option<&str>,
) -> Result<ShareOutcome, ShareError> {
    with_host("file share", |env, context, class| {
        let paths = path_array(env, paths)?;
        let subject = nullable_string(env, subject)?;
        env.call_static_method(
            class,
            jni_str!("shareFiles"),
            jni_sig!("(Landroid/content/Context;[Ljava/lang/String;Ljava/lang/String;)I"),
            &[
                JValue::Object(context),
                JValue::Object(&paths),
                JValue::Object(&subject),
            ],
        )?
        .i()
    })
    .map(|()| ShareOutcome::Presented)
}

/// Start a text chooser; `sender` resolves when it ends.
pub(crate) fn share_text_with_result(text: &str, _anchor: Option<&ShareAnchor>, sender: Sender) {
    request(sender, |id| {
        with_host("share", |env, context, class| {
            let text = env.new_string(text)?;
            env.call_static_method(
                class,
                jni_str!("shareTextForResult"),
                jni_sig!("(Landroid/content/Context;JLjava/lang/String;)I"),
                &[
                    JValue::Object(context),
                    JValue::Long(id),
                    JValue::Object(&text),
                ],
            )?
            .i()
        })
    });
}

/// Stage `paths` and start a chooser; `sender` resolves when the chooser ends,
/// or when staging or the launch fails, so never while a file is being copied.
pub(crate) fn share_files_with_result(
    paths: Vec<PathBuf>,
    subject: Option<&str>,
    _anchor: Option<&ShareAnchor>,
    sender: Sender,
) {
    request(sender, |id| {
        with_host("share", |env, context, class| {
            let paths = path_array(env, &paths)?;
            let subject = nullable_string(env, subject)?;
            env.call_static_method(
                class,
                jni_str!("shareFilesForResult"),
                jni_sig!("(Landroid/content/Context;J[Ljava/lang/String;Ljava/lang/String;)I"),
                &[
                    JValue::Object(context),
                    JValue::Long(id),
                    JValue::Object(&paths),
                    JValue::Object(&subject),
                ],
            )?
            .i()
        })
    });
}

/// `FrustShareHost.nativeOnShareResult`: on the main thread, the staging thread
/// or a thread of the result receiver, once per request that started.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_frust_share_FrustShareHost_nativeOnShareResult<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    request_id: jlong,
    kind: jint,
    activity: JString<'local>,
) {
    env.with_env(|env| {
        // An unreadable name still ends the share, unnamed.
        let activity = if activity.is_null() {
            None
        } else {
            activity.try_to_string(env).ok()
        };
        resolve(request_id, outcome(kind, activity));
        Ok::<(), jni::errors::Error>(())
    })
    .resolve::<LogErrorAndDefault>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jni_signature_strings_are_well_formed() {
        for sig in SIGNATURES {
            assert!(sig.starts_with('(') && sig.contains(')'), "{sig}");
            assert_eq!(sig.matches('L').count(), sig.matches(';').count(), "{sig}");
        }
        assert_eq!(FLAG_ACTIVITY_NEW_TASK, 0x1000_0000);
    }

    #[test]
    fn the_host_is_named_and_its_absence_explained() {
        assert!(NOT_WIRED.contains("re-run Add Plugin"));
        assert_eq!(HOST_CLASS_BINARY, "dev.frust.share.FrustShareHost");
    }
}
