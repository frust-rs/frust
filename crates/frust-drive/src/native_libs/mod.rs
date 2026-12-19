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
use crate::process::ProcessRunner;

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
    #[error(
        "could not read the dependency graph, so native libraries declared by plugins could not \
         be resolved: {reason}"
    )]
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
    /// A `profile` that cannot name a cargo output directory.
    #[error(
        "native library `{name}` has an invalid profile `{profile}`: use ASCII letters, digits, `-` and `_`, \
         not starting with `-` (`test` and `bench` are not build profiles of a library)"
    )]
    InvalidProfile {
        /// The library.
        name: String,
        /// The offending profile.
        profile: String,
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

/// Which kind of lane consumes a [`Resolution`], and so what a dependency
/// graph that cannot be read means for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    /// A build or bundle lane (`frust build`, installers): the artifact must
    /// carry every declared library, so an unreadable graph is an error.
    Build,
    /// A development run (`frust run` on any target, hot sessions): an
    /// unreadable graph is one warning line, and the app's own libraries are
    /// still staged.
    Run,
}

/// What [`resolve`] found: the libraries, and whether the plugin half of the
/// list is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    /// The app's own libraries in declaration order, then every plugin's.
    /// Only the app's own when [`plugin_discovery_failure`] is set.
    ///
    /// [`plugin_discovery_failure`]: Resolution::plugin_discovery_failure
    pub libraries: Vec<NativeLibrary>,
    /// Why the dependency graph could not be read (cargo's own text), when it
    /// could not: the libraries plugins declare are then unknown, not absent.
    pub plugin_discovery_failure: Option<String>,
}

impl Resolution {
    /// A resolution whose plugin half is known.
    pub fn complete(libraries: Vec<NativeLibrary>) -> Self {
        Self {
            libraries,
            plugin_discovery_failure: None,
        }
    }

    /// Whether the dependency graph was read (or the project has none), so
    /// [`libraries`](Self::libraries) is every declared library.
    pub fn is_complete(&self) -> bool {
        self.plugin_discovery_failure.is_none()
    }

    /// The libraries of a complete resolution; an incomplete one is
    /// [`NativeLibraryError::PluginDiscovery`] naming cargo's text.
    pub fn strict(self) -> Result<Vec<NativeLibrary>, NativeLibraryError> {
        match self.plugin_discovery_failure {
            None => Ok(self.libraries),
            Some(reason) => Err(NativeLibraryError::PluginDiscovery { reason }),
        }
    }

    /// The single warning line a development run prints for an incomplete
    /// resolution, cargo's text folded onto it; `None` when complete.
    pub fn warning(&self) -> Option<String> {
        let reason = self.plugin_discovery_failure.as_deref()?;
        let reason = reason
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        Some(format!(
            "warning: native libraries declared by plugins are not staged: could not read the \
             dependency graph: {reason}"
        ))
    }

    /// The libraries whatever the graph read did, after sending
    /// [`warning`](Self::warning), if any, to `on_line`.
    pub fn lenient(self, on_line: &mut dyn FnMut(&str)) -> Vec<NativeLibrary> {
        if let Some(warning) = self.warning() {
            on_line(&warning);
        }
        self.libraries
    }

    /// [`strict`](Self::strict) for [`Lane::Build`],
    /// [`lenient`](Self::lenient) for [`Lane::Run`].
    pub fn for_lane(
        self,
        lane: Lane,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<Vec<NativeLibrary>, NativeLibraryError> {
        match lane {
            Lane::Build => self.strict(),
            Lane::Run => Ok(self.lenient(on_line)),
        }
    }
}

/// The app's native libraries followed by those of every plugin in the app's
/// dependency graph: the app's own `[[native-library]]` entries in declaration
/// order, then each plugin's (plugins ordered by package name, entries in
/// declaration order). Prebuilt paths are made absolute, against `project_dir`
/// for the app and against the plugin's package directory for a plugin.
///
/// The dependency graph is read with one `cargo metadata` run through
/// `runner`, skipped when `project_dir` has no `Cargo.toml`. A graph cargo
/// cannot read is not an error here: the [`Resolution`] carries the app's own
/// libraries and cargo's text, and the caller decides what that means for its
/// lane ([`Resolution::for_lane`]). A plugin that declares nothing adds
/// nothing. A name declared twice, by the app and a plugin or by two plugins,
/// is an error naming both origins.
pub fn resolve(
    project_dir: &Path,
    manifest: &Manifest,
    runner: &dyn ProcessRunner,
) -> Result<Resolution, NativeLibraryError> {
    resolve_from(project_dir, manifest, &CargoLocator::new(runner))
}

/// [`resolve`] reading the dependency graph through `locator`, for a caller
/// that shares one graph read between several steps.
pub fn resolve_from(
    project_dir: &Path,
    manifest: &Manifest,
    locator: &dyn GraphLocator,
) -> Result<Resolution, NativeLibraryError> {
    let app = resolve_app(project_dir, manifest)?;
    if !project_dir.join("Cargo.toml").is_file() {
        return Ok(Resolution::complete(app));
    }
    match locator.package_graph(project_dir) {
        Ok(graph) => with_plugins(app, &graph).map(Resolution::complete),
        Err(err) => Ok(Resolution {
            libraries: app,
            plugin_discovery_failure: Some(err.to_string()),
        }),
    }
}

/// [`resolve_from`] where a graph that cannot be read is
/// [`NativeLibraryError::PluginDiscovery`] ([`Resolution::strict`]).
pub fn resolve_with(
    project_dir: &Path,
    manifest: &Manifest,
    locator: &dyn GraphLocator,
) -> Result<Vec<NativeLibrary>, NativeLibraryError> {
    resolve_from(project_dir, manifest, locator)?.strict()
}

/// `app` followed by every plugin library `graph` declares, checked for
/// packages cargo cannot find and for names used twice.
fn with_plugins(
    mut out: Vec<NativeLibrary>,
    graph: &crate::packages::PackageGraph,
) -> Result<Vec<NativeLibrary>, NativeLibraryError> {
    let plugins = plugin_native_libraries(graph);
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
            if let Some(profile) = section.profile.as_deref() {
                let chars_ok = profile
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
                // A leading `-` would reach cargo as a flag, not as the profile's name.
                if !chars_ok || profile.starts_with('-') || matches!(profile, "test" | "bench") {
                    return Err(NativeLibraryError::InvalidProfile {
                        name: name.clone(),
                        profile: profile.to_string(),
                    });
                }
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
pub(crate) fn project_relative(project_dir: &Path, path: &str) -> Result<PathBuf, &'static str> {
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

/// Canned `cargo metadata` answers for the lanes' tests: a readable graph
/// with or without a plugin library, and one cargo cannot read.
#[cfg(test)]
pub(crate) mod test_support {
    use std::fs;
    use std::path::Path;

    use crate::process::Output;

    /// cargo's text in [`unreadable_graph`].
    pub(crate) const CARGO_TEXT: &str =
        "error: failed to load manifest for dependency `vendor-kit`";

    /// The one graph read [`super::resolve`] runs for the project at `dir`.
    pub(crate) fn graph_read_key(dir: &Path) -> String {
        format!(
            "cargo metadata --format-version 1 --manifest-path {}",
            dir.join("Cargo.toml").display()
        )
    }

    /// Writes a minimal `Cargo.toml` for package `app` into `dir`, so the
    /// graph is read.
    pub(crate) fn write_cargo_toml(dir: &Path) {
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
    }

    fn package(name: &str, dir: &Path, metadata: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "name": name,
            "version": "0.1.0",
            "id": format!("{name} 0.1.0"),
            "source": null,
            "manifest_path": dir.join("Cargo.toml"),
            "features": {},
            "metadata": metadata,
            "dependencies": [],
        })
    }

    fn graph(packages: Vec<serde_json::Value>) -> Output {
        Output {
            success: true,
            stdout: serde_json::json!({
                "packages": packages,
                "workspace_members": ["app 0.1.0"],
                "resolve": null,
                "version": 1,
            })
            .to_string(),
            stderr: String::new(),
        }
    }

    /// cargo's answer for the app at `dir` with no dependencies.
    pub(crate) fn app_only_graph(dir: &Path) -> Output {
        graph(vec![package("app", dir, serde_json::Value::Null)])
    }

    /// cargo's answer for the app at `dir` depending on plugin `vendor-kit`
    /// at `plugin_dir`, which declares the prebuilt library `vendor` with
    /// `prebuilt` (target key, plugin-relative path) files.
    pub(crate) fn graph_with_plugin(
        dir: &Path,
        plugin_dir: &Path,
        prebuilt: &[(&str, &str)],
    ) -> Output {
        let files: serde_json::Map<String, serde_json::Value> = prebuilt
            .iter()
            .map(|(key, path)| (key.to_string(), serde_json::Value::from(*path)))
            .collect();
        let metadata = serde_json::json!({
            "frust": { "plugin": {
                "id": "vendor-kit",
                "summary": "Vendor kit",
                "native-library": [{ "name": "vendor", "prebuilt": files }],
            }}
        });
        graph(vec![
            package("app", dir, serde_json::Value::Null),
            package("vendor-kit", plugin_dir, metadata),
        ])
    }

    /// A graph read cargo fails with [`CARGO_TEXT`].
    pub(crate) fn unreadable_graph() -> Output {
        Output {
            success: false,
            stdout: String::new(),
            stderr: CARGO_TEXT.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;
    use crate::manifest;
    use crate::process::FakeProcessRunner;

    fn libs(extra: &str) -> Result<Vec<NativeLibrary>, NativeLibraryError> {
        let raw = format!("[app]\nname = \"a\"\norg = \"dev.f0x\"\n{extra}");
        let m = manifest::parse(&raw).unwrap();
        resolve(Path::new("/proj"), &m, &FakeProcessRunner::new()).and_then(Resolution::strict)
    }

    fn temp_project(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "frust-drive-native-resolve-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_cargo_toml(&dir);
        dir
    }

    const OWN: &str = "[[native-library]]\nname = \"own\"\n[native-library.prebuilt]\n\
                       linux-x64 = \"vendor/libown.so\"\n";

    fn app_manifest(extra: &str) -> Manifest {
        manifest::parse(&format!(
            "[app]\nname = \"app\"\norg = \"dev.f0x\"\n{extra}"
        ))
        .unwrap()
    }

    /// The graph is read through the caller's runner; a plugin's library
    /// follows the app's own, as before.
    #[test]
    fn a_healthy_graph_lists_the_app_then_the_plugin() {
        let dir = temp_project("healthy");
        let plugin = dir.join("plugin");
        let runner = FakeProcessRunner::new().with(
            graph_read_key(&dir),
            graph_with_plugin(&dir, &plugin, &[("linux-x64", "lib/libvendor.so")]),
        );
        let resolution = resolve(&dir, &app_manifest(OWN), &runner).unwrap();
        assert!(resolution.is_complete());
        assert_eq!(resolution.warning(), None);
        let names: Vec<_> = resolution
            .libraries
            .iter()
            .map(|l| l.name.as_str())
            .collect();
        assert_eq!(names, ["own", "vendor"]);
        assert_eq!(resolution.libraries[0].origin, Origin::App);
        assert_eq!(
            resolution.libraries[1].origin,
            Origin::Plugin {
                id: "vendor-kit".into()
            }
        );
        assert_eq!(
            resolution.libraries[1].source,
            NativeLibrarySource::Prebuilt(BTreeMap::from([(
                TargetKey::LinuxX64,
                plugin.join("lib/libvendor.so")
            )]))
        );
        let strict = resolution.clone().strict().unwrap();
        assert_eq!(strict, resolution.libraries);
        let mut lines = Vec::new();
        assert_eq!(
            resolution
                .clone()
                .for_lane(Lane::Run, &mut |l| lines.push(l.to_string()))
                .unwrap(),
            strict
        );
        assert!(lines.is_empty(), "{lines:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An unreadable graph keeps the app's own libraries and cargo's text:
    /// a build lane refuses with it, a run lane warns once and goes on.
    #[test]
    fn an_unreadable_graph_is_strict_for_builds_and_one_warning_for_runs() {
        let dir = temp_project("unreadable");
        let runner = FakeProcessRunner::new().with(graph_read_key(&dir), unreadable_graph());
        let resolution = resolve(&dir, &app_manifest(OWN), &runner).unwrap();
        assert!(!resolution.is_complete());
        let names: Vec<_> = resolution
            .libraries
            .iter()
            .map(|l| l.name.as_str())
            .collect();
        assert_eq!(names, ["own"]);

        let err = resolution
            .clone()
            .for_lane(Lane::Build, &mut |l| {
                panic!("a build lane prints nothing: {l}")
            })
            .unwrap_err();
        assert!(
            matches!(err, NativeLibraryError::PluginDiscovery { .. }),
            "{err:?}"
        );
        let msg = err.to_string();
        assert!(msg.contains(CARGO_TEXT), "{msg}");
        assert!(
            msg.contains("native libraries declared by plugins could not be resolved"),
            "{msg}"
        );

        let mut lines = Vec::new();
        let libraries = resolution
            .for_lane(Lane::Run, &mut |l| lines.push(l.to_string()))
            .unwrap();
        assert_eq!(libraries.len(), 1);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with("warning: "), "{lines:?}");
        assert!(lines[0].contains(CARGO_TEXT), "{lines:?}");
        assert!(!lines[0].contains('\n'), "{lines:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Without a `Cargo.toml` there is no graph to read and nothing runs.
    #[test]
    fn no_cargo_manifest_reads_no_graph() {
        let resolution = resolve(
            Path::new("/nonexistent/proj"),
            &app_manifest(OWN),
            &FakeProcessRunner::new(),
        )
        .unwrap();
        assert!(resolution.is_complete());
        assert_eq!(resolution.libraries.len(), 1);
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
    fn profiles_are_validated_at_declaration() {
        let decl = |profile: &str| {
            libs(&format!(
                "[[native-library]]\nname = \"probe\"\npackage = \"probe\"\nprofile = \"{profile}\"\n"
            ))
        };
        for bad in [
            "a/b", "..", "../x", "a b", "test", "bench", "a.b", "-x", "-",
        ] {
            let err = decl(bad).unwrap_err().to_string();
            assert!(
                err.contains("`probe`") && err.contains(&format!("`{bad}`")),
                "{bad}: {err}"
            );
        }
        for good in ["dev", "release", "probe", "my-prof_1"] {
            assert!(decl(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn build_and_run_time_agree_on_names() {
        let long64 = "a".repeat(64);
        let long65 = "a".repeat(65);
        let names = [
            "probe",
            "kilo_raw",
            "a1_b2",
            "a",
            "_x",
            "9lib",
            "",
            "Probe",
            "pro-be",
            "a b",
            "kilo__raw",
            "x_",
            "pröbe",
            &long64,
            &long65,
        ];
        for name in names {
            assert_eq!(
                check_name(name).is_ok(),
                frust_paths::native_valid_name(name),
                "{name:?}"
            );
            assert_eq!(
                framework_name(name),
                frust_paths::native_framework_name(name),
                "{name:?}"
            );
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
