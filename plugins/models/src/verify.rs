//! Re-hashing a stored model against its manifest, with the result cached beside the file.

use std::fs;
use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::error::ModelsError;
use crate::hub::refuse_ui_thread;
use crate::id::ModelId;
use crate::store::{Claim, ModelStore, hash_file};

/// What [`ModelStore::verify`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Verification {
    /// The file's SHA-256 was the manifest's when it was last hashed.
    Verified,
    /// There is no digest to compare with: the manifest records none, or there is no readable
    /// manifest.
    Unverifiable,
    /// The file's size or SHA-256 differs from the manifest's.
    Mismatch,
}

/// The size of a file and when it was last modified, as seconds and nanoseconds since the Unix
/// epoch; `None` for a time that cannot be told, which is never cached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stat {
    size: u64,
    modified: Option<(u64, u32)>,
}

impl Stat {
    /// A [`io::ErrorKind::NotFound`] error when `path` is not a file.
    fn of(path: &Path) -> io::Result<Self> {
        let meta = fs::metadata(path)?;
        if !meta.is_file() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no stored model"));
        }
        let modified = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|d| (d.as_secs(), d.subsec_nanos()));
        Ok(Self {
            size: meta.len(),
            modified,
        })
    }
}

/// The cache sidecar: one hash's result and what it was true of.
#[derive(Debug, Serialize, Deserialize)]
struct Record {
    size_bytes: u64,
    modified: (u64, u32),
    /// The manifest digest the file was compared with.
    sha256: String,
    matched: bool,
}

fn outcome(matched: bool) -> Verification {
    if matched {
        Verification::Verified
    } else {
        Verification::Mismatch
    }
}

/// Hashes the file at a path; a parameter so that a test can count the reads.
type Hash<'a> = &'a dyn Fn(&Path) -> io::Result<String>;

impl ModelStore {
    /// Compares the stored file of `id` with the size and SHA-256 in its manifest.
    ///
    /// The result of a hash is cached beside the model and returned again, without reading the
    /// file, while its size, its modification time and the manifest's digest are unchanged. So
    /// [`Verification::Verified`] means that the file matched when it was last hashed: a change
    /// that keeps both size and modification time goes unseen until
    /// [`verify_fresh`](Self::verify_fresh). A size that differs from the manifest's is
    /// [`Verification::Mismatch`] without hashing. The manifest is not changed.
    ///
    /// A download that finds the file already stored trusts the manifest and does not hash, so
    /// a caller that needs certainty calls this after the download reports completion.
    ///
    /// Blocks for a time proportional to the file size when it hashes, and cannot be cancelled.
    /// While it hashes it holds `id` as an import does: a download or an import of `id` is then
    /// [`ModelsError::Busy`], and so is this call while one of those, or another hash of `id`,
    /// is running.
    ///
    /// A model that is not stored is [`ModelsError::Io`] of kind `NotFound`. On the UI thread
    /// of Android, iOS and macOS the call fails with [`ModelsError::UiThread`].
    pub fn verify(&self, id: &ModelId) -> Result<Verification, ModelsError> {
        self.verify_with(id, true, &hash_file)
    }

    /// [`verify`](Self::verify) that ignores the cached result, hashes the file again and
    /// caches what it finds.
    pub fn verify_fresh(&self, id: &ModelId) -> Result<Verification, ModelsError> {
        self.verify_with(id, false, &hash_file)
    }

    fn verify_with(
        &self,
        id: &ModelId,
        use_cache: bool,
        hash: Hash<'_>,
    ) -> Result<Verification, ModelsError> {
        refuse_ui_thread()?;
        let path = self.path_for(id);
        // A cached result needs no claim: it names the file and the digest it holds for.
        if use_cache && let Some(found) = self.cached(id) {
            return Ok(found);
        }
        // No download or import can replace the file or its manifest while this is held.
        let _claim = Claim::acquire(std::iter::once(path.clone()))?;
        let before = Stat::of(&path)?;
        let Some(manifest) = self.read_manifest(id) else {
            return Ok(Verification::Unverifiable);
        };
        if manifest.size_bytes != before.size {
            return Ok(Verification::Mismatch);
        }
        let Some(expected) = manifest.sha256 else {
            return Ok(Verification::Unverifiable);
        };
        let expected = expected.to_ascii_lowercase();
        let matched = hash(&path)? == expected;
        // Not kept for a file that was written to or removed during the hash.
        if let Some(modified) = before.modified
            && Stat::of(&path).is_ok_and(|after| after == before)
        {
            self.cache(
                id,
                &Record {
                    size_bytes: before.size,
                    modified,
                    sha256: expected,
                    matched,
                },
            );
        }
        Ok(outcome(matched))
    }

    /// The cached result, when it still describes the file and the manifest of `id`.
    fn cached(&self, id: &ModelId) -> Option<Verification> {
        let bytes = fs::read(self.verify_path_for(id)).ok()?;
        let record: Record = serde_json::from_slice(&bytes).ok()?;
        let stat = Stat::of(&self.path_for(id)).ok()?;
        let manifest = self.read_manifest(id)?;
        let current = record.size_bytes == stat.size
            && Some(record.modified) == stat.modified
            && manifest.size_bytes == stat.size
            && manifest
                .sha256
                .is_some_and(|d| d.eq_ignore_ascii_case(&record.sha256));
        current.then(|| outcome(record.matched))
    }

    /// Writes the cache sidecar. Best effort: without it the next call hashes again.
    fn cache(&self, id: &ModelId, record: &Record) {
        let written = serde_json::to_vec(record)
            .map_err(io::Error::from)
            .and_then(|json| frust_paths::atomic_write(&self.verify_path_for(id), &json));
        if let Err(err) = written {
            log::warn!("cannot cache the verification of {id}: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::fs::File;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct Temp(PathBuf);

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A store holding `abc` as an import, and the number of times it has been hashed.
    struct Fixture {
        tmp: Temp,
        store: ModelStore,
        id: ModelId,
        reads: Cell<usize>,
    }

    impl Fixture {
        fn new() -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let tmp = Temp(
                std::env::temp_dir()
                    .join(format!("frust-models-verify-{}-{n}", std::process::id())),
            );
            fs::create_dir_all(&tmp.0).unwrap();
            let store = ModelStore::with_root(tmp.0.join("store")).unwrap();
            let id: ModelId = "ns/repo/m.onnx".parse().unwrap();
            let source = tmp.0.join("source.onnx");
            fs::write(&source, b"abc").unwrap();
            store.import(&source, &id, None).unwrap();
            Self {
                tmp,
                store,
                id,
                reads: Cell::new(0),
            }
        }

        fn check(&self, use_cache: bool) -> Result<Verification, ModelsError> {
            self.store.verify_with(&self.id, use_cache, &|path| {
                self.reads.set(self.reads.get() + 1);
                hash_file(path)
            })
        }

        fn model(&self) -> File {
            File::options()
                .write(true)
                .open(self.store.path_for(&self.id))
                .unwrap()
        }

        fn modified(&self) -> SystemTime {
            self.model().metadata().unwrap().modified().unwrap()
        }

        /// Replaces the bytes and keeps the modification time.
        fn overwrite_unseen(&self, bytes: &[u8]) {
            let modified = self.modified();
            fs::write(self.store.path_for(&self.id), bytes).unwrap();
            self.model().set_modified(modified).unwrap();
        }

        fn touch(&self) {
            let later = self.modified() + Duration::from_secs(5);
            self.model().set_modified(later).unwrap();
        }
    }

    #[test]
    fn an_unchanged_file_is_read_once() {
        let fx = Fixture::new();
        for _ in 0..3 {
            assert_eq!(fx.check(true).unwrap(), Verification::Verified);
        }
        assert_eq!(fx.reads.get(), 1);
    }

    #[test]
    fn a_new_modification_time_is_hashed_again() {
        let fx = Fixture::new();
        assert_eq!(fx.check(true).unwrap(), Verification::Verified);
        fx.touch();
        assert_eq!(fx.check(true).unwrap(), Verification::Verified);
        assert_eq!(fx.check(true).unwrap(), Verification::Verified);
        assert_eq!(fx.reads.get(), 2);
    }

    #[test]
    fn a_fresh_check_always_reads_and_replaces_the_cache() {
        let fx = Fixture::new();
        assert_eq!(fx.check(true).unwrap(), Verification::Verified);
        fx.overwrite_unseen(b"abd");
        assert_eq!(fx.check(true).unwrap(), Verification::Verified);
        assert_eq!(fx.reads.get(), 1);
        assert_eq!(fx.check(false).unwrap(), Verification::Mismatch);
        assert_eq!(fx.check(false).unwrap(), Verification::Mismatch);
        assert_eq!(fx.reads.get(), 3);
        // A mismatch is cached like a match.
        assert_eq!(fx.check(true).unwrap(), Verification::Mismatch);
        assert_eq!(fx.reads.get(), 3);
    }

    #[test]
    fn a_size_difference_is_not_read() {
        let fx = Fixture::new();
        assert_eq!(fx.check(true).unwrap(), Verification::Verified);
        fx.model().set_len(2).unwrap();
        assert_eq!(fx.check(true).unwrap(), Verification::Mismatch);
        assert_eq!(fx.check(false).unwrap(), Verification::Mismatch);
        assert_eq!(fx.reads.get(), 1);
    }

    #[test]
    fn a_changed_manifest_digest_is_not_answered_from_the_cache() {
        let fx = Fixture::new();
        assert_eq!(fx.check(true).unwrap(), Verification::Verified);
        let mut manifest = fx.store.get(&fx.id).unwrap().manifest.unwrap();
        manifest.sha256 = Some("0".repeat(64));
        let json = serde_json::to_vec(&manifest).unwrap();
        fs::write(fx.store.manifest_path_for(&fx.id), json).unwrap();
        assert_eq!(fx.check(true).unwrap(), Verification::Mismatch);
        assert_eq!(fx.reads.get(), 2);
    }

    #[test]
    fn a_file_written_during_the_hash_is_not_cached() {
        let fx = Fixture::new();
        let found = fx.store.verify_with(&fx.id, true, &|path| {
            let digest = hash_file(path);
            fx.touch();
            digest
        });
        assert_eq!(found.unwrap(), Verification::Verified);
        assert!(!fx.store.verify_path_for(&fx.id).exists());
    }

    #[test]
    fn hashing_holds_the_id_and_a_cached_result_does_not_need_it() {
        let fx = Fixture::new();
        let source = fx.tmp.0.join("source.onnx");
        let found = fx.store.verify_with(&fx.id, true, &|path| {
            assert!(matches!(
                fx.store.import(&source, &fx.id, None),
                Err(ModelsError::Busy)
            ));
            hash_file(path)
        });
        assert_eq!(found.unwrap(), Verification::Verified);
        let _held = Claim::acquire(std::iter::once(fx.store.path_for(&fx.id))).unwrap();
        assert_eq!(fx.check(true).unwrap(), Verification::Verified);
        assert!(matches!(fx.check(false), Err(ModelsError::Busy)));
        assert_eq!(fx.reads.get(), 0);
    }
}
