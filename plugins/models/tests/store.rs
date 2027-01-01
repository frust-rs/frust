use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use frust_models::{ModelId, ModelManifest, ModelSource, ModelStore, ModelsError};

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("frust-models-test-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn store(&self) -> ModelStore {
        ModelStore::with_root(self.0.join("root")).unwrap()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn id(ns: &str, name: &str, path: &str) -> ModelId {
    ModelId::new(ns, name, path).unwrap()
}

fn manifest(source: ModelSource, size: u64) -> ModelManifest {
    ModelManifest {
        source,
        size_bytes: size,
        sha256: Some("ab".repeat(32)),
        downloaded_at_unix: 1_700_000_000,
        licence: Some("apache-2.0".into()),
        verified: true,
    }
}

fn stage(store: &ModelStore, id: &ModelId, bytes: &[u8], manifest: &ModelManifest) {
    let part = store.part_path_for(id);
    fs::create_dir_all(part.parent().unwrap()).unwrap();
    fs::write(&part, bytes).unwrap();
    store.finalize_file(id, manifest).unwrap();
}

#[test]
fn layout_including_nested_path() {
    let tmp = Temp::new();
    let store = tmp.store();
    let nested = id("acme", "tiny", "onnx/model.onnx");
    let root = store.root();
    assert_eq!(
        store.path_for(&nested),
        root.join("acme")
            .join("tiny")
            .join("onnx")
            .join("model.onnx")
    );
    assert_eq!(
        store.part_path_for(&nested),
        root.join("acme/tiny/onnx/model.onnx.part")
    );
    assert_eq!(
        store.manifest_path_for(&nested),
        root.join("acme/tiny/onnx/model.onnx.frust-meta.json")
    );
    assert_eq!(nested.to_string(), "acme/tiny/onnx/model.onnx");
    assert_eq!(nested.repo_id(), "acme/tiny");
    assert_eq!(nested.file_name(), "model.onnx");
    assert_eq!(id("a", "b", "M.GGUF").extension().as_deref(), Some("gguf"));
    assert_eq!(
        ModelId::hub("acme/tiny", "x.bin").unwrap(),
        id("acme", "tiny", "x.bin")
    );
}

#[test]
fn manifest_round_trip_for_every_source() {
    let tmp = Temp::new();
    let store = tmp.store();
    let sources = [
        ModelSource::HuggingFace {
            repo: "acme/tiny".into(),
            revision: "abc123".into(),
        },
        ModelSource::Url {
            url: "https://example.com/m.bin".into(),
        },
        ModelSource::Imported {
            original_path: Some("/tmp/m.bin".into()),
        },
        ModelSource::Imported {
            original_path: None,
        },
    ];
    for (i, source) in sources.into_iter().enumerate() {
        let model = id("acme", "tiny", &format!("f{i}.bin"));
        let m = manifest(source, 3);
        stage(&store, &model, b"abc", &m);
        let got = store.get(&model).unwrap();
        assert_eq!(got.manifest.as_ref(), Some(&m));
        assert_eq!(got.size_bytes, 3);
    }
}

#[test]
fn malformed_manifest_is_no_manifest() {
    let tmp = Temp::new();
    let store = tmp.store();
    let model = id("acme", "tiny", "m.bin");
    stage(
        &store,
        &model,
        b"abc",
        &manifest(ModelSource::Url { url: "u".into() }, 3),
    );
    fs::write(store.manifest_path_for(&model), b"{ not json").unwrap();
    assert!(store.get(&model).unwrap().manifest.is_none());
}

#[test]
fn list_skips_sidecars_and_sorts() {
    let tmp = Temp::new();
    let store = tmp.store();
    let m = manifest(ModelSource::Url { url: "u".into() }, 1);
    for model in [
        id("zed", "m", "b.bin"),
        id("acme", "tiny", "onnx/model.onnx"),
        id("acme", "tiny", "a.bin"),
    ] {
        stage(&store, &model, b"x", &m);
    }
    fs::write(store.part_path_for(&id("acme", "tiny", "c.bin")), b"zz").unwrap();
    let ids: Vec<String> = store.list().iter().map(|l| l.id.to_string()).collect();
    assert_eq!(
        ids,
        [
            "acme/tiny/a.bin",
            "acme/tiny/onnx/model.onnx",
            "zed/m/b.bin"
        ]
    );
    assert_eq!(store.list_in("acme", "tiny").len(), 2);
    assert_eq!(store.total_bytes(), 3);
}

#[test]
fn remove_is_idempotent_and_prunes() {
    let tmp = Temp::new();
    let store = tmp.store();
    let model = id("acme", "tiny", "onnx/model.onnx");
    stage(
        &store,
        &model,
        b"x",
        &manifest(ModelSource::Url { url: "u".into() }, 1),
    );
    store.remove(&model).unwrap();
    store.remove(&model).unwrap();
    assert!(store.get(&model).is_none());
    assert!(!store.root().join("acme").exists());
    assert!(store.root().exists());

    let keep = id("acme", "tiny", "keep.bin");
    stage(
        &store,
        &keep,
        b"x",
        &manifest(ModelSource::Url { url: "u".into() }, 1),
    );
    store.remove(&model).unwrap();
    assert!(store.get(&keep).is_some());
}

#[test]
fn in_progress_reports_part_bytes() {
    let tmp = Temp::new();
    let store = tmp.store();
    let model = id("acme", "tiny", "big.bin");
    let part = store.part_path_for(&model);
    fs::create_dir_all(part.parent().unwrap()).unwrap();
    fs::write(&part, vec![0u8; 1234]).unwrap();
    assert_eq!(store.in_progress(), vec![(model.clone(), 1234)]);
    assert!(store.list().is_empty());
    store.remove(&model).unwrap();
    assert!(store.in_progress().is_empty());
}

#[test]
fn import_round_trip() {
    let tmp = Temp::new();
    let store = tmp.store();
    let source = tmp.0.join("src.bin");
    fs::write(&source, b"hello").unwrap();
    let model = id("local", "mine", "src.bin");
    let imported = store.import(&source, &model, Some("mit".into())).unwrap();
    assert_eq!(imported.size_bytes, 5);
    let manifest = imported.manifest.unwrap();
    assert!(!manifest.verified);
    assert_eq!(manifest.licence.as_deref(), Some("mit"));
    assert!(matches!(
        manifest.source,
        ModelSource::Imported {
            original_path: Some(_)
        }
    ));
    assert_eq!(fs::read(store.path_for(&model)).unwrap(), b"hello");
    assert!(!store.part_path_for(&model).exists());
    assert_eq!(store.get(&model).unwrap().manifest.unwrap().size_bytes, 5);
}

#[test]
fn model_id_rejects_bad_input() {
    let bad = [
        ("a", "b", "../x"),
        ("a", "b", "x/../y"),
        ("a", "b", "x//y"),
        ("a", "b", ""),
        ("a", "b", "/x"),
        ("a", "b", "x/"),
        ("a", "b", ".hidden"),
        ("a", "b", "dir/.hidden"),
        ("a", "b", "m.bin.part"),
        ("a", "b", "m.bin.frust-meta.json"),
        ("a", "b", "m.bin.part.frust-resume.json"),
        ("a", "b", "x\\y"),
        ("a", "b", "c:d"),
        ("a", "b", "x\0y"),
        ("a", "b", "x\ny"),
        ("a/b", "c", "x"),
        ("a", "b/c", "x"),
        ("", "b", "x"),
        ("..", "b", "x"),
        (".", "b", "x"),
    ];
    for (ns, name, path) in bad {
        assert!(
            matches!(
                ModelId::new(ns, name, path),
                Err(ModelsError::InvalidModelId(_))
            ),
            "{ns}/{name}/{path} should be rejected"
        );
    }
    let long = "x".repeat(600);
    assert!(ModelId::new("a", "b", long).is_err());
    assert!(ModelId::hub("norepo", "x").is_err());
}

#[test]
fn model_id_serde_is_a_string() {
    let model = id("acme", "tiny", "onnx/model.onnx");
    let json = serde_json::to_string(&model).unwrap();
    assert_eq!(json, "\"acme/tiny/onnx/model.onnx\"");
    assert_eq!(serde_json::from_str::<ModelId>(&json).unwrap(), model);
    assert!(serde_json::from_str::<ModelId>("\"a/b/../c\"").is_err());
}

#[test]
fn json_model_files_are_models_not_sidecars() {
    let tmp = Temp::new();
    let store = tmp.store();
    let src = tmp.0.join("src.json");
    fs::write(&src, b"{}").unwrap();
    let ids = [
        ModelId::hub("a/b", "tokenizer.json").unwrap(),
        ModelId::hub("a/b", "onnx/config.json").unwrap(),
        id("a", "b", "x.json"),
    ];
    for model in &ids {
        store.import(&src, model, None).unwrap();
    }
    // A sidecar and its model sit side by side when the model is named `x.json`.
    let x = &ids[2];
    assert!(store.path_for(x).is_file());
    assert!(store.manifest_path_for(x).is_file());
    assert_ne!(store.path_for(x), store.manifest_path_for(x));

    let listed = store.list();
    assert_eq!(listed.len(), 3);
    for model in &listed {
        assert!(model.manifest.is_some(), "{} lacks a manifest", model.id);
    }
    assert!(store.in_progress().is_empty());

    for model in &ids {
        fs::write(store.part_path_for(model), b"zz").unwrap();
        store.remove(model).unwrap();
        assert!(!store.path_for(model).exists());
        assert!(!store.part_path_for(model).exists());
        assert!(!store.manifest_path_for(model).exists());
    }
    assert!(store.list().is_empty());
}

#[test]
fn sidecar_suffixes_are_rejected() {
    for path in [
        "tokenizer.json.frust-meta.json",
        "onnx/m.bin.part",
        "onnx/m.bin.frust-verify.json",
    ] {
        assert!(ModelId::hub("a/b", path).is_err(), "{path}");
    }
}

#[test]
fn sidecar_suffixes_are_rejected_in_any_ascii_case() {
    for path in [
        "m.bin.PART",
        "m.bin.Part",
        "m.bin.FRUST-META.JSON",
        "m.bin.frust-meta.Json",
        "m.bin.PART.FRUST-RESUME.JSON",
        "m.bin.part.Frust-Resume.json",
        "onnx/m.bin.pArT",
    ] {
        assert!(
            matches!(
                ModelId::hub("a/b", path),
                Err(ModelsError::InvalidModelId(_))
            ),
            "{path}"
        );
    }
    for (ns, name) in [("A.PART", "b"), ("a", "B.Frust-Meta.json")] {
        assert!(ModelId::new(ns, name, "m.bin").is_err(), "{ns}/{name}");
    }
    // A component that only contains a reserved word is still a model name.
    assert!(ModelId::hub("a/b", "PART.bin").is_ok());
    assert!(ModelId::hub("a/b", "m.partial").is_ok());
}

/// A source file of `abc` in `tmp`.
fn abc_source(tmp: &Temp) -> PathBuf {
    let source = tmp.0.join("src.onnx");
    fs::write(&source, b"abc").unwrap();
    source
}

#[test]
fn import_moving_on_one_volume_consumes_the_source() {
    let tmp = Temp::new();
    let store = tmp.store();
    let source = abc_source(&tmp);
    #[cfg(unix)]
    let inode = std::os::unix::fs::MetadataExt::ino(&fs::metadata(&source).unwrap());
    let model = id("local", "mine", "m.onnx");
    let imported = store
        .import_moving(&source, &model, Some("mit".into()))
        .unwrap();
    assert!(!source.exists());
    assert!(!store.part_path_for(&model).exists());
    assert_eq!(fs::read(&imported.path).unwrap(), b"abc");
    // The same file, not a copy of it.
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::fs::MetadataExt::ino(&fs::metadata(&imported.path).unwrap()),
        inode
    );
    assert_eq!(imported.size_bytes, 3);
    assert_eq!(store.get(&model).unwrap().manifest, imported.manifest);
    let manifest = imported.manifest.unwrap();
    assert!(!manifest.verified);
    assert_eq!(manifest.size_bytes, 3);
    assert_eq!(manifest.sha256.is_some(), cfg!(feature = "hub"));
    assert_eq!(manifest.licence.as_deref(), Some("mit"));
    assert_eq!(
        manifest.source,
        ModelSource::Imported {
            original_path: source.to_str().map(str::to_owned)
        }
    );
}

#[cfg(unix)]
#[test]
fn import_moving_a_symlink_copies_and_removes_only_the_link() {
    let tmp = Temp::new();
    let store = tmp.store();
    let target = abc_source(&tmp);
    let link = tmp.0.join("link.onnx");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let model = id("local", "mine", "m.onnx");
    let imported = store.import_moving(&link, &model, None).unwrap();
    assert!(fs::symlink_metadata(&link).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"abc");
    assert!(!fs::symlink_metadata(&imported.path).unwrap().is_symlink());
    assert_eq!(fs::read(&imported.path).unwrap(), b"abc");
}

#[test]
fn import_moving_keeps_the_source_when_the_manifest_cannot_be_written() {
    let tmp = Temp::new();
    let store = tmp.store();
    let source = abc_source(&tmp);
    let model = id("local", "mine", "m.onnx");
    fs::create_dir_all(store.manifest_path_for(&model)).unwrap();
    assert!(matches!(
        store.import_moving(&source, &model, None),
        Err(ModelsError::Io(_))
    ));
    assert_eq!(fs::read(&source).unwrap(), b"abc");
    assert!(store.get(&model).is_none());
    assert!(store.in_progress().is_empty());
}

#[test]
fn import_moving_refuses_the_models_own_file_and_a_directory() {
    let tmp = Temp::new();
    let store = tmp.store();
    let model = id("local", "mine", "m.onnx");
    let stored = store.import(&abc_source(&tmp), &model, None).unwrap();
    assert!(matches!(
        store.import_moving(&stored.path, &model, None),
        Err(ModelsError::Storage(_))
    ));
    assert!(matches!(
        store.import_moving(&tmp.0, &model, None),
        Err(ModelsError::Io(_))
    ));
    assert_eq!(fs::read(&stored.path).unwrap(), b"abc");
    assert_eq!(store.get(&model).unwrap().manifest, stored.manifest);
}

/// SHA-256 of the ASCII bytes `abc`.
#[cfg(feature = "hub")]
const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

#[cfg(feature = "hub")]
#[test]
fn import_verified_moving_with_a_wrong_digest_keeps_the_source_and_stores_nothing() {
    let tmp = Temp::new();
    let store = tmp.store();
    let source = abc_source(&tmp);
    let model = id("local", "mine", "m.onnx");
    assert!(matches!(
        store.import_verified_moving(&source, &model, None, &"0".repeat(64)),
        Err(ModelsError::Hub(frust_models::HubError::Integrity { .. }))
    ));
    assert_eq!(fs::read(&source).unwrap(), b"abc");
    assert!(store.get(&model).is_none());
    assert!(!store.manifest_path_for(&model).exists());
    assert!(store.in_progress().is_empty());
}

#[cfg(feature = "hub")]
#[test]
fn import_verified_moving_with_the_right_digest_is_verified() {
    let tmp = Temp::new();
    let store = tmp.store();
    let source = abc_source(&tmp);
    let model = id("local", "mine", "m.onnx");
    let imported = store
        .import_verified_moving(&source, &model, None, &ABC.to_ascii_uppercase())
        .unwrap();
    assert!(!source.exists());
    let manifest = imported.manifest.unwrap();
    assert!(manifest.verified);
    assert_eq!(manifest.sha256.as_deref(), Some(ABC));
}
