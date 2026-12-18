//! Run-time lookup of native libraries the `frust` tool bundled with the app.

use std::path::{Path, PathBuf};

/// Environment variable that points desktop runs (`frust run` is `cargo run`, not a bundle) at the
/// directory holding the staged library. Read on macOS, Linux and Windows only.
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

/// True for a declared library name: non-empty lowercase letters, digits and underscores.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// The iOS framework name of a library: UpperCamelCase of the name with underscores removed
/// (`probe` -> `Probe`, `kilo_raw` -> `KiloRaw`).
///
/// This is the same rule as `framework_name` in `frust-drive`'s `native_libs` module. It is written
/// twice because this crate has no `frust-*` dependencies.
fn framework_name(name: &str) -> String {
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
/// variable is not read); `exists` answers whether a file is present.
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
            .or_else(|| found(exe_dir.join("lib").join(format!("lib{name}.so")))),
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
/// - **macOS**: `$FRUST_NATIVE_LIBRARY_DIR/lib<name>.dylib` when the variable is set and the file
///   exists, else `<exe dir>/../Frameworks/lib<name>.dylib` when it exists, else `None`.
/// - **Linux and other Unix**: `$FRUST_NATIVE_LIBRARY_DIR/lib<name>.so` when set and present, else
///   `<exe dir>/lib/lib<name>.so` when it exists, else `None`.
/// - **Windows**: `$FRUST_NATIVE_LIBRARY_DIR/<name>.dll` when set and present, else
///   `<exe dir>/<name>.dll` when it exists, else `None`.
/// - **Web and any other target**: `None`.
///
/// The environment variable is how `frust run` (which is `cargo run`, not a bundle) points at the
/// staged library. It is never read on iOS or Android.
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
    let env_dir = match target {
        Target::Macos | Target::Unix | Target::Windows => std::env::var_os(LIBRARY_DIR_ENV)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from),
        _ => None,
    };
    resolve(name, target, &exe, env_dir.as_deref(), &|path| {
        path.is_file()
    })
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

    #[test]
    fn ios_ignores_the_environment_directory() {
        let got = resolve(
            "probe",
            Target::Ios,
            Path::new("/app/Demo"),
            Some(Path::new("/env")),
            &present(&["/env/libprobe.dylib"]),
        );
        assert_eq!(got, None);
    }

    #[test]
    fn macos_prefers_the_environment_then_the_bundle() {
        let bundle = "/A.app/Contents/MacOS/../Frameworks/libprobe.dylib";
        let exe = Path::new("/A.app/Contents/MacOS/A");
        let files = ["/env/libprobe.dylib", bundle];
        let got = resolve(
            "probe",
            Target::Macos,
            exe,
            Some(Path::new("/env")),
            &present(&files),
        );
        assert_eq!(got, Some(PathBuf::from("/env/libprobe.dylib")));
        let got = resolve("probe", Target::Macos, exe, None, &present(&files));
        assert_eq!(got, Some(PathBuf::from(bundle)));
        let got = resolve(
            "probe",
            Target::Macos,
            exe,
            Some(Path::new("/env")),
            &present(&[bundle]),
        );
        assert_eq!(got, Some(PathBuf::from(bundle)));
    }

    #[test]
    fn unix_prefers_the_environment_then_the_lib_directory() {
        let exe = Path::new("/opt/app/bin");
        let files = ["/env/libprobe.so", "/opt/app/lib/libprobe.so"];
        let got = resolve(
            "probe",
            Target::Unix,
            exe,
            Some(Path::new("/env")),
            &present(&files),
        );
        assert_eq!(got, Some(PathBuf::from("/env/libprobe.so")));
        let got = resolve("probe", Target::Unix, exe, None, &present(&files));
        assert_eq!(got, Some(PathBuf::from("/opt/app/lib/libprobe.so")));
    }

    #[test]
    fn windows_prefers_the_environment_then_the_exe_directory() {
        let exe = Path::new("/opt/app/app.exe");
        let files = ["/env/probe.dll", "/opt/app/probe.dll"];
        let got = resolve(
            "probe",
            Target::Windows,
            exe,
            Some(Path::new("/env")),
            &present(&files),
        );
        assert_eq!(got, Some(PathBuf::from("/env/probe.dll")));
        let got = resolve("probe", Target::Windows, exe, None, &present(&files));
        assert_eq!(got, Some(PathBuf::from("/opt/app/probe.dll")));
    }

    #[test]
    fn a_missing_file_is_none_on_desktop() {
        for target in [Target::Macos, Target::Unix, Target::Windows] {
            let got = resolve(
                "probe",
                target,
                Path::new("/opt/app/bin"),
                Some(Path::new("/env")),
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
        for name in [
            "", "Probe", "pro-be", "pro.be", "a/b", "../x", "pröbe", "a b",
        ] {
            for target in [Target::Android, Target::Ios, Target::Unix] {
                let got = resolve(name, target, Path::new("/a/b"), None, &|_| true);
                assert_eq!(got, None, "{name:?} {target:?}");
            }
        }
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
