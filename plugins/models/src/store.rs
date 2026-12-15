//! The on-disk model store and its sidecar manifests.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::apple::exclude_from_backup;
use crate::error::ModelsError;
use crate::id::ModelId;

const PART_SUFFIX: &str = ".part";
const MANIFEST_SUFFIX: &str = ".frust-meta.json";
/// Resume sidecar of a partial download: the validator that `If-Range` needs.
const RESUME_SUFFIX: &str = ".part.frust-resume.json";

/// Final paths of every file a running download or an import owns.
static ACTIVE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Exclusive ownership of the final paths of one download or one import, released on drop
/// (and so on every return and on a panic). The `.part` and resume sidecar of a claimed path
/// belong to its holder.
pub(crate) struct Claim(Vec<PathBuf>);

impl Claim {
    /// Claims every path, or none: [`ModelsError::Busy`] when one is held or named twice.
    pub(crate) fn acquire(paths: impl Iterator<Item = PathBuf>) -> Result<Self, ModelsError> {
        let paths: Vec<PathBuf> = paths.collect();
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        for (i, path) in paths.iter().enumerate() {
            if active.contains(path) || paths[..i].contains(path) {
                return Err(ModelsError::Busy);
            }
        }
        active.extend(paths.iter().cloned());
        Ok(Self(paths))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        active.retain(|p| !self.0.contains(p));
    }
}

#[cfg(test)]
thread_local! {
    /// Runs once inside the next import on this thread, after the copy and before hashing.
    static AFTER_COPY: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Where a stored file came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum ModelSource {
    /// A file in a Hugging Face repository at a pinned revision.
    HuggingFace {
        /// `author/repo`.
        repo: String,
        /// Commit or ref the file was resolved at.
        revision: String,
    },
    /// A plain HTTPS download.
    Url {
        /// The source URL.
        url: String,
    },
    /// A file copied in from the local filesystem.
    Imported {
        /// The path it was copied from, when known.
        original_path: Option<String>,
    },
}

/// The sidecar record kept beside each stored file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelManifest {
    /// Where the file came from.
    pub source: ModelSource,
    /// Size of the stored file in bytes.
    pub size_bytes: u64,
    /// Lowercase hex SHA-256 of the file, when known.
    pub sha256: Option<String>,
    /// Seconds since the Unix epoch when the file was stored.
    pub downloaded_at_unix: u64,
    /// Licence identifier, when known.
    pub licence: Option<String>,
    /// Whether the content was checked against a published digest.
    pub verified: bool,
}

/// A model file present in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModel {
    /// Identifier of the file.
    pub id: ModelId,
    /// Absolute path of the file.
    pub path: PathBuf,
    /// Size on disk in bytes.
    pub size_bytes: u64,
    /// The sidecar manifest, when present and readable.
    pub manifest: Option<ModelManifest>,
}

/// Handle to the model directory.
#[derive(Debug, Clone)]
pub struct ModelStore {
    root: PathBuf,
}

fn with_suffix(path: PathBuf, suffix: &str) -> PathBuf {
    let mut os = path.into_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Lowercase hex SHA-256 of the file at `path`, read in chunks.
#[cfg(feature = "hub")]
fn hash_file(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    Ok(crate::download::to_hex(&hasher.finalize()))
}

impl ModelStore {
    /// Opens the store under the app data directory, creating it when missing.
    ///
    /// On Android the data directory exists only once the shell has initialised.
    pub fn open() -> Result<Self, ModelsError> {
        let base = frust_paths::data_dir().ok_or_else(|| {
            ModelsError::Storage(
                "data directory unavailable (on Android, open the store after the shell initialised)"
                    .into(),
            )
        })?;
        Self::with_root(base.join("frust-models"))
    }

    /// Opens a store rooted at `root`, creating it when missing.
    pub fn with_root(root: PathBuf) -> Result<Self, ModelsError> {
        fs::create_dir_all(&root)?;
        exclude_from_backup(&root);
        Ok(Self { root })
    }

    /// The store root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the finished file for `id` lives.
    pub fn path_for(&self, id: &ModelId) -> PathBuf {
        let mut path = self.root.join(id.namespace()).join(id.name());
        for part in id.path().split('/') {
            path.push(part);
        }
        path
    }

    /// Where a partial download of `id` lives.
    pub fn part_path_for(&self, id: &ModelId) -> PathBuf {
        with_suffix(self.path_for(id), PART_SUFFIX)
    }

    /// Where the sidecar manifest of `id` lives.
    pub fn manifest_path_for(&self, id: &ModelId) -> PathBuf {
        with_suffix(self.path_for(id), MANIFEST_SUFFIX)
    }

    /// Where the resume sidecar of `id` lives: the validator of the response that started the
    /// partial download. It is never a model, and `list` and `in_progress` skip it.
    pub(crate) fn resume_path_for(&self, id: &ModelId) -> PathBuf {
        with_suffix(self.path_for(id), RESUME_SUFFIX)
    }

    /// Deletes the resume sidecar of `id`. Missing is not an error.
    pub(crate) fn remove_resume(&self, id: &ModelId) {
        if let Err(err) = fs::remove_file(self.resume_path_for(id))
            && err.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("cannot remove resume sidecar of {}: {err}", id.path());
        }
    }

    fn read_manifest(&self, id: &ModelId) -> Option<ModelManifest> {
        let path = self.manifest_path_for(id);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
            Err(err) => {
                log::warn!("cannot read manifest {}: {err}", path.display());
                return None;
            }
        };
        match serde_json::from_slice(&bytes) {
            Ok(manifest) => Some(manifest),
            Err(err) => {
                log::warn!("ignoring malformed manifest {}: {err}", path.display());
                None
            }
        }
    }

    fn local(&self, id: ModelId, size_bytes: u64) -> LocalModel {
        LocalModel {
            path: self.path_for(&id),
            manifest: self.read_manifest(&id),
            id,
            size_bytes,
        }
    }

    /// Walks the store and calls `visit` with each file's id, size and whether it is a `.part`.
    fn walk(&self, visit: &mut dyn FnMut(ModelId, u64, bool)) {
        let mut stack = vec![self.root.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_dir() {
                    stack.push(path);
                    continue;
                }
                let Ok(rel) = path.strip_prefix(&self.root) else {
                    continue;
                };
                let Some(rel) = rel.to_str() else { continue };
                let rel = rel.replace(std::path::MAIN_SEPARATOR, "/");
                if rel.ends_with(MANIFEST_SUFFIX) || rel.ends_with(RESUME_SUFFIX) {
                    continue;
                }
                let (rel, is_part) = match rel.strip_suffix(PART_SUFFIX) {
                    Some(stripped) => (stripped, true),
                    None => (rel.as_str(), false),
                };
                if let Ok(id) = rel.parse::<ModelId>() {
                    visit(id, meta.len(), is_part);
                }
            }
        }
    }

    /// Every finished model, sorted by id.
    pub fn list(&self) -> Vec<LocalModel> {
        let mut found = Vec::new();
        self.walk(&mut |id, size, is_part| {
            if !is_part {
                found.push((id, size));
            }
        });
        found.sort();
        found
            .into_iter()
            .map(|(id, size)| self.local(id, size))
            .collect()
    }

    /// Every finished model of one repository, sorted by id.
    pub fn list_in(&self, namespace: &str, name: &str) -> Vec<LocalModel> {
        self.list()
            .into_iter()
            .filter(|m| m.id.namespace() == namespace && m.id.name() == name)
            .collect()
    }

    /// The finished model `id`, when present.
    pub fn get(&self, id: &ModelId) -> Option<LocalModel> {
        let meta = fs::metadata(self.path_for(id)).ok()?;
        meta.is_file().then(|| self.local(id.clone(), meta.len()))
    }

    /// Deletes the file, its partial download and its manifest. Missing files are not an error.
    pub fn remove(&self, id: &ModelId) -> Result<(), ModelsError> {
        for path in [
            self.path_for(id),
            self.part_path_for(id),
            self.manifest_path_for(id),
            self.resume_path_for(id),
        ] {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            }
        }
        let mut dir = self.path_for(id);
        while dir.pop() && dir != self.root && dir.starts_with(&self.root) {
            if fs::remove_dir(&dir).is_err() {
                break;
            }
        }
        Ok(())
    }

    /// Copies `source` into the store as `id` and records an `Imported` manifest.
    ///
    /// With the `hub` feature the manifest also records the SHA-256 of the copied bytes, with
    /// `verified` still `false`: nothing published was compared. Use
    /// [`import_verified`](Self::import_verified) to check a digest you hold.
    ///
    /// Fails with [`ModelsError::Busy`], touching nothing, while a download or another import
    /// targets `id`; the import holds `id` the same way until the file is stored.
    pub fn import(
        &self,
        source: &Path,
        id: &ModelId,
        licence: Option<String>,
    ) -> Result<LocalModel, ModelsError> {
        let _claim = Claim::acquire(std::iter::once(self.path_for(id)))?;
        let (size_bytes, sha256) = self.copy_to_part(source, id)?;
        self.finalize_import(source, id, licence, size_bytes, sha256, false)
    }

    /// Copies `source` into the store as `id` only when the copied bytes hash to
    /// `expected_sha256` (64 hex characters, either case), and records the digest with
    /// `verified = true`.
    ///
    /// The copy is hashed, not the source, which can change while it is read. A malformed digest
    /// is [`ModelsError::Storage`] before anything is copied. A mismatch deletes the copy, leaves
    /// any model already stored as `id` untouched, and is [`HubError::Integrity`] (the error a
    /// download with a wrong digest returns), so this method needs the `hub` feature. While a
    /// download or another import targets `id` it fails with [`ModelsError::Busy`], like
    /// [`import`](Self::import).
    #[cfg(feature = "hub")]
    pub fn import_verified(
        &self,
        source: &Path,
        id: &ModelId,
        licence: Option<String>,
        expected_sha256: &str,
    ) -> Result<LocalModel, ModelsError> {
        let expected = expected_sha256.trim().to_ascii_lowercase();
        if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ModelsError::Storage(
                "expected sha256 must be 64 hex characters".into(),
            ));
        }
        let _claim = Claim::acquire(std::iter::once(self.path_for(id)))?;
        let (size_bytes, sha256) = self.copy_to_part(source, id)?;
        let actual = sha256.unwrap_or_default();
        if actual != expected {
            let _ = fs::remove_file(self.part_path_for(id));
            return Err(crate::error::HubError::Integrity { expected, actual }.into());
        }
        self.finalize_import(source, id, licence, size_bytes, Some(actual), true)
    }

    /// Copies `source` to the part file of `id`; returns its size and, with `hub`, its digest.
    /// The caller holds the [`Claim`] on `id`.
    fn copy_to_part(
        &self,
        source: &Path,
        id: &ModelId,
    ) -> Result<(u64, Option<String>), ModelsError> {
        let part = self.part_path_for(id);
        if let Some(parent) = part.parent() {
            fs::create_dir_all(parent)?;
        }
        // An earlier download's validator describes bytes this copy replaces.
        self.remove_resume(id);
        let copied = fs::copy(source, &part).and_then(|_| {
            #[cfg(test)]
            if let Some(hook) = AFTER_COPY.with(|h| h.borrow_mut().take()) {
                hook();
            }
            let size = fs::metadata(&part)?.len();
            #[cfg(feature = "hub")]
            let digest = Some(hash_file(&part)?);
            #[cfg(not(feature = "hub"))]
            let digest = None;
            Ok((size, digest))
        });
        copied.map_err(|err| {
            let _ = fs::remove_file(&part);
            err.into()
        })
    }

    fn finalize_import(
        &self,
        source: &Path,
        id: &ModelId,
        licence: Option<String>,
        size_bytes: u64,
        sha256: Option<String>,
        verified: bool,
    ) -> Result<LocalModel, ModelsError> {
        let manifest = ModelManifest {
            source: ModelSource::Imported {
                original_path: source.to_str().map(str::to_owned),
            },
            size_bytes,
            sha256,
            downloaded_at_unix: now_unix(),
            licence,
            verified,
        };
        self.finalize_file(id, &manifest)
    }

    /// Partial downloads and their byte counts, sorted by id.
    pub fn in_progress(&self) -> Vec<(ModelId, u64)> {
        let mut found = Vec::new();
        self.walk(&mut |id, size, is_part| {
            if is_part {
                found.push((id, size));
            }
        });
        found.sort();
        found
    }

    /// Total bytes of finished models.
    pub fn total_bytes(&self) -> u64 {
        let mut total = 0;
        self.walk(&mut |_, size, is_part| {
            if !is_part {
                total += size;
            }
        });
        total
    }

    /// Promotes the partial file of `id` to its final name and writes its manifest.
    pub fn finalize_file(
        &self,
        id: &ModelId,
        manifest: &ModelManifest,
    ) -> Result<LocalModel, ModelsError> {
        let path = self.path_for(id);
        fs::rename(self.part_path_for(id), &path)?;
        self.remove_resume(id);
        exclude_from_backup(&path);
        let json = serde_json::to_vec_pretty(manifest)
            .map_err(|err| ModelsError::Storage(format!("cannot encode manifest: {err}")))?;
        frust_paths::atomic_write(&self.manifest_path_for(id), &json)?;
        let size = fs::metadata(&path)?.len();
        Ok(LocalModel {
            id: id.clone(),
            path,
            size_bytes: size,
            manifest: Some(manifest.clone()),
        })
    }
}

#[cfg(all(test, feature = "hub"))]
mod import_tests {
    use super::*;
    use crate::error::HubError;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("frust-models-import-{}-{n}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// SHA-256 of the ASCII bytes `abc`.
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn setup(content: &[u8]) -> (Temp, ModelStore, PathBuf, ModelId) {
        let tmp = Temp::new();
        let store = ModelStore::with_root(tmp.0.join("store")).unwrap();
        let source = tmp.0.join("source.onnx");
        fs::write(&source, content).unwrap();
        (tmp, store, source, "ns/repo/m.onnx".parse().unwrap())
    }

    #[test]
    fn matching_digest_is_stored_verified_in_either_case() {
        for digest in [ABC.to_owned(), ABC.to_ascii_uppercase()] {
            let (_tmp, store, source, id) = setup(b"abc");
            let model = store
                .import_verified(&source, &id, Some("mit".into()), &digest)
                .unwrap();
            let manifest = model.manifest.unwrap();
            assert_eq!(manifest.sha256.as_deref(), Some(ABC));
            assert!(manifest.verified);
            assert_eq!(manifest.licence.as_deref(), Some("mit"));
            assert_eq!(fs::read(&model.path).unwrap(), b"abc");
            assert!(store.in_progress().is_empty());
        }
    }

    #[test]
    fn mismatch_is_integrity_and_keeps_the_existing_model() {
        let (_tmp, store, source, id) = setup(b"abc");
        store.import(&source, &id, None).unwrap();
        let other = source.with_file_name("other.onnx");
        fs::write(&other, b"different").unwrap();
        let err = store.import_verified(&other, &id, None, ABC).unwrap_err();
        assert!(
            matches!(err, ModelsError::Hub(HubError::Integrity { ref expected, .. }) if expected == ABC),
            "{err:?}"
        );
        assert!(store.in_progress().is_empty());
        let kept = store.get(&id).unwrap();
        assert_eq!(fs::read(&kept.path).unwrap(), b"abc");
        assert_eq!(kept.manifest.unwrap().sha256.as_deref(), Some(ABC));
    }

    #[test]
    fn malformed_digest_is_refused_before_copying() {
        let (_tmp, store, source, id) = setup(b"abc");
        for bad in ["", "abc", &"g".repeat(64), &format!("{ABC}0")] {
            let err = store.import_verified(&source, &id, None, bad).unwrap_err();
            assert!(matches!(err, ModelsError::Storage(_)), "{bad}: {err:?}");
        }
        assert!(!store.part_path_for(&id).exists());
        assert!(store.get(&id).is_none());
    }

    #[test]
    fn plain_import_records_the_digest_but_stays_unverified() {
        let (_tmp, store, source, id) = setup(b"abc");
        let manifest = store.import(&source, &id, None).unwrap().manifest.unwrap();
        assert_eq!(manifest.sha256.as_deref(), Some(ABC));
        assert!(!manifest.verified);
    }
}

#[cfg(test)]
mod claim_tests {
    use super::*;
    use std::cell::RefCell;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("frust-models-claim-{}-{n}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn setup(content: &[u8]) -> (Temp, ModelStore, PathBuf, ModelId) {
        let tmp = Temp::new();
        let store = ModelStore::with_root(tmp.0.join("store")).unwrap();
        let source = tmp.0.join("source.onnx");
        fs::write(&source, content).unwrap();
        (tmp, store, source, "ns/repo/m.onnx".parse().unwrap())
    }

    /// Runs `hook` inside the next import on this thread, while it holds its claim.
    fn during_next_import(hook: impl FnOnce() + 'static) {
        AFTER_COPY.with(|h| *h.borrow_mut() = Some(Box::new(hook)));
    }

    fn is_free(store: &ModelStore, id: &ModelId) -> bool {
        Claim::acquire(std::iter::once(store.path_for(id))).is_ok()
    }

    #[test]
    fn a_second_import_of_one_id_during_an_import_is_busy() {
        let (_tmp, store, source, id) = setup(b"first");
        let other = source.with_file_name("other.onnx");
        fs::write(&other, b"second").unwrap();
        let inner: Rc<RefCell<Option<Result<LocalModel, ModelsError>>>> = Rc::default();
        let (s, i, out) = (store.clone(), id.clone(), inner.clone());
        during_next_import(move || {
            *out.borrow_mut() = Some(s.import(&other, &i, None));
        });
        let model = store.import(&source, &id, None).unwrap();
        assert!(
            matches!(*inner.borrow(), Some(Err(ModelsError::Busy))),
            "{:?}",
            inner.borrow()
        );
        assert_eq!(fs::read(&model.path).unwrap(), b"first");
        assert_eq!(model.size_bytes, 5);
        assert!(is_free(&store, &id));
    }

    #[test]
    fn the_claim_is_free_after_success_a_copy_error_and_a_panic() {
        let (tmp, store, source, id) = setup(b"abc");
        store.import(&source, &id, None).unwrap();
        assert!(is_free(&store, &id));

        let missing = tmp.0.join("missing.onnx");
        assert!(matches!(
            store.import(&missing, &id, None),
            Err(ModelsError::Io(_))
        ));
        assert!(is_free(&store, &id));

        during_next_import(|| panic!("hook panics inside the import"));
        let panicked = catch_unwind(AssertUnwindSafe(|| store.import(&source, &id, None)));
        assert!(panicked.is_err());
        assert!(is_free(&store, &id));
        assert_eq!(
            fs::read(store.import(&source, &id, None).unwrap().path).unwrap(),
            b"abc"
        );
    }

    #[cfg(feature = "hub")]
    #[test]
    fn the_claim_is_free_after_a_digest_mismatch() {
        let (_tmp, store, source, id) = setup(b"abc");
        let err = store
            .import_verified(&source, &id, None, &"0".repeat(64))
            .unwrap_err();
        assert!(matches!(
            err,
            ModelsError::Hub(crate::error::HubError::Integrity { .. })
        ));
        assert!(is_free(&store, &id));
    }

    #[cfg(feature = "hub")]
    #[test]
    fn a_download_started_during_an_import_is_busy() {
        use crate::download::{DownloadRequest, DownloadSink, Downloader};
        use crate::hub::HubClient;

        /// SHA-256 of the ASCII bytes `abc`.
        const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        for verified in [false, true] {
            let (_tmp, store, source, id) = setup(b"abc");
            let started: Rc<RefCell<Option<bool>>> = Rc::default();
            let (s, i, out) = (store.clone(), id.clone(), started.clone());
            during_next_import(move || {
                // Refused before any connection: nothing listens on this loopback port.
                let request =
                    DownloadRequest::from_url("http://127.0.0.1:9/m.onnx", i, None, None).unwrap();
                let sink: DownloadSink = std::sync::Arc::new(|_| {});
                let client = HubClient::new().unwrap();
                let busy = matches!(
                    Downloader::start(&client, &s, request, sink),
                    Err(ModelsError::Busy)
                );
                *out.borrow_mut() = Some(busy);
            });
            let model = if verified {
                store.import_verified(&source, &id, None, ABC).unwrap()
            } else {
                store.import(&source, &id, None).unwrap()
            };
            assert_eq!(*started.borrow(), Some(true), "verified={verified}");
            assert_eq!(fs::read(&model.path).unwrap(), b"abc");
            assert!(is_free(&store, &id));
        }
    }
}
