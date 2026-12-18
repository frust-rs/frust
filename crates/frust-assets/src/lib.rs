//! Assets the `frust` tool bundled with the app, read by key.
//!
//! A key is the project-relative path an asset was declared with, forward slashes only
//! (`images/logo.png`). The bundle is a directory named `frust_assets` holding `manifest.txt` and
//! `files/<key>`:
//!
//! | Platform | Location |
//! |----------|----------|
//! | iOS | `<executable dir>/frust_assets` |
//! | macOS | `<executable dir>/../Resources/frust_assets` |
//! | Linux, Windows | `<executable dir>/data/frust_assets` |
//! | Android | APK assets under `frust_assets/`, read through the asset manager the shell installs; `path` and `dir` extract into `<data dir>/frust_assets/<stamp>/files`, streaming and blocking: call them off the UI thread |
//! | Web | `frust_assets/` beside the page, fetched by `load_async`; `list` and `exists` answer after the first load |
//!
//! `manifest.txt` is UTF-8 with `\n` line endings. Line 1 is `frust-assets 1 <stamp>` (format
//! version 1, then an opaque build stamp); every further line is `<size in bytes><TAB><key>`, one
//! per asset, sorted by key. Only keys the manifest lists are ever read.
//!
//! A development run (`cargo run`, not a bundle) has no bundle beside its executable. The `frust`
//! tool then compiles in the `dev-asset-dir` feature and sets `FRUST_ASSET_DIR` to an absolute
//! directory laid out like `frust_assets`, which macOS, Linux and Windows try first. A built or
//! installed app lacks the feature and never reads the variable; iOS and Android never read it.
//!
//! The manifest is read once per process. [`load_async`] reads blocking: see its docs.

use std::path::PathBuf;

// The Android and web backends read their manifest once they are filled in.
#[cfg_attr(any(target_os = "android", target_arch = "wasm32"), allow(dead_code))]
mod manifest;

// Also compiled in a host test build, for the extraction unit tests it carries.
#[cfg(any(target_os = "android", test))]
mod android;
#[cfg(target_os = "android")]
use android as backend;
#[cfg(target_os = "android")]
pub use android::install_android_asset_manager;

// Also compiled in a host test build, for the URL-building unit tests it carries.
#[cfg(any(target_arch = "wasm32", test))]
mod web;
#[cfg(target_arch = "wasm32")]
use web as backend;

#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
mod files;
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
use files as backend;

/// Why an asset operation failed. Match with a wildcard arm: variants may be added.
#[derive(Debug)]
#[non_exhaustive]
pub enum AssetError {
    /// No `frust_assets` directory or manifest was found: the app was not bundled with assets.
    NotBundled,
    /// The manifest lists no asset with this key (or, for [`dir`], no asset under this prefix).
    NotFound {
        /// The key or prefix asked for.
        key: String,
    },
    /// The key is empty, starts with `/`, holds a backslash, an empty, `.` or `..` component, or a
    /// control character.
    InvalidKey {
        /// The rejected key.
        key: String,
    },
    /// The operation does not exist on this platform.
    Unsupported {
        /// What is missing.
        what: &'static str,
    },
    /// Reading the asset (or the manifest, keyed `manifest.txt`) failed.
    Io {
        /// The key being read.
        key: String,
        /// The underlying error.
        source: std::io::Error,
    },
    /// The manifest is malformed or of an unsupported version.
    Manifest {
        /// What is wrong with it.
        reason: String,
    },
}

impl AssetError {
    /// A copy of this error, for one cached per process. `std::io::Error` is not `Clone`, so an
    /// `Io` copy keeps the kind and the message.
    #[cfg_attr(any(target_os = "android", target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn replicate(&self) -> Self {
        match self {
            Self::NotBundled => Self::NotBundled,
            Self::NotFound { key } => Self::NotFound { key: key.clone() },
            Self::InvalidKey { key } => Self::InvalidKey { key: key.clone() },
            Self::Unsupported { what } => Self::Unsupported { what },
            Self::Io { key, source } => Self::Io {
                key: key.clone(),
                source: std::io::Error::new(source.kind(), source.to_string()),
            },
            Self::Manifest { reason } => Self::Manifest {
                reason: reason.clone(),
            },
        }
    }
}

impl std::fmt::Display for AssetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotBundled => write!(f, "no bundled assets: frust_assets/manifest.txt not found"),
            Self::NotFound { key } => write!(f, "asset {key:?} is not bundled"),
            Self::InvalidKey { key } => write!(f, "invalid asset key {key:?}"),
            Self::Unsupported { what } => write!(f, "{what} is not supported on this platform"),
            Self::Io { key, source } => write!(f, "reading asset {key:?} failed: {source}"),
            Self::Manifest { reason } => write!(f, "malformed asset manifest: {reason}"),
        }
    }
}

impl std::error::Error for AssetError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// `Ok` when `key` is a valid asset key (see [`AssetError::InvalidKey`]).
pub(crate) fn check_key(key: &str) -> Result<(), AssetError> {
    let valid = !key.is_empty()
        && !key.contains('\\')
        && !key.chars().any(char::is_control)
        && key.split('/').all(|part| !matches!(part, "" | "." | ".."));
    if valid {
        Ok(())
    } else {
        Err(AssetError::InvalidKey {
            key: key.to_owned(),
        })
    }
}

/// The prefix [`dir`] looks under: `""` for the root, else `prefix` without one trailing slash,
/// which must then be a valid key.
pub(crate) fn dir_prefix(prefix: &str) -> Result<&str, AssetError> {
    if prefix.is_empty() {
        return Ok("");
    }
    let trimmed = prefix.strip_suffix('/').unwrap_or(prefix);
    check_key(trimmed).map_err(|_| AssetError::InvalidKey {
        key: prefix.to_owned(),
    })?;
    Ok(trimmed)
}

/// The bytes of the asset `key`, read on the calling thread.
pub fn load(key: &str) -> Result<Vec<u8>, AssetError> {
    check_key(key)?;
    backend::load(key)
}

/// The bytes of the asset `key`.
///
/// The split: on native targets this `async fn` performs the same blocking read as [`load`] when
/// polled, because this crate has no executor of its own. UI code uses the facade's
/// `frust::assets::load_async`, which runs [`load`] on a blocking thread instead. The web backend
/// is the one whose read is asynchronous here.
pub async fn load_async(key: &str) -> Result<Vec<u8>, AssetError> {
    check_key(key)?;
    backend::load_async(key).await
}

/// Every bundled key, sorted.
pub fn list() -> Result<Vec<String>, AssetError> {
    backend::list()
}

/// Whether `key` is a valid key the bundle lists. `false` when nothing is bundled.
pub fn exists(key: &str) -> bool {
    check_key(key).is_ok() && backend::exists(key)
}

/// A real file holding the asset `key`, for code that needs a path rather than bytes.
///
/// On Android this does blocking file I/O the first time a file is requested (it is copied out of
/// the APK in chunks), so it must not be called on the UI thread: call it from a background task
/// (the facade's `spawn_blocking`, as `load_async` does). Later calls for an extracted file are
/// cheap.
pub fn path(key: &str) -> Result<PathBuf, AssetError> {
    check_key(key)?;
    backend::path(key)
}

/// A real directory holding every asset under `key_prefix`, laid out by key.
///
/// The prefix may end with `/` or not; `""` is the root of all assets. `NotFound` when no
/// bundled key lies under the prefix.
///
/// On Android this extracts every asset under the prefix the first time it is requested, which is
/// blocking file I/O: it must not be called on the UI thread; call it from a background task (the
/// facade's `spawn_blocking`, as `load_async` does) and prefer the narrowest prefix. Later calls
/// for an extracted prefix are cheap.
pub fn dir(key_prefix: &str) -> Result<PathBuf, AssetError> {
    let prefix = dir_prefix(key_prefix)?;
    backend::dir(prefix)
}

/// The build stamp from the manifest's first line: changes whenever the bundle is rebuilt.
pub fn stamp() -> Result<String, AssetError> {
    backend::stamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_keys_pass() {
        for key in [
            "a",
            "a.txt",
            "images/logo.png",
            "a/b/c.d",
            ".hidden",
            "a..b",
            "ü/ñ.txt",
        ] {
            assert!(check_key(key).is_ok(), "{key:?}");
        }
    }

    #[test]
    fn every_invalid_key_form_is_rejected() {
        for key in [
            "", "/a", "a\\b", "a//b", "a/", "./a", "a/./b", "../a", "a/..", "a\nb", "a\tb", "a\0b",
            "\u{7f}",
        ] {
            assert!(
                matches!(check_key(key), Err(AssetError::InvalidKey { key: k }) if k == key),
                "{key:?}"
            );
        }
    }

    #[test]
    fn dir_prefixes_take_an_optional_trailing_slash() {
        assert_eq!(dir_prefix("").unwrap(), "");
        assert_eq!(dir_prefix("img").unwrap(), "img");
        assert_eq!(dir_prefix("img/").unwrap(), "img");
        assert_eq!(dir_prefix("a/b/").unwrap(), "a/b");
        for bad in ["/", "img//", "/img", "../", "a\\b/"] {
            assert!(
                matches!(dir_prefix(bad), Err(AssetError::InvalidKey { key }) if key == bad),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn the_public_functions_reject_invalid_keys_first() {
        assert!(matches!(load("../x"), Err(AssetError::InvalidKey { .. })));
        assert!(matches!(path("/x"), Err(AssetError::InvalidKey { .. })));
        assert!(matches!(dir("a//"), Err(AssetError::InvalidKey { .. })));
        assert!(!exists("a/../b"));
    }

    #[test]
    fn messages_name_the_key() {
        let not_found = AssetError::NotFound {
            key: "a/b.png".into(),
        };
        assert!(not_found.to_string().contains("\"a/b.png\""));
        let invalid = AssetError::InvalidKey { key: "../x".into() };
        assert!(invalid.to_string().contains("\"../x\""));
        let io = AssetError::Io {
            key: "k.bin".into(),
            source: std::io::Error::other("boom"),
        };
        assert!(io.to_string().contains("\"k.bin\""));
        assert!(std::error::Error::source(&io).is_some());
    }

    #[test]
    fn replicate_keeps_the_variant_and_text() {
        let io = AssetError::Io {
            key: "k".into(),
            source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "no"),
        };
        let copy = io.replicate();
        assert_eq!(copy.to_string(), io.to_string());
        assert!(
            matches!(copy, AssetError::Io { source, .. } if source.kind() == std::io::ErrorKind::PermissionDenied)
        );
        assert!(matches!(
            AssetError::NotBundled.replicate(),
            AssetError::NotBundled
        ));
    }
}
