//! The Android backend: assets under `frust_assets/` in the APK, read through the
//! `AAssetManager` the shell installs ([`install_android_asset_manager`]).
//!
//! `load`, `list`, `exists` and `stamp` read the APK directly; the manifest is read once, on the
//! first call after the manager is installed. `path` and `dir` extract into
//! `<frust_paths::data_dir()>/frust_assets/<stamp>/files/<key>`: exactly the file asked for, or
//! every key under the prefix. A file is written under a temporary name in its own directory and
//! renamed, and skipped when a file of the manifest's size is already there; a marker per completed
//! prefix spares a second `dir` the walk. One process-wide mutex serialises extraction, and the
//! first extraction in a process removes the directories of other stamps.
//!
//! Extraction streams: each asset is copied from the APK to its temporary file in fixed-size
//! chunks, so no asset is ever held whole in memory, and the byte count is checked against the
//! manifest before the file is renamed into place. It is blocking file I/O. On Android `path` and
//! `dir` must not be called on the UI thread the first time a file or prefix is requested; call
//! them from a background task (the facade's `spawn_blocking`, as `load_async` does) and prefer
//! the narrowest prefix. Later calls for an extracted prefix only check for the file or marker.
//!
//! The extraction logic reads the bundle through [`Source`], so it is not tied to the asset
//! manager; only the `AAssetManager` reader and the process-wide state are Android-only.

// Off Android (a host test build) only the reader-independent logic is used.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::AssetError;
use crate::manifest::Manifest;

/// The manifest's file name inside the bundle directory.
const MANIFEST: &str = "manifest.txt";
/// The directory inside the bundle (and inside a stamp directory) holding `<key>` files.
const FILES: &str = "files";
/// The directory under the app's data directory that stamp directories live in.
const EXTRACT_ROOT: &str = "frust_assets";
/// The suffix of a file being written, before it is renamed into place.
const PARTIAL_SUFFIX: &str = ".partial";
/// The start of a completed-prefix marker's file name, in the stamp directory.
const MARKER_PREFIX: &str = "dir-done-";

/// Reads files of the bundle directory: `manifest.txt` and `files/<key>`.
pub(crate) trait Source {
    /// The bytes of `relative` (a path inside the bundle directory, `/`-separated), or `None`
    /// when the bundle has no such file.
    fn read(&self, relative: &str) -> std::io::Result<Option<Vec<u8>>>;

    /// Streams the bytes of `relative` into `out` without holding the whole file, returning how
    /// many were written, or `None` (nothing written) when the bundle has no such file. Used by
    /// extraction; `read` stays the whole-file path for the manifest and `load`.
    fn copy_to(&self, relative: &str, out: &mut dyn std::io::Write)
    -> std::io::Result<Option<u64>>;
}

/// An opened bundle: its reader and parsed manifest.
pub(crate) struct Bundle<S> {
    source: S,
    manifest: Manifest,
}

impl<S: Source> Bundle<S> {
    /// Reads and parses `manifest.txt`. `NotBundled` when the bundle has none.
    pub(crate) fn open(source: S) -> Result<Self, AssetError> {
        let bytes = source
            .read(MANIFEST)
            .map_err(|source| AssetError::Io {
                key: MANIFEST.to_owned(),
                source,
            })?
            .ok_or(AssetError::NotBundled)?;
        let text = String::from_utf8(bytes).map_err(|_| AssetError::Manifest {
            reason: "it is not UTF-8".to_owned(),
        })?;
        let manifest = Manifest::parse(&text)?;
        let stamp = manifest.stamp();
        if stamp.contains(['/', '\\']) || stamp == "." || stamp == ".." {
            return Err(AssetError::Manifest {
                reason: format!("stamp {stamp:?} is not usable as a directory name"),
            });
        }
        Ok(Self { source, manifest })
    }

    /// The manifest size of `key`, or `NotFound` when it does not list it.
    fn size_of(&self, key: &str) -> Result<u64, AssetError> {
        self.manifest
            .entry(key)
            .map(|entry| entry.size)
            .ok_or_else(|| AssetError::NotFound {
                key: key.to_owned(),
            })
    }

    /// `NotFound` unless some key lies under `prefix`.
    fn check_prefix(&self, prefix: &str) -> Result<(), AssetError> {
        if self.manifest.has_under(prefix) {
            Ok(())
        } else {
            Err(AssetError::NotFound {
                key: prefix.to_owned(),
            })
        }
    }

    /// The bytes of the listed `key`, read from `files/<key>`.
    fn read_listed(&self, key: &str, size: u64) -> Result<Vec<u8>, AssetError> {
        let bytes = self
            .source
            .read(&format!("{FILES}/{key}"))
            .map_err(|source| AssetError::Io {
                key: key.to_owned(),
                source,
            })?
            .ok_or_else(|| missing(key))?;
        if bytes.len() as u64 != size {
            log::warn!(
                "asset {key:?} is {} bytes, the manifest lists {size}",
                bytes.len()
            );
        }
        Ok(bytes)
    }

    pub(crate) fn load(&self, key: &str) -> Result<Vec<u8>, AssetError> {
        let size = self.size_of(key)?;
        self.read_listed(key, size)
    }

    pub(crate) fn list(&self) -> Vec<String> {
        self.manifest.keys().map(str::to_owned).collect()
    }

    pub(crate) fn exists(&self, key: &str) -> bool {
        self.manifest.entry(key).is_some()
    }

    pub(crate) fn stamp(&self) -> &str {
        self.manifest.stamp()
    }

    /// A real file holding `key`, extracted under `extractor` when it is not already there.
    pub(crate) fn path(&self, extractor: &Extractor, key: &str) -> Result<PathBuf, AssetError> {
        let size = self.size_of(key)?;
        // Fast path, without the lock: extraction writes a temporary file and renames it into
        // place, so a regular file of the listed length at the final name is complete; a file
        // another thread is still writing only exists under the temporary name.
        let target = key_path(&extractor.stamp_dir(self.stamp()).join(FILES), key);
        if std::fs::metadata(&target).is_ok_and(|meta| meta.is_file() && meta.len() == size) {
            return Ok(target);
        }
        let mut state = extractor.lock();
        let stamp_dir = extractor.prepare(&mut state, self.stamp())?;
        self.extract(&stamp_dir, key, size)
    }

    /// A real directory holding every key under `prefix` (`""` for all), extracted under
    /// `extractor` unless a marker shows an earlier call completed it.
    pub(crate) fn dir(&self, extractor: &Extractor, prefix: &str) -> Result<PathBuf, AssetError> {
        self.check_prefix(prefix)?;
        // Fast path, without the lock: the marker is written only after every file under the
        // prefix was renamed into place.
        let fast_dir = extractor.stamp_dir(self.stamp());
        let target = key_path(&fast_dir.join(FILES), prefix);
        if fast_dir.join(marker_name(prefix)).is_file() && target.is_dir() {
            return Ok(target);
        }
        let mut state = extractor.lock();
        let stamp_dir = extractor.prepare(&mut state, self.stamp())?;
        let marker = stamp_dir.join(marker_name(prefix));
        if marker.is_file() && target.is_dir() {
            return Ok(target);
        }
        let under = |key: &&str| {
            prefix.is_empty()
                || key
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('/'))
        };
        for key in self.manifest.keys().filter(under) {
            let size = self.size_of(key)?;
            self.extract(&stamp_dir, key, size)?;
        }
        std::fs::write(&marker, b"").map_err(|source| AssetError::Io {
            key: prefix.to_owned(),
            source,
        })?;
        Ok(target)
    }

    /// Writes `key` to `<stamp_dir>/files/<key>` unless a file of `size` bytes is already there.
    /// The bytes go to a temporary name in the same directory first, then are renamed into place.
    fn extract(&self, stamp_dir: &Path, key: &str, size: u64) -> Result<PathBuf, AssetError> {
        let target = key_path(&stamp_dir.join(FILES), key);
        if std::fs::metadata(&target).is_ok_and(|meta| meta.is_file() && meta.len() == size) {
            return Ok(target);
        }
        let io = |source| AssetError::Io {
            key: key.to_owned(),
            source,
        };
        let parent = target.parent().ok_or_else(|| {
            io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the extraction path has no parent directory",
            ))
        })?;
        std::fs::create_dir_all(parent).map_err(io)?;
        let mut partial = target.clone().into_os_string();
        partial.push(PARTIAL_SUFFIX);
        let partial = PathBuf::from(partial);
        let written = self.stream_to(&partial, key, size);
        if written.is_err() {
            // Best effort: a leftover would only be replaced by the next attempt.
            let _ = std::fs::remove_file(&partial);
        }
        written?;
        if let Err(source) = std::fs::rename(&partial, &target) {
            let _ = std::fs::remove_file(&partial);
            return Err(io(source));
        }
        Ok(target)
    }

    /// Streams `files/<key>` into the new file `partial`, checks it holds `size` bytes, and syncs
    /// it. The caller removes `partial` on an error.
    fn stream_to(&self, partial: &Path, key: &str, size: u64) -> Result<(), AssetError> {
        let io = |source| AssetError::Io {
            key: key.to_owned(),
            source,
        };
        let mut file = std::fs::File::create(partial).map_err(io)?;
        let copied = self
            .source
            .copy_to(&format!("{FILES}/{key}"), &mut file)
            .map_err(io)?
            .ok_or_else(|| missing(key))?;
        if copied != size {
            return Err(io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("the APK holds {copied} bytes, the manifest lists {size}"),
            )));
        }
        file.sync_all().map_err(io)
    }
}

/// The error for a key the manifest lists but the APK lacks.
fn missing(key: &str) -> AssetError {
    AssetError::Io {
        key: key.to_owned(),
        source: std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "listed in the manifest but missing from the APK",
        ),
    }
}

/// `base/<key>`, joined component by component (`""` is `base`).
fn key_path(base: &Path, key: &str) -> PathBuf {
    let mut path = base.to_path_buf();
    path.extend(key.split('/').filter(|part| !part.is_empty()));
    path
}

/// The marker file name for a completed `dir(prefix)`: the prefix hex-encoded, so every prefix
/// maps to one flat, distinct name.
fn marker_name(prefix: &str) -> String {
    let mut name = String::from(MARKER_PREFIX);
    for byte in prefix.bytes() {
        name.push_str(&format!("{byte:02x}"));
    }
    name
}

/// Where extracted files go, and the lock that serialises extraction.
pub(crate) struct Extractor {
    /// `<data dir>/frust_assets`, holding one directory per stamp.
    root: PathBuf,
    /// Guards extraction: it is held from choosing the stamp directory to the last file renamed
    /// into place, so two calls never write the same file or race the marker; it is not held for
    /// the manifest read or key checks. `true` once the other stamps' directories were removed.
    cleaned: Mutex<bool>,
}

impl Extractor {
    pub(crate) fn new(data_dir: &Path) -> Self {
        Self {
            root: data_dir.join(EXTRACT_ROOT),
            cleaned: Mutex::new(false),
        }
    }

    /// `<root>/<stamp>`, not created.
    fn stamp_dir(&self, stamp: &str) -> PathBuf {
        self.root.join(stamp)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, bool> {
        // A panic mid-extraction leaves at worst a `.partial` file, which the next write
        // replaces: the state is still sound.
        self.cleaned
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The directory of `stamp`, created; on the first call, removes every other directory under
    /// the root (a failure there is logged, never returned).
    fn prepare(&self, cleaned: &mut bool, stamp: &str) -> Result<PathBuf, AssetError> {
        if !*cleaned {
            *cleaned = true;
            self.remove_other_stamps(stamp);
        }
        let dir = self.root.join(stamp);
        std::fs::create_dir_all(&dir).map_err(|source| AssetError::Io {
            key: String::new(),
            source,
        })?;
        Ok(dir)
    }

    fn remove_other_stamps(&self, stamp: &str) {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return;
        };
        for entry in entries.flatten() {
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if !is_dir || entry.file_name() == stamp {
                continue;
            }
            if let Err(err) = std::fs::remove_dir_all(entry.path()) {
                log::warn!(
                    "could not remove the old asset directory {}: {err}",
                    entry.path().display()
                );
            }
        }
    }
}

#[cfg(target_os = "android")]
mod apk {
    //! The `AAssetManager` reader and this process's bundle and extractor.

    use std::ffi::CString;
    use std::io::Read as _;
    use std::ptr::NonNull;
    use std::sync::OnceLock;

    use ndk::asset::AssetManager;

    use super::{Bundle, Extractor, Source};
    use crate::AssetError;

    /// The directory under the APK's assets root that holds the bundle.
    const ROOT_NAME: &str = "frust_assets";

    /// How many bytes of an asset are read from the APK at a time during extraction.
    const CHUNK: usize = 64 * 1024;

    /// The manager [`install`] received; unset until the shell installs one.
    static MANAGER: OnceLock<AssetManager> = OnceLock::new();

    /// Reads `frust_assets/<relative>` from the APK, compressed or not.
    pub(super) struct ApkSource(&'static AssetManager);

    impl Source for ApkSource {
        fn read(&self, relative: &str) -> std::io::Result<Option<Vec<u8>>> {
            let name = CString::new(format!("{ROOT_NAME}/{relative}"))
                .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidInput, err))?;
            let Some(mut asset) = self.0.open(&name) else {
                return Ok(None);
            };
            let mut bytes = Vec::with_capacity(asset.length());
            asset.read_to_end(&mut bytes)?;
            Ok(Some(bytes))
        }

        fn copy_to(
            &self,
            relative: &str,
            out: &mut dyn std::io::Write,
        ) -> std::io::Result<Option<u64>> {
            let name = CString::new(format!("{ROOT_NAME}/{relative}"))
                .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidInput, err))?;
            let Some(mut asset) = self.0.open(&name) else {
                return Ok(None);
            };
            let mut chunk = vec![0u8; CHUNK];
            let mut total = 0u64;
            loop {
                let n = asset.read(&mut chunk)?;
                if n == 0 {
                    return Ok(Some(total));
                }
                out.write_all(&chunk[..n])?;
                total += n as u64;
            }
        }
    }

    pub(super) fn install(ptr: *mut core::ffi::c_void) {
        let Some(ptr) = NonNull::new(ptr.cast::<ndk_sys::AAssetManager>()) else {
            log::error!("frust-assets: a null AAssetManager was installed; assets stay unbundled");
            return;
        };
        // SAFETY: the caller (the Android shell) passes the `AAssetManager*` that
        // `AAssetManager_fromJava` returned for a Java `AssetManager` it keeps a global
        // reference to for the process lifetime, so the pointer is valid and stays valid for as
        // long as this static holds it. `AAssetManager` is thread-safe.
        let manager = unsafe { AssetManager::from_ptr(ptr) };
        if MANAGER.set(manager).is_err() {
            log::debug!("frust-assets: an asset manager is already installed; kept the first");
        }
    }

    /// This process's bundle: `NotBundled` before the manager is installed (not cached, so a
    /// later install is seen), then opened once.
    pub(super) fn bundle() -> Result<&'static Bundle<ApkSource>, AssetError> {
        static BUNDLE: OnceLock<Result<Bundle<ApkSource>, AssetError>> = OnceLock::new();
        let manager = MANAGER.get().ok_or(AssetError::NotBundled)?;
        BUNDLE
            .get_or_init(|| Bundle::open(ApkSource(manager)))
            .as_ref()
            .map_err(AssetError::replicate)
    }

    /// This process's extractor, rooted in the app's data directory.
    pub(super) fn extractor() -> Result<&'static Extractor, AssetError> {
        static EXTRACTOR: OnceLock<Extractor> = OnceLock::new();
        if let Some(extractor) = EXTRACTOR.get() {
            return Ok(extractor);
        }
        let data_dir = frust_paths::data_dir().ok_or_else(|| AssetError::Io {
            key: String::new(),
            source: std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "the app's data directory is not known yet",
            ),
        })?;
        Ok(EXTRACTOR.get_or_init(|| Extractor::new(&data_dir)))
    }
}

/// Hands the app's `AAssetManager` (a JNI `AAssetManager*`) to the asset reader. The Android
/// shell calls this once at start-up; the pointer must stay valid for the process lifetime.
///
/// Nothing is read here: the manifest is read on the first asset call. A null pointer is logged
/// and ignored, a second call keeps the first manager, and before any call every asset operation
/// reports `NotBundled`.
#[cfg(target_os = "android")]
pub fn install_android_asset_manager(ptr: *mut core::ffi::c_void) {
    apk::install(ptr);
}

#[cfg(target_os = "android")]
pub(crate) fn load(key: &str) -> Result<Vec<u8>, AssetError> {
    apk::bundle()?.load(key)
}

#[cfg(target_os = "android")]
pub(crate) async fn load_async(key: &str) -> Result<Vec<u8>, AssetError> {
    load(key)
}

#[cfg(target_os = "android")]
pub(crate) fn list() -> Result<Vec<String>, AssetError> {
    Ok(apk::bundle()?.list())
}

#[cfg(target_os = "android")]
pub(crate) fn exists(key: &str) -> bool {
    apk::bundle().is_ok_and(|bundle| bundle.exists(key))
}

#[cfg(target_os = "android")]
pub(crate) fn path(key: &str) -> Result<PathBuf, AssetError> {
    let bundle = apk::bundle()?;
    bundle.size_of(key)?;
    bundle.path(apk::extractor()?, key)
}

#[cfg(target_os = "android")]
pub(crate) fn dir(key_prefix: &str) -> Result<PathBuf, AssetError> {
    let bundle = apk::bundle()?;
    bundle.check_prefix(key_prefix)?;
    bundle.dir(apk::extractor()?, key_prefix)
}

#[cfg(target_os = "android")]
pub(crate) fn stamp() -> Result<String, AssetError> {
    Ok(apk::bundle()?.stamp().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

    /// A bundle held in memory, counting the asset files it is asked for.
    #[derive(Clone, Default)]
    struct Fake {
        files: Arc<HashMap<String, Vec<u8>>>,
        reads: Arc<AtomicUsize>,
        copies: Arc<AtomicUsize>,
    }

    impl Fake {
        fn with(stamp: &str, assets: &[(&str, &[u8])]) -> Self {
            let mut manifest = format!("frust-assets 1 {stamp}\n");
            let mut files = HashMap::new();
            for (key, bytes) in assets {
                manifest.push_str(&format!("{}\t{key}\n", bytes.len()));
                files.insert(format!("{FILES}/{key}"), bytes.to_vec());
            }
            files.insert(MANIFEST.to_owned(), manifest.into_bytes());
            Self {
                files: Arc::new(files),
                reads: Arc::default(),
                copies: Arc::default(),
            }
        }

        /// Whole-file reads of assets (never the manifest).
        fn asset_reads(&self) -> usize {
            self.reads.load(Ordering::SeqCst)
        }

        /// Streamed copies of assets, counted when the file exists.
        fn asset_copies(&self) -> usize {
            self.copies.load(Ordering::SeqCst)
        }
    }

    impl Source for Fake {
        fn read(&self, relative: &str) -> std::io::Result<Option<Vec<u8>>> {
            if relative != MANIFEST {
                self.reads.fetch_add(1, Ordering::SeqCst);
            }
            Ok(self.files.get(relative).cloned())
        }

        fn copy_to(
            &self,
            relative: &str,
            out: &mut dyn std::io::Write,
        ) -> std::io::Result<Option<u64>> {
            let Some(bytes) = self.files.get(relative) else {
                return Ok(None);
            };
            self.copies.fetch_add(1, Ordering::SeqCst);
            // Small writes, like a chunked reader's.
            for chunk in bytes.chunks(1000) {
                out.write_all(chunk)?;
            }
            Ok(Some(bytes.len() as u64))
        }
    }

    const ASSETS: &[(&str, &[u8])] = &[
        ("a.txt", b"hello"),
        ("img/b.png", b"png"),
        ("img/_private/c.bin", b"\0\x01"),
        ("imgx", b"not a dir"),
    ];

    /// A scratch data directory under the system temp directory, removed on drop.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "frust-assets-android-{tag}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn stamp_dir(&self, stamp: &str) -> PathBuf {
            self.0.join(EXTRACT_ROOT).join(stamp)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sample(tag: &str) -> (Scratch, Fake, Bundle<Fake>, Extractor) {
        let scratch = Scratch::new(tag);
        let fake = Fake::with("s1", ASSETS);
        let bundle = Bundle::open(fake.clone()).unwrap();
        let extractor = Extractor::new(&scratch.0);
        (scratch, fake, bundle, extractor)
    }

    /// Every regular file under `dir`, relative and `/`-separated, sorted.
    fn files_under(dir: &Path) -> Vec<String> {
        fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(base, &path, out);
                } else {
                    let rel = path.strip_prefix(base).unwrap();
                    let parts: Vec<_> = rel.iter().map(|p| p.to_string_lossy()).collect();
                    out.push(parts.join("/"));
                }
            }
        }
        let mut out = Vec::new();
        if dir.is_dir() {
            walk(dir, dir, &mut out);
        }
        out.sort();
        out
    }

    #[test]
    fn load_list_exists_and_stamp_read_the_source() {
        let (_scratch, _fake, bundle, _) = sample("load");
        assert_eq!(bundle.load("a.txt").unwrap(), b"hello");
        assert_eq!(bundle.load("img/_private/c.bin").unwrap(), b"\0\x01");
        assert_eq!(
            bundle.list(),
            ["a.txt", "img/_private/c.bin", "img/b.png", "imgx"]
        );
        assert!(bundle.exists("img/b.png"));
        assert!(!bundle.exists("img"));
        assert_eq!(bundle.stamp(), "s1");
        assert!(matches!(
            bundle.load("nope"),
            Err(AssetError::NotFound { key }) if key == "nope"
        ));
    }

    #[test]
    fn a_missing_manifest_is_not_bundled_and_a_bad_one_is_refused() {
        let empty = Fake::default();
        assert!(matches!(Bundle::open(empty), Err(AssetError::NotBundled)));
        let mut files = HashMap::new();
        files.insert(MANIFEST.to_owned(), b"frust-assets 9 s\n".to_vec());
        let bad = Fake {
            files: Arc::new(files),
            reads: Arc::default(),
            copies: Arc::default(),
        };
        assert!(matches!(
            Bundle::open(bad),
            Err(AssetError::Manifest { .. })
        ));
        let slash = Fake::with("a/b", &[]);
        assert!(matches!(
            Bundle::open(slash),
            Err(AssetError::Manifest { .. })
        ));
    }

    #[test]
    fn a_listed_file_missing_from_the_apk_is_an_io_error() {
        let mut fake = Fake::with("s1", ASSETS);
        Arc::get_mut(&mut fake.files)
            .unwrap()
            .remove("files/img/b.png");
        let bundle = Bundle::open(fake).unwrap();
        assert!(matches!(
            bundle.load("img/b.png"),
            Err(AssetError::Io { .. })
        ));
    }

    #[test]
    fn path_extracts_exactly_that_file() {
        let (scratch, fake, bundle, extractor) = sample("single");
        let path = bundle.path(&extractor, "img/b.png").unwrap();
        let files = scratch.stamp_dir("s1").join(FILES);
        assert_eq!(path, files.join("img").join("b.png"));
        assert_eq!(std::fs::read(&path).unwrap(), b"png");
        assert_eq!(files_under(&files), ["img/b.png"]);
        assert_eq!(fake.asset_copies(), 1);
        assert_eq!(fake.asset_reads(), 0, "extraction never reads a whole file");
        assert!(matches!(
            bundle.path(&extractor, "img"),
            Err(AssetError::NotFound { .. })
        ));
    }

    #[test]
    fn dir_extracts_every_key_under_the_prefix() {
        let (scratch, _fake, bundle, extractor) = sample("prefix");
        let dir = bundle.dir(&extractor, "img").unwrap();
        let files = scratch.stamp_dir("s1").join(FILES);
        assert_eq!(dir, files.join("img"));
        assert_eq!(files_under(&files), ["img/_private/c.bin", "img/b.png"]);
        assert_eq!(
            std::fs::read(dir.join("_private").join("c.bin")).unwrap(),
            b"\0\x01"
        );
        let root = bundle.dir(&extractor, "").unwrap();
        assert_eq!(root, files);
        assert_eq!(
            files_under(&files),
            ["a.txt", "img/_private/c.bin", "img/b.png", "imgx"]
        );
        for prefix in ["im", "a.txt", "nope"] {
            assert!(
                matches!(bundle.dir(&extractor, prefix), Err(AssetError::NotFound { key }) if key == prefix),
                "{prefix:?}"
            );
        }
    }

    #[test]
    fn present_files_are_skipped_and_a_completed_prefix_is_not_walked_again() {
        let (_scratch, fake, bundle, extractor) = sample("skip");
        bundle.path(&extractor, "img/b.png").unwrap();
        assert_eq!(fake.asset_copies(), 1);
        bundle.path(&extractor, "img/b.png").unwrap();
        assert_eq!(fake.asset_copies(), 1, "a file of the listed size is kept");
        bundle.dir(&extractor, "img").unwrap();
        assert_eq!(fake.asset_copies(), 2, "only the missing file is read");
        bundle.dir(&extractor, "img").unwrap();
        assert_eq!(fake.asset_copies(), 2, "the marker spares the walk");
    }

    #[test]
    fn a_partial_file_is_replaced() {
        let (scratch, fake, bundle, extractor) = sample("partial");
        let target = scratch.stamp_dir("s1").join(FILES).join("a.txt");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, b"he").unwrap();
        let leftover = target.with_file_name(format!("a.txt{PARTIAL_SUFFIX}"));
        std::fs::write(&leftover, b"stale").unwrap();
        assert_eq!(bundle.path(&extractor, "a.txt").unwrap(), target);
        assert_eq!(std::fs::read(&target).unwrap(), b"hello");
        assert_eq!(fake.asset_copies(), 1);
        assert!(
            !leftover.exists(),
            "the temporary file was renamed into place"
        );
    }

    #[test]
    fn the_first_extraction_removes_other_stamps() {
        let (scratch, _fake, bundle, extractor) = sample("stamps");
        let old = scratch.stamp_dir("s0");
        std::fs::create_dir_all(old.join(FILES)).unwrap();
        std::fs::write(old.join(FILES).join("a.txt"), b"old").unwrap();
        let stray = scratch.0.join(EXTRACT_ROOT).join("note.txt");
        std::fs::write(&stray, b"kept").unwrap();
        bundle.path(&extractor, "a.txt").unwrap();
        assert!(!old.exists(), "the old stamp's directory is removed");
        assert!(stray.exists(), "only directories are removed");
        assert!(scratch.stamp_dir("s1").is_dir());

        // Only the first extraction in a process cleans: a directory appearing later stays.
        std::fs::create_dir_all(&old).unwrap();
        bundle.path(&extractor, "img/b.png").unwrap();
        assert!(old.exists());
    }

    #[test]
    fn concurrent_calls_extract_each_file_once() {
        let (scratch, fake, bundle, extractor) = sample("threads");
        std::thread::scope(|scope| {
            for n in 0..8 {
                let (bundle, extractor) = (&bundle, &extractor);
                scope.spawn(move || {
                    if n % 2 == 0 {
                        bundle.dir(extractor, "").unwrap();
                    } else {
                        bundle.path(extractor, "img/b.png").unwrap();
                    }
                });
            }
        });
        let files = scratch.stamp_dir("s1").join(FILES);
        assert_eq!(
            files_under(&files),
            ["a.txt", "img/_private/c.bin", "img/b.png", "imgx"]
        );
        assert_eq!(fake.asset_copies(), ASSETS.len(), "each file is read once");
        for (key, bytes) in ASSETS {
            assert_eq!(std::fs::read(key_path(&files, key)).unwrap(), *bytes);
        }
    }

    /// A source whose streamed length differs from what its manifest lists.
    fn lying(listed: usize, actual: usize) -> (Scratch, Bundle<Fake>, Extractor) {
        let scratch = Scratch::new("lying");
        let mut fake = Fake::with("s1", &[("big.bin", &vec![7u8; listed])]);
        Arc::get_mut(&mut fake.files)
            .unwrap()
            .insert(format!("{FILES}/big.bin"), vec![7u8; actual]);
        let bundle = Bundle::open(fake).unwrap();
        let extractor = Extractor::new(&scratch.0);
        (scratch, bundle, extractor)
    }

    #[test]
    fn a_large_file_streams_to_identical_bytes_without_a_whole_read() {
        let scratch = Scratch::new("large");
        let big: Vec<u8> = (0..300_000u32).map(|n| (n % 251) as u8).collect();
        let fake = Fake::with("s1", &[("big.bin", &big)]);
        let bundle = Bundle::open(fake.clone()).unwrap();
        let extractor = Extractor::new(&scratch.0);
        let path = bundle.path(&extractor, "big.bin").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), big);
        assert_eq!(fake.asset_copies(), 1);
        assert_eq!(fake.asset_reads(), 0);
        let files = scratch.stamp_dir("s1").join(FILES);
        assert_eq!(files_under(&files), ["big.bin"]);
    }

    #[test]
    fn a_source_with_the_wrong_length_fails_and_leaves_no_file() {
        for (listed, actual) in [(2000, 1500), (2000, 2500)] {
            let (scratch, bundle, extractor) = lying(listed, actual);
            let err = bundle.path(&extractor, "big.bin").unwrap_err();
            match err {
                AssetError::Io { key, source } => {
                    assert_eq!(key, "big.bin");
                    let text = source.to_string();
                    assert!(text.contains(&actual.to_string()), "{text}");
                    assert!(text.contains(&listed.to_string()), "{text}");
                }
                other => panic!("expected Io, got {other:?}"),
            }
            let files = scratch.stamp_dir("s1").join(FILES);
            assert_eq!(files_under(&files), Vec::<String>::new());
            let err = bundle.dir(&extractor, "").unwrap_err();
            assert!(matches!(err, AssetError::Io { .. }));
            assert_eq!(files_under(&files), Vec::<String>::new());
        }
    }

    #[test]
    fn an_extracted_path_is_returned_while_the_lock_is_held() {
        let (_scratch, fake, bundle, extractor) = sample("fast-path");
        let first = bundle.path(&extractor, "a.txt").unwrap();
        let guard = extractor.lock();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| tx.send(bundle.path(&extractor, "a.txt").unwrap()).unwrap());
            let second = rx
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("path waited on the extraction lock");
            assert_eq!(second, first);
        });
        drop(guard);
        assert_eq!(fake.asset_copies(), 1);
    }

    #[test]
    fn a_wrong_length_file_is_not_returned_by_the_fast_path() {
        let (scratch, fake, bundle, extractor) = sample("fast-wrong");
        let target = scratch.stamp_dir("s1").join(FILES).join("a.txt");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, b"he").unwrap();
        assert_eq!(bundle.path(&extractor, "a.txt").unwrap(), target);
        assert_eq!(std::fs::read(&target).unwrap(), b"hello");
        assert_eq!(fake.asset_copies(), 1);
    }

    #[test]
    fn dir_with_a_marker_skips_the_lock_and_without_one_waits() {
        let (_scratch, fake, bundle, extractor) = sample("fast-dir");
        let guard = extractor.lock();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| tx.send(bundle.dir(&extractor, "img").unwrap()).unwrap());
            assert!(
                rx.recv_timeout(std::time::Duration::from_millis(300))
                    .is_err(),
                "without a marker dir waits for the lock"
            );
            drop(guard);
            let dir = rx
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("dir extracts once the lock is free");
            assert!(dir.is_dir());
        });
        let copies = fake.asset_copies();
        let guard = extractor.lock();
        let again = std::thread::scope(|scope| {
            let handle = scope.spawn(|| bundle.dir(&extractor, "img").unwrap());
            let start = std::time::Instant::now();
            while !handle.is_finished() {
                assert!(start.elapsed().as_secs() < 10, "dir waited on the lock");
                std::thread::yield_now();
            }
            handle.join().unwrap()
        });
        drop(guard);
        assert!(again.is_dir());
        assert_eq!(fake.asset_copies(), copies);
    }

    #[test]
    fn the_first_locked_call_still_cleans_after_a_fast_path_hit() {
        let (scratch, _fake, bundle, extractor) = sample("fast-clean");
        let old = scratch.stamp_dir("s0");
        std::fs::create_dir_all(&old).unwrap();
        bundle.path(&extractor, "a.txt").unwrap();
        assert!(!old.exists());
    }

    #[test]
    fn marker_names_are_distinct_and_flat() {
        assert_eq!(marker_name(""), "dir-done-");
        assert_eq!(marker_name("a/b"), "dir-done-612f62");
        assert_ne!(marker_name("a/b"), marker_name("a_b"));
        assert!(!marker_name("x/y/z").contains('/'));
    }
}
