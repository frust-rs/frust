//! The web backend: assets fetched from `frust_assets/` beside the page. Not available yet: every
//! operation is `Unsupported`.

use std::path::PathBuf;

use crate::AssetError;

/// What every operation reports until this backend fetches from the page.
const UNSUPPORTED: AssetError = AssetError::Unsupported {
    what: "web backend",
};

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
