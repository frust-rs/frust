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
/// Cached result of the last hash of a stored file; present only until the file is replaced.
const VERIFY_SUFFIX: &str = ".frust-verify.json";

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
pub(crate) fn hash_file(path: &Path) -> std::io::Result<String> {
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

/// The digest of the file at `path`; `None` without the `hub` feature.
fn digest_of(path: &Path) -> std::io::Result<Option<String>> {
    #[cfg(feature = "hub")]
    {
        hash_file(path).map(Some)
    }
    #[cfg(not(feature = "hub"))]
    {
        let _ = path;
        Ok(None)
    }
}

/// `expected` in lowercase, refused unless it is 64 hex characters.
#[cfg(feature = "hub")]
fn parse_digest(expected: &str) -> Result<String, ModelsError> {
    let expected = expected.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ModelsError::Storage(
            "expected sha256 must be 64 hex characters".into(),
        ));
    }
    Ok(expected)
}

/// Whether `actual` is the `expected` digest; `false` when none is expected, an error when it
/// differs.
fn check_digest(expected: Option<&str>, actual: Option<&str>) -> Result<bool, ModelsError> {
    let Some(expected) = expected else {
        return Ok(false);
    };
    let actual = actual.unwrap_or_default();
    if actual == expected {
        return Ok(true);
    }
    #[cfg(feature = "hub")]
    {
        Err(crate::error::HubError::Integrity {
            expected: expected.to_owned(),
            actual: actual.to_owned(),
        }
        .into())
    }
    #[cfg(not(feature = "hub"))]
    {
        Err(ModelsError::Unsupported(
            "digest checks need the `hub` feature".into(),
        ))
    }
}

fn imported_manifest(
    source: &Path,
    licence: Option<String>,
    size_bytes: u64,
    sha256: Option<String>,
    verified: bool,
) -> ModelManifest {
    ModelManifest {
        source: ModelSource::Imported {
            original_path: source.to_str().map(str::to_owned),
        },
        size_bytes,
        sha256,
        downloaded_at_unix: now_unix(),
        licence,
        verified,
    }
}

fn run_after_copy() {
    #[cfg(test)]
    if let Some(hook) = AFTER_COPY.with(|h| h.borrow_mut().take()) {
        hook();
    }
}

/// A rename; a parameter of the moving import so a test can stand in for another volume.
type Rename = fn(&Path, &Path) -> std::io::Result<()>;

fn rename_file(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::rename(from, to)
}

/// What changes when a file is written to or replaced, and survives a rename.
fn stamp(meta: &fs::Metadata) -> (u64, Option<SystemTime>, u64) {
    #[cfg(unix)]
    let file = std::os::unix::fs::MetadataExt::ino(meta);
    #[cfg(not(unix))]
    let file = 0;
    (meta.len(), meta.modified().ok(), file)
}

/// Flushes the file at `path` to the disk.
fn sync_file(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        // Flushing needs write access, which a copy of a read-only source does not give.
        match fs::OpenOptions::new().write(true).open(path) {
            Ok(file) => file.sync_all(),
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => Ok(()),
            Err(err) => Err(err),
        }
    }
    #[cfg(not(windows))]
    {
        fs::File::open(path)?.sync_all()
    }
}

/// A moving import's file inside the store before its manifest exists. Dropped while armed (an
/// error or a panic), it puts a renamed source back, or deletes a copy.
struct Staged<'a> {
    /// Where the file is now.
    at: PathBuf,
    /// The source it was renamed from; `None` for a copy.
    home: Option<&'a Path>,
    /// The manifest to delete, once `at` is the final path.
    manifest: Option<PathBuf>,
    armed: bool,
}

impl<'a> Staged<'a> {
    fn renamed(at: PathBuf, home: &'a Path) -> Self {
        Self {
            at,
            home: Some(home),
            manifest: None,
            armed: true,
        }
    }

    fn copied(at: PathBuf) -> Self {
        Self {
            at,
            home: None,
            manifest: None,
            armed: true,
        }
    }
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        match self.home {
            // Never over a file that appeared there meanwhile.
            Some(home) if fs::symlink_metadata(home).is_ok() => log::error!(
                "{} exists again; the file of the failed import stays at {}",
                home.display(),
                self.at.display()
            ),
            Some(home) => {
                if let Err(err) = fs::rename(&self.at, home) {
                    log::error!(
                        "cannot move {} back to {}: {err}",
                        self.at.display(),
                        home.display()
                    );
                }
            }
            None => {
                let _ = fs::remove_file(&self.at);
            }
        }
        // It would describe a file that is no longer there.
        if let Some(manifest) = &self.manifest {
            let _ = fs::remove_file(manifest);
        }
    }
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

    /// Where the cached verification of `id` lives.
    pub(crate) fn verify_path_for(&self, id: &ModelId) -> PathBuf {
        with_suffix(self.path_for(id), VERIFY_SUFFIX)
    }

    /// Deletes the resume sidecar of `id`. Missing is not an error.
    pub(crate) fn remove_resume(&self, id: &ModelId) {
        if let Err(err) = fs::remove_file(self.resume_path_for(id))
            && err.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("cannot remove resume sidecar of {}: {err}", id.path());
        }
    }

    pub(crate) fn read_manifest(&self, id: &ModelId) -> Option<ModelManifest> {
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
                if [MANIFEST_SUFFIX, RESUME_SUFFIX, VERIFY_SUFFIX]
                    .iter()
                    .any(|suffix| rel.ends_with(suffix))
                {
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

    /// Deletes the file, its partial download, its manifest and its cached verification.
    /// Missing files are not an error.
    pub fn remove(&self, id: &ModelId) -> Result<(), ModelsError> {
        for path in [
            self.path_for(id),
            self.part_path_for(id),
            self.manifest_path_for(id),
            self.resume_path_for(id),
            self.verify_path_for(id),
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
    /// [`import_moving`](Self::import_moving) and
    /// [`import_verified_moving`](Self::import_verified_moving) consume the source instead.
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
    /// [`import_verified_moving`](Self::import_verified_moving) consumes the source instead.
    #[cfg(feature = "hub")]
    pub fn import_verified(
        &self,
        source: &Path,
        id: &ModelId,
        licence: Option<String>,
        expected_sha256: &str,
    ) -> Result<LocalModel, ModelsError> {
        let expected = parse_digest(expected_sha256)?;
        let _claim = Claim::acquire(std::iter::once(self.path_for(id)))?;
        let (size_bytes, sha256) = self.copy_to_part(source, id)?;
        let actual = sha256.unwrap_or_default();
        if actual != expected {
            let _ = fs::remove_file(self.part_path_for(id));
            return Err(crate::error::HubError::Integrity { expected, actual }.into());
        }
        self.finalize_import(source, id, licence, size_bytes, Some(actual), true)
    }

    /// [`import`](Self::import) that consumes `source`: on the store's volume the file is
    /// renamed into the store, so a large model never takes its space twice. Across volumes, and
    /// for a symbolic link, it is copied and `source` removed afterwards (of a link, the link
    /// alone).
    ///
    /// `source` is removed only once the manifest is written. An error leaves `source` where it
    /// was; after a failed manifest write, no model stays stored as `id`. A source that cannot be
    /// removed after a copy is logged and left behind, and the import still succeeds. A process
    /// killed in the instant between the rename and the manifest write leaves the file in the
    /// store, as the part or as a model without a manifest.
    ///
    /// A `source` that is not a file, or is the stored or partial file of `id` itself, is
    /// refused. [`ModelsError::Busy`] as for [`import`](Self::import).
    pub fn import_moving(
        &self,
        source: &Path,
        id: &ModelId,
        licence: Option<String>,
    ) -> Result<LocalModel, ModelsError> {
        self.move_in(source, id, licence, None, rename_file)
    }

    /// [`import_verified`](Self::import_verified) that consumes `source` the way
    /// [`import_moving`](Self::import_moving) does. The digest is checked before anything is
    /// removed: on a mismatch ([`HubError::Integrity`]) `source` stays where it was.
    #[cfg(feature = "hub")]
    pub fn import_verified_moving(
        &self,
        source: &Path,
        id: &ModelId,
        licence: Option<String>,
        expected_sha256: &str,
    ) -> Result<LocalModel, ModelsError> {
        let expected = parse_digest(expected_sha256)?;
        self.move_in(source, id, licence, Some(&expected), rename_file)
    }

    /// The body of the moving imports; `expected` is a normalised digest.
    fn move_in(
        &self,
        source: &Path,
        id: &ModelId,
        licence: Option<String>,
        expected: Option<&str>,
        rename: Rename,
    ) -> Result<LocalModel, ModelsError> {
        let _claim = Claim::acquire(std::iter::once(self.path_for(id)))?;
        self.check_movable(source, id)?;
        let part = self.part_path_for(id);
        if let Some(parent) = part.parent() {
            fs::create_dir_all(parent)?;
        }
        let before = fs::symlink_metadata(source)?;
        if before.is_file() {
            // Hashed where it is: a process killed during a long hash leaves the source alone.
            let mut digest = digest_of(source)?;
            let mut verified = check_digest(expected, digest.as_deref())?;
            // A leftover part may be another name of the source; renaming onto it does nothing.
            if let Err(err) = fs::remove_file(&part)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                return Err(err.into());
            }
            self.remove_resume(id);
            match rename(source, &part) {
                Ok(()) => {
                    let staged = Staged::renamed(part.clone(), source);
                    run_after_copy();
                    let moved = fs::symlink_metadata(&part)?;
                    // Written to or replaced since it was hashed: hash what was moved.
                    if stamp(&moved) != stamp(&before) {
                        digest = digest_of(&part)?;
                        verified = check_digest(expected, digest.as_deref())?;
                    }
                    let manifest =
                        imported_manifest(source, licence, moved.len(), digest, verified);
                    return self.store_staged(id, manifest, staged);
                }
                Err(err) => log::debug!("cannot rename into the store, copying: {err}"),
            }
        }
        let (size_bytes, digest) = self.copy_to_part(source, id)?;
        let staged = Staged::copied(part.clone());
        let verified = check_digest(expected, digest.as_deref())?;
        // The copy reaches the disk before the only other one is removed.
        sync_file(&part)?;
        let manifest = imported_manifest(source, licence, size_bytes, digest, verified);
        let model = self.store_staged(id, manifest, staged)?;
        if let Err(err) = fs::remove_file(source)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!(
                "imported {id} but cannot remove {}: {err}",
                source.display()
            );
        }
        Ok(model)
    }

    /// Refuses a source that is not a file, or that the import of `id` would overwrite.
    fn check_movable(&self, source: &Path, id: &ModelId) -> Result<(), ModelsError> {
        if !fs::metadata(source)?.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the import source is not a file",
            )
            .into());
        }
        let real = fs::canonicalize(source)?;
        let own = [self.path_for(id), self.part_path_for(id)];
        if own
            .iter()
            .any(|path| fs::canonicalize(path).is_ok_and(|p| p == real))
        {
            return Err(ModelsError::Storage(
                "cannot move a model's own file onto itself".into(),
            ));
        }
        Ok(())
    }

    /// Promotes a staged file and writes its manifest; on failure `staged` undoes both. Nothing
    /// can fail once the manifest is written.
    fn store_staged(
        &self,
        id: &ModelId,
        manifest: ModelManifest,
        mut staged: Staged<'_>,
    ) -> Result<LocalModel, ModelsError> {
        let path = self.promote(id)?;
        staged.at = path.clone();
        staged.manifest = Some(self.manifest_path_for(id));
        self.write_manifest(id, &manifest)?;
        staged.armed = false;
        exclude_from_backup(&path);
        Ok(LocalModel {
            id: id.clone(),
            path,
            size_bytes: manifest.size_bytes,
            manifest: Some(manifest),
        })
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
            run_after_copy();
            let size = fs::metadata(&part)?.len();
            Ok((size, digest_of(&part)?))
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
        let manifest = imported_manifest(source, licence, size_bytes, sha256, verified);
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
        let path = self.promote(id)?;
        self.remove_resume(id);
        exclude_from_backup(&path);
        self.write_manifest(id, manifest)?;
        let size = fs::metadata(&path)?.len();
        Ok(LocalModel {
            id: id.clone(),
            path,
            size_bytes: size,
            manifest: Some(manifest.clone()),
        })
    }

    /// Renames the part file of `id` to its final name. Every path that replaces a stored file
    /// comes through here, so the cached verification of the old file is dropped first.
    fn promote(&self, id: &ModelId) -> Result<PathBuf, ModelsError> {
        let path = self.path_for(id);
        if let Err(err) = fs::remove_file(self.verify_path_for(id))
            && err.kind() != std::io::ErrorKind::NotFound
        {
            return Err(err.into());
        }
        fs::rename(self.part_path_for(id), &path)?;
        Ok(path)
    }

    fn write_manifest(&self, id: &ModelId, manifest: &ModelManifest) -> Result<(), ModelsError> {
        let json = serde_json::to_vec_pretty(manifest)
            .map_err(|err| ModelsError::Storage(format!("cannot encode manifest: {err}")))?;
        frust_paths::atomic_write(&self.manifest_path_for(id), &json)?;
        Ok(())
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
mod move_tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("frust-models-move-{}-{n}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn setup() -> (Temp, ModelStore, PathBuf, ModelId) {
        let tmp = Temp::new();
        let store = ModelStore::with_root(tmp.0.join("store")).unwrap();
        let source = tmp.0.join("source.onnx");
        fs::write(&source, b"abc").unwrap();
        (tmp, store, source, "ns/repo/m.onnx".parse().unwrap())
    }

    /// The rename of a source on another volume.
    fn other_volume(_: &Path, _: &Path) -> std::io::Result<()> {
        Err(std::io::ErrorKind::CrossesDevices.into())
    }

    const BOTH: [Rename; 2] = [rename_file, other_volume];

    fn after_staging(hook: impl FnOnce() + 'static) {
        AFTER_COPY.with(|h| *h.borrow_mut() = Some(Box::new(hook)));
    }

    /// Makes the manifest write of the next import fail: a directory takes its place.
    fn block_manifest(store: &ModelStore, id: &ModelId) {
        let manifest = store.manifest_path_for(id);
        after_staging(move || fs::create_dir_all(manifest).unwrap());
    }

    fn assert_nothing_stored(store: &ModelStore, id: &ModelId) {
        assert!(store.get(id).is_none());
        assert!(!store.part_path_for(id).exists());
    }

    #[test]
    fn a_source_that_cannot_be_renamed_is_copied_then_removed() {
        let (_tmp, store, source, id) = setup();
        let model = store
            .move_in(&source, &id, None, None, other_volume)
            .unwrap();
        assert!(!source.exists());
        assert_eq!(fs::read(&model.path).unwrap(), b"abc");
        assert_eq!(model.size_bytes, 3);
        assert_eq!(store.get(&id).unwrap().manifest, model.manifest);
        assert!(!store.part_path_for(&id).exists());
    }

    #[test]
    fn a_failure_after_staging_leaves_the_source_intact() {
        for (i, rename) in BOTH.into_iter().enumerate() {
            let (_tmp, store, source, id) = setup();
            block_manifest(&store, &id);
            let err = store.move_in(&source, &id, None, None, rename).unwrap_err();
            assert!(matches!(err, ModelsError::Io(_)), "{i}: {err:?}");
            assert_eq!(fs::read(&source).unwrap(), b"abc", "{i}");
            assert_nothing_stored(&store, &id);
        }
    }

    #[test]
    fn a_panic_after_the_rename_moves_the_source_back() {
        let (_tmp, store, source, id) = setup();
        after_staging(|| panic!("hook panics inside the import"));
        let panicked = catch_unwind(AssertUnwindSafe(|| store.import_moving(&source, &id, None)));
        assert!(panicked.is_err());
        assert_eq!(fs::read(&source).unwrap(), b"abc");
        assert_nothing_stored(&store, &id);
    }

    #[cfg(feature = "hub")]
    mod digests {
        use super::*;

        /// SHA-256 of the ASCII bytes `abc`.
        const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

        #[test]
        fn a_right_digest_is_verified_and_a_wrong_one_keeps_the_source() {
            let wrong = "0".repeat(64);
            for rename in BOTH {
                let (_tmp, store, source, id) = setup();
                let err = store
                    .move_in(&source, &id, None, Some(&wrong), rename)
                    .unwrap_err();
                assert!(
                    matches!(
                        err,
                        ModelsError::Hub(crate::error::HubError::Integrity { .. })
                    ),
                    "{err:?}"
                );
                assert_eq!(fs::read(&source).unwrap(), b"abc");
                assert_nothing_stored(&store, &id);

                let model = store
                    .move_in(&source, &id, None, Some(ABC), rename)
                    .unwrap();
                assert!(model.manifest.unwrap().verified);
                assert!(!source.exists());
            }
        }

        #[test]
        fn bytes_that_change_after_the_hash_are_hashed_again() {
            let (_tmp, store, source, id) = setup();
            let part = store.part_path_for(&id);
            after_staging(move || fs::write(part, b"changed").unwrap());
            let err = store
                .import_verified_moving(&source, &id, None, ABC)
                .unwrap_err();
            assert!(
                matches!(
                    err,
                    ModelsError::Hub(crate::error::HubError::Integrity { .. })
                ),
                "{err:?}"
            );
            assert_eq!(fs::read(&source).unwrap(), b"changed");
            assert_nothing_stored(&store, &id);
        }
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
