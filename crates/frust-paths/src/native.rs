//! Run-time lookup of native libraries the `frust` tool bundled with the app.
//!
//! A development run (`frust run` is `cargo run`, not a bundle) points at its staged libraries
//! through `FRUST_NATIVE_LIBRARY_DIR`. That read exists only with the `dev-native-library-dir`
//! feature, which the `frust` tool compiles in for development runs alone, so a built or installed
//! app never reads the variable.

use std::path::{Path, PathBuf};

/// Environment variable that points a development run at the directory holding the staged
/// library. Read on macOS, Linux and Windows only, and only with the `dev-native-library-dir`
/// feature.
#[cfg(feature = "dev-native-library-dir")]
const LIBRARY_DIR_ENV: &str = "FRUST_NATIVE_LIBRARY_DIR";

/// The platform layouts [`resolve`] knows about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Android,
    Ios,
    Macos,
    /// Linux and every other Unix.
    Unix,
    Windows,
    /// wasm and any other target: no native libraries.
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

/// Longest declared library name, as in `frust-drive`'s `native_libs` module.
const MAX_NAME_LEN: usize = 64;

/// True for a declared library name: lowercase ASCII letters, digits and underscores, starting
/// with a lowercase letter, at most 64 characters.
///
/// This is the declaration rule of `frust-drive` (`check_name`), written twice because this crate
/// has no `frust-*` dependencies. A test in `frust-drive` keeps the two equal.
#[doc(hidden)]
pub fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= MAX_NAME_LEN
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// The iOS framework name of a library: UpperCamelCase of the name with underscores removed
/// (`probe` -> `Probe`, `kilo_raw` -> `KiloRaw`).
///
/// This is the same rule as `framework_name` in `frust-drive`'s `native_libs` module. It is written
/// twice because this crate has no `frust-*` dependencies.
#[doc(hidden)]
pub fn framework_name(name: &str) -> String {
    name.split('_')
        .filter_map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
        })
        .collect()
}

/// Pure path logic behind [`native_library`].
///
/// `env_dir` is the value of the library-directory variable (the caller passes `None` where the
/// variable is not read); `exists` answers whether a file is present. `env_dir` counts only with
/// the `dev-native-library-dir` feature and only when it is an absolute path; otherwise it is
/// ignored.
pub(crate) fn resolve(
    name: &str,
    target: Target,
    exe: &Path,
    env_dir: Option<&Path>,
    exists: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    if !valid_name(name) {
        return None;
    }
    let env_dir =
        env_dir.filter(|dir| cfg!(feature = "dev-native-library-dir") && dir.is_absolute());
    let exe_dir = exe.parent()?;
    let from_env = |file: String| {
        env_dir
            .map(|dir| dir.join(file))
            .filter(|path| exists(path))
    };
    let found = |path: PathBuf| exists(&path).then_some(path);
    match target {
        Target::Android => Some(PathBuf::from(format!("lib{name}.so"))),
        Target::Ios => {
            let framework = framework_name(name);
            found(
                exe_dir
                    .join("Frameworks")
                    .join(format!("{framework}.framework"))
                    .join(&framework),
            )
        }
        Target::Macos => from_env(format!("lib{name}.dylib")).or_else(|| {
            found(
                exe_dir
                    .join("..")
                    .join("Frameworks")
                    .join(format!("lib{name}.dylib")),
            )
        }),
        Target::Unix => from_env(format!("lib{name}.so"))
            .or_else(|| found(exe_dir.join("lib").join(format!("lib{name}.so"))))
            .or_else(|| {
                let exe_name = exe.file_name()?.to_str()?;
                found(
                    exe_dir
                        .join("..")
                        .join("lib")
                        .join(exe_name)
                        .join(format!("lib{name}.so")),
                )
            }),
        Target::Windows => {
            from_env(format!("{name}.dll")).or_else(|| found(exe_dir.join(format!("{name}.dll"))))
        }
        Target::Other => None,
    }
}

/// The path to pass to the dynamic loader for a native library the `frust` tool bundled with the
/// app, or `None` when there is none.
///
/// `name` is the library's declared name: lowercase letters, digits and underscores. Anything else
/// returns `None`.
///
/// - **Android**: the bare file name `lib<name>.so`. The app's linker namespace resolves it, also
///   when libraries are not extracted from the APK. No existence check is possible, so this always
///   returns `Some` for a valid name; a missing library surfaces as a loader error.
/// - **iOS**: `<exe dir>/Frameworks/<Framework>.framework/<Framework>`, where `<Framework>` is the
///   UpperCamelCase of the name with underscores removed (`probe` -> `Probe`, `kilo_raw` ->
///   `KiloRaw`). `None` when the file does not exist.
/// - **macOS**: `<exe dir>/../Frameworks/lib<name>.dylib` when it exists, else `None`.
/// - **Linux and other Unix**: `<exe dir>/lib/lib<name>.so` when it exists (a bundle directory,
///   an AppImage), else `<exe dir>/../lib/<exe file name>/lib<name>.so` (a `.deb`, which installs
///   the executable in `/usr/bin` and its libraries in `/usr/lib/<exe file name>/`), else `None`.
/// - **Windows**: `<exe dir>/<name>.dll` when it exists, else `None`.
/// - **Web and any other target**: `None`.
///
/// A development run (`frust run`, the workbench, a hot session) is `cargo run`, not a bundle, so
/// it has no bundled library beside the executable. The `frust` tool then compiles in the
/// `dev-native-library-dir` feature and sets `FRUST_NATIVE_LIBRARY_DIR` to the directory it staged
/// the libraries in; on macOS, Linux and Windows `$FRUST_NATIVE_LIBRARY_DIR/<file>` is checked
/// first when the file exists. The value must be an absolute path: an empty or relative one is
/// ignored. An app built by `frust build` (a bundle or an installer) lacks the feature and never
/// reads the variable, and neither does iOS or Android.
///
/// The app loads the library itself; the shell does not. Data that crosses the boundary goes
/// through a C ABI and is freed on the side that allocated it, because the library carries its own
/// copy of any shared dependency (two allocators, two copies of every shared crate).
///
/// ```no_run
/// if let Some(path) = frust_paths::native_library("probe") {
///     // Hand the path to a loader, for example `libloading::Library::new(&path)`.
///     println!("loading {}", path.display());
/// }
/// ```
#[must_use]
pub fn native_library(name: &str) -> Option<PathBuf> {
    let target = Target::current();
    let exe = std::env::current_exe().ok()?;
    #[cfg(feature = "dev-native-library-dir")]
    let env_dir = dev_library_dir(target, &|key| std::env::var_os(key));
    #[cfg(not(feature = "dev-native-library-dir"))]
    let env_dir: Option<PathBuf> = None;
    resolve(name, target, &exe, env_dir.as_deref(), &|path| {
        path.is_file()
    })
}

/// The development-run library directory for `target`, read through `lookup`: the value of
/// [`LIBRARY_DIR_ENV`] on macOS, Linux and Windows, never looked up anywhere else. Exists only
/// with the `dev-native-library-dir` feature.
#[cfg(feature = "dev-native-library-dir")]
fn dev_library_dir(
    target: Target,
    lookup: &dyn Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    match target {
        Target::Macos | Target::Unix | Target::Windows => lookup(LIBRARY_DIR_ENV)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from),
        Target::Android | Target::Ios | Target::Other => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn present<'a>(files: &'a [&'a str]) -> impl Fn(&Path) -> bool + 'a {
        move |path| files.iter().any(|f| path == Path::new(f))
    }

    #[test]
    fn android_is_the_bare_file_name_without_an_existence_check() {
        let got = resolve("probe", Target::Android, Path::new("/x/app"), None, &|_| {
            false
        });
        assert_eq!(got, Some(PathBuf::from("libprobe.so")));
    }

    #[test]
    fn ios_uses_the_framework_layout() {
        let file = "/app/Frameworks/KiloRaw.framework/KiloRaw";
        let got = resolve(
            "kilo_raw",
            Target::Ios,
            Path::new("/app/Demo"),
            None,
            &present(&[file]),
        );
        assert_eq!(got, Some(PathBuf::from(file)));
        let got = resolve(
            "kilo_raw",
            Target::Ios,
            Path::new("/app/Demo"),
            None,
            &|_| false,
        );
        assert_eq!(got, None);
    }

    /// An absolute directory on every host (`/env` is not absolute on Windows). Only a path:
    /// nothing is created there.
    fn env_dir() -> PathBuf {
        std::env::temp_dir().join("frust-paths-native-env")
    }

    /// Each desktop layout: the target, its executable, the library's file name and the bundled
    /// path `resolve` finds beside that executable.
    fn desktop_layouts() -> [(Target, &'static str, &'static str, &'static str); 3] {
        [
            (
                Target::Macos,
                "/A.app/Contents/MacOS/A",
                "libprobe.dylib",
                "/A.app/Contents/MacOS/../Frameworks/libprobe.dylib",
            ),
            (
                Target::Unix,
                "/opt/app/bin",
                "libprobe.so",
                "/opt/app/lib/libprobe.so",
            ),
            (
                Target::Windows,
                "/opt/app/app.exe",
                "probe.dll",
                "/opt/app/probe.dll",
            ),
        ]
    }

    /// `exists` for `files` plus the library staged in [`env_dir`].
    fn present_with_env<'a>(file: &'a str, files: &'a [&'a str]) -> impl Fn(&Path) -> bool + 'a {
        move |path| path == env_dir().join(file) || files.iter().any(|f| path == Path::new(f))
    }

    #[test]
    fn ios_ignores_the_environment_directory() {
        let env = env_dir();
        let got = resolve(
            "probe",
            Target::Ios,
            Path::new("/app/Demo"),
            Some(&env),
            &present_with_env("libprobe.dylib", &[]),
        );
        assert_eq!(got, None);
    }

    #[test]
    fn android_ignores_the_environment_directory() {
        let env = env_dir();
        let got = resolve(
            "probe",
            Target::Android,
            Path::new("/x/app"),
            Some(&env),
            &|_| true,
        );
        assert_eq!(got, Some(PathBuf::from("libprobe.so")));
    }

    /// Without the feature (the default, every built app) an environment directory changes
    /// nothing: the bundled library is found, or nothing is.
    #[cfg(not(feature = "dev-native-library-dir"))]
    #[test]
    fn without_the_feature_the_environment_directory_is_ignored() {
        let env = env_dir();
        for (target, exe, file, bundle) in desktop_layouts() {
            let exe = Path::new(exe);
            let got = resolve(
                "probe",
                target,
                exe,
                Some(&env),
                &present_with_env(file, &[bundle]),
            );
            assert_eq!(got, Some(PathBuf::from(bundle)), "{target:?}");
            let got = resolve(
                "probe",
                target,
                exe,
                Some(&env),
                &present_with_env(file, &[]),
            );
            assert_eq!(got, None, "{target:?}: the staged file alone is never used");
        }
    }

    /// With the feature (a development run) an absolute environment directory wins when the file
    /// is there, and the bundle answers otherwise.
    #[cfg(feature = "dev-native-library-dir")]
    #[test]
    fn with_the_feature_an_absolute_environment_directory_wins() {
        let env = env_dir();
        for (target, exe, file, bundle) in desktop_layouts() {
            let exe = Path::new(exe);
            let bundled = [bundle];
            let both = present_with_env(file, &bundled);
            let got = resolve("probe", target, exe, Some(&env), &both);
            assert_eq!(got, Some(env.join(file)), "{target:?}");
            let got = resolve("probe", target, exe, None, &both);
            assert_eq!(got, Some(PathBuf::from(bundle)), "{target:?}");
            let got = resolve("probe", target, exe, Some(&env), &present(&[bundle]));
            assert_eq!(got, Some(PathBuf::from(bundle)), "{target:?}");
        }
    }

    /// With the feature, a relative or empty value is ignored even when a file is there.
    #[cfg(feature = "dev-native-library-dir")]
    #[test]
    fn with_the_feature_a_relative_or_empty_directory_is_ignored() {
        for (target, exe, file, bundle) in desktop_layouts() {
            let exe = Path::new(exe);
            for dir in ["env", "./env", ""] {
                let relative = Path::new(dir).join(file);
                let exists = |path: &Path| path == relative || path == Path::new(bundle);
                let got = resolve("probe", target, exe, Some(Path::new(dir)), &exists);
                assert_eq!(got, Some(PathBuf::from(bundle)), "{target:?} {dir:?}");
                let got = resolve("probe", target, exe, Some(Path::new(dir)), &|path| {
                    path == relative
                });
                assert_eq!(got, None, "{target:?} {dir:?}");
            }
        }
    }

    /// With the feature, the variable is looked up on the three desktop targets only, and an
    /// empty value reads as unset.
    #[cfg(feature = "dev-native-library-dir")]
    #[test]
    fn with_the_feature_only_desktop_targets_read_the_variable() {
        let value = env_dir().into_os_string();
        let lookup = |key: &str| {
            assert_eq!(key, LIBRARY_DIR_ENV);
            Some(value.clone())
        };
        for target in [Target::Macos, Target::Unix, Target::Windows] {
            assert_eq!(
                dev_library_dir(target, &lookup),
                Some(env_dir()),
                "{target:?}"
            );
            let empty = |_: &str| Some(std::ffi::OsString::new());
            assert_eq!(dev_library_dir(target, &empty), None, "{target:?}");
        }
        let never = |key: &str| -> Option<std::ffi::OsString> { panic!("looked up {key}") };
        for target in [Target::Android, Target::Ios, Target::Other] {
            assert_eq!(dev_library_dir(target, &never), None, "{target:?}");
        }
    }

    #[test]
    fn unix_finds_the_bundle_then_the_per_app_directory() {
        let exe = Path::new("/usr/bin/app");
        let bundle = "/usr/bin/lib/libprobe.so";
        let per_app = "/usr/bin/../lib/app/libprobe.so";
        let go = |files: &[&str]| resolve("probe", Target::Unix, exe, None, &present(files));
        assert_eq!(go(&[bundle]), Some(PathBuf::from(bundle)));
        assert_eq!(go(&[per_app]), Some(PathBuf::from(per_app)));
        assert_eq!(go(&[bundle, per_app]), Some(PathBuf::from(bundle)));
        assert_eq!(go(&[]), None);
        // Another executable's directory is never searched.
        assert_eq!(go(&["/usr/bin/../lib/other/libprobe.so"]), None);
    }

    #[test]
    fn unix_without_an_executable_file_name_does_not_panic() {
        for exe in ["/", "", ".."] {
            let got = resolve("probe", Target::Unix, Path::new(exe), None, &|_| false);
            assert_eq!(got, None, "{exe:?}");
        }
    }

    #[test]
    fn a_missing_file_is_none_on_desktop() {
        let env = env_dir();
        for target in [Target::Macos, Target::Unix, Target::Windows] {
            let got = resolve(
                "probe",
                target,
                Path::new("/opt/app/bin"),
                Some(&env),
                &|_| false,
            );
            assert_eq!(got, None, "{target:?}");
        }
    }

    #[test]
    fn other_targets_are_none() {
        let got = resolve("probe", Target::Other, Path::new("/a/b"), None, &|_| true);
        assert_eq!(got, None);
    }

    #[test]
    fn an_invalid_name_is_none() {
        let long = "a".repeat(MAX_NAME_LEN + 1);
        for name in [
            "", "Probe", "pro-be", "pro.be", "a/b", "../x", "pröbe", "a b", "_x", "9lib", &long,
        ] {
            for target in [
                Target::Android,
                Target::Ios,
                Target::Macos,
                Target::Unix,
                Target::Windows,
            ] {
                let got = resolve(name, target, Path::new("/a/b"), None, &|_| true);
                assert_eq!(got, None, "{name:?} {target:?}");
            }
        }
    }

    #[test]
    fn the_longest_name_and_inner_digits_are_valid() {
        assert!(valid_name(&"a".repeat(MAX_NAME_LEN)));
        assert!(valid_name("a9_b"));
        assert!(!valid_name(&"a".repeat(MAX_NAME_LEN + 1)));
    }

    #[test]
    fn framework_names_are_upper_camel_without_underscores() {
        assert_eq!(framework_name("probe"), "Probe");
        assert_eq!(framework_name("kilo_raw"), "KiloRaw");
        assert_eq!(framework_name("a_b_c1"), "ABC1");
        assert_eq!(framework_name("x9"), "X9");
    }

    #[test]
    fn the_public_function_rejects_invalid_names() {
        assert_eq!(native_library("Bad Name"), None);
    }
}
