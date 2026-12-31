//! Device reads for Frust apps: memory, thermal state, low-power mode and device model.
//!
//! [`DeviceMemory::query`] answers "how much memory does this device have, and how much is
//! left?" so an app can size an image or data working set. [`thermal_state`],
//! [`low_power_mode`] and [`device_model`] answer "how hot is the device, does the user want to
//! save power, and what is it?" so an app can decide before it starts heavy on-device work.
//!
//! # Why it exists
//!
//! On Android 14 and later a foreground app receives no `onTrimMemory` level:
//! `RUNNING_MODERATE`, `RUNNING_LOW` and `RUNNING_CRITICAL` are not delivered ("not notified since
//! API level 34"), only `UI_HIDDEN` and `BACKGROUND` remain, and `onLowMemory` is never called. The
//! framework's `on_memory_pressure` event therefore never fires while an app is on screen, and an
//! app has no signal to size a cache by. This crate gives it a figure to poll instead.
//!
//! # Per platform
//!
//! | Platform | `total_bytes` | `system_available_bytes` | `process_headroom_bytes` | `system_low` |
//! |---|---|---|---|---|
//! | Android | `MemoryInfo.totalMem` | `MemoryInfo.availMem` | none | `MemoryInfo.lowMemory` |
//! | iOS | `sysctl hw.memsize` | none | `os_proc_available_memory()` | none |
//! | macOS | `sysctl hw.memsize` | none | none | none |
//! | Linux | `/proc/meminfo` `MemTotal` | `MemAvailable` | none | none |
//! | Windows | `ullTotalPhys` | `ullAvailPhys` | none | none |
//! | Web, other | `query()` is `None` | | | |
//!
//! | Platform | [`thermal_state`] | [`low_power_mode`] | [`device_model`] |
//! |---|---|---|---|
//! | Android | `PowerManager.getCurrentThermalStatus()` | `PowerManager.isPowerSaveMode()` | `android.os.Build` |
//! | iOS | `NSProcessInfo.thermalState` | `NSProcessInfo.lowPowerModeEnabled` | `sysctl hw.machine` |
//! | macOS | `NSProcessInfo.thermalState` | `NSProcessInfo.lowPowerModeEnabled` (12+) | `sysctl hw.model` |
//! | Linux, Windows, web, other | `None` | `None` | `None` |
//!
//! None of these needs a permission on any platform.
//!
//! # Usage
//!
//! The call is synchronous and cheap, may be made from any thread, and needs no setup beyond
//! the shell's normal platform initialisation. It is a reading, not a signal: nothing is cached,
//! so re-query when you need a fresh figure, for example from
//! `AppLifecycleListener::on_memory_pressure` or when a page opens. Callers own the polling
//! cadence. The figures are hints: size conservatively, with hysteresis, and re-query on
//! `on_memory_pressure` where it still fires.
//!
//! ```ignore
//! use frust_device_info::DeviceMemory;
//!
//! if let Some(memory) = DeviceMemory::query() {
//!     let gib = memory.total_bytes as f64 / (1u64 << 30) as f64;
//!     println!("{gib:.1} GiB total, low-RAM device: {}", memory.low_ram_device);
//! }
//! ```

mod meminfo;

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "ios", target_os = "macos"))]
mod apple;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(any(
    target_os = "android",
    target_os = "ios",
    target_os = "macos",
    target_os = "linux",
    target_os = "windows"
)))]
mod noop;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "android")]
use android as platform;
#[cfg(any(target_os = "ios", target_os = "macos"))]
use apple as platform;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(not(any(
    target_os = "android",
    target_os = "ios",
    target_os = "macos",
    target_os = "linux",
    target_os = "windows"
)))]
use noop as platform;
#[cfg(target_os = "windows")]
use windows as platform;

/// One reading of the device's memory. Fields a platform cannot report are `None` (or `false`
/// for [`low_ram_device`](Self::low_ram_device)).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceMemory {
    /// Total physical RAM in bytes. Android `MemoryInfo.totalMem`, Apple `sysctl hw.memsize`,
    /// Linux `MemTotal`, Windows `ullTotalPhys`. On Linux this is the host's RAM when the app
    /// runs in a container or under a cgroup limit: `/proc/meminfo` does not report the limit.
    pub total_bytes: u64,
    /// Android `ActivityManager.isLowRamDevice()`, generally a device with 1 GB of RAM or less.
    /// `false` on every other platform.
    pub low_ram_device: bool,
    /// Memory the system reports as available, in bytes. Android `MemoryInfo.availMem` (a
    /// system-wide estimate that "should not be considered absolute", not this process's
    /// budget), Linux `MemAvailable`, Windows `ullAvailPhys`. `None` on Apple and web. On Linux
    /// the figure is the host's, not the cgroup's, when the app runs in a container or under a
    /// cgroup limit.
    pub system_available_bytes: Option<u64>,
    /// Bytes this app may still allocate before the OS limit: iOS `os_proc_available_memory()`
    /// only. Advisory and moving; never cache it. On iOS `Some(0)` means the limit is exhausted:
    /// shed memory now, and do not fall back to total-based sizing. `None` elsewhere.
    pub process_headroom_bytes: Option<u64>,
    /// Android `MemoryInfo.lowMemory`: the system is currently below its low-memory threshold.
    /// This is the one live low-memory state a foreground app still gets on API 34 and later.
    /// `None` elsewhere.
    pub system_low: Option<bool>,
}

impl DeviceMemory {
    /// Reads the device's memory now.
    ///
    /// Returns `None` when the platform cannot report: web and other targets, Android before the
    /// shell's `nativeInitPlatform` has installed the platform handles
    /// (`frust_plugin::PlatformHandleError::NotInitialized`), or a JNI or syscall failure
    /// (logged at `debug`).
    #[must_use]
    pub fn query() -> Option<DeviceMemory> {
        platform::query()
    }
}

/// How hot the device is, as the platform rates it. The variants are ordered from coolest to
/// hottest, so an app can write `state >= ThermalState::Serious`.
///
/// | Variant | Apple `NSProcessInfoThermalState` | Android `PowerManager.THERMAL_STATUS_*` |
/// |---|---|---|
/// | `Nominal` | nominal | `NONE` |
/// | `Fair` | fair | `LIGHT` |
/// | `Serious` | serious | `MODERATE`, `SEVERE` |
/// | `Critical` | critical | `CRITICAL`, `EMERGENCY`, `SHUTDOWN` |
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ThermalState {
    /// No thermal limit is in effect.
    Nominal,
    /// Slightly elevated: a light limit may be in effect.
    Fair,
    /// High: performance is being reduced. Defer optional heavy work.
    Serious,
    /// Severe enough that the device must cool down. Do only essential work.
    Critical,
}

/// What the platform says this device is. A field the platform does not report is `None`.
///
/// The strings are the platform's own (for example `iPhone14,4`), not marketing names. They are
/// meant for coarse capability tables: always keep a fallback for a string the table does not
/// know.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceModel {
    /// Device manufacturer. `"Apple"` on iOS and macOS, `Build.MANUFACTURER` on Android.
    pub manufacturer: Option<String>,
    /// Device model. iOS `hw.machine` (on the Simulator, the simulated model identifier),
    /// macOS `hw.model`, Android `Build.MODEL`.
    pub model: Option<String>,
    /// System-on-chip manufacturer: Android `Build.SOC_MANUFACTURER`, API 31 and later. `None`
    /// elsewhere.
    pub soc_manufacturer: Option<String>,
    /// System-on-chip model: Android `Build.SOC_MODEL`, API 31 and later. `None` elsewhere.
    pub soc_model: Option<String>,
}

/// How hot the device is now.
///
/// - iOS and macOS: `[[NSProcessInfo processInfo] thermalState]`.
/// - Android: `PowerManager.getCurrentThermalStatus()`. No permission is needed.
/// - Linux, Windows, web and other targets: always `None`.
///
/// A reading taken now, not a signal: nothing is cached and nothing is delivered when the state
/// changes, so call it again before each piece of heavy work. `None` means the platform has no
/// such notion or the read failed (on Android this includes a call before the shell has
/// installed the platform handles).
#[must_use]
pub fn thermal_state() -> Option<ThermalState> {
    platform::thermal_state()
}

/// Whether the user has low-power mode on now.
///
/// - iOS: `NSProcessInfo.lowPowerModeEnabled`.
/// - macOS: the same property, which exists from macOS 12; `None` on earlier versions.
/// - Android: `PowerManager.isPowerSaveMode()` (battery saver). No permission is needed.
/// - Linux, Windows, web and other targets: always `None`.
///
/// A reading taken now, not a signal: nothing is cached and nothing is delivered when the user
/// toggles the mode. `None` means the platform has no such notion or the read failed (on Android
/// this includes a call before the shell has installed the platform handles).
#[must_use]
pub fn low_power_mode() -> Option<bool> {
    platform::low_power_mode()
}

/// What this device is.
///
/// - iOS: `sysctl hw.machine` (on the Simulator, `SIMULATOR_MODEL_IDENTIFIER` when set).
/// - macOS: `sysctl hw.model`.
/// - Android: `android.os.Build.MANUFACTURER` and `MODEL`, plus `SOC_MANUFACTURER` and
///   `SOC_MODEL` from API 31. A value of `Build.UNKNOWN` (`"unknown"`) is `None`. No permission
///   is needed.
/// - Linux, Windows, web and other targets: always `None`.
///
/// A reading taken now, not a signal. `None` means the platform has no such notion or the read
/// failed. The strings are the platform's own and are meant for coarse capability tables with a
/// fallback.
#[must_use]
pub fn device_model() -> Option<DeviceModel> {
    platform::device_model()
}

/// Maps `PowerManager.getCurrentThermalStatus()` to a [`ThermalState`]. The integers are the
/// documented values of the `PowerManager.THERMAL_STATUS_*` constants
/// (<https://developer.android.com/reference/android/os/PowerManager>). An unknown value is
/// `None`.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn android_thermal_state(status: i32) -> Option<ThermalState> {
    match status {
        // THERMAL_STATUS_NONE
        0 => Some(ThermalState::Nominal),
        // THERMAL_STATUS_LIGHT
        1 => Some(ThermalState::Fair),
        // THERMAL_STATUS_MODERATE, THERMAL_STATUS_SEVERE
        2 | 3 => Some(ThermalState::Serious),
        // THERMAL_STATUS_CRITICAL, THERMAL_STATUS_EMERGENCY, THERMAL_STATUS_SHUTDOWN
        4..=6 => Some(ThermalState::Critical),
        _ => None,
    }
}

/// Maps the `NSProcessInfoThermalState` raw value (an `NSInteger`) to a [`ThermalState`]. An
/// unknown value is `None`.
#[cfg_attr(not(any(target_os = "ios", target_os = "macos")), allow(dead_code))]
pub(crate) fn apple_thermal_state(raw: isize) -> Option<ThermalState> {
    match raw {
        0 => Some(ThermalState::Nominal),
        1 => Some(ThermalState::Fair),
        2 => Some(ThermalState::Serious),
        3 => Some(ThermalState::Critical),
        _ => None,
    }
}

/// Filters an `android.os.Build` string: an empty value or the platform's placeholder
/// `Build.UNKNOWN` (`"unknown"`) is no value.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn android_build_string(value: String) -> Option<String> {
    (!value.is_empty() && value != "unknown").then_some(value)
}

/// Maps the raw `ActivityManager.MemoryInfo` figures to a [`DeviceMemory`]. Pure, so the mapping
/// is tested on every host; the Android backend calls it with the values it read over JNI.
///
/// A non-positive `total_mem` is not a reading, so the result is `None`. A negative `avail_mem`
/// is not a figure: `system_available_bytes` is `None` and the rest of the reading stands.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn android_reading(
    total_mem: i64,
    avail_mem: i64,
    low_memory: bool,
    low_ram_device: bool,
) -> Option<DeviceMemory> {
    let total_bytes = u64::try_from(total_mem).ok().filter(|&total| total > 0)?;
    Some(DeviceMemory {
        total_bytes,
        low_ram_device,
        system_available_bytes: u64::try_from(avail_mem).ok(),
        process_headroom_bytes: None,
        system_low: Some(low_memory),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_thermal_statuses_map() {
        let cases = [
            (0, ThermalState::Nominal),
            (1, ThermalState::Fair),
            (2, ThermalState::Serious),
            (3, ThermalState::Serious),
            (4, ThermalState::Critical),
            (5, ThermalState::Critical),
            (6, ThermalState::Critical),
        ];
        for (status, state) in cases {
            assert_eq!(android_thermal_state(status), Some(state), "{status}");
        }
        assert_eq!(android_thermal_state(7), None);
        assert_eq!(android_thermal_state(-1), None);
    }

    #[test]
    fn apple_thermal_states_map() {
        assert_eq!(apple_thermal_state(0), Some(ThermalState::Nominal));
        assert_eq!(apple_thermal_state(1), Some(ThermalState::Fair));
        assert_eq!(apple_thermal_state(2), Some(ThermalState::Serious));
        assert_eq!(apple_thermal_state(3), Some(ThermalState::Critical));
        assert_eq!(apple_thermal_state(4), None);
        assert_eq!(apple_thermal_state(-1), None);
    }

    #[test]
    fn android_build_placeholder_is_none() {
        assert_eq!(android_build_string("unknown".to_string()), None);
        assert_eq!(android_build_string(String::new()), None);
        assert_eq!(
            android_build_string("Google".to_string()),
            Some("Google".to_string())
        );
    }

    #[test]
    fn thermal_states_are_ordered_coolest_first() {
        assert!(ThermalState::Nominal < ThermalState::Fair);
        assert!(ThermalState::Fair < ThermalState::Serious);
        assert!(ThermalState::Serious < ThermalState::Critical);
    }

    #[test]
    fn capability_reads_return_on_the_test_host() {
        let _: Option<ThermalState> = thermal_state();
        let _: Option<bool> = low_power_mode();
        let _: Option<DeviceModel> = device_model();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_names_an_apple_model() {
        let device = device_model().expect("macOS has a device model");
        assert_eq!(device.manufacturer.as_deref(), Some("Apple"));
        assert!(device.model.is_some_and(|model| !model.is_empty()));
    }

    #[test]
    fn android_positive_values_map() {
        assert_eq!(
            android_reading(8_000_000_000, 3_000_000_000, true, false),
            Some(DeviceMemory {
                total_bytes: 8_000_000_000,
                low_ram_device: false,
                system_available_bytes: Some(3_000_000_000),
                process_headroom_bytes: None,
                system_low: Some(true),
            })
        );
    }

    #[test]
    fn android_zero_available_is_a_reading() {
        assert_eq!(
            android_reading(2_000_000_000, 0, false, true),
            Some(DeviceMemory {
                total_bytes: 2_000_000_000,
                low_ram_device: true,
                system_available_bytes: Some(0),
                process_headroom_bytes: None,
                system_low: Some(false),
            })
        );
    }

    #[test]
    fn android_non_positive_total_is_none() {
        assert_eq!(android_reading(0, 1, false, false), None);
        assert_eq!(android_reading(-1, 1, false, false), None);
    }

    #[test]
    fn android_negative_available_is_no_availability() {
        assert_eq!(
            android_reading(8_000_000_000, -5, false, true),
            Some(DeviceMemory {
                total_bytes: 8_000_000_000,
                low_ram_device: true,
                system_available_bytes: None,
                process_headroom_bytes: None,
                system_low: Some(false),
            })
        );
    }
}
