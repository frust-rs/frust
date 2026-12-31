//! Web and every other target: nothing to report. `navigator.deviceMemory` is Chromium-only,
//! coarse and secure-context-gated, so v1 reports nothing on web.

use crate::{DeviceMemory, DeviceModel, ThermalState};

pub(crate) fn query() -> Option<DeviceMemory> {
    None
}

pub(crate) fn thermal_state() -> Option<ThermalState> {
    None
}

pub(crate) fn low_power_mode() -> Option<bool> {
    None
}

pub(crate) fn device_model() -> Option<DeviceModel> {
    None
}
