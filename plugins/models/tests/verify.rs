//! `ModelStore::verify` and its cache sidecar, through the public API.

#[cfg(feature = "hub")]
mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use frust_models::{ModelId, ModelStore, ModelsError};

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("frust-models-vf-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// A store holding `abc` as an import of `a/b/m.bin`.
    fn with_model(&self) -> (ModelStore, ModelId) {
        let store = ModelStore::with_root(self.0.join("root")).unwrap();
        let id = ModelId::new("a", "b", "m.bin").unwrap();
        fs::write(self.0.join("src.bin"), b"abc").unwrap();
        store.import(&self.0.join("src.bin"), &id, None).unwrap();
        (store, id)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Where the cache sidecar of `id` is.
fn sidecar(store: &ModelStore, id: &ModelId) -> PathBuf {
    let mut path = store.path_for(id).into_os_string();
    path.push(".frust-verify.json");
    PathBuf::from(path)
}

#[test]
fn the_cache_sidecar_is_not_a_model_and_goes_with_the_model() {
    let tmp = Temp::new();
    let (store, id) = tmp.with_model();
    fs::write(sidecar(&store, &id), b"{}").unwrap();

    let listed: Vec<String> = store.list().iter().map(|m| m.id.to_string()).collect();
    assert_eq!(listed, ["a/b/m.bin"]);
    assert_eq!(store.total_bytes(), 3);
    assert!(store.in_progress().is_empty());
    for name in ["m.bin.frust-verify.json", "m.bin.FRUST-Verify.JSON"] {
        assert!(
            matches!(
                ModelId::new("a", "b", name),
                Err(ModelsError::InvalidModelId(_))
            ),
            "{name}"
        );
    }

    store.remove(&id).unwrap();
    assert!(!sidecar(&store, &id).exists());
    assert!(!store.root().join("a").exists());
}

#[test]
fn every_replacement_of_a_model_drops_the_cache_sidecar() {
    let tmp = Temp::new();
    let (store, id) = tmp.with_model();
    let source = tmp.0.join("src.bin");
    let stale = || fs::write(sidecar(&store, &id), b"{}").unwrap();

    stale();
    store.import(&source, &id, None).unwrap();
    assert!(!sidecar(&store, &id).exists(), "import");

    stale();
    store.import_moving(&source, &id, None).unwrap();
    assert!(!sidecar(&store, &id).exists(), "import_moving");

    stale();
    let manifest = store.get(&id).unwrap().manifest.unwrap();
    fs::write(store.part_path_for(&id), b"abc").unwrap();
    store.finalize_file(&id, &manifest).unwrap();
    assert!(!sidecar(&store, &id).exists(), "finalize_file");
}

#[cfg(feature = "hub")]
mod hashing {
    use std::fs::File;
    use std::sync::Arc;
    use std::time::Duration;

    use frust_models::{
        DownloadRequest, DownloadSink, Downloader, HubClient, ModelManifest, ModelSource,
        Verification,
    };

    use super::support::http_fixture::{BLOB, Fixture, REPO};
    use super::*;

    /// SHA-256 of the ASCII bytes `abc`.
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn downloaded(tmp: &Temp) -> (ModelStore, ModelId) {
        let fx = Fixture::start();
        let store = ModelStore::with_root(tmp.0.join("root")).unwrap();
        let client = HubClient::new().unwrap().with_base_url(fx.hub.clone());
        let request: DownloadRequest = client.request_for_main(REPO, &[BLOB]).unwrap();
        let sink: DownloadSink = Arc::new(|_| {});
        Downloader::start(&client, &store, request, sink)
            .unwrap()
            .wait()
            .unwrap();
        (store, ModelId::hub(REPO, BLOB).unwrap())
    }

    fn open(store: &ModelStore, id: &ModelId) -> File {
        File::options()
            .write(true)
            .open(store.path_for(id))
            .unwrap()
    }

    /// Moves the modification time on, so that a write within one timestamp tick still shows.
    fn touch(store: &ModelStore, id: &ModelId) {
        let file = open(store, id);
        let modified = file.metadata().unwrap().modified().unwrap();
        file.set_modified(modified + Duration::from_secs(5))
            .unwrap();
    }

    #[test]
    fn a_download_verifies_and_one_flipped_byte_does_not() {
        let tmp = Temp::new();
        let (store, id) = downloaded(&tmp);
        let manifest = store.get(&id).unwrap().manifest;
        assert_eq!(store.verify(&id).unwrap(), Verification::Verified);
        assert!(sidecar(&store, &id).is_file());

        let mut bytes = fs::read(store.path_for(&id)).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        fs::write(store.path_for(&id), &bytes).unwrap();
        touch(&store, &id);
        assert_eq!(store.verify(&id).unwrap(), Verification::Mismatch);
        assert_eq!(store.verify_fresh(&id).unwrap(), Verification::Mismatch);
        assert_eq!(store.get(&id).unwrap().manifest, manifest);
    }

    /// Whether the file can be made unreadable here; it cannot for a privileged user.
    #[cfg(unix)]
    fn unreadable(store: &ModelStore, id: &ModelId) -> bool {
        use std::os::unix::fs::PermissionsExt;
        let path = store.path_for(id);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        File::open(&path).is_err()
    }

    #[cfg(unix)]
    #[test]
    fn a_cached_result_and_a_truncation_need_no_read() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = Temp::new();
        let (store, id) = tmp.with_model();
        assert_eq!(store.verify(&id).unwrap(), Verification::Verified);
        if !unreadable(&store, &id) {
            return;
        }
        assert_eq!(store.verify(&id).unwrap(), Verification::Verified);
        assert!(matches!(store.verify_fresh(&id), Err(ModelsError::Io(_))));

        let path = store.path_for(&id);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        open(&store, &id).set_len(2).unwrap();
        assert!(unreadable(&store, &id));
        assert_eq!(store.verify(&id).unwrap(), Verification::Mismatch);
        assert_eq!(store.verify_fresh(&id).unwrap(), Verification::Mismatch);
    }

    #[test]
    fn a_manifest_without_a_digest_or_no_manifest_is_unverifiable() {
        let tmp = Temp::new();
        let (store, id) = tmp.with_model();
        let manifest = ModelManifest {
            source: ModelSource::Imported {
                original_path: None,
            },
            size_bytes: 3,
            sha256: None,
            downloaded_at_unix: 0,
            licence: None,
            verified: false,
        };
        fs::write(store.part_path_for(&id), b"abc").unwrap();
        store.finalize_file(&id, &manifest).unwrap();
        assert_eq!(store.verify(&id).unwrap(), Verification::Unverifiable);
        assert!(!sidecar(&store, &id).exists());

        fs::remove_file(store.manifest_path_for(&id)).unwrap();
        assert_eq!(store.verify(&id).unwrap(), Verification::Unverifiable);
    }

    #[test]
    fn an_uppercase_manifest_digest_matches() {
        let tmp = Temp::new();
        let (store, id) = tmp.with_model();
        let mut manifest = store.get(&id).unwrap().manifest.unwrap();
        manifest.sha256 = Some(ABC.to_ascii_uppercase());
        fs::write(store.part_path_for(&id), b"abc").unwrap();
        store.finalize_file(&id, &manifest).unwrap();
        assert_eq!(store.verify(&id).unwrap(), Verification::Verified);
        assert_eq!(store.verify(&id).unwrap(), Verification::Verified);
    }

    #[test]
    fn a_replaced_model_is_hashed_again() {
        let tmp = Temp::new();
        let (store, id) = tmp.with_model();
        assert_eq!(store.verify(&id).unwrap(), Verification::Verified);
        fs::write(tmp.0.join("src.bin"), b"longer").unwrap();
        store.import(&tmp.0.join("src.bin"), &id, None).unwrap();
        assert!(!sidecar(&store, &id).exists());
        assert_eq!(store.verify(&id).unwrap(), Verification::Verified);
    }

    #[test]
    fn a_missing_model_is_not_found() {
        let tmp = Temp::new();
        let (store, id) = tmp.with_model();
        assert_eq!(store.verify(&id).unwrap(), Verification::Verified);
        // Removed behind the store's back, its sidecars left.
        fs::remove_file(store.path_for(&id)).unwrap();
        for found in [store.verify(&id), store.verify_fresh(&id)] {
            assert!(
                matches!(
                    &found,
                    Err(ModelsError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound
                ),
                "{found:?}"
            );
        }
    }
}
