//! Extra native dynamic libraries an app ships (`[[native-library]]` in
//! `frust.toml`).
//!
//! This module owns the resolved, validated model ([`NativeLibrary`]) and the
//! naming rules every platform shares; building, staging and packaging live
//! in the [`desktop`], [`android`] and [`ios`] submodules, filled by later
//! steps. Nothing here changes build, run or packaging behaviour.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use crate::manifest::{Manifest, NativeLibrarySection};
use crate::packages::{CargoLocator, GraphLocator};
use crate::plugin::plugin_native_libraries;
use crate::process::RealProcessRunner;

pub mod android;
pub mod desktop;
pub mod ios;

/// Longest accepted library name.
const MAX_NAME_LEN: usize = 64;

/// A platform a prebuilt library can be supplied for (the `prebuilt` keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TargetKey {
    /// Android `arm64-v8a`.
    AndroidArm64,
    /// Android `armeabi-v7a`.
    AndroidArm,
    /// Android `x86_64`.
    AndroidX64,
    /// iOS device.
    Ios,
    /// iOS simulator.
    IosSim,
    /// macOS.
    Macos,
    /// Linux x86-64.
    LinuxX64,
    /// Linux arm64.
    LinuxArm64,
    /// Windows x86-64.
    WindowsX64,
}

impl TargetKey {
    /// Every key, in manifest documentation order.
    pub const ALL: [TargetKey; 9] = [
        TargetKey::AndroidArm64,
        TargetKey::AndroidArm,
        TargetKey::AndroidX64,
        TargetKey::Ios,
        TargetKey::IosSim,
        TargetKey::Macos,
        TargetKey::LinuxX64,
        TargetKey::LinuxArm64,
        TargetKey::WindowsX64,
    ];

    /// The key as spelled in `frust.toml`.
    pub fn as_str(self) -> &'static str {
        match self {
            TargetKey::AndroidArm64 => "android-arm64",
            TargetKey::AndroidArm => "android-arm",
            TargetKey::AndroidX64 => "android-x64",
            TargetKey::Ios => "ios",
            TargetKey::IosSim => "ios-sim",
            TargetKey::Macos => "macos",
            TargetKey::LinuxX64 => "linux-x64",
            TargetKey::LinuxArm64 => "linux-arm64",
            TargetKey::WindowsX64 => "windows-x64",
        }
    }

    /// Parses a manifest key; `None` for anything outside the nine known keys.
    pub fn parse(key: &str) -> Option<TargetKey> {
        Self::ALL.into_iter().find(|t| t.as_str() == key)
    }

    /// The Android ABI directory name, `None` for non-Android keys.
    pub fn android_abi(self) -> Option<&'static str> {
        match self {
            TargetKey::AndroidArm64 => Some("arm64-v8a"),
            TargetKey::AndroidArm => Some("armeabi-v7a"),
            TargetKey::AndroidX64 => Some("x86_64"),
            _ => None,
        }
    }

    /// The Rust target triple, `None` for [`TargetKey::Macos`] whose triple
    /// is the host's and is resolved by the caller.
    pub fn rust_triple(self) -> Option<&'static str> {
        match self {
            TargetKey::AndroidArm64 => Some("aarch64-linux-android"),
            TargetKey::AndroidArm => Some("armv7-linux-androideabi"),
            TargetKey::AndroidX64 => Some("x86_64-linux-android"),
            TargetKey::Ios => Some("aarch64-apple-ios"),
            TargetKey::IosSim => Some("aarch64-apple-ios-sim"),
            TargetKey::Macos => None,
            TargetKey::LinuxX64 => Some("x86_64-unknown-linux-gnu"),
            TargetKey::LinuxArm64 => Some("aarch64-unknown-linux-gnu"),
            TargetKey::WindowsX64 => Some("x86_64-pc-windows-msvc"),
        }
    }
}

/// Who declared a library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// The app's own `frust.toml`.
    App,
    /// A plugin's manifest table.
    Plugin {
        /// The plugin's id.
        id: String,
    },
}

impl std::fmt::Display for Origin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Origin::App => f.write_str("the app's `frust.toml`"),
            Origin::Plugin { id } => write!(f, "plugin `{id}`"),
        }
    }
}

/// Where a library's binary comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeLibrarySource {
    /// Built from a cargo package with a `cdylib` target.
    Package {
        /// The cargo package name.
        package: String,
        /// Cargo profile; `None` follows the app's profile for the build mode.
        profile: Option<String>,
    },
    /// Supplied per target as an existing file (absolute paths).
    Prebuilt(BTreeMap<TargetKey, PathBuf>),
}

/// One validated native library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeLibrary {
    /// Library name, without prefix or extension.
    pub name: String,
    /// Where the binary comes from.
    pub source: NativeLibrarySource,
    /// Who declared it.
    pub origin: Origin,
}

/// Why a `[[native-library]]` declaration is refused.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum NativeLibraryError {
    /// The name breaks the naming rule.
    #[error(
        "invalid native library name `{name}`: use lowercase ASCII letters, digits and `_`, \
         starting with a letter, at most {MAX_NAME_LEN} characters"
    )]
    InvalidName {
        /// The offending name.
        name: String,
    },
    /// Two entries share a name.
    #[error(
        "native library `{name}` is declared twice: names must be unique, remove or rename one"
    )]
    DuplicateName {
        /// The repeated name.
        name: String,
    },
    /// Two entries from different origins, or two plugin entries, share a name.
    #[error(
        "native library `{name}` is declared by {first} and by {second}: names must be unique, \
         rename one of them"
    )]
    DuplicateAcrossOrigins {
        /// The repeated name.
        name: String,
        /// The origin that declared it first.
        first: String,
        /// The origin that declared it again.
        second: String,
    },
    /// A plugin's declaration is invalid.
    #[error("plugin `{plugin}`: {source}")]
    InPlugin {
        /// The plugin's id.
        plugin: String,
        /// What is wrong with the declaration.
        source: Box<NativeLibraryError>,
    },
    /// A plugin builds a package that is not in the app's dependency graph.
    #[error(
        "plugin `{plugin}` ships native library `{name}` built from package `{package}`, which \
         cargo cannot find in this app's dependency graph or workspace: add `{package}` as a \
         dependency of the plugin or the app"
    )]
    PluginPackageNotFound {
        /// The library.
        name: String,
        /// The cargo package that is missing.
        package: String,
        /// The plugin's id.
        plugin: String,
    },
    /// The dependency graph could not be read to find plugin libraries.
    #[error("could not read the dependency graph to find plugin native libraries: {reason}")]
    PluginDiscovery {
        /// Why the graph could not be read.
        reason: String,
    },
    /// Two names map to one iOS framework name.
    #[error(
        "native libraries `{first}` and `{second}` both become the iOS framework `{framework}`: \
         rename one of them"
    )]
    DuplicateFramework {
        /// The first name.
        first: String,
        /// The second name.
        second: String,
        /// The shared framework name.
        framework: String,
    },
    /// Neither `package` nor `prebuilt`.
    #[error(
        "native library `{name}` has no source: set `package` or a `[native-library.prebuilt]` table"
    )]
    MissingSource {
        /// The library.
        name: String,
    },
    /// Both `package` and `prebuilt`.
    #[error("native library `{name}` sets both `package` and `prebuilt`: keep exactly one")]
    BothSources {
        /// The library.
        name: String,
    },
    /// `profile` without `package`.
    #[error(
        "native library `{name}` sets `profile` with `prebuilt`: `profile` only applies to a `package` source, remove it"
    )]
    ProfileWithPrebuilt {
        /// The library.
        name: String,
    },
    /// Empty `package` or `profile`.
    #[error("native library `{name}` has an empty `{key}`: set a value or remove the key")]
    EmptyValue {
        /// The library.
        name: String,
        /// The key that is empty.
        key: &'static str,
    },
    /// A `prebuilt` table with no entries.
    #[error("native library `{name}` has an empty `prebuilt` table: add at least one target")]
    EmptyPrebuilt {
        /// The library.
        name: String,
    },
    /// A `prebuilt` key outside the nine known ones.
    #[error(
        "native library `{name}` has unknown prebuilt target `{key}`: use one of {}",
        TargetKey::ALL.map(TargetKey::as_str).join(", ")
    )]
    UnknownTarget {
        /// The library.
        name: String,
        /// The unknown key.
        key: String,
    },
    /// A `prebuilt` path that is empty or could leave the project.
    #[error(
        "native library `{name}` prebuilt `{target}` path `{path}` is unsafe: it {reason}; use a \
         project-relative path written with `/`"
    )]
    UnsafePath {
        /// The library.
        name: String,
        /// The target key.
        target: String,
        /// The path as written.
        path: String,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// A `package` whose cdylib artifact stem differs from `name`.
    #[error(
        "native library `{name}` builds package `{package}`, whose artifact is `{artifact}`: \
         rename `name` to `{artifact}` or the package so they match"
    )]
    NameArtifactMismatch {
        /// The library.
        name: String,
        /// The cargo package.
        package: String,
        /// The artifact stem cargo produces.
        artifact: String,
    },
}

/// The app's native libraries followed by those of every plugin in the app's
/// dependency graph: the app's own `[[native-library]]` entries in declaration
/// order, then each plugin's (plugins ordered by package name, entries in
/// declaration order). Prebuilt paths are made absolute, against `project_dir`
/// for the app and against the plugin's package directory for a plugin.
///
/// The dependency graph is read with one `cargo metadata` run, skipped when
/// `project_dir` has no `Cargo.toml`. When cargo cannot read the graph the
/// app's own libraries are returned alone: the build that follows runs cargo
/// on the same manifest and reports the real failure, so nothing ships
/// silently without a plugin's library. [`resolve_with`] reports that
/// failure instead. A plugin that declares nothing adds
/// nothing. A name declared twice, by the app and a plugin or by two plugins,
/// is an error naming both origins.
pub fn resolve(
    project_dir: &Path,
    manifest: &Manifest,
) -> Result<Vec<NativeLibrary>, NativeLibraryError> {
    match resolve_with(
        project_dir,
        manifest,
        &CargoLocator::new(&RealProcessRunner),
    ) {
        Err(NativeLibraryError::PluginDiscovery { .. }) => resolve_app(project_dir, manifest),
        other => other,
    }
}

/// [`resolve`] reading the dependency graph through `locator`; a graph that
/// cannot be read is [`NativeLibraryError::PluginDiscovery`].
pub fn resolve_with(
    project_dir: &Path,
    manifest: &Manifest,
    locator: &dyn GraphLocator,
) -> Result<Vec<NativeLibrary>, NativeLibraryError> {
    let mut out = resolve_app(project_dir, manifest)?;
    if !project_dir.join("Cargo.toml").is_file() {
        return Ok(out);
    }
    let graph =
        locator
            .package_graph(project_dir)
            .map_err(|err| NativeLibraryError::PluginDiscovery {
                reason: err.to_string(),
            })?;
    let plugins = plugin_native_libraries(&graph);
    for plugin in plugins {
        for library in plugin.libraries? {
            if let NativeLibrarySource::Package { package, .. } = &library.source
                && !graph.packages.iter().any(|p| p.name == *package)
            {
                return Err(NativeLibraryError::PluginPackageNotFound {
                    name: library.name,
                    package: package.clone(),
                    plugin: plugin.plugin_id,
                });
            }
            out.push(library);
        }
    }
    check_unique(&out)?;
    Ok(out)
}

/// Rejects a name, or an iOS framework name, used by two entries, naming the
/// origin of each.
fn check_unique(libraries: &[NativeLibrary]) -> Result<(), NativeLibraryError> {
    let mut names: BTreeMap<&str, &Origin> = BTreeMap::new();
    let mut frameworks: BTreeMap<String, &NativeLibrary> = BTreeMap::new();
    for library in libraries {
        if let Some(first) = names.insert(&library.name, &library.origin) {
            return Err(
                if *first == library.origin && library.origin == Origin::App {
                    NativeLibraryError::DuplicateName {
                        name: library.name.clone(),
                    }
                } else {
                    NativeLibraryError::DuplicateAcrossOrigins {
                        name: library.name.clone(),
                        first: first.to_string(),
                        second: library.origin.to_string(),
                    }
                },
            );
        }
        let framework = framework_name(&library.name);
        if let Some(first) = frameworks.insert(framework.clone(), library) {
            return Err(NativeLibraryError::DuplicateFramework {
                first: first.name.clone(),
                second: library.name.clone(),
                framework,
            });
        }
    }
    Ok(())
}

/// Validates the app's own `[[native-library]]` entries.
fn resolve_app(
    project_dir: &Path,
    manifest: &Manifest,
) -> Result<Vec<NativeLibrary>, NativeLibraryError> {
    let mut out = Vec::with_capacity(manifest.native_library.len());
    for section in &manifest.native_library {
        out.push(resolve_section(project_dir, section, Origin::App)?);
    }
    check_unique(&out)?;
    Ok(out)
}

/// Validates one declaration, whichever manifest it came from, and resolves
/// its prebuilt paths against `base_dir`. The one place the rules live: the
/// app's `frust.toml` and a plugin's manifest table both go through it.
pub(crate) fn resolve_section(
    base_dir: &Path,
    section: &NativeLibrarySection,
    origin: Origin,
) -> Result<NativeLibrary, NativeLibraryError> {
    check_name(&section.name)?;
    Ok(NativeLibrary {
        name: section.name.clone(),
        source: resolve_source(base_dir, section)?,
        origin,
    })
}

fn check_name(name: &str) -> Result<(), NativeLibraryError> {
    let mut bytes = name.bytes();
    let ok = name.len() <= MAX_NAME_LEN
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(NativeLibraryError::InvalidName {
            name: name.to_string(),
        })
    }
}

fn resolve_source(
    project_dir: &Path,
    section: &NativeLibrarySection,
) -> Result<NativeLibrarySource, NativeLibraryError> {
    let name = &section.name;
    let empty = |key| NativeLibraryError::EmptyValue {
        name: name.clone(),
        key,
    };
    match (&section.package, &section.prebuilt) {
        (None, None) => Err(NativeLibraryError::MissingSource { name: name.clone() }),
        (Some(_), Some(_)) => Err(NativeLibraryError::BothSources { name: name.clone() }),
        (Some(package), None) => {
            if package.trim().is_empty() {
                return Err(empty("package"));
            }
            if section
                .profile
                .as_deref()
                .is_some_and(|p| p.trim().is_empty())
            {
                return Err(empty("profile"));
            }
            let artifact = cdylib_artifact(package);
            if artifact != *name {
                return Err(NativeLibraryError::NameArtifactMismatch {
                    name: name.clone(),
                    package: package.clone(),
                    artifact,
                });
            }
            Ok(NativeLibrarySource::Package {
                package: package.clone(),
                profile: section.profile.clone(),
            })
        }
        (None, Some(prebuilt)) => {
            if section.profile.is_some() {
                return Err(NativeLibraryError::ProfileWithPrebuilt { name: name.clone() });
            }
            if prebuilt.is_empty() {
                return Err(NativeLibraryError::EmptyPrebuilt { name: name.clone() });
            }
            let mut files = BTreeMap::new();
            for (key, path) in prebuilt {
                let target =
                    TargetKey::parse(key).ok_or_else(|| NativeLibraryError::UnknownTarget {
                        name: name.clone(),
                        key: key.clone(),
                    })?;
                let resolved = project_relative(project_dir, path).map_err(|reason| {
                    NativeLibraryError::UnsafePath {
                        name: name.clone(),
                        target: key.clone(),
                        path: path.clone(),
                        reason,
                    }
                })?;
                files.insert(target, resolved);
            }
            Ok(NativeLibrarySource::Prebuilt(files))
        }
    }
}

/// Resolves `path` against `project_dir`, refusing anything that could name
/// a file outside it: empty, control characters, a `\` separator, `..`, and
/// absolute paths. Applies the same rules as the desktop icon path.
fn project_relative(project_dir: &Path, path: &str) -> Result<PathBuf, &'static str> {
    if path.trim().is_empty() {
        return Err("is empty");
    }
    if path.chars().any(char::is_control) {
        return Err("contains a control character");
    }
    if path.contains('\\') {
        return Err("contains a `\\` separator");
    }
    let relative = Path::new(path);
    for component in relative.components() {
        match component {
            Component::ParentDir => return Err("contains a `..` component"),
            Component::RootDir | Component::Prefix(_) => {
                return Err("is an absolute path");
            }
            Component::Normal(_) | Component::CurDir => {}
        }
    }
    let resolved = project_dir.join(relative);
    if !resolved.starts_with(project_dir) {
        return Err("resolves outside the project directory");
    }
    Ok(resolved)
}

/// The file name a library `name` has on `target`: `lib<name>.so` for
/// Android and Linux, `lib<name>.dylib` for macOS, `<name>.dll` for Windows,
/// and the [`framework_name`] binary for iOS.
pub fn file_name(name: &str, target: TargetKey) -> String {
    match target {
        TargetKey::AndroidArm64
        | TargetKey::AndroidArm
        | TargetKey::AndroidX64
        | TargetKey::LinuxX64
        | TargetKey::LinuxArm64 => format!("lib{name}.so"),
        TargetKey::Macos => format!("lib{name}.dylib"),
        TargetKey::WindowsX64 => format!("{name}.dll"),
        TargetKey::Ios | TargetKey::IosSim => framework_name(name),
    }
}

/// The iOS framework (and binary) name for `name`: UpperCamelCase with
/// underscores removed (`probe` -> `Probe`, `kilo_raw` -> `KiloRaw`).
pub fn framework_name(name: &str) -> String {
    name.split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect()
}

/// The stem cargo gives a package's `cdylib` artifact: the package name with
/// hyphens as underscores.
pub fn cdylib_artifact(package: &str) -> String {
    package.replace('-', "_")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest;

    fn libs(extra: &str) -> Result<Vec<NativeLibrary>, NativeLibraryError> {
        let raw = format!("[app]\nname = \"a\"\norg = \"dev.f0x\"\n{extra}");
        let m = manifest::parse(&raw).unwrap();
        resolve(Path::new("/proj"), &m)
    }

    fn err(extra: &str) -> String {
        libs(extra).unwrap_err().to_string()
    }

    #[test]
    fn resolves_package_and_prebuilt() {
        let out = libs(
            "[[native-library]]\nname = \"probe_lib\"\npackage = \"probe-lib\"\nprofile = \"release\"\n\
             [[native-library]]\nname = \"codec\"\n[native-library.prebuilt]\n\
             android-arm64 = \"vendor/a/libcodec.so\"\nmacos = \"vendor/m/libcodec.dylib\"\n",
        )
        .unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].origin, Origin::App);
        assert_eq!(
            out[0].source,
            NativeLibrarySource::Package {
                package: "probe-lib".into(),
                profile: Some("release".into())
            }
        );
        let NativeLibrarySource::Prebuilt(files) = &out[1].source else {
            panic!("expected prebuilt");
        };
        assert_eq!(
            files[&TargetKey::AndroidArm64],
            Path::new("/proj/vendor/a/libcodec.so")
        );
        assert!(files.values().all(|p| p.is_absolute()));
    }

    #[test]
    fn no_key_resolves_empty() {
        assert!(libs("").unwrap().is_empty());
    }

    #[test]
    fn refusals_name_the_library() {
        let cases = [
            ("[[native-library]]\nname = \"zed\"\n", "no source"),
            (
                "[[native-library]]\nname = \"zed\"\npackage = \"zed\"\n[native-library.prebuilt]\nios = \"a\"\n",
                "both",
            ),
            (
                "[[native-library]]\nname = \"zed\"\nprofile = \"release\"\n[native-library.prebuilt]\nios = \"a\"\n",
                "profile",
            ),
            (
                "[[native-library]]\nname = \"Zed\"\npackage = \"Zed\"\n",
                "invalid native library name `Zed`",
            ),
            (
                "[[native-library]]\nname = \"1zed\"\npackage = \"1zed\"\n",
                "`1zed`",
            ),
            (
                "[[native-library]]\nname = \"zed\"\npackage = \"zed\"\n[[native-library]]\nname = \"zed\"\npackage = \"zed\"\n",
                "declared twice",
            ),
            (
                "[[native-library]]\nname = \"kilo_raw\"\npackage = \"kilo-raw\"\n[[native-library]]\nname = \"kilo__raw\"\npackage = \"kilo--raw\"\n",
                "KiloRaw",
            ),
            (
                "[[native-library]]\nname = \"zed\"\n[native-library.prebuilt]\nbeos = \"a\"\n",
                "unknown prebuilt target `beos`",
            ),
            (
                "[[native-library]]\nname = \"zed\"\n[native-library.prebuilt]\nios = \"../a\"\n",
                "unsafe",
            ),
            (
                "[[native-library]]\nname = \"zed\"\n[native-library.prebuilt]\nios = \"/etc/a\"\n",
                "absolute",
            ),
            (
                "[[native-library]]\nname = \"zed\"\npackage = \"zed-lib\"\n",
                "zed_lib",
            ),
        ];
        for (toml, needle) in cases {
            let msg = err(toml);
            assert!(msg.contains(needle), "{msg} should contain {needle}");
            assert!(
                msg.contains("zed")
                    || msg.contains("Zed")
                    || msg.contains("1zed")
                    || msg.contains("kilo"),
                "{msg}"
            );
        }
    }

    #[test]
    fn overlong_name_is_refused() {
        let name = "a".repeat(65);
        assert!(
            err(&format!(
                "[[native-library]]\nname = \"{name}\"\npackage = \"{name}\"\n"
            ))
            .contains("invalid")
        );
        let ok = "a".repeat(64);
        assert!(
            libs(&format!(
                "[[native-library]]\nname = \"{ok}\"\npackage = \"{ok}\"\n"
            ))
            .is_ok()
        );
    }

    #[test]
    fn unknown_table_key_is_a_parse_error() {
        let raw =
            "[app]\nname = \"a\"\norg = \"o\"\n[[native-library]]\nname = \"zed\"\nbogus = 1\n";
        assert!(manifest::parse(raw).is_err());
    }

    #[test]
    fn target_key_helpers_cover_every_target() {
        let expect = [
            (
                "android-arm64",
                Some("arm64-v8a"),
                Some("aarch64-linux-android"),
            ),
            (
                "android-arm",
                Some("armeabi-v7a"),
                Some("armv7-linux-androideabi"),
            ),
            ("android-x64", Some("x86_64"), Some("x86_64-linux-android")),
            ("ios", None, Some("aarch64-apple-ios")),
            ("ios-sim", None, Some("aarch64-apple-ios-sim")),
            ("macos", None, None),
            ("linux-x64", None, Some("x86_64-unknown-linux-gnu")),
            ("linux-arm64", None, Some("aarch64-unknown-linux-gnu")),
            ("windows-x64", None, Some("x86_64-pc-windows-msvc")),
        ];
        for (target, (key, abi, triple)) in TargetKey::ALL.into_iter().zip(expect) {
            assert_eq!(target.as_str(), key);
            assert_eq!(TargetKey::parse(key), Some(target));
            assert_eq!(target.android_abi(), abi);
            assert_eq!(target.rust_triple(), triple);
        }
        assert_eq!(TargetKey::parse("nope"), None);
    }

    #[test]
    fn file_names_per_target() {
        let expect = [
            (TargetKey::AndroidArm64, "libkilo_raw.so"),
            (TargetKey::AndroidArm, "libkilo_raw.so"),
            (TargetKey::AndroidX64, "libkilo_raw.so"),
            (TargetKey::Ios, "KiloRaw"),
            (TargetKey::IosSim, "KiloRaw"),
            (TargetKey::Macos, "libkilo_raw.dylib"),
            (TargetKey::LinuxX64, "libkilo_raw.so"),
            (TargetKey::LinuxArm64, "libkilo_raw.so"),
            (TargetKey::WindowsX64, "kilo_raw.dll"),
        ];
        for (target, name) in expect {
            assert_eq!(file_name("kilo_raw", target), name);
        }
    }

    #[test]
    fn framework_and_artifact_names() {
        assert_eq!(framework_name("probe"), "Probe");
        assert_eq!(framework_name("kilo_raw"), "KiloRaw");
        assert_eq!(framework_name("a1_b2"), "A1B2");
        assert_eq!(cdylib_artifact("probe-lib"), "probe_lib");
        assert_eq!(cdylib_artifact("probe"), "probe");
    }
}
