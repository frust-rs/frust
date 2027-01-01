//! iOS and macOS backend.
//!
//! Capability reads: `NSProcessInfo` (`thermalState`, `isLowPowerModeEnabled`) through the
//! `objc2-foundation` bindings, and `sysctl hw.machine` / `hw.model` for the device model. None is
//! cached and none needs a permission.
//!
//! Two memory reads, neither cached (the figures are cheap and the headroom moves):
//!
//! - `sysctl hw.memsize` on both platforms: the device's physical memory. On a 4 GB-class
//!   iPhone this reads below 4 GiB, because the kernel reserves part of the RAM for itself
//!   (`crates/frust-engine/src/cache/images.rs` notes the same).
//! - `os_proc_available_memory()` on iOS only: the bytes this app may still allocate before it
//!   hits its memory limit. It needs iOS 13, which is below frust's iOS floor. A frust binary on
//!   iOS is always an app, so `0` is a real reading: the headroom is exhausted.
//!
//! macOS reports no headroom and no system-available figure in v1: `os_proc_available_memory`
//! is `API_UNAVAILABLE` there, macOS has no per-process memory limit API, and the Mach
//! `host_statistics64` read is a later card.

use std::ffi::{CStr, c_void};

use objc2::runtime::NSObjectProtocol;
use objc2::sel;
use objc2_foundation::NSProcessInfo;

use crate::{DeviceMemory, DeviceModel, ThermalState, apple_thermal_state};

pub(crate) fn thermal_state() -> Option<ThermalState> {
    let info = NSProcessInfo::processInfo();
    // `thermalState` exists from iOS 11 and macOS 10.10.3; the check keeps an older system from
    // raising on an unrecognised selector.
    if !info.respondsToSelector(sel!(thermalState)) {
        return None;
    }
    // The raw `NSInteger` is mapped here, so a value this crate does not know is handled there.
    apple_thermal_state(info.thermalState().0)
}

pub(crate) fn low_power_mode() -> Option<bool> {
    let info = NSProcessInfo::processInfo();
    // iOS 9 and later always has the property; macOS only from 12.
    if !info.respondsToSelector(sel!(isLowPowerModeEnabled)) {
        return None;
    }
    Some(info.isLowPowerModeEnabled())
}

/// Reads a string-valued `sysctl`, or `None` when the read fails or the value is empty.
fn sysctl_string(name: &CStr) -> Option<String> {
    let mut len = 0usize;
    // SAFETY: `name` is NUL-terminated; a null old-value pointer asks only for the size, written
    // to `len`; the new-value pointer is null with length 0 (a read).
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            std::ptr::null_mut(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 || len == 0 {
        log::debug!("frust-device-info apple: sysctl {name:?} size read failed");
        return None;
    }
    let mut bytes = vec![0u8; len];
    // SAFETY: `bytes` is writable for `len` bytes and `len` says so, so the kernel writes no
    // further; the other arguments are as above.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            bytes.as_mut_ptr().cast::<c_void>(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        log::debug!("frust-device-info apple: sysctl {name:?} read failed");
        return None;
    }
    let value = CStr::from_bytes_until_nul(&bytes).ok()?.to_str().ok()?;
    (!value.is_empty()).then(|| value.to_string())
}

/// The model identifier, for example `iPhone14,4`. The Simulator's `hw.machine` is the host's
/// architecture, so the simulated model the Simulator puts in the environment wins there; the
/// variable is absent on a device.
#[cfg(target_os = "ios")]
fn model_identifier() -> Option<String> {
    std::env::var("SIMULATOR_MODEL_IDENTIFIER")
        .ok()
        .filter(|model| !model.is_empty())
        .or_else(|| sysctl_string(c"hw.machine"))
}

/// The model identifier, for example `Mac14,2`.
#[cfg(target_os = "macos")]
fn model_identifier() -> Option<String> {
    sysctl_string(c"hw.model")
}

pub(crate) fn device_model() -> Option<DeviceModel> {
    Some(DeviceModel {
        manufacturer: Some("Apple".to_string()),
        model: model_identifier(),
        soc_manufacturer: None,
        soc_model: None,
    })
}

/// The device's physical memory in bytes from `sysctl hw.memsize`, or `None` when the read
/// fails or reports nothing.
fn physical_memory() -> Option<u64> {
    let mut bytes: u64 = 0;
    let mut len = std::mem::size_of::<u64>();
    // SAFETY: `c"hw.memsize"` is NUL-terminated; `bytes` is a valid, writable `u64` and `len`
    // holds its size, so the kernel writes at most 8 bytes into it; the new-value pointer is
    // null with length 0 (a read).
    let status = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut bytes).cast::<libc::c_void>(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0 && len == std::mem::size_of::<u64>() && bytes > 0).then_some(bytes)
}

// `libc` does not export `os_proc_available_memory`, so it is declared here (it lives in
// libSystem, which every Apple target already links).
#[cfg(target_os = "ios")]
unsafe extern "C" {
    /// Bytes the app may allocate before it hits its memory limit; 0 if the calling process is
    /// not an app or has already exceeded its limit. Advisory; do not cache. iOS 13+.
    fn os_proc_available_memory() -> usize;
}

/// Remaining allocation headroom of this app. `Some(0)` is a reading, not an absence: on iOS
/// the calling process is always an app, so 0 means the app is at or over its memory limit.
#[cfg(target_os = "ios")]
fn headroom() -> Option<u64> {
    // SAFETY: `os_proc_available_memory` takes no arguments, reads only process accounting
    // state and has no preconditions.
    let n = unsafe { os_proc_available_memory() };
    Some(n as u64)
}

/// macOS has no headroom: `os_proc_available_memory` is `API_UNAVAILABLE` there and the OS
/// offers no per-process memory limit to report.
#[cfg(target_os = "macos")]
fn headroom() -> Option<u64> {
    None
}

pub(crate) fn query() -> Option<DeviceMemory> {
    Some(DeviceMemory {
        total_bytes: physical_memory()?,
        low_ram_device: false,
        system_available_bytes: None,
        process_headroom_bytes: headroom(),
        system_low: None,
    })
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn macos_reports_total_only() {
        let m = DeviceMemory::query().expect("macOS can read hw.memsize");
        assert!(m.total_bytes > 1 << 30);
        assert!(m.process_headroom_bytes.is_none());
        assert!(m.system_available_bytes.is_none());
        assert!(query().is_some());
    }

    #[test]
    fn macos_reads_thermal_state() {
        // No UI framework is linked here, so this also shows Foundation comes with the bindings.
        assert!(thermal_state().is_some());
    }
}
