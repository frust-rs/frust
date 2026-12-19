//! The file-based backend for iOS, macOS, Linux and Windows: a `frust_assets` directory found
//! relative to the executable (or, in a development run, named by `FRUST_ASSET_DIR`).
//!
//! [`locate`] is a pure function of the executable path, the target, the optional environment
//! directory and a file-existence predicate, so every platform's layout is tested on any host.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::AssetError;
use crate::manifest::Manifest;

/// The bundle directory's name.
const ROOT_NAME: &str = "frust_assets";
/// The manifest's file name inside the bundle directory.
const MANIFEST: &str = "manifest.txt";
/// The directory inside the bundle that holds `<key>` files.
const FILES: &str = "files";

/// Environment variable naming a development run's asset directory. Read on macOS, Linux and
/// Windows only, and only with the `dev-asset-dir` feature.
#[cfg(feature = "dev-asset-dir")]
const ASSET_DIR_ENV: &str = "FRUST_ASSET_DIR";

/// The platform layouts [`locate`] knows about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Android,
    Ios,
    Macos,
    /// Linux and every other Unix.
    Unix,
    Windows,
    /// wasm and any other target: no file bundle.
    Other,
}

impl Target {
    /// The layout of the target this crate was compiled for.
    const fn current() -> Self {
        if cfg!(target_os = "android") {
            Self::Android
        } else if cfg!(target_os = "ios") {
            Self::Ios
        } else if cfg!(target_os = "macos") {
            Self::Macos
        } else if cfg!(windows) {
            Self::Windows
        } else if cfg!(all(unix, not(target_arch = "wasm32"))) {
            Self::Unix
        } else {
            Self::Other
        }
    }
}

/// The bundle directory for `target`: the first candidate whose `manifest.txt` exists.
///
/// On macOS, Linux and Windows an absolute `env_dir` (the development-run directory; the caller
/// passes `None` where the variable is not read) is tried before the bundle beside `exe`. A
/// relative or empty `env_dir` is ignored, and iOS never uses one. Linux then tries
/// `<exe dir>/data/frust_assets` and, for a `.deb` install, `<exe dir>/../lib/<exe file name>/
/// frust_assets` (skipped when the file name is not UTF-8). `NotBundled` when no candidate holds a
/// manifest, and always on Android and other targets.
pub(crate) fn locate(
    target: Target,
    exe: &Path,
    env_dir: Option<&Path>,
    exists: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, AssetError> {
    if let Some(dir) = env_dir.filter(|dir| !dir.is_absolute()) {
        log::debug!("ignoring asset directory {dir:?}: not an absolute path");
    }
    let env_dir = env_dir.filter(|dir| dir.is_absolute());
    let found = |root: PathBuf| exists(&root.join(MANIFEST)).then_some(root);
    let from_env = || env_dir.and_then(|dir| found(dir.to_path_buf()));
    let exe_dir = exe.parent().ok_or(AssetError::NotBundled)?;
    let root = match target {
        Target::Ios => found(exe_dir.join(ROOT_NAME)),
        Target::Macos => {
            from_env().or_else(|| found(exe_dir.join("..").join("Resources").join(ROOT_NAME)))
        }
        Target::Unix => from_env()
            .or_else(|| found(exe_dir.join("data").join(ROOT_NAME)))
            .or_else(|| {
                let exe_name = exe.file_name()?.to_str()?;
                found(
                    exe_dir
                        .join("..")
                        .join("lib")
                        .join(exe_name)
                        .join(ROOT_NAME),
                )
            }),
        Target::Windows => from_env().or_else(|| found(exe_dir.join("data").join(ROOT_NAME))),
        Target::Android | Target::Other => None,
    };
    root.ok_or(AssetError::NotBundled)
}

/// The development-run asset directory for `target`, read through `lookup`: the value of
/// [`ASSET_DIR_ENV`] on macOS, Linux and Windows, never looked up anywhere else. An empty value
/// reads as unset. Exists only with the `dev-asset-dir` feature.
#[cfg(feature = "dev-asset-dir")]
fn dev_asset_dir(
    target: Target,
    lookup: &dyn Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    match target {
        Target::Macos | Target::Unix | Target::Windows => lookup(ASSET_DIR_ENV)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from),
        Target::Android | Target::Ios | Target::Other => None,
    }
}

/// The environment directory this process passes to [`locate`]: `None` without the
/// `dev-asset-dir` feature, which compiles no environment read at all.
fn process_env_dir(target: Target) -> Option<PathBuf> {
    #[cfg(feature = "dev-asset-dir")]
    {
        dev_asset_dir(target, &|key| std::env::var_os(key))
    }
    #[cfg(not(feature = "dev-asset-dir"))]
    {
        let _ = target;
        None
    }
}

/// An opened bundle directory: its root and parsed manifest.
#[derive(Debug)]
pub(crate) struct Bundle {
    root: PathBuf,
    manifest: Manifest,
}

impl Bundle {
    /// Reads and parses `<root>/manifest.txt`. `NotBundled` when it does not exist.
    pub(crate) fn open(root: &Path) -> Result<Self, AssetError> {
        let text = std::fs::read_to_string(root.join(MANIFEST)).map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound {
                AssetError::NotBundled
            } else {
                AssetError::Io {
                    key: MANIFEST.to_owned(),
                    source,
                }
            }
        })?;
        Ok(Self {
            root: root.to_path_buf(),
            manifest: Manifest::parse(&text)?,
        })
    }

    /// `<root>/files/<key>`, joined component by component.
    fn file_path(&self, key: &str) -> PathBuf {
        let mut path = self.root.join(FILES);
        path.extend(key.split('/').filter(|part| !part.is_empty()));
        path
    }

    /// `NotFound` unless `key` is valid and listed.
    fn listed(&self, key: &str) -> Result<(), AssetError> {
        crate::check_key(key)?;
        self.manifest
            .entry(key)
            .map(|_| ())
            .ok_or_else(|| AssetError::NotFound {
                key: key.to_owned(),
            })
    }

    pub(crate) fn load(&self, key: &str) -> Result<Vec<u8>, AssetError> {
        self.listed(key)?;
        let bytes = std::fs::read(self.file_path(key)).map_err(|source| AssetError::Io {
            key: key.to_owned(),
            source,
        })?;
        let listed = self.manifest.entry(key).map(|entry| entry.size);
        if listed != Some(bytes.len() as u64) {
            log::warn!(
                "asset {key:?} is {} bytes, the manifest lists {listed:?}",
                bytes.len()
            );
        }
        Ok(bytes)
    }

    pub(crate) fn list(&self) -> Vec<String> {
        self.manifest.keys().map(str::to_owned).collect()
    }

    pub(crate) fn exists(&self, key: &str) -> bool {
        self.listed(key).is_ok()
    }

    pub(crate) fn path(&self, key: &str) -> Result<PathBuf, AssetError> {
        self.listed(key)?;
        let path = self.file_path(key);
        if path.is_file() {
            Ok(path)
        } else {
            Err(missing(key))
        }
    }

    pub(crate) fn dir(&self, key_prefix: &str) -> Result<PathBuf, AssetError> {
        let prefix = crate::dir_prefix(key_prefix)?;
        if !self.manifest.has_under(prefix) {
            return Err(AssetError::NotFound {
                key: key_prefix.to_owned(),
            });
        }
        let dir = self.file_path(prefix);
        if dir.is_dir() {
            Ok(dir)
        } else {
            Err(missing(key_prefix))
        }
    }

    pub(crate) fn stamp(&self) -> &str {
        self.manifest.stamp()
    }
}

/// The error for a key the manifest lists but the bundle directory lacks.
fn missing(key: &str) -> AssetError {
    AssetError::Io {
        key: key.to_owned(),
        source: std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "listed in the manifest but missing from the bundle",
        ),
    }
}

/// This process's bundle, located and opened once.
fn bundle() -> Result<&'static Bundle, AssetError> {
    static BUNDLE: OnceLock<Result<Bundle, AssetError>> = OnceLock::new();
    BUNDLE
        .get_or_init(|| {
            let target = Target::current();
            let exe = std::env::current_exe().map_err(|_| AssetError::NotBundled)?;
            let env_dir = process_env_dir(target);
            let root = locate(target, &exe, env_dir.as_deref(), &|path| path.is_file())?;
            Bundle::open(&root)
        })
        .as_ref()
        .map_err(AssetError::replicate)
}

pub(crate) fn load(key: &str) -> Result<Vec<u8>, AssetError> {
    bundle()?.load(key)
}

pub(crate) async fn load_async(key: &str) -> Result<Vec<u8>, AssetError> {
    load(key)
}

pub(crate) fn list() -> Result<Vec<String>, AssetError> {
    Ok(bundle()?.list())
}

pub(crate) fn exists(key: &str) -> bool {
    bundle().is_ok_and(|bundle| bundle.exists(key))
}

pub(crate) fn path(key: &str) -> Result<PathBuf, AssetError> {
    bundle()?.path(key)
}

pub(crate) fn dir(key_prefix: &str) -> Result<PathBuf, AssetError> {
    bundle()?.dir(key_prefix)
}

pub(crate) fn stamp() -> Result<String, AssetError> {
    Ok(bundle()?.stamp().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An absolute directory on every host (`/env` is not absolute on Windows). Only a path:
    /// nothing is created there.
    fn env_dir() -> PathBuf {
        std::env::temp_dir().join("frust-assets-env")
    }

    fn present<'a>(files: &'a [PathBuf]) -> impl Fn(&Path) -> bool + 'a {
        move |path| files.iter().any(|f| path == f)
    }

    /// Each desktop layout: the target, its executable and the bundle root beside it.
    fn desktop_layouts() -> [(Target, &'static str, &'static str); 3] {
        [
            (
                Target::Macos,
                "/A.app/Contents/MacOS/A",
                "/A.app/Contents/MacOS/../Resources/frust_assets",
            ),
            (Target::Unix, "/opt/app/app", "/opt/app/data/frust_assets"),
            (
                Target::Windows,
                "/opt/app/app.exe",
                "/opt/app/data/frust_assets",
            ),
        ]
    }

    fn manifest_of(root: impl AsRef<Path>) -> PathBuf {
        root.as_ref().join(MANIFEST)
    }

    #[test]
    fn ios_finds_the_bundle_beside_the_executable() {
        let exe = Path::new("/var/app/Demo.app/Demo");
        let root = PathBuf::from("/var/app/Demo.app/frust_assets");
        let files = [manifest_of(&root)];
        let got = locate(Target::Ios, exe, None, &present(&files));
        assert_eq!(got.unwrap(), root);
    }

    #[test]
    fn each_desktop_layout_finds_its_bundle() {
        for (target, exe, root) in desktop_layouts() {
            let files = [manifest_of(root)];
            let got = locate(target, Path::new(exe), None, &present(&files));
            assert_eq!(got.unwrap(), PathBuf::from(root), "{target:?}");
        }
    }

    #[test]
    fn a_missing_bundle_is_not_bundled_on_every_target() {
        let env = env_dir();
        for target in [
            Target::Ios,
            Target::Macos,
            Target::Unix,
            Target::Windows,
            Target::Android,
            Target::Other,
        ] {
            let got = locate(target, Path::new("/opt/app/app"), Some(&env), &|_| false);
            assert!(matches!(got, Err(AssetError::NotBundled)), "{target:?}");
        }
    }

    #[test]
    fn a_directory_without_a_manifest_is_not_a_bundle() {
        let exe = Path::new("/opt/app/app");
        let only_dir = |path: &Path| path == Path::new("/opt/app/data/frust_assets");
        let got = locate(Target::Unix, exe, None, &only_dir);
        assert!(matches!(got, Err(AssetError::NotBundled)));
    }

    #[test]
    fn android_and_other_targets_have_no_file_bundle() {
        for target in [Target::Android, Target::Other] {
            let got = locate(target, Path::new("/x/app"), None, &|_| true);
            assert!(matches!(got, Err(AssetError::NotBundled)), "{target:?}");
        }
    }

    #[test]
    fn an_executable_without_a_parent_is_not_bundled() {
        let got = locate(Target::Unix, Path::new("/"), None, &|_| true);
        assert!(matches!(got, Err(AssetError::NotBundled)));
    }

    /// The `.deb` layout: `/usr/bin/<exe>` with its assets in `/usr/lib/<exe>/frust_assets`.
    const DEB_EXE: &str = "/usr/bin/demo";
    const DEB_DATA: &str = "/usr/bin/data/frust_assets";
    const DEB_LIB: &str = "/usr/bin/../lib/demo/frust_assets";

    #[test]
    fn linux_finds_the_bundle_in_data_when_only_there() {
        let files = [manifest_of(DEB_DATA)];
        let got = locate(Target::Unix, Path::new(DEB_EXE), None, &present(&files));
        assert_eq!(got.unwrap(), PathBuf::from(DEB_DATA));
    }

    #[test]
    fn linux_finds_the_per_app_lib_directory_when_only_there() {
        let files = [manifest_of(DEB_LIB)];
        let got = locate(Target::Unix, Path::new(DEB_EXE), None, &present(&files));
        assert_eq!(got.unwrap(), PathBuf::from(DEB_LIB));
    }

    #[test]
    fn linux_prefers_data_over_the_per_app_lib_directory() {
        let files = [manifest_of(DEB_LIB), manifest_of(DEB_DATA)];
        let got = locate(Target::Unix, Path::new(DEB_EXE), None, &present(&files));
        assert_eq!(got.unwrap(), PathBuf::from(DEB_DATA));
    }

    #[test]
    fn linux_with_neither_directory_is_not_bundled() {
        let got = locate(Target::Unix, Path::new(DEB_EXE), None, &|_| false);
        assert!(matches!(got, Err(AssetError::NotBundled)));
    }

    #[test]
    fn the_per_app_lib_directory_is_linux_only() {
        let exe = Path::new("/usr/bin/demo");
        let files = [manifest_of(DEB_LIB)];
        for target in [Target::Windows, Target::Macos] {
            let got = locate(target, exe, None, &present(&files));
            assert!(matches!(got, Err(AssetError::NotBundled)), "{target:?}");
        }
    }

    #[test]
    fn linux_without_an_executable_file_name_does_not_panic() {
        for exe in ["/usr/bin/..", "/usr/bin/.", "/"] {
            let got = locate(Target::Unix, Path::new(exe), None, &|_| false);
            assert!(matches!(got, Err(AssetError::NotBundled)), "{exe:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn linux_skips_the_lib_directory_for_a_non_utf8_executable_name() {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::OsStr::from_bytes(b"demo\xff");
        let exe = Path::new("/usr/bin").join(name);
        let lib = Path::new("/usr/bin/../lib").join(name).join(ROOT_NAME);
        let files = [manifest_of(&lib)];
        let got = locate(Target::Unix, &exe, None, &present(&files));
        assert!(matches!(got, Err(AssetError::NotBundled)));
    }

    #[test]
    fn on_desktop_an_absolute_environment_directory_comes_first() {
        let env = env_dir();
        for (target, exe, root) in desktop_layouts() {
            let exe = Path::new(exe);
            let both = [manifest_of(&env), manifest_of(root)];
            let got = locate(target, exe, Some(&env), &present(&both));
            assert_eq!(got.unwrap(), env, "{target:?}");
            let got = locate(target, exe, None, &present(&both));
            assert_eq!(got.unwrap(), PathBuf::from(root), "{target:?}");
            let bundle_only = [manifest_of(root)];
            let got = locate(target, exe, Some(&env), &present(&bundle_only));
            assert_eq!(got.unwrap(), PathBuf::from(root), "{target:?}: falls back");
            let env_only = [manifest_of(&env)];
            let got = locate(target, exe, Some(&env), &present(&env_only));
            assert_eq!(got.unwrap(), env, "{target:?}: the environment alone");
        }
    }

    #[test]
    fn a_relative_or_empty_environment_directory_is_ignored() {
        for (target, exe, root) in desktop_layouts() {
            for dir in ["env", "./env", ""] {
                let files = [manifest_of(dir), manifest_of(root)];
                let got = locate(
                    target,
                    Path::new(exe),
                    Some(Path::new(dir)),
                    &present(&files),
                );
                assert_eq!(got.unwrap(), PathBuf::from(root), "{target:?} {dir:?}");
                let files = [manifest_of(dir)];
                let got = locate(
                    target,
                    Path::new(exe),
                    Some(Path::new(dir)),
                    &present(&files),
                );
                assert!(
                    matches!(got, Err(AssetError::NotBundled)),
                    "{target:?} {dir:?}"
                );
            }
        }
    }

    #[test]
    fn ios_ignores_an_environment_directory() {
        let env = env_dir();
        let files = [manifest_of(&env)];
        let got = locate(
            Target::Ios,
            Path::new("/app/Demo"),
            Some(&env),
            &present(&files),
        );
        assert!(matches!(got, Err(AssetError::NotBundled)));
    }

    /// Without the feature no environment variable is read: the process passes no directory.
    #[cfg(not(feature = "dev-asset-dir"))]
    #[test]
    fn without_the_feature_no_environment_directory_is_passed() {
        for target in [
            Target::Ios,
            Target::Macos,
            Target::Unix,
            Target::Windows,
            Target::Android,
            Target::Other,
        ] {
            assert_eq!(process_env_dir(target), None, "{target:?}");
        }
    }

    /// With the feature, the variable is looked up on the three desktop targets only, an empty
    /// value reads as unset, and the absolute value it yields wins over the bundle.
    #[cfg(feature = "dev-asset-dir")]
    #[test]
    fn with_the_feature_an_absolute_variable_wins_on_desktop() {
        let value = env_dir().into_os_string();
        let lookup = |key: &str| {
            assert_eq!(key, ASSET_DIR_ENV);
            Some(value.clone())
        };
        for (target, exe, root) in desktop_layouts() {
            let dir = dev_asset_dir(target, &lookup);
            assert_eq!(dir, Some(env_dir()), "{target:?}");
            let files = [manifest_of(env_dir()), manifest_of(root)];
            let got = locate(target, Path::new(exe), dir.as_deref(), &present(&files));
            assert_eq!(got.unwrap(), env_dir(), "{target:?}");
            let empty = |_: &str| Some(std::ffi::OsString::new());
            assert_eq!(dev_asset_dir(target, &empty), None, "{target:?}");
        }
    }

    /// With the feature, a relative variable is read but ignored by the location logic.
    #[cfg(feature = "dev-asset-dir")]
    #[test]
    fn with_the_feature_a_relative_variable_is_ignored() {
        for (target, exe, root) in desktop_layouts() {
            for value in ["env", "./env"] {
                let lookup = |_: &str| Some(std::ffi::OsString::from(value));
                let dir = dev_asset_dir(target, &lookup);
                let files = [manifest_of(value), manifest_of(root)];
                let got = locate(target, Path::new(exe), dir.as_deref(), &present(&files));
                assert_eq!(got.unwrap(), PathBuf::from(root), "{target:?} {value:?}");
            }
        }
    }

    /// With the feature, iOS, Android and other targets never look the variable up.
    #[cfg(feature = "dev-asset-dir")]
    #[test]
    fn with_the_feature_ios_and_android_never_read_the_variable() {
        let never = |key: &str| -> Option<std::ffi::OsString> { panic!("looked up {key}") };
        for target in [Target::Ios, Target::Android, Target::Other] {
            assert_eq!(dev_asset_dir(target, &never), None, "{target:?}");
        }
    }

    /// A scratch `frust_assets` directory under the system temp directory, removed on drop.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("frust-assets-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, relative: &str, bytes: &[u8]) {
            let path = self.0.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A bundle with `a.txt`, `img/b.png` and `img/sub/c.bin`, plus a file the manifest omits.
    fn sample(name: &str) -> (Scratch, Bundle) {
        let scratch = Scratch::new(name);
        scratch.write(
            MANIFEST,
            b"frust-assets 1 stamp-1\n5\ta.txt\n3\timg/b.png\n2\timg/sub/c.bin\n",
        );
        scratch.write("files/a.txt", b"hello");
        scratch.write("files/img/b.png", b"png");
        scratch.write("files/img/sub/c.bin", b"\0\x01");
        scratch.write("files/unlisted.txt", b"secret");
        let bundle = Bundle::open(&scratch.0).unwrap();
        (scratch, bundle)
    }

    #[test]
    fn load_list_exists_and_stamp() {
        let (_scratch, bundle) = sample("basic");
        assert_eq!(bundle.load("a.txt").unwrap(), b"hello");
        assert_eq!(bundle.load("img/sub/c.bin").unwrap(), b"\0\x01");
        assert_eq!(bundle.list(), ["a.txt", "img/b.png", "img/sub/c.bin"]);
        assert!(bundle.exists("img/b.png"));
        assert!(!bundle.exists("img"));
        assert!(!bundle.exists("unlisted.txt"));
        assert_eq!(bundle.stamp(), "stamp-1");
    }

    #[test]
    fn path_is_a_real_file() {
        let (scratch, bundle) = sample("path");
        let path = bundle.path("img/b.png").unwrap();
        assert!(path.starts_with(&scratch.0));
        assert_eq!(std::fs::read(path).unwrap(), b"png");
    }

    #[test]
    fn dir_takes_a_prefix_with_or_without_a_trailing_slash() {
        let (scratch, bundle) = sample("dir");
        let files = scratch.0.join(FILES);
        assert_eq!(bundle.dir("img").unwrap(), files.join("img"));
        assert_eq!(bundle.dir("img/").unwrap(), files.join("img"));
        assert_eq!(
            bundle.dir("img/sub").unwrap(),
            files.join("img").join("sub")
        );
        let root = bundle.dir("").unwrap();
        assert_eq!(root, files);
        assert_eq!(std::fs::read(root.join("a.txt")).unwrap(), b"hello");
    }

    #[test]
    fn unlisted_keys_and_prefixes_are_not_found() {
        let (_scratch, bundle) = sample("missing");
        for key in ["nope.txt", "unlisted.txt", "img", "A.TXT"] {
            assert!(
                matches!(bundle.load(key), Err(AssetError::NotFound { key: k }) if k == key),
                "{key:?}"
            );
            assert!(
                matches!(bundle.path(key), Err(AssetError::NotFound { .. })),
                "{key:?}"
            );
        }
        for prefix in ["nope", "nope/", "a.txt", "img/b.png/", "im"] {
            assert!(
                matches!(bundle.dir(prefix), Err(AssetError::NotFound { key }) if key == prefix),
                "{prefix:?}"
            );
        }
    }

    #[test]
    fn every_invalid_key_form_is_rejected() {
        let (_scratch, bundle) = sample("invalid");
        let invalid = [
            "",
            "/a.txt",
            "img\\b.png",
            "img//b.png",
            "./a.txt",
            "img/../a.txt",
            "a.txt\n",
        ];
        for key in invalid {
            let rejected = |result: Result<_, AssetError>| matches!(result, Err(AssetError::InvalidKey { key: k }) if k == key);
            assert!(rejected(bundle.load(key).map(|_| ())), "{key:?}");
            assert!(rejected(bundle.path(key).map(|_| ())), "{key:?}");
            assert!(!bundle.exists(key), "{key:?}");
        }
        for prefix in ["/", "/img", "img//", "../", "img\\"] {
            assert!(
                matches!(bundle.dir(prefix), Err(AssetError::InvalidKey { .. })),
                "{prefix:?}"
            );
        }
    }

    #[test]
    fn a_listed_file_missing_from_disk_is_an_io_error() {
        let (scratch, bundle) = sample("gone");
        std::fs::remove_file(scratch.0.join("files/img/b.png")).unwrap();
        assert!(matches!(
            bundle.load("img/b.png"),
            Err(AssetError::Io { .. })
        ));
        assert!(matches!(
            bundle.path("img/b.png"),
            Err(AssetError::Io { .. })
        ));
    }

    #[test]
    fn a_malformed_manifest_fails_to_open() {
        let scratch = Scratch::new("malformed");
        scratch.write(MANIFEST, b"frust-assets 1 s\nnot a line\n");
        assert!(matches!(
            Bundle::open(&scratch.0),
            Err(AssetError::Manifest { .. })
        ));
        scratch.write(MANIFEST, b"frust-assets 9 s\n");
        assert!(matches!(
            Bundle::open(&scratch.0),
            Err(AssetError::Manifest { .. })
        ));
        scratch.write(MANIFEST, b"something else\n");
        assert!(matches!(
            Bundle::open(&scratch.0),
            Err(AssetError::Manifest { .. })
        ));
    }

    #[test]
    fn a_directory_without_a_manifest_is_not_bundled() {
        let scratch = Scratch::new("empty");
        assert!(matches!(
            Bundle::open(&scratch.0),
            Err(AssetError::NotBundled)
        ));
    }

    /// Without the feature nothing but the executable's directory is consulted, and the test
    /// executable has no bundle beside it.
    #[cfg(not(feature = "dev-asset-dir"))]
    #[test]
    fn the_test_executable_has_no_bundle() {
        assert!(matches!(list(), Err(AssetError::NotBundled)));
        assert!(matches!(stamp(), Err(AssetError::NotBundled)));
        assert!(!exists("a.txt"));
    }
}
