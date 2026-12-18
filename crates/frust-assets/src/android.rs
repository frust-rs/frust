//! The Android backend: assets under `frust_assets/` in the APK, read through the
//! `AAssetManager` the shell installs. Not available yet: every operation is `Unsupported`.

use std::path::PathBuf;

use crate::AssetError;

/// What every operation reports until this backend reads the APK.
const UNSUPPORTED: AssetError = AssetError::Unsupported {
    what: "android backend",
};

/// Hands the app's `AAssetManager` (a JNI `AAssetManager*`) to the asset reader. The Android
/// shell calls this once at start-up; the pointer must stay valid for the process lifetime.
///
/// The pointer is accepted and not yet used: the Android backend reports `Unsupported`.
pub fn install_android_asset_manager(ptr: *mut core::ffi::c_void) {
    let _ = ptr;
}

pub(crate) fn load(_key: &str) -> Result<Vec<u8>, AssetError> {
    Err(UNSUPPORTED)
}

pub(crate) async fn load_async(_key: &str) -> Result<Vec<u8>, AssetError> {
    Err(UNSUPPORTED)
}

pub(crate) fn list() -> Result<Vec<String>, AssetError> {
    Err(UNSUPPORTED)
}

pub(crate) fn exists(_key: &str) -> bool {
    false
}

pub(crate) fn path(_key: &str) -> Result<PathBuf, AssetError> {
    Err(UNSUPPORTED)
}

pub(crate) fn dir(_key_prefix: &str) -> Result<PathBuf, AssetError> {
    Err(UNSUPPORTED)
}

pub(crate) fn stamp() -> Result<String, AssetError> {
    Err(UNSUPPORTED)
}
