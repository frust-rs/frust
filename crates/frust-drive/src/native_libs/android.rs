//! Android staging: builds or copies every declared native library for each
//! selected ABI into `build/android/jniLibs/<abi>/`, the directory the
//! generated Gradle script packages (`jniLibs.setSrcDirs`), so the library
//! ships in the APK or App Bundle beside the app's own `lib<crate>.so`.
//!
//! Both Android lanes call [`stage`] before Gradle runs, with the ABI list
//! they pass to Gradle as `-Pfrust.targetPlatforms`: `frust build
//! apk|appbundle` (`android_build::build_with_env`) and `frust run -d
//! <android>` (`android_run::prepare_session_with`, one ABI read from the
//! device). With nothing declared, [`stage`] runs nothing.
//!
//! **Package libraries** are built by one `cargo ndk` call per library
//! ([`build_package`]): `cargo ndk -t <abi>... --platform <level> -o
//! <jniLibs> build -p <package> --lib <profile>`, run in the project
//! directory, at the same NDK API level as the hot-patch fat build and the
//! template's `cargoNdkBuild` task ([`PLATFORM`]), with the NDK the Gradle
//! script builds the app library with ([`build_ndk_home`]).
//!
//! **Prebuilt libraries** are copied from the `android-*` file their
//! `prebuilt` table names for each ABI ([`stage_prebuilt`]).
//!
//! **Sharing the output directory.** The template's `cargoNdkBuild` writes
//! the app library into the same directory later. cargo-ndk (checked with
//! 4.1.2) copies its own artifacts into `-o <dir>/<abi>/` and leaves every
//! other file there alone, so a library staged here survives the app build.
//! Staging itself never deletes anything either: a `lib<x>.so` in a targeted
//! ABI's directory that is neither the app library, `libc++_shared.so` nor a
//! declared library is left where it is (it may be placed by hand). Before it
//! runs, though, both lanes remove the ABI directories the build does not
//! target, hand-placed files included
//! ([`crate::android_build::retain_staged_abis`]).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};

use super::{NativeLibrary, NativeLibrarySource, TargetKey, cdylib_artifact, file_name};
use crate::android_build::local_properties;
use crate::build_dirs::BuildLayout;
use crate::build_info::BuildMode;
use crate::doctor::EnvLookup;
use crate::process::{ProcessRunner, tail_lines};

/// The NDK API level a declared library links at: the minSdk floor, from the
/// same source the hot-patch fat build uses
/// ([`crate::hotpatch::android::API_LEVEL`]), matching the
/// `--platform <minSdk>` the template's `cargoNdkBuild` task passes.
pub const PLATFORM: u32 = crate::hotpatch::android::API_LEVEL;

/// The NDK version the generated Gradle script builds with unless
/// `FRUST_ANDROID_NDK_VERSION` names another (`ndkVersionValue` in
/// `build.gradle.kts`); a test checks the template still carries it.
const DEFAULT_NDK_VERSION: &str = "28.2.13676358";

/// Builds or copies every library in `libraries` for each ABI in `abis` into
/// `<project_dir>/build/android/jniLibs/<abi>/`, then checks that each
/// expected `lib<name>.so` is there. `abis` is the list handed to Gradle as
/// `-Pfrust.targetPlatforms` (`arm64-v8a`, `armeabi-v7a`, `x86_64`).
///
/// Runs nothing and touches nothing when `libraries` or `abis` is empty.
/// Never deletes a file.
pub fn stage(
    runner: &dyn ProcessRunner,
    project_dir: &Path,
    libraries: &[NativeLibrary],
    abis: &[&str],
    mode: BuildMode,
    env: &dyn EnvLookup,
    on_line: &mut dyn FnMut(&str),
) -> Result<()> {
    if libraries.is_empty() || abis.is_empty() {
        return Ok(());
    }
    for lib in libraries {
        match &lib.source {
            NativeLibrarySource::Package { .. } => {
                build_package(runner, project_dir, lib, abis, mode, PLATFORM, env, on_line)?;
            }
            NativeLibrarySource::Prebuilt(_) => {
                stage_prebuilt(project_dir, lib, abis, on_line)?;
            }
        }
    }
    verify_staged(project_dir, libraries, abis)
}

/// Builds the package library `lib` for every ABI in `abis` with one `cargo
/// ndk` call run in `project_dir`:
///
/// ```text
/// cargo ndk -t <abi>... --platform <platform> -o <project>/build/android/jniLibs \
///     build -p <package> --lib [--profile <declared> | <mode's profile argument>]
/// ```
///
/// The profile is the declared one, else the app's for `mode` (none for
/// debug, `--release`, `--profile profile`). `ANDROID_NDK_HOME` names the NDK
/// the Gradle script uses ([`build_ndk_home`]) when it is installed; when it
/// is not, the inherited environment decides, as for any `cargo ndk` call.
/// cargo's output streams to `on_line` prefixed `[cargo] `. A non-zero exit
/// is an error naming the library; a prebuilt `lib` is refused.
#[allow(clippy::too_many_arguments)] // the card's inputs plus the injected environment
pub fn build_package(
    runner: &dyn ProcessRunner,
    project_dir: &Path,
    lib: &NativeLibrary,
    abis: &[&str],
    mode: BuildMode,
    platform: u32,
    env: &dyn EnvLookup,
    on_line: &mut dyn FnMut(&str),
) -> Result<()> {
    let NativeLibrarySource::Package { package, profile } = &lib.source else {
        bail!(
            "native library `{}` is prebuilt, not built from a package",
            lib.name
        );
    };
    let out_dir = jni_libs_dir(project_dir)?;
    let args = cargo_ndk_args(
        package,
        profile.as_deref(),
        abis,
        mode,
        platform,
        &out_dir.to_string_lossy(),
    );
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let ndk_home = build_ndk_home(project_dir, env).map(|p| p.to_string_lossy().into_owned());
    let child_env: Vec<(&str, &str)> = ndk_home
        .as_deref()
        .map(|home| ("ANDROID_NDK_HOME", home))
        .into_iter()
        .collect();

    on_line(&format!(
        "Building native library `{}` (package `{package}`) for {}…",
        lib.name,
        abis.join(", ")
    ));
    let mut prefixed = |line: &str| on_line(&format!("[cargo] {line}"));
    let out = runner
        .run_streaming(
            "cargo",
            &arg_refs,
            Some(project_dir),
            &child_env,
            &mut prefixed,
        )
        .with_context(|| {
            format!(
                "running `cargo ndk` for native library `{}` (package `{package}`)",
                lib.name
            )
        })?;
    if !out.success {
        let tail = tail_lines(&out.stderr, 50);
        if tail.is_empty() {
            bail!(
                "`cargo ndk ... build -p {package}` failed for native library `{}`",
                lib.name
            );
        }
        bail!(
            "`cargo ndk ... build -p {package}` failed for native library `{}`:\n{tail}",
            lib.name
        );
    }
    Ok(())
}

/// The `cargo` arguments of [`build_package`]'s `cargo ndk` call.
fn cargo_ndk_args(
    package: &str,
    profile: Option<&str>,
    abis: &[&str],
    mode: BuildMode,
    platform: u32,
    out_dir: &str,
) -> Vec<String> {
    let mut args = vec!["ndk".to_string()];
    for abi in abis {
        args.push("-t".to_string());
        args.push((*abi).to_string());
    }
    args.extend([
        "--platform".to_string(),
        platform.to_string(),
        "-o".to_string(),
        out_dir.to_string(),
        "build".to_string(),
        "-p".to_string(),
        package.to_string(),
        "--lib".to_string(),
    ]);
    match profile {
        Some(profile) => args.extend(["--profile".to_string(), profile.to_string()]),
        None => args.extend(mode.cargo_profile_arg().iter().map(|a| (*a).to_string())),
    }
    args
}

/// Copies the prebuilt library `lib`'s file for each ABI in `abis` to
/// `<project_dir>/build/android/jniLibs/<abi>/lib<name>.so`, creating the ABI
/// directory when needed. A selected ABI with no `android-*` key in the
/// `prebuilt` table, or whose file is missing, is an error naming the
/// library and the key; a package `lib` is refused.
pub fn stage_prebuilt(
    project_dir: &Path,
    lib: &NativeLibrary,
    abis: &[&str],
    on_line: &mut dyn FnMut(&str),
) -> Result<()> {
    let NativeLibrarySource::Prebuilt(files) = &lib.source else {
        bail!(
            "native library `{}` is built from a package, not prebuilt",
            lib.name
        );
    };
    let jni_libs = jni_libs_dir(project_dir)?;
    for abi in abis {
        let key = target_key(abi)?;
        let source = files.get(&key).ok_or_else(|| {
            anyhow!(
                "native library `{}` has no prebuilt `{}` file for the Android ABI {abi}: add \
                 `{} = \"<path>\"` to its `[native-library.prebuilt]` table, or leave {abi} out \
                 of the build",
                lib.name,
                key.as_str(),
                key.as_str()
            )
        })?;
        if !source.is_file() {
            bail!(
                "native library `{}` prebuilt `{}` file `{}` does not exist",
                lib.name,
                key.as_str(),
                source.display()
            );
        }
        let dir = jni_libs.join(abi);
        std::fs::create_dir_all(&dir).with_context(|| format!("creating `{}`", dir.display()))?;
        let dest = dir.join(file_name(&lib.name, key));
        std::fs::copy(source, &dest).with_context(|| {
            format!(
                "copying native library `{}` from `{}` to `{}`",
                lib.name,
                source.display(),
                dest.display()
            )
        })?;
        on_line(&format!(
            "Staged prebuilt native library `{}` for {abi}",
            lib.name
        ));
    }
    Ok(())
}

/// Checks that `build/android/jniLibs/<abi>/lib<name>.so` exists for every
/// library and ABI; the first missing one is an error naming it.
fn verify_staged(project_dir: &Path, libraries: &[NativeLibrary], abis: &[&str]) -> Result<()> {
    let jni_libs = jni_libs_dir(project_dir)?;
    for lib in libraries {
        for abi in abis {
            let key = target_key(abi)?;
            let path = jni_libs.join(abi).join(file_name(&lib.name, key));
            if !path.is_file() {
                let reason = match &lib.source {
                    NativeLibrarySource::Package { package, .. } => format!(
                        "the build of package `{package}` did not produce `lib{}.so`: check \
                         that the package has a `cdylib` target",
                        cdylib_artifact(package)
                    ),
                    NativeLibrarySource::Prebuilt(_) => "the prebuilt copy is missing".to_string(),
                };
                bail!(
                    "native library `{}` is not staged for {abi}: `{}` is missing; {reason}",
                    lib.name,
                    path.display()
                );
            }
        }
    }
    Ok(())
}

/// The prebuilt key of an Android ABI name; an unknown ABI is an error.
fn target_key(abi: &str) -> Result<TargetKey> {
    TargetKey::ALL
        .into_iter()
        .find(|key| key.android_abi() == Some(abi))
        .ok_or_else(|| {
            anyhow!(
                "native libraries cannot be staged for the Android ABI `{abi}`: supported ABIs \
                 are arm64-v8a, armeabi-v7a and x86_64"
            )
        })
}

/// `<project_dir>/build/android/jniLibs` as an absolute path, the `-o`
/// directory cargo-ndk resolves against its own working directory otherwise.
fn jni_libs_dir(project_dir: &Path) -> Result<PathBuf> {
    let dir = project_dir.join(BuildLayout::android_jni_libs());
    std::path::absolute(&dir).with_context(|| format!("resolving `{}`", dir.display()))
}

/// The NDK the generated Gradle script builds the app library with:
/// `<sdk>/ndk/<version>`, where `<sdk>` is `sdk.dir` from
/// `android/local.properties`, else `ANDROID_HOME`, else `ANDROID_SDK_ROOT`,
/// and `<version>` is `FRUST_ANDROID_NDK_VERSION` when set, else the
/// template's default. `None` when that directory does not exist; the Gradle
/// build then reports the missing NDK itself.
pub fn build_ndk_home(project_dir: &Path, env: &dyn EnvLookup) -> Option<PathBuf> {
    let non_empty = |value: String| {
        let value = value.trim().to_string();
        (!value.is_empty()).then_some(value)
    };
    let sdk = local_properties::read_value(
        &project_dir.join("android").join("local.properties"),
        "sdk.dir",
    )
    .ok()
    .flatten()
    .and_then(non_empty)
    .or_else(|| env.get("ANDROID_HOME").and_then(non_empty))
    .or_else(|| env.get("ANDROID_SDK_ROOT").and_then(non_empty))?;
    let version = env
        .get("FRUST_ANDROID_NDK_VERSION")
        .and_then(non_empty)
        .unwrap_or_else(|| DEFAULT_NDK_VERSION.to_string());
    let dir = Path::new(&sdk).join("ndk").join(version);
    dir.is_dir().then_some(dir)
}

/// A recording runner for the Android lanes' staging tests.
#[cfg(test)]
pub(crate) mod test_support {
    use std::path::Path;
    use std::sync::Mutex;

    use anyhow::Result;

    use crate::process::{FakeProcessRunner, Output, ProcessRunner, StreamHandle};

    /// Answers through `inner`, recording every invocation as `"<cmd>
    /// <args...>"` in call order. A streamed `cargo ndk -t ...` call is
    /// answered here instead, standing in for cargo-ndk: it records the
    /// call's environment and, when `produce` is set, writes `lib<artifact>.so`
    /// for each `-t <abi>` under the `-o` directory.
    pub(crate) struct RecordingRunner {
        pub(crate) inner: FakeProcessRunner,
        pub(crate) produce: bool,
        pub(crate) calls: Mutex<Vec<String>>,
        pub(crate) ndk_envs: Mutex<Vec<Vec<(String, String)>>>,
    }

    impl RecordingRunner {
        pub(crate) fn new(inner: FakeProcessRunner) -> Self {
            Self {
                inner,
                produce: true,
                calls: Mutex::new(Vec::new()),
                ndk_envs: Mutex::new(Vec::new()),
            }
        }

        /// Every recorded invocation, in order.
        pub(crate) fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }

        fn record(&self, cmd: &str, args: &[&str]) -> String {
            let key = std::iter::once(cmd)
                .chain(args.iter().copied())
                .collect::<Vec<_>>()
                .join(" ");
            self.calls.lock().unwrap().push(key.clone());
            key
        }

        fn fake_cargo_ndk(&self, args: &[&str], env: &[(&str, &str)]) -> Result<Output> {
            self.ndk_envs.lock().unwrap().push(
                env.iter()
                    .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                    .collect(),
            );
            if self.produce {
                let after = |flag: &str| {
                    args.iter()
                        .position(|a| *a == flag)
                        .and_then(|at| args.get(at + 1))
                        .copied()
                };
                let out = after("-o").expect("cargo ndk -o");
                let package = after("-p").expect("cargo ndk -p");
                let abis = args
                    .windows(2)
                    .filter(|pair| pair[0] == "-t")
                    .map(|pair| pair[1]);
                for abi in abis {
                    let dir = Path::new(out).join(abi);
                    std::fs::create_dir_all(&dir)?;
                    std::fs::write(
                        dir.join(format!("lib{}.so", super::cdylib_artifact(package))),
                        b"fake-so",
                    )?;
                }
            }
            Ok(Output {
                success: true,
                stdout: String::new(),
                stderr: String::new(),
            })
        }
    }

    impl ProcessRunner for RecordingRunner {
        fn run(&self, cmd: &str, args: &[&str]) -> Result<Output> {
            self.record(cmd, args);
            self.inner.run(cmd, args)
        }

        fn run_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&Path>,
            env: &[(&str, &str)],
            on_line: &mut dyn FnMut(&str),
        ) -> Result<Output> {
            self.record(cmd, args);
            if cmd == "cargo" && args.first() == Some(&"ndk") && args.get(1) == Some(&"-t") {
                return self.fake_cargo_ndk(args, env);
            }
            self.inner.run_streaming(cmd, args, cwd, env, on_line)
        }

        fn spawn_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&Path>,
            env: &[(&str, &str)],
        ) -> Result<StreamHandle> {
            self.record(cmd, args);
            self.inner.spawn_streaming(cmd, args, cwd, env)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::test_support::RecordingRunner;
    use super::*;
    use crate::doctor::FakeEnv;
    use crate::native_libs::Origin;
    use crate::process::{FakeProcessRunner, Output};

    fn temp_project(tag: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "frust-native-libs-android-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("android")).unwrap();
        dir
    }

    fn package(name: &str, package: &str, profile: Option<&str>) -> NativeLibrary {
        NativeLibrary {
            name: name.to_string(),
            source: NativeLibrarySource::Package {
                package: package.to_string(),
                profile: profile.map(str::to_string),
            },
            origin: Origin::App,
        }
    }

    fn prebuilt(name: &str, files: &[(TargetKey, PathBuf)]) -> NativeLibrary {
        NativeLibrary {
            name: name.to_string(),
            source: NativeLibrarySource::Prebuilt(
                files.iter().cloned().collect::<BTreeMap<_, _>>(),
            ),
            origin: Origin::App,
        }
    }

    fn jni(dir: &Path) -> PathBuf {
        std::path::absolute(dir.join(BuildLayout::android_jni_libs())).unwrap()
    }

    #[test]
    fn build_package_issues_one_cargo_ndk_call_for_every_abi() {
        let dir = temp_project("pkg-argv");
        let sdk = dir.join("sdk");
        fs::create_dir_all(sdk.join("ndk").join(DEFAULT_NDK_VERSION)).unwrap();
        let env = FakeEnv::new().set("ANDROID_HOME", sdk.to_str().unwrap());
        let runner = RecordingRunner::new(FakeProcessRunner::new());
        let mut lines = Vec::new();
        stage(
            &runner,
            &dir,
            &[package("probe_lib", "probe-lib", None)],
            &["arm64-v8a", "x86_64"],
            BuildMode::Release,
            &env,
            &mut |l| lines.push(l.to_string()),
        )
        .unwrap();
        assert_eq!(
            runner.calls(),
            vec![format!(
                "cargo ndk -t arm64-v8a -t x86_64 --platform 29 -o {} build -p probe-lib --lib --release",
                jni(&dir).display()
            )]
        );
        assert_eq!(
            runner.ndk_envs.lock().unwrap()[0],
            vec![(
                "ANDROID_NDK_HOME".to_string(),
                sdk.join("ndk")
                    .join(DEFAULT_NDK_VERSION)
                    .to_string_lossy()
                    .into_owned()
            )]
        );
        assert!(lines[0].contains("`probe_lib`"), "{lines:?}");
        assert!(jni(&dir).join("x86_64/libprobe_lib.so").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_profile_follows_the_declaration_else_the_build_mode() {
        let args = |profile, mode| cargo_ndk_args("p", profile, &["arm64-v8a"], mode, 29, "/o");
        let tail = |args: Vec<String>| args[7..].join(" ");
        assert_eq!(tail(args(None, BuildMode::Debug)), "build -p p --lib");
        assert_eq!(
            tail(args(None, BuildMode::Release)),
            "build -p p --lib --release"
        );
        assert_eq!(
            tail(args(None, BuildMode::Profile)),
            "build -p p --lib --profile profile"
        );
        assert_eq!(
            tail(args(Some("small"), BuildMode::Release)),
            "build -p p --lib --profile small"
        );
    }

    #[test]
    fn a_failed_cargo_ndk_names_the_library() {
        let dir = temp_project("pkg-fails");
        let inner = FakeProcessRunner::new().with(
            "cargo ndk",
            Output {
                success: false,
                stdout: String::new(),
                stderr: "error: package `nope` not found".to_string(),
            },
        );
        let err = build_package(
            &inner,
            &dir,
            &package("nope", "nope", None),
            &["arm64-v8a"],
            BuildMode::Debug,
            PLATFORM,
            &FakeEnv::new(),
            &mut |_| {},
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("native library `nope`"), "{err}");
        assert!(err.contains("package `nope` not found"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_artifact_after_the_build_is_an_error() {
        let dir = temp_project("pkg-missing");
        let mut runner = RecordingRunner::new(FakeProcessRunner::new());
        runner.produce = false;
        let err = stage(
            &runner,
            &dir,
            &[package("probe_lib", "probe-lib", None)],
            &["arm64-v8a"],
            BuildMode::Debug,
            &FakeEnv::new(),
            &mut |_| {},
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("native library `probe_lib`"), "{err}");
        assert!(err.contains("libprobe_lib.so"), "{err}");
        assert!(err.contains("arm64-v8a"), "{err}");
        assert!(runner.ndk_envs.lock().unwrap()[0].is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_prebuilt_library_is_copied_for_each_abi() {
        let dir = temp_project("prebuilt");
        let vendor = dir.join("vendor");
        fs::create_dir_all(&vendor).unwrap();
        fs::write(vendor.join("a64.so"), b"arm64").unwrap();
        fs::write(vendor.join("x64.so"), b"x86_64").unwrap();
        // A user-placed library is left alone.
        fs::create_dir_all(jni(&dir).join("arm64-v8a")).unwrap();
        fs::write(jni(&dir).join("arm64-v8a/libmine.so"), b"mine").unwrap();
        let lib = prebuilt(
            "codec",
            &[
                (TargetKey::AndroidArm64, vendor.join("a64.so")),
                (TargetKey::AndroidX64, vendor.join("x64.so")),
            ],
        );
        let runner = RecordingRunner::new(FakeProcessRunner::new());
        stage(
            &runner,
            &dir,
            &[lib],
            &["arm64-v8a", "x86_64"],
            BuildMode::Release,
            &FakeEnv::new(),
            &mut |_| {},
        )
        .unwrap();
        assert!(runner.calls().is_empty(), "a prebuilt library runs nothing");
        assert_eq!(
            fs::read(jni(&dir).join("arm64-v8a/libcodec.so")).unwrap(),
            b"arm64"
        );
        assert_eq!(
            fs::read(jni(&dir).join("x86_64/libcodec.so")).unwrap(),
            b"x86_64"
        );
        assert_eq!(
            fs::read(jni(&dir).join("arm64-v8a/libmine.so")).unwrap(),
            b"mine"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_prebuilt_library_without_the_abi_key_is_an_error() {
        let dir = temp_project("prebuilt-missing-key");
        fs::write(dir.join("a64.so"), b"arm64").unwrap();
        let lib = prebuilt("codec", &[(TargetKey::AndroidArm64, dir.join("a64.so"))]);
        let err = stage_prebuilt(&dir, &lib, &["arm64-v8a", "armeabi-v7a"], &mut |_| {})
            .unwrap_err()
            .to_string();
        assert!(err.contains("native library `codec`"), "{err}");
        assert!(err.contains("`android-arm`"), "{err}");
        assert!(err.contains("armeabi-v7a"), "{err}");

        let lib = prebuilt("codec", &[(TargetKey::AndroidArm64, dir.join("gone.so"))]);
        let err = stage_prebuilt(&dir, &lib, &["arm64-v8a"], &mut |_| {})
            .unwrap_err()
            .to_string();
        assert!(err.contains("does not exist"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_declared_runs_nothing() {
        let dir = temp_project("nothing");
        let runner = RecordingRunner::new(FakeProcessRunner::new());
        stage(
            &runner,
            &dir,
            &[],
            &["arm64-v8a"],
            BuildMode::Release,
            &FakeEnv::new(),
            &mut |_| panic!("no line"),
        )
        .unwrap();
        assert!(runner.calls().is_empty());
        assert!(!dir.join("build").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unknown_abi_is_refused() {
        assert!(target_key("mips").unwrap_err().to_string().contains("mips"));
        assert_eq!(target_key("armeabi-v7a").unwrap(), TargetKey::AndroidArm);
    }

    #[test]
    fn the_ndk_follows_the_gradle_script() {
        let dir = temp_project("ndk-home");
        let env_sdk = dir.join("env-sdk");
        let props_sdk = dir.join("props-sdk");
        fs::create_dir_all(env_sdk.join("ndk").join(DEFAULT_NDK_VERSION)).unwrap();
        fs::create_dir_all(env_sdk.join("ndk/27.0.1")).unwrap();
        fs::create_dir_all(props_sdk.join("ndk").join(DEFAULT_NDK_VERSION)).unwrap();
        let env = FakeEnv::new().set("ANDROID_HOME", env_sdk.to_str().unwrap());
        assert_eq!(
            build_ndk_home(&dir, &env),
            Some(env_sdk.join("ndk").join(DEFAULT_NDK_VERSION))
        );
        let pinned = FakeEnv::new()
            .set("ANDROID_SDK_ROOT", env_sdk.to_str().unwrap())
            .set("FRUST_ANDROID_NDK_VERSION", " 27.0.1 ");
        assert_eq!(
            build_ndk_home(&dir, &pinned),
            Some(env_sdk.join("ndk/27.0.1"))
        );
        // `sdk.dir` in local.properties wins over the environment.
        fs::write(
            dir.join("android/local.properties"),
            format!("sdk.dir={}\n", props_sdk.display()),
        )
        .unwrap();
        assert_eq!(
            build_ndk_home(&dir, &env),
            Some(props_sdk.join("ndk").join(DEFAULT_NDK_VERSION))
        );
        // Not installed: no override.
        let missing = FakeEnv::new().set("FRUST_ANDROID_NDK_VERSION", "99.0");
        assert_eq!(build_ndk_home(&dir, &missing), None);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(build_ndk_home(&dir, &FakeEnv::new()), None);
    }

    #[test]
    fn the_constants_match_the_gradle_template() {
        let template = include_str!("../../templates/app/android.tmpl/app/build.gradle.kts.tmpl");
        assert!(
            template.contains(&format!("?: \"{DEFAULT_NDK_VERSION}\"")),
            "the template's ndkVersionValue default must equal DEFAULT_NDK_VERSION"
        );
        assert!(
            template.contains(&format!("val minSdkValue = {PLATFORM}")),
            "the template's minSdk must equal PLATFORM"
        );
    }
}
