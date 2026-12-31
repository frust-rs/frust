//! Android backend: `ActivityManager` (memory), `PowerManager` (thermal status, battery saver) and
//! `android.os.Build` (device model) over plain JNI through `frust-plugin`.
//!
//! # Why no Gradle module
//!
//! `ActivityManager`, `ActivityManager.MemoryInfo`, `PowerManager`, `Build` and
//! `Context.getSystemService` are framework classes reachable through the bootstrap class loader,
//! so there is no app-defined helper class, no `platform/android` module and no R8 keep rule. No
//! read here needs a manifest permission: `getMemoryInfo`, `isLowRamDevice`,
//! `getCurrentThermalStatus`, `isPowerSaveMode` and the `Build` fields declare none.
//!
//! # Platform handles + threading
//!
//! Each read runs inside [`frust_plugin::android::with_jni_env`], which attaches the current
//! thread for the duration of the call and hands over a live `Env` and the application `Context`.
//! The attachment is scoped per read, which is cheap enough for a per-call read, and a read
//! may be made from any thread: none of the methods used documents a main-thread requirement. Before the shell installs the platform handles the call reports
//! `NotInitialized`, which surfaces as `None`.
//!
//! # Why this exists
//!
//! Since API 34 `ComponentCallbacks2` delivers only `TRIM_MEMORY_UI_HIDDEN` and
//! `TRIM_MEMORY_BACKGROUND`; the running-state levels are not sent to a foreground app. This
//! module answers that gap with a figure the app can poll.
//!
//! # What each figure means
//!
//! - `total_bytes` is `MemoryInfo.totalMem`, basically the RAM size of the device, not including
//!   below-kernel fixed allocations.
//! - `system_available_bytes` is `MemoryInfo.availMem`; a system-wide estimate that should not be
//!   considered absolute, not this process's budget.
//! - `system_low` is `MemoryInfo.lowMemory`, whether the system is below its low-memory
//!   threshold. `MemoryInfo.threshold` is logged at debug but not surfaced.
//! - `low_ram_device` is `ActivityManager.isLowRamDevice()`.
//!
//! Every JNI failure is logged at debug and reported as `None`; a pending Java exception is
//! cleared before returning. The Android floor is API 29, the level that added
//! `getCurrentThermalStatus`, so the only API-level branch is for the `Build.SOC_*` fields
//! (API 31).

use jni::objects::{JObject, JString, JValue};
use jni::strings::JNIStr;
use jni::{Env, jni_sig, jni_str};

use crate::{
    DeviceMemory, DeviceModel, ThermalState, android_build_string, android_reading,
    android_thermal_state,
};

/// `Context.ACTIVITY_SERVICE`.
const ACTIVITY_SERVICE: &str = "activity";

/// `Context.POWER_SERVICE`.
const POWER_SERVICE: &str = "power";

/// `Build.VERSION_CODES.S`, which added `Build.SOC_MANUFACTURER` and `Build.SOC_MODEL`.
const API_SOC_FIELDS: i32 = 31;

/// Reads the device's memory now; `None` on any JNI failure.
pub(crate) fn query() -> Option<DeviceMemory> {
    guarded(read_inner)
}

/// `PowerManager.getCurrentThermalStatus()`, added in API 29 (the Android floor, so no guard).
pub(crate) fn thermal_state() -> Option<ThermalState> {
    guarded(|env, context| {
        let power = system_service(env, context, POWER_SERVICE)?;
        let status = step(
            env.call_method(
                &power,
                jni_str!("getCurrentThermalStatus"),
                jni_sig!("()I"),
                &[],
            )
            .and_then(|v| v.i()),
            "getCurrentThermalStatus",
        )?;
        android_thermal_state(status)
    })
}

/// `PowerManager.isPowerSaveMode()`.
pub(crate) fn low_power_mode() -> Option<bool> {
    guarded(|env, context| {
        let power = system_service(env, context, POWER_SERVICE)?;
        step(
            env.call_method(&power, jni_str!("isPowerSaveMode"), jni_sig!("()Z"), &[])
                .and_then(|v| v.z()),
            "isPowerSaveMode",
        )
    })
}

/// The `android.os.Build` identity fields.
pub(crate) fn device_model() -> Option<DeviceModel> {
    guarded(|env, _context| {
        let sdk = step(
            env.get_static_field(
                jni_str!("android/os/Build$VERSION"),
                jni_str!("SDK_INT"),
                jni_sig!("I"),
            )
            .and_then(|v| v.i()),
            "SDK_INT",
        )?;
        let manufacturer =
            build_field(env, jni_str!("MANUFACTURER")).and_then(android_build_string);
        let model = build_field(env, jni_str!("MODEL")).and_then(android_build_string);
        let (soc_manufacturer, soc_model) = if sdk >= API_SOC_FIELDS {
            (
                build_field(env, jni_str!("SOC_MANUFACTURER")).and_then(android_build_string),
                build_field(env, jni_str!("SOC_MODEL")).and_then(android_build_string),
            )
        } else {
            (None, None)
        };
        Some(DeviceModel {
            manufacturer,
            model,
            soc_manufacturer,
            soc_model,
        })
    })
}

/// Runs one JNI read with the platform handles, clearing any pending Java exception afterwards.
/// `None` when the handles are not installed or the read fails.
fn guarded<T>(read: impl FnOnce(&mut Env, &JObject) -> Option<T>) -> Option<T> {
    let run = |env: &mut Env, context: &JObject| {
        let result = read(env, context);
        if env.exception_check() {
            log::debug!("frust-device-info android: Java exception during read, cleared");
            env.exception_clear();
            return None;
        }
        result
    };
    match frust_plugin::android::with_jni_env(run) {
        Ok(value) => value,
        Err(err) => {
            log::debug!("frust-device-info android: platform handle unavailable: {err}");
            None
        }
    }
}

/// `Context.getSystemService(name)`; `None` on failure or a null service.
fn system_service<'local>(
    env: &mut Env<'local>,
    context: &JObject,
    name: &str,
) -> Option<JObject<'local>> {
    let service_name = step(env.new_string(name), "new_string")?;
    let service = step(
        env.call_method(
            context,
            jni_str!("getSystemService"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
            &[JValue::Object(&service_name)],
        )
        .and_then(|v| v.l()),
        "getSystemService",
    )?;
    if service.is_null() {
        log::debug!("frust-device-info android: getSystemService(\"{name}\") returned null");
        return None;
    }
    Some(service)
}

/// Reads one static `String` field of `android.os.Build`; `None` on failure or a null value.
/// A Java exception the read raised is cleared, so one field that cannot be read leaves the
/// others readable.
fn build_field(env: &mut Env, name: &JNIStr) -> Option<String> {
    let value = build_field_inner(env, name);
    if value.is_none() && env.exception_check() {
        log::debug!("frust-device-info android: Java exception reading a Build field, cleared");
        env.exception_clear();
    }
    value
}

fn build_field_inner(env: &mut Env, name: &JNIStr) -> Option<String> {
    let value = step(
        env.get_static_field(
            jni_str!("android/os/Build"),
            name,
            jni_sig!("Ljava/lang/String;"),
        )
        .and_then(|v| v.l()),
        "Build field",
    )?;
    if value.is_null() {
        log::debug!("frust-device-info android: a Build field is null");
        return None;
    }
    let value = step(env.cast_local::<JString>(value), "Build field cast")?;
    step(value.try_to_string(env), "Build field string")
}

fn read_inner(env: &mut Env, context: &JObject) -> Option<DeviceMemory> {
    let am = system_service(env, context, ACTIVITY_SERVICE)?;
    let mi = step(
        env.new_object(
            jni_str!("android/app/ActivityManager$MemoryInfo"),
            jni_sig!("()V"),
            &[],
        ),
        "new MemoryInfo",
    )?;
    step(
        env.call_method(
            &am,
            jni_str!("getMemoryInfo"),
            jni_sig!("(Landroid/app/ActivityManager$MemoryInfo;)V"),
            &[JValue::Object(&mi)],
        ),
        "getMemoryInfo",
    )?;
    let total = step(
        env.get_field(&mi, jni_str!("totalMem"), jni_sig!("J"))
            .and_then(|v| v.j()),
        "totalMem",
    )?;
    let avail = step(
        env.get_field(&mi, jni_str!("availMem"), jni_sig!("J"))
            .and_then(|v| v.j()),
        "availMem",
    )?;
    let low = step(
        env.get_field(&mi, jni_str!("lowMemory"), jni_sig!("Z"))
            .and_then(|v| v.z()),
        "lowMemory",
    )?;
    let threshold = step(
        env.get_field(&mi, jni_str!("threshold"), jni_sig!("J"))
            .and_then(|v| v.j()),
        "threshold",
    )?;
    let low_ram = step(
        env.call_method(&am, jni_str!("isLowRamDevice"), jni_sig!("()Z"), &[])
            .and_then(|v| v.z()),
        "isLowRamDevice",
    )?;
    log::debug!(
        "frust-device-info android: total={total} avail={avail} low={low} threshold={threshold} low_ram={low_ram}"
    );
    android_reading(total, avail, low, low_ram)
}

/// Logs a failed JNI step at debug and converts the result to an `Option`.
fn step<T>(result: Result<T, jni::errors::Error>, what: &str) -> Option<T> {
    match result {
        Ok(v) => Some(v),
        Err(err) => {
            log::debug!("frust-device-info android: {what} failed: {err}");
            None
        }
    }
}
