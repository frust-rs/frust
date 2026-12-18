//! iOS staging: wraps each declared native library as a framework under
//! `build/ios/bundle/<sdk>/Frameworks`, where the Runner target's `Embed Frust
//! bundle` script phase copies (and, for a signed build, signs) it into
//! `Runner.app/Frameworks`. Runs before every `xcodebuild`, so the phase never
//! needs editing when the declarations change.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::build_dirs::BuildLayout;
use crate::build_info::BuildMode;
use crate::process::{ProcessRunner, tail_lines};

use super::{
    Lane, NativeLibrary, NativeLibrarySource, Resolution, TargetKey, cdylib_artifact,
    framework_name,
};

/// The project file the deployment target and version defaults are read from.
const PBXPROJ_REL: &str = "ios/Runner.xcodeproj/project.pbxproj";

/// `MinimumOSVersion` when the project file names no deployment target: the
/// scaffold's own floor.
const DEFAULT_MINIMUM_OS: &str = "15.1";

/// The SDK an iOS build targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IosSdk {
    /// A device (`iphoneos`): builds, physical runs and archives.
    Device,
    /// The Simulator (`iphonesimulator`).
    Simulator,
}

impl IosSdk {
    /// Xcode's `PLATFORM_NAME` for this SDK, which also names the staging
    /// directory (`build/ios/bundle/<this>`).
    pub fn platform_name(self) -> &'static str {
        match self {
            IosSdk::Device => "iphoneos",
            IosSdk::Simulator => "iphonesimulator",
        }
    }

    /// The `prebuilt` key a library supplies this SDK's file under.
    pub fn target_key(self) -> TargetKey {
        match self {
            IosSdk::Device => TargetKey::Ios,
            IosSdk::Simulator => TargetKey::IosSim,
        }
    }

    /// The Rust triple a `package` library is built for: the one the
    /// template's `Build Rust staticlib` phase picks, so the framework and the
    /// app share an architecture (the host's for the Simulator).
    pub fn rust_triple(self) -> &'static str {
        match self {
            IosSdk::Device => "aarch64-apple-ios",
            IosSdk::Simulator => crate::hotpatch::ios_sim::triple(),
        }
    }

    /// The `CFBundleSupportedPlatforms` entry.
    fn supported_platform(self) -> &'static str {
        match self {
            IosSdk::Device => "iPhoneOS",
            IosSdk::Simulator => "iPhoneSimulator",
        }
    }
}

/// What one staging run needs to know about the build.
#[derive(Debug, Clone)]
pub struct IosStageRequest<'a> {
    /// The app's project root.
    pub project_dir: &'a Path,
    /// The SDK being built.
    pub sdk: IosSdk,
    /// The build mode, which picks the cargo profile of a `package` library
    /// that declares none.
    pub mode: BuildMode,
    /// The app's bundle identifier; each framework's is derived from it.
    pub bundle_id: &'a str,
    /// The app's version name, when the build sets one; otherwise the
    /// project file's `MARKETING_VERSION`.
    pub version_name: Option<&'a str>,
    /// The app's build number, when the build sets one; otherwise the
    /// project file's `CURRENT_PROJECT_VERSION`.
    pub version_number: Option<u32>,
    /// The lane staging for: a [`Lane::Build`] refuses a dependency graph
    /// that cannot be read, a [`Lane::Run`] warns and stages the app's own
    /// libraries.
    pub lane: Lane,
}

/// Stages every declared library for `request.sdk` and returns the framework
/// directories it wrote. With nothing declared it removes the staging
/// `Frameworks` directory, if any, and runs nothing but the graph read.
///
/// The libraries are resolved through `runner` ([`super::resolve`]). When the
/// dependency graph cannot be read, a [`Lane::Build`] request is an error
/// before anything is touched, and a [`Lane::Run`] one prints one warning,
/// stages the app's own libraries and removes nothing: a framework a plugin
/// staged on an earlier run cannot be told from an undeclared one.
///
/// A `package` library is built with `cargo build -p <package> --lib
/// --target <triple>` in the project directory; a `prebuilt` one uses the
/// file declared for this SDK (`ios` or `ios-sim`) and is skipped with a
/// warning when it declares none. Each binary is copied into
/// `<Framework>.framework/<Framework>` beside a generated `Info.plist`, and
/// its install name set to `@rpath/<Framework>.framework/<Framework>`.
/// Frameworks no longer declared are removed from the staging directory.
pub fn stage(
    runner: &dyn ProcessRunner,
    request: &IosStageRequest<'_>,
    on_line: &mut dyn FnMut(&str),
) -> Result<Vec<PathBuf>> {
    let project_dir = request.project_dir;
    let resolution = match crate::manifest::load_optional(project_dir)? {
        Some(manifest) => super::resolve(project_dir, &manifest, runner)?,
        None => Resolution::complete(Vec::new()),
    };
    // Only a complete list may prune: an incomplete one lacks the plugins'.
    let prune = resolution.is_complete();
    let libraries = resolution.for_lane(request.lane, on_line)?;
    let frameworks_dir = project_dir
        .join(BuildLayout::ios_bundle_staging(request.sdk.platform_name()))
        .join("Frameworks");
    if libraries.is_empty() {
        if prune && frameworks_dir.exists() {
            fs::remove_dir_all(&frameworks_dir)
                .with_context(|| format!("removing `{}`", frameworks_dir.display()))?;
        }
        return Ok(Vec::new());
    }

    let pbxproj = fs::read_to_string(project_dir.join(PBXPROJ_REL)).unwrap_or_default();
    let info = PlistValues::resolve(request, &pbxproj);
    fs::create_dir_all(&frameworks_dir)
        .with_context(|| format!("creating `{}`", frameworks_dir.display()))?;

    let mut staged = Vec::new();
    for library in &libraries {
        let Some(binary) = library_binary(runner, request, &info, library, on_line)? else {
            continue;
        };
        let framework = framework_name(&library.name);
        let dir = write_framework(&frameworks_dir, &framework, &binary, &info, request)?;
        set_install_name(runner, &dir, &framework)?;
        on_line(&format!(
            "Staged {framework}.framework for {}",
            request.sdk.platform_name()
        ));
        staged.push(dir);
    }
    if prune {
        remove_undeclared(&frameworks_dir, &staged)?;
    }
    Ok(staged)
}

/// The plist values every framework of one staging run shares.
struct PlistValues {
    short_version: String,
    version: String,
    minimum_os: String,
}

impl PlistValues {
    fn resolve(request: &IosStageRequest<'_>, pbxproj: &str) -> Self {
        let short_version = request
            .version_name
            .map(str::to_string)
            .or_else(|| pbx_setting(pbxproj, "MARKETING_VERSION"))
            .unwrap_or_else(|| "1.0".to_string());
        let version = request
            .version_number
            .map(|n| n.to_string())
            .or_else(|| pbx_setting(pbxproj, "CURRENT_PROJECT_VERSION"))
            .unwrap_or_else(|| "1".to_string());
        let minimum_os = crate::plugin::apply::lowest_ios_deployment_target(pbxproj)
            .map(|(raw, _)| raw)
            .unwrap_or_else(|_| DEFAULT_MINIMUM_OS.to_string());
        Self {
            short_version,
            version,
            minimum_os,
        }
    }
}

/// The first value of build setting `key` in any build configuration of
/// pbxproj text `src`, unquoted; `None` when unset or unparsable.
fn pbx_setting(src: &str, key: &str) -> Option<String> {
    use crate::plugin::apply::{
        pbx_dict_body, pbx_objects, pbx_section_range, pbx_statements, pbx_strip_comments,
        pbx_unquote,
    };
    let section = pbx_section_range(src, "XCBuildConfiguration").ok()?;
    for object in pbx_objects(src, section).ok()? {
        let statements = pbx_statements(src, object.body).ok()?;
        let Some(settings) = statements.iter().find(|s| s.key == "buildSettings") else {
            continue;
        };
        let body = pbx_dict_body(src, settings.value.clone()).ok()?;
        if let Some(setting) = pbx_statements(src, body)
            .ok()?
            .iter()
            .find(|s| s.key == key)
        {
            let value = pbx_unquote(pbx_strip_comments(&src[setting.value.clone()]).trim());
            if !value.is_empty() && !value.contains("$(") {
                return Some(value);
            }
        }
    }
    None
}

/// The binary to wrap for `library`: built from its package, or its prebuilt
/// file for this SDK. `None` when a prebuilt library supplies no file for it.
fn library_binary(
    runner: &dyn ProcessRunner,
    request: &IosStageRequest<'_>,
    info: &PlistValues,
    library: &NativeLibrary,
    on_line: &mut dyn FnMut(&str),
) -> Result<Option<PathBuf>> {
    match &library.source {
        NativeLibrarySource::Package { package, profile } => {
            build_package(runner, request, info, package, profile.as_deref(), on_line).map(Some)
        }
        NativeLibrarySource::Prebuilt(files) => {
            let key = request.sdk.target_key();
            let Some(path) = files.get(&key) else {
                on_line(&format!(
                    "warning: native library `{}` declares no prebuilt `{}` file; it is not \
                     bundled for {}",
                    library.name,
                    key.as_str(),
                    request.sdk.platform_name()
                ));
                return Ok(None);
            };
            if !path.is_file() {
                bail!(
                    "native library `{}`: prebuilt `{}` file `{}` does not exist",
                    library.name,
                    key.as_str(),
                    path.display()
                );
            }
            Ok(Some(path.clone()))
        }
    }
}

/// The cargo profile arguments for a `package` library: its declared profile,
/// else the one the `Build Rust staticlib` phase uses for `mode`.
fn profile_args(declared: Option<&str>, mode: BuildMode) -> Vec<String> {
    match (declared, mode) {
        (Some(profile), _) => vec!["--profile".into(), profile.into()],
        (None, BuildMode::Debug) => Vec::new(),
        (None, BuildMode::Profile) => vec!["--profile".into(), "profile".into()],
        (None, BuildMode::Release) => vec!["--release".into()],
    }
}

/// Builds `package`'s cdylib for the request's triple and returns the
/// `lib<artifact>.dylib` cargo reports writing.
fn build_package(
    runner: &dyn ProcessRunner,
    request: &IosStageRequest<'_>,
    info: &PlistValues,
    package: &str,
    profile: Option<&str>,
    on_line: &mut dyn FnMut(&str),
) -> Result<PathBuf> {
    let triple = request.sdk.rust_triple();
    let mut args: Vec<String> = ["build", "-p", package, "--lib", "--target", triple]
        .into_iter()
        .map(String::from)
        .collect();
    args.extend(profile_args(profile, request.mode));
    args.push("--message-format=json-render-diagnostics".into());
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();

    on_line(&format!(
        "Building native library `{package}` for {triple}…"
    ));
    let mut forward = |line: &str| {
        if !line.starts_with('{') {
            on_line(&format!("[cargo] {line}"));
        }
    };
    let env = [("IPHONEOS_DEPLOYMENT_TARGET", info.minimum_os.as_str())];
    let out = runner
        .run_streaming(
            "cargo",
            &refs,
            Some(request.project_dir),
            &env,
            &mut forward,
        )
        .with_context(|| format!("running `cargo build -p {package}`"))?;
    if !out.success {
        bail!(
            "`cargo build -p {package} --target {triple}` failed:\n{}",
            tail_lines(&out.stderr, 40)
        );
    }
    let wanted = format!("lib{}.dylib", cdylib_artifact(package));
    cdylib_from_messages(&out.stdout, &wanted).ok_or_else(|| {
        anyhow::anyhow!(
            "`cargo build -p {package} --target {triple}` produced no `{wanted}`: the package \
             needs `crate-type = [\"cdylib\"]` in its `[lib]` section"
        )
    })
}

/// The last `compiler-artifact` file named `wanted` in cargo's JSON messages.
fn cdylib_from_messages(stdout: &str, wanted: &str) -> Option<PathBuf> {
    stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| {
            message.get("reason").and_then(|r| r.as_str()) == Some("compiler-artifact")
        })
        .filter_map(|message| message.get("filenames").and_then(|f| f.as_array()).cloned())
        .flatten()
        .filter_map(|file| file.as_str().map(PathBuf::from))
        .rfind(|file| file.file_name().and_then(|n| n.to_str()) == Some(wanted))
}

/// Writes `<dir>/<framework>.framework` afresh from `binary` and returns it.
fn write_framework(
    frameworks_dir: &Path,
    framework: &str,
    binary: &Path,
    info: &PlistValues,
    request: &IosStageRequest<'_>,
) -> Result<PathBuf> {
    let dir = frameworks_dir.join(format!("{framework}.framework"));
    if dir.exists() {
        fs::remove_dir_all(&dir).with_context(|| format!("removing `{}`", dir.display()))?;
    }
    fs::create_dir_all(&dir).with_context(|| format!("creating `{}`", dir.display()))?;
    let target = dir.join(framework);
    fs::copy(binary, &target)
        .with_context(|| format!("copying `{}` to `{}`", binary.display(), target.display()))?;
    let plist = info_plist(framework, request.bundle_id, request.sdk, info);
    let plist_path = dir.join("Info.plist");
    fs::write(&plist_path, plist).with_context(|| format!("writing `{}`", plist_path.display()))?;
    Ok(dir)
}

/// `install_name_tool -id @rpath/<F>.framework/<F>` on the staged binary.
fn set_install_name(runner: &dyn ProcessRunner, dir: &Path, framework: &str) -> Result<()> {
    let id = format!("@rpath/{framework}.framework/{framework}");
    let binary = dir.join(framework);
    let binary = binary.to_string_lossy();
    let out = runner
        .run("install_name_tool", &["-id", &id, &binary])
        .context("running `install_name_tool`")?;
    if !out.success {
        bail!(
            "`install_name_tool -id {id} {binary}` failed: {}",
            out.stderr.trim()
        );
    }
    Ok(())
}

/// Removes every `*.framework` in `frameworks_dir` this run did not stage.
fn remove_undeclared(frameworks_dir: &Path, staged: &[PathBuf]) -> Result<()> {
    let keep: BTreeSet<&Path> = staged.iter().map(PathBuf::as_path).collect();
    let entries = fs::read_dir(frameworks_dir)
        .with_context(|| format!("reading `{}`", frameworks_dir.display()))?;
    for entry in entries.filter_map(|entry| entry.ok()) {
        let path = entry.path();
        let is_framework = path.extension().and_then(|e| e.to_str()) == Some("framework");
        if is_framework && !keep.contains(path.as_path()) {
            fs::remove_dir_all(&path).with_context(|| format!("removing `{}`", path.display()))?;
        }
    }
    Ok(())
}

/// The framework's bundle identifier: `<app id>.<framework lowercased>`,
/// keeping only ASCII letters, digits, `-` and `.`.
pub fn framework_bundle_id(app_bundle_id: &str, framework: &str) -> String {
    format!("{app_bundle_id}.{}", framework.to_ascii_lowercase())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '.')
        .collect()
}

fn info_plist(framework: &str, app_bundle_id: &str, sdk: IosSdk, info: &PlistValues) -> String {
    let entries = [
        ("CFBundleExecutable", framework.to_string()),
        (
            "CFBundleIdentifier",
            framework_bundle_id(app_bundle_id, framework),
        ),
        ("CFBundleName", framework.to_string()),
        ("CFBundlePackageType", "FMWK".to_string()),
        ("CFBundleShortVersionString", info.short_version.clone()),
        ("CFBundleVersion", info.version.clone()),
        ("MinimumOSVersion", info.minimum_os.clone()),
    ];
    let mut plist = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n",
    );
    for (key, value) in entries {
        plist.push_str(&format!(
            "\t<key>{key}</key>\n\t<string>{}</string>\n",
            xml_escape(&value)
        ));
    }
    plist.push_str(&format!(
        "\t<key>CFBundleSupportedPlatforms</key>\n\t<array>\n\t\t<string>{}</string>\n\t</array>\n",
        sdk.supported_platform()
    ));
    plist.push_str("</dict>\n</plist>\n");
    plist
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Fakes shared by the staging tests here and the `ios_build`/`ios_run`
/// tests that assert staging runs before `xcodebuild`.
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::process::{FakeProcessRunner, Output};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A runner that records every invocation, in order, before delegating to
    /// a [`FakeProcessRunner`].
    pub(crate) struct RecordingRunner {
        pub(crate) inner: FakeProcessRunner,
        pub(crate) calls: Mutex<Vec<String>>,
    }

    impl RecordingRunner {
        pub(crate) fn new(inner: FakeProcessRunner) -> Self {
            Self {
                inner,
                calls: Mutex::new(Vec::new()),
            }
        }

        pub(crate) fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }

        fn record(&self, cmd: &str, args: &[&str]) {
            let key = std::iter::once(cmd)
                .chain(args.iter().copied())
                .collect::<Vec<_>>()
                .join(" ");
            self.calls.lock().unwrap().push(key);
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
            self.inner.run_streaming(cmd, args, cwd, env, on_line)
        }

        fn spawn_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&Path>,
            env: &[(&str, &str)],
        ) -> Result<crate::process::StreamHandle> {
            self.record(cmd, args);
            self.inner.spawn_streaming(cmd, args, cwd, env)
        }
    }

    pub(crate) fn ok(stdout: &str) -> Output {
        Output {
            success: true,
            stdout: stdout.to_string(),
            stderr: String::new(),
        }
    }

    pub(crate) fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "frust-drive-native-ios-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The cargo invocation [`stage`] runs for `package` on `sdk`, with the
    /// profile arguments `profile` (space-joined, empty for none).
    pub(crate) fn cargo_key(package: &str, sdk: IosSdk, profile: &str) -> String {
        let profile = if profile.is_empty() {
            String::new()
        } else {
            format!(" {profile}")
        };
        format!(
            "cargo build -p {package} --lib --target {}{profile} --message-format=json-render-diagnostics",
            sdk.rust_triple()
        )
    }

    /// Cargo's JSON message for a built cdylib at `path`.
    pub(crate) fn artifact_message(path: &Path) -> String {
        format!(
            "{{\"reason\":\"compiler-artifact\",\"target\":{{\"kind\":[\"cdylib\"]}},\"filenames\":[\"{}\"]}}\n\
             {{\"reason\":\"build-finished\",\"success\":true}}",
            path.display()
        )
    }

    /// Adds a `probe` package library to `dir`'s `frust.toml` and plants the
    /// dylib cargo would write, returning the runner entry for its build.
    pub(crate) fn declare_probe(
        dir: &Path,
        sdk: IosSdk,
        profile: &str,
        runner: FakeProcessRunner,
    ) -> FakeProcessRunner {
        let manifest = dir.join("frust.toml");
        let mut text = fs::read_to_string(&manifest).unwrap_or_default();
        text.push_str("\n[[native-library]]\nname = \"probe\"\npackage = \"probe\"\n");
        fs::write(&manifest, text).unwrap();
        let dylib = dir
            .join("fake-target")
            .join(sdk.rust_triple())
            .join("libprobe.dylib");
        fs::create_dir_all(dylib.parent().unwrap()).unwrap();
        fs::write(&dylib, b"\xcf\xfa\xed\xfe").unwrap();
        let framework = dir
            .join(BuildLayout::ios_bundle_staging(sdk.platform_name()))
            .join("Frameworks/Probe.framework/Probe");
        runner
            .with(
                cargo_key("probe", sdk, profile),
                ok(&artifact_message(&dylib)),
            )
            .with(
                format!(
                    "install_name_tool -id @rpath/Probe.framework/Probe {}",
                    framework.display()
                ),
                ok(""),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;
    use crate::process::FakeProcessRunner;

    fn project(tag: &str) -> PathBuf {
        let dir = temp_dir(tag);
        fs::write(
            dir.join("frust.toml"),
            "[app]\nname = \"myapp\"\norg = \"dev.f0x\"\n",
        )
        .unwrap();
        dir
    }

    fn request(dir: &Path, sdk: IosSdk, mode: BuildMode) -> IosStageRequest<'_> {
        IosStageRequest {
            project_dir: dir,
            sdk,
            mode,
            bundle_id: "dev.f0x.myapp",
            version_name: None,
            version_number: None,
            lane: Lane::Build,
        }
    }

    #[test]
    fn nothing_declared_runs_nothing_and_clears_staging() {
        let dir = project("none");
        let stale = dir.join("build/ios/bundle/iphoneos/Frameworks/Old.framework");
        fs::create_dir_all(&stale).unwrap();
        let runner = RecordingRunner::new(FakeProcessRunner::new());
        let staged = stage(
            &runner,
            &request(&dir, IosSdk::Device, BuildMode::Debug),
            &mut |_| {},
        )
        .unwrap();
        assert!(staged.is_empty());
        assert!(runner.calls().is_empty(), "{:?}", runner.calls());
        assert!(!dir.join("build/ios/bundle/iphoneos/Frameworks").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn package_library_is_built_wrapped_and_renamed() {
        for (sdk, mode, profile) in [
            (IosSdk::Device, BuildMode::Release, "--release"),
            (IosSdk::Simulator, BuildMode::Debug, ""),
            (IosSdk::Device, BuildMode::Profile, "--profile profile"),
        ] {
            let dir = project("package");
            let stale = dir
                .join(BuildLayout::ios_bundle_staging(sdk.platform_name()))
                .join("Frameworks/Gone.framework");
            fs::create_dir_all(&stale).unwrap();
            let runner =
                RecordingRunner::new(declare_probe(&dir, sdk, profile, FakeProcessRunner::new()));
            let mut lines = Vec::new();
            let staged = stage(&runner, &request(&dir, sdk, mode), &mut |l| {
                lines.push(l.to_string())
            })
            .unwrap();
            let calls = runner.calls();
            assert_eq!(calls.len(), 2, "{calls:?}");
            assert_eq!(calls[0], cargo_key("probe", sdk, profile));
            assert!(
                calls[1].starts_with("install_name_tool -id @rpath/Probe.framework/Probe "),
                "{calls:?}"
            );
            assert_eq!(staged.len(), 1);
            let framework = &staged[0];
            assert!(framework.join("Probe").is_file());
            let plist = fs::read_to_string(framework.join("Info.plist")).unwrap();
            for needle in [
                "<string>Probe</string>",
                "<string>dev.f0x.myapp.probe</string>",
                "<string>FMWK</string>",
                &format!("<string>{}</string>", sdk.supported_platform()),
                "<key>MinimumOSVersion</key>\n\t<string>15.1</string>",
                "<key>CFBundleShortVersionString</key>\n\t<string>1.0</string>",
            ] {
                assert!(plist.contains(needle), "{needle} missing:\n{plist}");
            }
            assert!(!stale.exists(), "an undeclared framework must be removed");
            assert!(
                lines
                    .iter()
                    .any(|l| l == &format!("Staged Probe.framework for {}", sdk.platform_name()))
            );
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn declared_profile_wins_over_mode() {
        let dir = project("declared-profile");
        fs::write(
            dir.join("frust.toml"),
            "[app]\nname = \"myapp\"\norg = \"dev.f0x\"\n\n[[native-library]]\nname = \"probe\"\n\
             package = \"probe\"\nprofile = \"fast\"\n",
        )
        .unwrap();
        let dylib = dir.join("libprobe.dylib");
        fs::write(&dylib, b"x").unwrap();
        let runner = RecordingRunner::new(
            FakeProcessRunner::new()
                .with(
                    cargo_key("probe", IosSdk::Device, "--profile fast"),
                    ok(&artifact_message(&dylib)),
                )
                .with("install_name_tool", ok("")),
        );
        stage(
            &runner,
            &request(&dir, IosSdk::Device, BuildMode::Release),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            runner.calls()[0],
            cargo_key("probe", IosSdk::Device, "--profile fast")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prebuilt_uses_the_sdk_file_and_skips_a_missing_one() {
        let dir = project("prebuilt");
        fs::create_dir_all(dir.join("vendor")).unwrap();
        fs::write(dir.join("vendor/KiloRaw"), b"bin").unwrap();
        fs::write(
            dir.join("frust.toml"),
            "[app]\nname = \"myapp\"\norg = \"dev.f0x\"\n\n[[native-library]]\nname = \"kilo_raw\"\n\
             [native-library.prebuilt]\nios = \"vendor/KiloRaw\"\n",
        )
        .unwrap();
        let runner =
            RecordingRunner::new(FakeProcessRunner::new().with("install_name_tool", ok("")));
        let staged = stage(
            &runner,
            &request(&dir, IosSdk::Device, BuildMode::Debug),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(staged.len(), 1);
        assert!(staged[0].ends_with("KiloRaw.framework"));
        assert_eq!(fs::read(staged[0].join("KiloRaw")).unwrap(), b"bin");
        assert!(runner.calls().iter().all(|c| !c.starts_with("cargo")));

        let mut lines = Vec::new();
        let staged = stage(
            &runner,
            &request(&dir, IosSdk::Simulator, BuildMode::Debug),
            &mut |l| lines.push(l.to_string()),
        )
        .unwrap();
        assert!(staged.is_empty());
        assert!(
            lines[0].starts_with("warning: native library `kilo_raw`"),
            "{lines:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn plist_values_follow_the_project_file() {
        let pbxproj = "/* Begin XCBuildConfiguration section */\n\
             \t\tA = {\n\t\t\tisa = XCBuildConfiguration;\n\t\t\tbuildSettings = {\n\
             \t\t\t\tIPHONEOS_DEPLOYMENT_TARGET = 16.4;\n\t\t\t\tMARKETING_VERSION = 2.3;\n\
             \t\t\t\tCURRENT_PROJECT_VERSION = 7;\n\t\t\t};\n\t\t\tname = Debug;\n\t\t};\n\
             /* End XCBuildConfiguration section */\n";
        let dir = PathBuf::from("/p");
        let mut req = request(&dir, IosSdk::Device, BuildMode::Debug);
        let values = PlistValues::resolve(&req, pbxproj);
        assert_eq!(values.minimum_os, "16.4");
        assert_eq!(values.short_version, "2.3");
        assert_eq!(values.version, "7");
        req.version_name = Some("3.0");
        req.version_number = Some(9);
        let values = PlistValues::resolve(&req, pbxproj);
        assert_eq!(
            (values.short_version.as_str(), values.version.as_str()),
            ("3.0", "9")
        );
    }

    #[test]
    fn bundle_id_keeps_only_safe_characters() {
        assert_eq!(
            framework_bundle_id("dev.f0x.my_app", "KiloRaw"),
            "dev.f0x.myapp.kiloraw"
        );
        assert_eq!(framework_bundle_id("a.b-c", "P1"), "a.b-c.p1");
    }

    /// A project with a `Cargo.toml` (so the graph is read) whose app
    /// declares the prebuilt `kilo_raw` for the device SDK, and whose staging
    /// already holds `Vendor.framework` from an earlier run.
    fn graph_project(tag: &str) -> (PathBuf, PathBuf) {
        let dir = project(tag);
        crate::native_libs::test_support::write_cargo_toml(&dir);
        fs::create_dir_all(dir.join("vendor")).unwrap();
        fs::write(dir.join("vendor/KiloRaw"), b"bin").unwrap();
        fs::write(
            dir.join("frust.toml"),
            "[app]\nname = \"myapp\"\norg = \"dev.f0x\"\n\n[[native-library]]\nname = \"kilo_raw\"\n\
             [native-library.prebuilt]\nios = \"vendor/KiloRaw\"\n",
        )
        .unwrap();
        let earlier = dir.join("build/ios/bundle/iphoneos/Frameworks/Vendor.framework");
        fs::create_dir_all(&earlier).unwrap();
        fs::write(earlier.join("Vendor"), b"plugin").unwrap();
        (dir, earlier)
    }

    /// A run whose graph cannot be read warns once, stages the app's own
    /// framework and keeps the plugin framework an earlier run staged.
    #[test]
    fn a_degraded_run_keeps_previously_staged_frameworks() {
        use crate::native_libs::test_support::{CARGO_TEXT, graph_read_key, unreadable_graph};
        let (dir, earlier) = graph_project("degraded-run");
        let runner = RecordingRunner::new(
            FakeProcessRunner::new()
                .with(graph_read_key(&dir), unreadable_graph())
                .with("install_name_tool", ok("")),
        );
        let mut req = request(&dir, IosSdk::Device, BuildMode::Debug);
        req.lane = Lane::Run;
        let mut lines = Vec::new();
        let staged = stage(&runner, &req, &mut |l| lines.push(l.to_string())).unwrap();
        assert_eq!(staged.len(), 1);
        assert!(staged[0].ends_with("KiloRaw.framework"));
        assert!(earlier.join("Vendor").is_file(), "pruned on a degraded run");
        let warnings: Vec<_> = lines.iter().filter(|l| l.starts_with("warning:")).collect();
        assert_eq!(warnings.len(), 1, "{lines:?}");
        assert!(warnings[0].contains(CARGO_TEXT), "{lines:?}");
        assert_eq!(runner.calls()[0], graph_read_key(&dir));

        // Nothing of the app's own declared: still nothing removed.
        fs::write(
            dir.join("frust.toml"),
            "[app]\nname = \"myapp\"\norg = \"dev.f0x\"\n",
        )
        .unwrap();
        assert!(stage(&runner, &req, &mut |_| {}).unwrap().is_empty());
        assert!(earlier.join("Vendor").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    /// A build whose graph cannot be read refuses before anything is staged
    /// or removed.
    #[test]
    fn a_degraded_build_refuses_and_touches_nothing() {
        use crate::native_libs::test_support::{CARGO_TEXT, graph_read_key, unreadable_graph};
        let (dir, earlier) = graph_project("degraded-build");
        let runner = RecordingRunner::new(
            FakeProcessRunner::new()
                .with(graph_read_key(&dir), unreadable_graph())
                .with("install_name_tool", ok("")),
        );
        let err = stage(
            &runner,
            &request(&dir, IosSdk::Device, BuildMode::Release),
            &mut |_| {},
        )
        .unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains(CARGO_TEXT), "{msg}");
        assert!(msg.contains("declared by plugins"), "{msg}");
        assert_eq!(runner.calls(), vec![graph_read_key(&dir)]);
        assert!(earlier.join("Vendor").is_file());
        assert!(
            !dir.join("build/ios/bundle/iphoneos/Frameworks/KiloRaw.framework")
                .exists()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// A readable graph stages the plugin's framework after the app's and
    /// still prunes a framework nobody declares.
    #[test]
    fn a_healthy_graph_stages_the_plugin_and_prunes_the_undeclared() {
        use crate::native_libs::test_support::{graph_read_key, graph_with_plugin};
        let (dir, earlier) = graph_project("healthy");
        let plugin = dir.join("plugin");
        fs::create_dir_all(plugin.join("lib")).unwrap();
        fs::write(plugin.join("lib/Vendor"), b"fresh").unwrap();
        let gone = dir.join("build/ios/bundle/iphoneos/Frameworks/Gone.framework");
        fs::create_dir_all(&gone).unwrap();
        let runner = RecordingRunner::new(
            FakeProcessRunner::new()
                .with(
                    graph_read_key(&dir),
                    graph_with_plugin(&dir, &plugin, &[("ios", "lib/Vendor")]),
                )
                .with("install_name_tool", ok("")),
        );
        let staged = stage(
            &runner,
            &request(&dir, IosSdk::Device, BuildMode::Release),
            &mut |_| {},
        )
        .unwrap();
        let names: Vec<_> = staged
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["KiloRaw.framework", "Vendor.framework"]);
        assert_eq!(fs::read(earlier.join("Vendor")).unwrap(), b"fresh");
        assert!(!gone.exists(), "an undeclared framework is still pruned");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_cdylib_names_the_crate_type() {
        let dir = project("no-cdylib");
        declare_probe(&dir, IosSdk::Device, "", FakeProcessRunner::new());
        let runner = FakeProcessRunner::new().with(
            cargo_key("probe", IosSdk::Device, ""),
            ok("{\"reason\":\"build-finished\",\"success\":true}"),
        );
        let err = stage(
            &runner,
            &request(&dir, IosSdk::Device, BuildMode::Debug),
            &mut |_| {},
        )
        .unwrap_err();
        assert!(err.to_string().contains("cdylib"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }
}
