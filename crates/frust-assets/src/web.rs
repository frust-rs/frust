//! The web backend: assets fetched from `frust_assets/` beside the page.
//!
//! The `frust` tool stages `frust_assets/manifest.txt` and `frust_assets/files/<key>` in the web
//! artifact directory. [`load_async`] fetches a file with a URL relative to the document's base
//! URL. The manifest is fetched once, on the first `load_async`, and cached: [`list`], [`exists`]
//! and [`stamp`] answer from the cache, and report `Unsupported` (or `false`) until it is there.
//! A page cannot read files synchronously, so [`load`], [`path`] and [`dir`] are `Unsupported`.
//!
//! The URL building is plain string logic with host unit tests; only the fetch itself is
//! wasm-only. The test build of this file (a `[[test]]` target rooted here) leaves the fetch out.

/// The directory beside the page that holds the bundle.
const ROOT: &str = "frust_assets";

/// The URL of the manifest, relative to the document's base URL.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn manifest_url() -> String {
    format!("{ROOT}/manifest.txt")
}

/// The URL of the asset `key` (already a valid key), relative to the document's base URL: every
/// `/`-separated component percent-encoded, so spaces, `?`, `#`, `%` and non-ASCII text survive.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn file_url(key: &str) -> String {
    let encoded: Vec<String> = key.split('/').map(encode_component).collect();
    format!("{ROOT}/files/{}", encoded.join("/"))
}

/// Percent-encodes one path component: the RFC 3986 unreserved characters stay, every other byte
/// of the UTF-8 text becomes `%XX` (uppercase hex).
fn encode_component(component: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(component.len());
    for &byte in component.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    out
}

#[cfg(all(target_arch = "wasm32", not(test)))]
pub(crate) use fetching::{dir, exists, list, load, load_async, path, stamp};

#[cfg(all(target_arch = "wasm32", not(test)))]
mod fetching {
    use std::path::PathBuf;
    use std::sync::OnceLock;

    use js_sys::Uint8Array;
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;

    use super::{file_url, manifest_url};
    use crate::AssetError;
    use crate::manifest::Manifest;

    /// The manifest, cached by the first successful `load_async`.
    static MANIFEST: OnceLock<Manifest> = OnceLock::new();

    const SYNC_UNSUPPORTED: AssetError = AssetError::Unsupported {
        what: "synchronous access on web",
    };
    const BEFORE_LOAD: AssetError = AssetError::Unsupported {
        what: "list before the first load_async on web",
    };

    pub(crate) fn load(_key: &str) -> Result<Vec<u8>, AssetError> {
        Err(SYNC_UNSUPPORTED)
    }

    pub(crate) async fn load_async(key: &str) -> Result<Vec<u8>, AssetError> {
        let manifest = manifest().await?;
        if manifest.entry(key).is_none() {
            return Err(AssetError::NotFound {
                key: key.to_owned(),
            });
        }
        match fetch(&file_url(key)).await {
            Ok(Some(bytes)) => Ok(bytes),
            Ok(None) => Err(AssetError::NotFound {
                key: key.to_owned(),
            }),
            Err(text) => Err(io_error(key, text)),
        }
    }

    pub(crate) fn list() -> Result<Vec<String>, AssetError> {
        let manifest = MANIFEST.get().ok_or(BEFORE_LOAD)?;
        Ok(manifest.keys().map(str::to_owned).collect())
    }

    /// `false` until the first `load_async` has cached the manifest.
    pub(crate) fn exists(key: &str) -> bool {
        MANIFEST
            .get()
            .is_some_and(|manifest| manifest.entry(key).is_some())
    }

    pub(crate) fn path(_key: &str) -> Result<PathBuf, AssetError> {
        Err(SYNC_UNSUPPORTED)
    }

    pub(crate) fn dir(_key_prefix: &str) -> Result<PathBuf, AssetError> {
        Err(SYNC_UNSUPPORTED)
    }

    pub(crate) fn stamp() -> Result<String, AssetError> {
        let manifest = MANIFEST.get().ok_or(BEFORE_LOAD)?;
        Ok(manifest.stamp().to_owned())
    }

    /// The cached manifest, fetched and parsed on first use.
    async fn manifest() -> Result<&'static Manifest, AssetError> {
        if let Some(manifest) = MANIFEST.get() {
            return Ok(manifest);
        }
        let bytes = match fetch(&manifest_url()).await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Err(AssetError::NotBundled),
            Err(text) => return Err(io_error("manifest.txt", text)),
        };
        let text = std::str::from_utf8(&bytes).map_err(|err| AssetError::Manifest {
            reason: format!("not UTF-8: {err}"),
        })?;
        let parsed = Manifest::parse(text)?;
        // A concurrent first load may have won; either copy is the same manifest.
        Ok(MANIFEST.get_or_init(|| parsed))
    }

    fn io_error(key: &str, text: String) -> AssetError {
        AssetError::Io {
            key: key.to_owned(),
            source: std::io::Error::other(text),
        }
    }

    /// Fetches `url` (relative to the document's base URL); `None` for a 404. Works in a window
    /// and in a worker. The error is the status or the JS error text.
    async fn fetch(url: &str) -> Result<Option<Vec<u8>>, String> {
        let global = js_sys::global();
        let promise = if let Some(window) = global.dyn_ref::<web_sys::Window>() {
            window.fetch_with_str(url)
        } else if let Some(scope) = global.dyn_ref::<web_sys::WorkerGlobalScope>() {
            scope.fetch_with_str(url)
        } else {
            return Err("no window or worker scope to fetch from".to_owned());
        };
        let response: web_sys::Response = JsFuture::from(promise)
            .await
            .map_err(js_text)?
            .dyn_into()
            .map_err(|_| "fetch did not return a Response".to_owned())?;
        if response.status() == 404 {
            return Ok(None);
        }
        if !response.ok() {
            return Err(format!("HTTP status {}", response.status()));
        }
        let buffer = JsFuture::from(response.array_buffer().map_err(js_text)?)
            .await
            .map_err(js_text)?;
        Ok(Some(Uint8Array::new(&buffer).to_vec()))
    }

    fn js_text(value: JsValue) -> String {
        if let Some(error) = value.dyn_ref::<js_sys::Error>() {
            return String::from(error.message());
        }
        value.as_string().unwrap_or_else(|| format!("{value:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_sits_beside_the_files() {
        assert_eq!(manifest_url(), "frust_assets/manifest.txt");
    }

    #[test]
    fn plain_and_nested_keys_keep_their_slashes() {
        assert_eq!(file_url("a.txt"), "frust_assets/files/a.txt");
        assert_eq!(
            file_url("images/icons/logo-1_x~y.png"),
            "frust_assets/files/images/icons/logo-1_x~y.png"
        );
    }

    #[test]
    fn spaces_and_reserved_characters_are_encoded_per_component() {
        assert_eq!(
            file_url("my docs/read me.txt"),
            "frust_assets/files/my%20docs/read%20me.txt"
        );
        assert_eq!(
            file_url("a?b/c#d/100%.txt"),
            "frust_assets/files/a%3Fb/c%23d/100%25.txt"
        );
    }

    #[test]
    fn non_ascii_keys_encode_their_utf8_bytes() {
        assert_eq!(
            file_url("café/ü.txt"),
            "frust_assets/files/caf%C3%A9/%C3%BC.txt"
        );
        assert_eq!(file_url("日本"), "frust_assets/files/%E6%97%A5%E6%9C%AC");
    }
}
