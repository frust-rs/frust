//! Desktop staging: builds a declared package's `cdylib` (or picks the
//! prebuilt file for the host), and copies each library into a directory.
//!
//! Where that directory is comes from the caller: the bundle layout
//! ([`bundle_library_dir`]) for `frust build macos|linux|windows`, and
//! `build/desktop/run` for `frust run`. Renaming the install name and signing
//! on macOS belong to `desktop_build`, which runs them over the placed files.

use std::fs;
use std::path::{Path, PathBuf};

use crate::build_info::BuildMode;
use crate::desktop_build::{DesktopBundleTarget, resolve_target_dir};
use crate::doctor::EnvLookup;
use crate::process::{ProcessRunner, tail_lines};

use super::{NativeLibrary, NativeLibrarySource, TargetKey, file_name};

/// How many trailing output lines a failed library compile reports.
const FAILURE_TAIL_LINES: usize = 50;

/// Why a declared library could not be built or staged.
#[derive(Debug, thiserror::Error)]
pub enum DesktopLibraryError {
    /// `cargo` could not be started.
    #[error("native library `{name}`: spawning `cargo {args}`: {reason}")]
    CargoSpawn {
        /// The library.
        name: String,
        /// The cargo arguments.
        args: String,
        /// The spawn failure.
        reason: String,
    },
    /// The library's `cargo build` failed.
    #[error("native library `{name}`: `cargo {args}` failed:\n{tail}")]
    CargoFailed {
        /// The library.
        name: String,
        /// The cargo arguments.
        args: String,
        /// The last lines of its output.
        tail: String,
    },
    /// The package built but produced no dynamic library.
    #[error(
        "native library `{name}`: package `{package}` built, but there is no dynamic library at \
         '{}' — add `crate-type = [\"cdylib\"]` under `[lib]` in the package's Cargo.toml",
        path.display()
    )]
    NoCdylib {
        /// The library.
        name: String,
        /// The cargo package.
        package: String,
        /// Where the library was expected.
        path: PathBuf,
    },
    /// The host has no `prebuilt` key at all (for example Windows on arm64).
    #[error(
        "native library `{name}` is prebuilt, but {os} on {arch} has no prebuilt target key: \
         build it from a `package` instead"
    )]
    NoHostTargetKey {
        /// The library.
        name: String,
        /// The bundle's operating system.
        os: &'static str,
        /// The host architecture.
        arch: String,
    },
    /// The `prebuilt` table lacks the host's key.
    #[error(
        "native library `{name}` has no prebuilt file for `{key}`: add `{key} = \"<path>\"` to \
         its `[native-library.prebuilt]` table"
    )]
    MissingPrebuilt {
        /// The library.
        name: String,
        /// The missing key.
        key: &'static str,
    },
    /// The declared prebuilt file is not there.
    #[error("native library `{name}`: prebuilt `{key}` file '{}' does not exist", path.display())]
    PrebuiltNotFound {
        /// The library.
        name: String,
        /// The target key.
        key: &'static str,
        /// The declared path.
        path: PathBuf,
    },
    /// A filesystem step failed.
    #[error("{action} '{}': {source}", path.display())]
    Io {
        /// What was being done.
        action: &'static str,
        /// The path involved.
        path: PathBuf,
        /// The I/O error.
        #[source]
        source: std::io::Error,
    },
}

/// What [`build_package`] and [`library_sources`] need to know about the build.
pub struct BuildContext<'a> {
    /// Runs `cargo`.
    pub runner: &'a dyn ProcessRunner,
    /// Reads `CARGO_TARGET_DIR`.
    pub env: &'a dyn EnvLookup,
    /// The app project (cargo's working directory).
    pub project_dir: &'a Path,
    /// The app's build mode; picks the profile when a library declares none.
    pub mode: BuildMode,
    /// The operating system the library is for.
    pub target: DesktopBundleTarget,
}

/// A library ready to copy: its declared name and the file to copy from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrarySource {
    /// The declared name.
    pub name: String,
    /// The built or prebuilt file.
    pub path: PathBuf,
}

/// The `prebuilt` key for a bundle `target` on a host CPU `arch`
/// (`std::env::consts::ARCH` spelling), `None` when the manifest has no key
/// for that pair.
pub fn host_target_key(target: DesktopBundleTarget, arch: &str) -> Option<TargetKey> {
    match (target, arch) {
        (DesktopBundleTarget::Macos, _) => Some(TargetKey::Macos),
        (DesktopBundleTarget::Linux, "x86_64") => Some(TargetKey::LinuxX64),
        (DesktopBundleTarget::Linux, "aarch64") => Some(TargetKey::LinuxArm64),
        (DesktopBundleTarget::Windows, "x86_64") => Some(TargetKey::WindowsX64),
        _ => None,
    }
}

/// The file name library `name` has on `target`: `lib<name>.dylib`,
/// `lib<name>.so` or `<name>.dll`. The CPU does not change it.
pub fn desktop_file_name(name: &str, target: DesktopBundleTarget) -> String {
    let key = match target {
        DesktopBundleTarget::Macos => TargetKey::Macos,
        DesktopBundleTarget::Linux => TargetKey::LinuxX64,
        DesktopBundleTarget::Windows => TargetKey::WindowsX64,
    };
    file_name(name, key)
}

/// Where libraries go inside an assembled bundle rooted at `bundle_root`, the
/// place `frust::paths::native_library` looks: `Contents/Frameworks` in a
/// `.app`, `lib/` beside the Linux binary, and beside the Windows `.exe`.
pub fn bundle_library_dir(target: DesktopBundleTarget, bundle_root: &Path) -> PathBuf {
    match target {
        DesktopBundleTarget::Macos => bundle_root.join("Contents").join("Frameworks"),
        DesktopBundleTarget::Linux => bundle_root.join("lib"),
        DesktopBundleTarget::Windows => bundle_root.to_path_buf(),
    }
}

/// Builds `lib`'s package with `cargo build -p <package> --lib` plus
/// `--profile <declared>`, or the app's profile argument for `cx.mode` when
/// the library declares none, and returns the produced dynamic library under
/// the target directory `desktop_build` resolves for the app.
///
/// A prebuilt `lib` is returned through [`prebuilt_for`] instead, so callers
/// can hand every declared library to this one function.
pub fn build_package(
    cx: &BuildContext<'_>,
    lib: &NativeLibrary,
    on_line: &mut dyn FnMut(&str),
) -> Result<PathBuf, DesktopLibraryError> {
    let (package, profile) = match &lib.source {
        NativeLibrarySource::Package { package, profile } => (package, profile.as_deref()),
        NativeLibrarySource::Prebuilt(_) => {
            let arch = std::env::consts::ARCH;
            let key = host_target_key(cx.target, arch).ok_or_else(|| {
                DesktopLibraryError::NoHostTargetKey {
                    name: lib.name.clone(),
                    os: cx.target.as_str(),
                    arch: arch.to_string(),
                }
            })?;
            return prebuilt_for(lib, key);
        }
    };

    let mut args: Vec<String> = ["build", "-p", package, "--lib"]
        .map(str::to_string)
        .to_vec();
    let profile_dir = match profile {
        Some(profile) => {
            args.push("--profile".to_string());
            args.push(profile.to_string());
            if profile == "dev" { "debug" } else { profile }
        }
        None => {
            args.extend(cx.mode.cargo_profile_arg().iter().map(|a| a.to_string()));
            cx.mode.cargo_profile_dir()
        }
    };
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    let printable = args.join(" ");

    let mut prefixed = |line: &str| on_line(&format!("[cargo] {line}"));
    let out = cx
        .runner
        .run_streaming("cargo", &argv, Some(cx.project_dir), &[], &mut prefixed)
        .map_err(|err| DesktopLibraryError::CargoSpawn {
            name: lib.name.clone(),
            args: printable.clone(),
            reason: format!("{err:#}"),
        })?;
    if !out.success {
        let tail = tail_lines(&out.stderr, FAILURE_TAIL_LINES);
        let tail = if tail.is_empty() {
            tail_lines(&out.stdout, FAILURE_TAIL_LINES)
        } else {
            tail
        };
        return Err(DesktopLibraryError::CargoFailed {
            name: lib.name.clone(),
            args: printable,
            tail,
        });
    }

    let path = resolve_target_dir(cx.runner, cx.env, cx.project_dir)
        .join(profile_dir)
        .join(desktop_file_name(&lib.name, cx.target));
    if !path.is_file() {
        return Err(DesktopLibraryError::NoCdylib {
            name: lib.name.clone(),
            package: package.clone(),
            path,
        });
    }
    Ok(path)
}

/// The declared prebuilt file of `lib` for `key`, or an error naming the
/// missing key (or the missing file). A `package` library has no prebuilt
/// files, so it answers [`DesktopLibraryError::MissingPrebuilt`].
pub fn prebuilt_for(lib: &NativeLibrary, key: TargetKey) -> Result<PathBuf, DesktopLibraryError> {
    let path = match &lib.source {
        NativeLibrarySource::Prebuilt(files) => files.get(&key),
        NativeLibrarySource::Package { .. } => None,
    }
    .ok_or_else(|| DesktopLibraryError::MissingPrebuilt {
        name: lib.name.clone(),
        key: key.as_str(),
    })?;
    if !path.is_file() {
        return Err(DesktopLibraryError::PrebuiltNotFound {
            name: lib.name.clone(),
            key: key.as_str(),
            path: path.clone(),
        });
    }
    Ok(path.clone())
}

/// Builds or locates every library in `libs`, in declaration order.
pub fn library_sources(
    cx: &BuildContext<'_>,
    libs: &[NativeLibrary],
    on_line: &mut dyn FnMut(&str),
) -> Result<Vec<LibrarySource>, DesktopLibraryError> {
    libs.iter()
        .map(|lib| {
            Ok(LibrarySource {
                name: lib.name.clone(),
                path: build_package(cx, lib, on_line)?,
            })
        })
        .collect()
}

/// Copies each source into `dest_dir` under its `target` file name and
/// returns the placed files, in order. The copies are left owner-writable so
/// a later step (`install_name_tool`, `codesign`) can rewrite them even when
/// a prebuilt file was read-only.
pub fn stage(
    sources: &[LibrarySource],
    dest_dir: &Path,
    target: DesktopBundleTarget,
) -> Result<Vec<PathBuf>, DesktopLibraryError> {
    if sources.is_empty() {
        return Ok(Vec::new());
    }
    fs::create_dir_all(dest_dir).map_err(|source| DesktopLibraryError::Io {
        action: "creating directory",
        path: dest_dir.to_path_buf(),
        source,
    })?;
    let mut placed = Vec::with_capacity(sources.len());
    for source in sources {
        let dest = dest_dir.join(desktop_file_name(&source.name, target));
        // A previous copy may be read-only; replace it rather than write through it.
        if dest.exists() {
            fs::remove_file(&dest).map_err(|err| DesktopLibraryError::Io {
                action: "replacing",
                path: dest.clone(),
                source: err,
            })?;
        }
        fs::copy(&source.path, &dest).map_err(|err| DesktopLibraryError::Io {
            action: "copying native library",
            path: source.path.clone(),
            source: err,
        })?;
        make_owner_writable(&dest)?;
        placed.push(dest);
    }
    Ok(placed)
}

#[cfg(unix)]
fn make_owner_writable(path: &Path) -> Result<(), DesktopLibraryError> {
    use std::os::unix::fs::PermissionsExt;
    let io = |source| DesktopLibraryError::Io {
        action: "making writable",
        path: path.to_path_buf(),
        source,
    };
    let mut perms = fs::metadata(path).map_err(io)?.permissions();
    perms.set_mode(perms.mode() | 0o200);
    fs::set_permissions(path, perms).map_err(io)
}

#[cfg(not(unix))]
fn make_owner_writable(path: &Path) -> Result<(), DesktopLibraryError> {
    let io = |source| DesktopLibraryError::Io {
        action: "making writable",
        path: path.to_path_buf(),
        source,
    };
    let mut perms = fs::metadata(path).map_err(io)?.permissions();
    #[allow(clippy::permissions_set_readonly_false)] // Windows has only the read-only bit
    perms.set_readonly(false);
    fs::set_permissions(path, perms).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctor::FakeEnv;
    use crate::process::{FakeProcessRunner, Output};
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "frust-drive-native-desktop-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn ok() -> Output {
        Output {
            success: true,
            stdout: String::new(),
            stderr: String::new(),
        }
    }

    fn package(name: &str, profile: Option<&str>) -> NativeLibrary {
        NativeLibrary {
            name: name.to_string(),
            source: NativeLibrarySource::Package {
                package: name.replace('_', "-"),
                profile: profile.map(str::to_string),
            },
            origin: super::super::Origin::App,
        }
    }

    fn prebuilt(name: &str, files: &[(TargetKey, PathBuf)]) -> NativeLibrary {
        NativeLibrary {
            name: name.to_string(),
            source: NativeLibrarySource::Prebuilt(
                files.iter().cloned().collect::<BTreeMap<_, _>>(),
            ),
            origin: super::super::Origin::App,
        }
    }

    fn plant(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"lib").unwrap();
    }

    #[test]
    fn a_declared_profile_is_passed_and_names_the_output_directory() {
        let dir = temp_dir("profile");
        let runner =
            FakeProcessRunner::new().with("cargo build -p probe-lib --lib --profile release", ok());
        plant(&dir.join("target/release/libprobe_lib.so"));
        let cx = BuildContext {
            runner: &runner,
            env: &FakeEnv::new(),
            project_dir: &dir,
            mode: BuildMode::Debug,
            target: DesktopBundleTarget::Linux,
        };
        let path = build_package(&cx, &package("probe_lib", Some("release")), &mut |_| {}).unwrap();
        assert_eq!(path, dir.join("target/release/libprobe_lib.so"));
        assert_eq!(runner.recorded_cwd(), Some(dir.clone()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_profile_follows_the_app_mode_and_dev_maps_to_debug() {
        let dir = temp_dir("modes");
        let env = FakeEnv::new().set("CARGO_TARGET_DIR", dir.join("t").to_str().unwrap());
        plant(&dir.join("t/release/probe.dll"));
        plant(&dir.join("t/debug/libprobe.dylib"));
        let runner = FakeProcessRunner::new()
            .with("cargo build -p probe --lib --release", ok())
            .with("cargo build -p probe --lib --profile dev", ok());
        let release = BuildContext {
            runner: &runner,
            env: &env,
            project_dir: &dir,
            mode: BuildMode::Release,
            target: DesktopBundleTarget::Windows,
        };
        assert_eq!(
            build_package(&release, &package("probe", None), &mut |_| {}).unwrap(),
            dir.join("t/release/probe.dll")
        );
        let dev = BuildContext {
            target: DesktopBundleTarget::Macos,
            ..release
        };
        assert_eq!(
            build_package(&dev, &package("probe", Some("dev")), &mut |_| {}).unwrap(),
            dir.join("t/debug/libprobe.dylib")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_package_without_a_cdylib_says_to_add_the_crate_type() {
        let dir = temp_dir("no-cdylib");
        let runner = FakeProcessRunner::new().with("cargo build -p probe --lib --release", ok());
        let cx = BuildContext {
            runner: &runner,
            env: &FakeEnv::new(),
            project_dir: &dir,
            mode: BuildMode::Release,
            target: DesktopBundleTarget::Linux,
        };
        let err = build_package(&cx, &package("probe", None), &mut |_| {}).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("`probe`") && msg.contains("crate-type = [\"cdylib\"]"),
            "{msg}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_library_compile_surfaces_its_tail() {
        let dir = temp_dir("fail");
        let runner = FakeProcessRunner::new().with(
            "cargo build -p probe --lib --release",
            Output {
                success: false,
                stdout: String::new(),
                stderr: "error[E0425]: boom".to_string(),
            },
        );
        let cx = BuildContext {
            runner: &runner,
            env: &FakeEnv::new(),
            project_dir: &dir,
            mode: BuildMode::Release,
            target: DesktopBundleTarget::Linux,
        };
        let err = build_package(&cx, &package("probe", None), &mut |_| {}).unwrap_err();
        assert!(
            matches!(err, DesktopLibraryError::CargoFailed { .. }),
            "{err}"
        );
        assert!(err.to_string().contains("boom"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prebuilt_for_returns_the_host_file_or_names_the_missing_key() {
        let dir = temp_dir("prebuilt");
        let file = dir.join("vendor/libcodec.dylib");
        plant(&file);
        let lib = prebuilt(
            "codec",
            &[
                (TargetKey::Macos, file.clone()),
                (TargetKey::WindowsX64, dir.join("vendor/missing.dll")),
            ],
        );
        assert_eq!(prebuilt_for(&lib, TargetKey::Macos).unwrap(), file);
        let missing = prebuilt_for(&lib, TargetKey::LinuxX64)
            .unwrap_err()
            .to_string();
        assert!(
            missing.contains("`codec`") && missing.contains("linux-x64"),
            "{missing}"
        );
        let absent = prebuilt_for(&lib, TargetKey::WindowsX64).unwrap_err();
        assert!(
            matches!(absent, DesktopLibraryError::PrebuiltNotFound { .. }),
            "{absent}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn host_keys_and_file_names_per_os() {
        let t = DesktopBundleTarget::Macos;
        assert_eq!(host_target_key(t, "aarch64"), Some(TargetKey::Macos));
        let l = DesktopBundleTarget::Linux;
        assert_eq!(host_target_key(l, "x86_64"), Some(TargetKey::LinuxX64));
        assert_eq!(host_target_key(l, "aarch64"), Some(TargetKey::LinuxArm64));
        let w = DesktopBundleTarget::Windows;
        assert_eq!(host_target_key(w, "x86_64"), Some(TargetKey::WindowsX64));
        assert_eq!(host_target_key(w, "aarch64"), None);
        assert_eq!(desktop_file_name("p_q", t), "libp_q.dylib");
        assert_eq!(desktop_file_name("p_q", l), "libp_q.so");
        assert_eq!(desktop_file_name("p_q", w), "p_q.dll");
        let root = Path::new("/b/A.app");
        assert_eq!(
            bundle_library_dir(t, root),
            root.join("Contents").join("Frameworks")
        );
        assert_eq!(bundle_library_dir(l, root), root.join("lib"));
        assert_eq!(bundle_library_dir(w, root), root);
    }

    #[test]
    fn stage_copies_under_the_target_name_and_replaces_a_read_only_copy() {
        let dir = temp_dir("stage");
        let src = dir.join("out/libprobe.so");
        plant(&src);
        let mut perms = fs::metadata(&src).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&src, perms).unwrap();
        let sources = [LibrarySource {
            name: "probe".into(),
            path: src,
        }];
        let dest = dir.join("bundle/lib");
        for _ in 0..2 {
            let placed = stage(&sources, &dest, DesktopBundleTarget::Linux).unwrap();
            assert_eq!(placed, vec![dest.join("libprobe.so")]);
            assert!(!fs::metadata(&placed[0]).unwrap().permissions().readonly());
        }
        assert!(
            stage(&[], &dir.join("none"), DesktopBundleTarget::Linux)
                .unwrap()
                .is_empty()
        );
        assert!(!dir.join("none").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
