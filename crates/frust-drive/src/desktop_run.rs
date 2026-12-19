//! The desktop `cargo run` launch plan — the workspace's **single**
//! construction site for what a desktop preview of a Frust project actually
//! runs. Every front-end that previews on the host rather than a device
//! resolves its invocation here: `frust run`'s desktop fallback (which adds
//! the release-lean preflight's resolved feature list on top), `frust-tui`'s
//! supervisor
//! (`crates/frust-tui/src/supervise/session.rs`'s `SessionSpec::launch_plan`,
//! which reshapes the result into its own `LaunchPlan`), and `frust-mcp`'s
//! session engine (through [`spawn_desktop_session`]). Value-building (whose
//! only I/O is reading the app's facade dependency key, [`FacadeKey`]) plus a
//! thin [`ProcessRunner`] wrapper — no threads, no tokio, matching this
//! crate's charter (`docs/CLI_ARCHITECTURE.md`).
//!
//! A plan carries its own child environment as well as its argv, because the
//! two halves are one behavior: a `--profile` preview needs `FRUST_TRACE=1` set
//! for the same reason it needs `--features frust/perf-trace` compiled in, and
//! a front-end that resolved only the args would silently drop half of it.
//!
//! An app declaring `[[native-library]]` entries gets them built and copied
//! into `build/desktop/run` by [`stage_native_libraries`], and every plan
//! points `FRUST_NATIVE_LIBRARY_DIR` there and compiles in
//! [`DEV_NATIVE_LIBRARY_DIR_FEATURE`], the only thing that makes the app read
//! the variable. An app declaring none gets neither. This module is the only
//! place that feature is selected: `frust build` never passes it.
//!
//! Declared `[assets]` follow the same rule: [`stage_desktop_run`] stages them
//! into `build/desktop/run/frust_assets` beside the libraries, and a plan
//! points `FRUST_ASSET_DIR` there and compiles in [`DEV_ASSET_DIR_FEATURE`].

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::assets;
use crate::build_dirs::{ASSETS_DIR_NAME, BuildLayout};
use crate::build_info::{
    BuildInfo, BuildMode, DEV_ASSET_DIR_FEATURE, DEV_NATIVE_LIBRARY_DIR_FEATURE,
};
use crate::desktop_build::{DesktopBundleTarget, prepare_dir_keeping};
use crate::doctor::{EnvLookup, RealEnv};
use crate::facade_key::{FacadeKey, FacadeKeyError};
use crate::lock_refresh;
use crate::manifest;
use crate::native_libs::desktop::{BuildContext, library_sources, stage};
use crate::native_libs::{self, Resolution};
use crate::process::{ProcessRunner, RealProcessRunner, StreamHandle};

/// The env var a `--profile` desktop preview needs set for the shell's perf
/// instrumentation to actually emit trace lines — the same variable
/// `BuildInfo::from_args` auto-injects as a define for a `--profile` build.
const TRACE_ENV_VAR: &str = "FRUST_TRACE";

/// The env var `frust::paths::native_library` reads first on desktop when the
/// app is compiled with [`DEV_NATIVE_LIBRARY_DIR_FEATURE`]: the directory
/// [`stage_native_libraries`] copies the declared libraries into.
pub const NATIVE_LIBRARY_DIR_ENV: &str = "FRUST_NATIVE_LIBRARY_DIR";

/// The env var `frust::assets` reads first on desktop when the app is compiled
/// with [`DEV_ASSET_DIR_FEATURE`]: the `frust_assets` directory
/// [`stage_desktop_run`] stages the declared assets into.
pub const ASSET_DIR_ENV: &str = "FRUST_ASSET_DIR";

/// The resolved `cargo run` desktop-preview invocation for a [`BuildInfo`] in
/// `root`: which program to spawn, its arguments in order, the working
/// directory to spawn it in, and the extra environment the child needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopPlan {
    /// The program to spawn — always `cargo`.
    pub program: String,
    /// Its arguments, in order (e.g. `["run", "--features", "frust/perf-trace", ...]`).
    pub args: Vec<String>,
    /// The child's working directory — the project root.
    pub cwd: PathBuf,
    /// Extra environment for the child only (added/overridden, never touching
    /// the parent's environment): every `--define KEY=VALUE` from `info`, plus
    /// the auto-injected [`TRACE_ENV_VAR`] for a profile build that doesn't
    /// already define it, plus [`NATIVE_LIBRARY_DIR_ENV`] when the app declares
    /// a native library and [`ASSET_DIR_ENV`] when it declares assets. Sorted
    /// by key, so a plan (and any test scripting it) is deterministic despite
    /// the defines living in a `HashMap`.
    pub env: Vec<(String, String)>,
}

/// Builds the `cargo run` plan for `info` in `root`: the mode's cargo
/// profile flag(s) (`BuildMode::cargo_profile_arg`) followed by one
/// `--features <name>` pair per mode-selected cargo feature
/// (`BuildMode::cargo_features` — `frust/perf-trace`+`frust/devtools` for
/// Debug/Profile, `lean` for Release), each spelled with the app's facade
/// dependency key ([`FacadeKey`]: `frust-ui/devtools` for an app that
/// depends on `frust-ui = ".."`). Without the feature flags the spawned
/// preview compiles the devtools service and perf instrumentation OUT, so a
/// tool waiting on a discovery line would wait forever.
///
/// Spawns no build: the only I/O is resolving the facade key from `root`'s
/// manifest ([`FacadeKey::resolve`]; a `root` without a `Cargo.toml` answers
/// the default `frust` key). A key that cannot be resolved (the facade under
/// two keys, or under a key no cargo feature can spell) is an error
/// ([`FacadeKeyError`]), never a silent fallback. See
/// [`spawn_desktop_session`] for the side-effecting wrapper, and
/// [`desktop_plan_with_features`] for the caller that resolved its own
/// feature list first.
pub fn desktop_plan(root: &Path, info: &BuildInfo) -> Result<DesktopPlan, FacadeKeyError> {
    desktop_plan_with_features(root, info, info.mode.cargo_features())
}

/// [`desktop_plan`] over a caller-resolved `features` list rather than the
/// mode's own.
///
/// The one caller that needs this is `frust run`'s desktop fallback, which
/// resolves its list through
/// [`crate::cargo_manifest::resolve_release_features`] for two reasons: the
/// release-lean preflight drops `lean` for an app that predates the feature
/// (passing an undeclared `--features lean` to `cargo run` fails the whole
/// build with cargo's opaque message), and `--features` passthrough entries
/// are appended after the mode's own. Passing `info.mode.cargo_features()`
/// here is byte-identical to [`desktop_plan`].
///
/// `features` are canonical (`frust/<feature>`); each is mapped to the app's
/// facade key at this argv boundary. An unresolvable key (the facade under two
/// keys, or under one no feature can spell: [`FacadeKeyError`]) is returned as
/// an error so the caller can report it, rather than handing cargo a spelling
/// it cannot resolve.
pub fn desktop_plan_with_features(
    root: &Path,
    info: &BuildInfo,
    features: &[&str],
) -> Result<DesktopPlan, FacadeKeyError> {
    let key = FacadeKey::resolve(root)?;
    Ok(keyed_desktop_plan(root, info, features, &key))
}

/// The plan for `features` spelled with `key`: the pure core every
/// desktop-plan builder shares once the key is known. The features are
/// [`dev_run_features`] of the plan's own environment, so the library
/// directory variable and the feature that reads it travel together; the
/// feature is added after any caller filtering (the release-lean preflight),
/// which therefore never drops it.
fn keyed_desktop_plan(
    root: &Path,
    info: &BuildInfo,
    features: &[&str],
    key: &FacadeKey,
) -> DesktopPlan {
    let env = desktop_child_env(root, info);
    let mut args = vec!["run".to_string()];
    for arg in info.mode.cargo_profile_arg() {
        args.push((*arg).to_string());
    }
    for feature in dev_run_features(features, &env) {
        args.push("--features".to_string());
        args.push(key.map(feature));
    }

    DesktopPlan {
        program: "cargo".to_string(),
        args,
        cwd: root.to_path_buf(),
        env,
    }
}

/// `features` followed by [`DEV_NATIVE_LIBRARY_DIR_FEATURE`] when `env` (a
/// development run's child environment) sets [`NATIVE_LIBRARY_DIR_ENV`], then
/// by [`DEV_ASSET_DIR_FEATURE`] when it sets [`ASSET_DIR_ENV`], and `features`
/// unchanged otherwise. Every development launch that sets a variable compiles
/// the read of it in through this, and none compiles it in without the
/// variable.
pub(crate) fn dev_run_features<'a>(features: &[&'a str], env: &[(String, String)]) -> Vec<&'a str> {
    let mut all = features.to_vec();
    let sets = |name: &str| env.iter().any(|(key, _)| key == name);
    for (variable, feature) in [
        (NATIVE_LIBRARY_DIR_ENV, DEV_NATIVE_LIBRARY_DIR_FEATURE),
        (ASSET_DIR_ENV, DEV_ASSET_DIR_FEATURE),
    ] {
        if sets(variable) && !all.contains(&feature) {
            all.push(feature);
        }
    }
    all
}

/// cargo's wording when a `--features <key>/<feature>` names a dependency key
/// the package does not have — e.g. `frust/devtools` for an app that depends
/// on `frust-ui = ".."` (`the package 'app' does not contain this feature:
/// frust/devtools`).
const MISSING_FEATURE_MARKER: &str = "does not contain this feature";

/// [`FacadeKey::hint`] when a failed cargo invocation for a `mode` build
/// printed `output` that names a feature the package does not contain —
/// the shape a facade-key mismatch takes. Only Debug and Profile select
/// facade features (`frust/perf-trace`, `frust/devtools`); Release selects
/// the app's own `lean`, so its feature errors are never the key's fault.
/// Shared by every drive pipeline that reports a failed cargo-backed build.
pub(crate) fn facade_feature_hint(mode: BuildMode, output: &str) -> Option<&'static str> {
    (mode != BuildMode::Release && output.contains(MISSING_FEATURE_MARKER)).then(FacadeKey::hint)
}

/// The child environment a desktop preview of `info` runs with: every
/// `--define KEY=VALUE` as an env pair, plus [`TRACE_ENV_VAR`]`=1` for a
/// profile build that doesn't define it itself.
///
/// The injection exists because not every front-end funnels through
/// `BuildInfo::from_args` (which does the same thing as a *define*): the
/// workbench's run-config modal builds a [`BuildInfo`] by hand, so a
/// `--profile` desktop session would otherwise start with perf instrumentation
/// compiled in and nothing turning it on. An explicit user define always wins.
pub(crate) fn desktop_env(info: &BuildInfo) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = info
        .defines
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if info.mode == BuildMode::Profile && !env.iter().any(|(key, _)| key == TRACE_ENV_VAR) {
        env.push((TRACE_ENV_VAR.to_string(), "1".to_string()));
    }
    env.sort();
    env
}

/// [`desktop_env`] for a child launched from `root`: adds
/// [`NATIVE_LIBRARY_DIR_ENV`] (the absolute `build/desktop/run`) when `root`'s
/// `frust.toml` declares a native library, [`ASSET_DIR_ENV`] (the absolute
/// `build/desktop/run/frust_assets`) when it declares assets, and nothing
/// otherwise. An explicit `--define` of the same name wins.
///
/// The plan builders behind this have no runner, so the dependency graph is
/// read with the real one and an unreadable graph counts the app's own
/// libraries alone; [`stage_native_libraries`] reports that case.
pub(crate) fn desktop_child_env(root: &Path, info: &BuildInfo) -> Vec<(String, String)> {
    desktop_child_env_with(&RealProcessRunner, root, info)
}

/// [`desktop_child_env`] reading the dependency graph through `runner`, for a
/// caller that holds the runner its build uses (a hot-patch session).
pub(crate) fn desktop_child_env_with(
    runner: &dyn ProcessRunner,
    root: &Path,
    info: &BuildInfo,
) -> Vec<(String, String)> {
    let mut env = desktop_env(info);
    // An unreadable `frust.toml` declares nothing here: this builder has no
    // error channel, and the staging that always precedes the spawn
    // ([`stage_desktop_run`]) reports the manifest error and stops the run.
    let declared =
        declared_libraries(runner, root).is_ok_and(|resolution| !resolution.libraries.is_empty());
    let mut add = |name: &str, dir: PathBuf| {
        if !env.iter().any(|(key, _)| key == name) {
            env.push((name.to_string(), dir.to_string_lossy().into_owned()));
        }
    };
    if declared {
        add(NATIVE_LIBRARY_DIR_ENV, run_staging_dir(root));
    }
    if declares_assets(root).unwrap_or(false) {
        add(ASSET_DIR_ENV, run_staging_dir(root).join(ASSETS_DIR_NAME));
    }
    env.sort();
    env
}

/// Whether `root`'s `frust.toml` declares assets for a development run: a
/// non-empty collected set, or, when collecting fails, a non-empty `include`
/// list (staging then reports the failure before anything spawns). A `root`
/// whose `frust.toml` is absent declares none; one that cannot be parsed is
/// an error naming it.
fn declares_assets(root: &Path) -> Result<bool> {
    let Some(manifest) = manifest::load_optional(root)? else {
        return Ok(false);
    };
    Ok(match assets::collect(root, &manifest) {
        Ok(set) => !set.is_empty(),
        Err(_) => manifest
            .assets
            .as_ref()
            .is_some_and(|section| !section.include.is_empty()),
    })
}

/// The app's resolved `[[native-library]]` entries and its plugins', the
/// graph read through `runner`. A `root` whose `frust.toml` is absent
/// declares none, so a preview that ran before this key existed still runs;
/// an unreadable `frust.toml` or an invalid declaration is an error.
fn declared_libraries(runner: &dyn ProcessRunner, root: &Path) -> Result<Resolution> {
    let Some(manifest) = manifest::load_optional(root)? else {
        return Ok(Resolution::complete(Vec::new()));
    };
    Ok(native_libs::resolve(root, &manifest, runner)?)
}

/// The absolute `build/desktop/run` of `root`.
fn run_staging_dir(root: &Path) -> PathBuf {
    let dir = root.join(BuildLayout::desktop_run_staging());
    std::path::absolute(&dir).unwrap_or(dir)
}

/// Builds every native library `root` declares for `info`'s mode, copies them
/// into a freshly cleared `build/desktop/run` (its `frust_assets` directory
/// kept), and returns that directory (absolute). Declaring none stages
/// nothing, touches nothing and returns `None`. Call it before spawning a plan
/// from [`desktop_plan`], whose env already points there. Compile output
/// reaches `on_line` prefixed `[cargo]`.
///
/// The dependency graph is read through `runner`. When it cannot be read this
/// is a development run, so `on_line` gets one warning line naming cargo's
/// text, the app's own libraries are staged, and the directory is not
/// cleared: libraries an earlier run staged for plugins stay where they are.
pub fn stage_native_libraries(
    runner: &dyn ProcessRunner,
    root: &Path,
    info: &BuildInfo,
    on_line: &mut dyn FnMut(&str),
) -> Result<Option<PathBuf>> {
    stage_native_libraries_for(
        runner,
        &RealEnv,
        root,
        info,
        DesktopBundleTarget::host(),
        on_line,
    )
}

/// [`stage_native_libraries`] reading `env` instead of the process
/// environment, for a caller that already holds the one its build uses (a
/// hot-patch session's `SessionHost`).
pub fn stage_native_libraries_with_env(
    runner: &dyn ProcessRunner,
    env: &dyn EnvLookup,
    root: &Path,
    info: &BuildInfo,
    on_line: &mut dyn FnMut(&str),
) -> Result<Option<PathBuf>> {
    stage_native_libraries_for(
        runner,
        env,
        root,
        info,
        DesktopBundleTarget::host(),
        on_line,
    )
}

/// [`stage_native_libraries`] with the environment and the host injected.
fn stage_native_libraries_for(
    runner: &dyn ProcessRunner,
    env: &dyn EnvLookup,
    root: &Path,
    info: &BuildInfo,
    host: Option<DesktopBundleTarget>,
    on_line: &mut dyn FnMut(&str),
) -> Result<Option<PathBuf>> {
    let resolution = declared_libraries(runner, root)
        .with_context(|| format!("reading the native libraries `{}` declares", root.display()))?;
    // Only a complete list may clear the directory: an incomplete one lacks
    // the plugins' libraries.
    let complete = resolution.is_complete();
    let libraries = resolution.lenient(on_line);
    if libraries.is_empty() {
        return Ok(None);
    }
    let target = host.context("native libraries run only on a macOS, Linux or Windows host")?;
    let cx = BuildContext {
        runner,
        env,
        project_dir: root,
        mode: info.mode,
        target,
    };
    let sources = library_sources(&cx, &libraries, on_line)?;
    let dir = root.join(BuildLayout::desktop_run_staging());
    if complete {
        prepare_dir_keeping(&dir, root, &[&dir.join(ASSETS_DIR_NAME)])?;
    } else {
        std::fs::create_dir_all(&dir).with_context(|| format!("creating `{}`", dir.display()))?;
    }
    stage(&sources, &dir, target)?;
    on_line(&format!(
        "native libraries: staged {} in {}",
        sources.len(),
        dir.display()
    ));
    Ok(Some(run_staging_dir(root)))
}

/// What [`stage_desktop_run`] staged, each directory absolute.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunStaging {
    /// `build/desktop/run`, when a native library is declared.
    pub libraries: Option<PathBuf>,
    /// `build/desktop/run/frust_assets`, when assets are declared.
    pub assets: Option<PathBuf>,
}

/// Everything a desktop development run stages before its first spawn: the
/// native libraries ([`stage_native_libraries`]) and then the declared assets
/// ([`stage_run_assets`]). Each half leaves the other's files in place, so a
/// relaunch that stages again loses neither. Declaring nothing stages nothing.
pub fn stage_desktop_run(
    runner: &dyn ProcessRunner,
    root: &Path,
    info: &BuildInfo,
    on_line: &mut dyn FnMut(&str),
) -> Result<RunStaging> {
    stage_desktop_run_for(
        runner,
        &RealEnv,
        root,
        info,
        DesktopBundleTarget::host(),
        on_line,
    )
}

/// [`stage_desktop_run`] reading `env` instead of the process environment,
/// for a caller that already holds the one its build uses (a hot-patch
/// session's `SessionHost`).
pub fn stage_desktop_run_with_env(
    runner: &dyn ProcessRunner,
    env: &dyn EnvLookup,
    root: &Path,
    info: &BuildInfo,
    on_line: &mut dyn FnMut(&str),
) -> Result<RunStaging> {
    stage_desktop_run_for(
        runner,
        env,
        root,
        info,
        DesktopBundleTarget::host(),
        on_line,
    )
}

/// [`stage_desktop_run`] with the environment and the host injected.
fn stage_desktop_run_for(
    runner: &dyn ProcessRunner,
    env: &dyn EnvLookup,
    root: &Path,
    info: &BuildInfo,
    host: Option<DesktopBundleTarget>,
    on_line: &mut dyn FnMut(&str),
) -> Result<RunStaging> {
    let libraries = stage_native_libraries_for(runner, env, root, info, host, on_line)?;
    let assets = stage_run_assets(root, on_line)?;
    Ok(RunStaging { libraries, assets })
}

/// Stages the assets `root` declares into `build/desktop/run/frust_assets`
/// and returns that directory (absolute), copying only what changed since the
/// last run. Declaring none removes a stale staged directory, creates nothing
/// and returns `None`; a `root` whose `frust.toml` is absent declares none.
/// A `frust.toml` that cannot be parsed is an error and nothing staged
/// earlier is removed. The rest of `build/desktop/run` is never touched.
pub fn stage_run_assets(root: &Path, on_line: &mut dyn FnMut(&str)) -> Result<Option<PathBuf>> {
    let dest = root
        .join(BuildLayout::desktop_run_staging())
        .join(ASSETS_DIR_NAME);
    let set = match manifest::load_optional(root)? {
        Some(manifest) => assets::collect(root, &manifest)
            .with_context(|| format!("reading the assets `{}` declares", root.display()))?,
        None => assets::AssetSet::default(),
    };
    if set.is_empty() {
        assets::unstage(&dest)?;
        return Ok(None);
    }
    let staged = assets::stage(&set, &dest)?;
    if set.skipped_hidden > 0 {
        let count = set.skipped_hidden;
        let noun = if count == 1 { "entry" } else { "entries" };
        on_line(&format!(
            "assets: skipped {count} hidden {noun} (names starting with `.`)"
        ));
    }
    on_line(&format!(
        "assets: staged {} file(s) in {}",
        staged.file_count,
        dest.display()
    ));
    Ok(Some(std::path::absolute(&dest).unwrap_or(dest)))
}

/// Resolves [`desktop_plan`] for `info` in `root` and spawns it through
/// `runner` (`docs/CODE_STANDARDS.md`'s "shelling out through `ProcessRunner`"
/// contract — never `std::process` directly), handing back the caller's
/// [`StreamHandle`] over the child's merged stdout/stderr.
///
/// The plan's whole shape is spawned, environment included — a caller that got
/// the args but not the env would be running a different preview than the one
/// this module resolved. An unresolvable facade key is an error here
/// ([`desktop_plan_with_features`]), before anything spawns.
///
/// A Debug/Profile plan first resolves the app's dependency graph under the
/// plan's own `--features` ([`lock_refresh::ensure_resolves`]): those features
/// pull in frust crates the app's lockfile may lack, and a stale index entry
/// then fails here with cargo's own text instead of as an opaque failed
/// `cargo run`. `on_line` receives the single line announcing a refresh. The
/// resolve blocks the calling thread for one `cargo metadata` (two, plus a
/// `cargo add --dry-run`, on a refresh). Release adds no crate, so it resolves
/// nothing. Declared native libraries and assets are then staged
/// ([`stage_desktop_run`]), the libraries' compile output reaching `on_line`
/// too.
pub fn spawn_desktop_session(
    runner: &dyn ProcessRunner,
    root: &Path,
    info: &BuildInfo,
    on_line: &mut dyn FnMut(&str),
) -> Result<StreamHandle> {
    let plan = desktop_plan_with_features(root, info, info.mode.cargo_features())
        .with_context(|| format!("resolving the frust dependency of `{}`", root.display()))?;
    if info.mode != BuildMode::Release {
        lock_refresh::ensure_resolves(runner, root, &plan_features(&plan), on_line)?;
    }
    stage_desktop_run(runner, root, info, on_line)?;
    spawn_desktop_plan(runner, &plan)
}

/// The `--features` values of `plan`'s argv, in order — already spelled with
/// the app's facade key, exactly what `cargo run` will resolve.
fn plan_features(plan: &DesktopPlan) -> Vec<String> {
    plan.args
        .windows(2)
        .filter(|pair| pair[0] == "--features")
        .map(|pair| pair[1].clone())
        .collect()
}

/// The plan that runs an already-linked desktop executable directly — a
/// hot-patch session's fat image (`hotpatch::session`) — instead of
/// `cargo run`: `exe` with no arguments, in `root`, with the same child
/// environment [`desktop_plan`] gives `info`. Spawning the image directly
/// is what keeps the process the builder's symbol cache describes; `cargo
/// run` would relink it.
///
/// The image must have been built with [`dev_run_features`] of that same
/// environment, or the app ignores the library directory it is given;
/// `hotpatch::session` builds it that way and spawns it through
/// [`desktop_exe_plan_with_env`] so the two cannot disagree.
pub fn desktop_exe_plan(root: &Path, exe: &Path, info: &BuildInfo) -> DesktopPlan {
    desktop_exe_plan_with_env(root, exe, desktop_child_env(root, info))
}

/// [`desktop_exe_plan`] over an already-resolved child `env`.
pub(crate) fn desktop_exe_plan_with_env(
    root: &Path,
    exe: &Path,
    env: Vec<(String, String)>,
) -> DesktopPlan {
    DesktopPlan {
        program: exe.to_string_lossy().into_owned(),
        args: Vec::new(),
        cwd: root.to_path_buf(),
        env,
    }
}

/// Spawns `plan` through `runner`, environment included, handing back the
/// [`StreamHandle`] over the child's merged stdout/stderr. The shared tail
/// of [`spawn_desktop_session`] for a plan resolved some other way (e.g.
/// [`desktop_exe_plan`]).
pub fn spawn_desktop_plan(runner: &dyn ProcessRunner, plan: &DesktopPlan) -> Result<StreamHandle> {
    let args: Vec<&str> = plan.args.iter().map(String::as_str).collect();
    let env: Vec<(&str, &str)> = plan
        .env
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    runner
        .spawn_streaming(&plan.program, &args, Some(plan.cwd.as_path()), &env)
        .with_context(|| format!("spawning `{} {}`", plan.program, plan.args.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_info::BuildMode;
    use crate::native_libs::test_support::{
        CARGO_TEXT, app_only_graph, graph_read_key, unreadable_graph,
    };
    use crate::process::{FakeProcessRunner, Output};
    use std::collections::HashMap;
    use std::path::PathBuf;

    fn build_info(mode: BuildMode) -> BuildInfo {
        BuildInfo {
            mode,
            flavor: None,
            defines: HashMap::new(),
            build_name: None,
            build_number: None,
        }
    }

    #[test]
    fn debug_plan_carries_perf_trace_and_devtools_features() {
        let root = PathBuf::from("/tmp/project");
        let plan = desktop_plan(&root, &build_info(BuildMode::Debug)).unwrap();
        assert_eq!(plan.program, "cargo");
        assert_eq!(
            plan.args,
            vec![
                "run",
                "--features",
                "frust/perf-trace",
                "--features",
                "frust/devtools",
            ]
        );
        assert_eq!(plan.cwd, root);
        assert!(plan.env.is_empty());
    }

    #[test]
    fn profile_plan_threads_the_profile_flag() {
        let root = PathBuf::from("/tmp/project");
        let plan = desktop_plan(&root, &build_info(BuildMode::Profile)).unwrap();
        assert_eq!(
            plan.args,
            vec![
                "run",
                "--profile",
                "profile",
                "--features",
                "frust/perf-trace",
                "--features",
                "frust/devtools",
            ]
        );
        assert_eq!(plan.cwd, root);
    }

    #[test]
    fn release_plan_carries_lean() {
        let root = PathBuf::from("/tmp/project");
        let plan = desktop_plan(&root, &build_info(BuildMode::Release)).unwrap();
        assert_eq!(plan.args, vec!["run", "--release", "--features", "lean"]);
        assert_eq!(plan.cwd, root);
        assert!(plan.env.is_empty());
    }

    /// The release-lean preflight's direction: a legacy app resolves to an
    /// EMPTY feature list, and the plan then simply omits `--features` rather
    /// than passing cargo an undeclared feature.
    #[test]
    fn a_caller_resolved_feature_list_replaces_the_modes_own() {
        let root = PathBuf::from("/tmp/project");
        let info = build_info(BuildMode::Release);
        assert_eq!(
            desktop_plan_with_features(&root, &info, &[]).unwrap().args,
            vec!["run", "--release"]
        );
        // The declaring direction is byte-identical to `desktop_plan`.
        assert_eq!(
            desktop_plan_with_features(&root, &info, &["lean"])
                .unwrap()
                .args,
            desktop_plan(&root, &info).unwrap().args
        );
    }

    #[test]
    fn defines_become_sorted_child_env_pairs() {
        let mut info = build_info(BuildMode::Debug);
        info.defines.insert("Z_KEY".into(), "1".into());
        info.defines.insert("A_KEY".into(), "2".into());
        let plan = desktop_plan(Path::new("/tmp/project"), &info).unwrap();
        assert_eq!(
            plan.env,
            vec![
                ("A_KEY".to_string(), "2".to_string()),
                ("Z_KEY".to_string(), "1".to_string()),
            ]
        );
    }

    #[test]
    fn a_profile_plan_injects_frust_trace_unless_the_caller_defined_it() {
        let plan =
            desktop_plan(Path::new("/tmp/project"), &build_info(BuildMode::Profile)).unwrap();
        assert_eq!(
            plan.env,
            vec![("FRUST_TRACE".to_string(), "1".to_string())],
            "a --profile desktop preview turns instrumentation on, not just in"
        );

        let mut info = build_info(BuildMode::Profile);
        info.defines.insert("FRUST_TRACE".into(), "0".into());
        assert_eq!(
            desktop_plan(Path::new("/tmp/project"), &info).unwrap().env,
            vec![("FRUST_TRACE".to_string(), "0".to_string())],
            "an explicit user define always wins over the auto-inject"
        );
    }

    #[test]
    fn debug_and_release_plans_never_inject_frust_trace() {
        for mode in [BuildMode::Debug, BuildMode::Release] {
            let plan = desktop_plan(Path::new("/tmp/project"), &build_info(mode)).unwrap();
            assert!(plan.env.is_empty(), "{mode:?} must not inject FRUST_TRACE");
        }
    }

    #[test]
    fn spawn_desktop_session_goes_through_the_injected_runner() {
        let root = PathBuf::from("/tmp/project");
        let runner = FakeProcessRunner::new().with_stream(
            "cargo run --release --features lean",
            ["Compiling frust v0.1.0", "Running `target/release/app`"],
            true,
        );
        let mut handle =
            spawn_desktop_session(&runner, &root, &build_info(BuildMode::Release), &mut |_| {})
                .unwrap();
        let lines: Vec<String> = handle.lines.iter().collect();
        assert_eq!(
            lines,
            vec!["Compiling frust v0.1.0", "Running `target/release/app`"]
        );
        assert!(handle.wait());
    }

    #[test]
    fn an_exe_plan_runs_the_image_directly_with_the_modes_env() {
        let root = PathBuf::from("/tmp/project");
        let exe = PathBuf::from("/tmp/project/build/rust/frust-hotpatch/fat/app");
        let mut info = build_info(BuildMode::Debug);
        info.defines.insert("A_KEY".into(), "2".into());
        let plan = desktop_exe_plan(&root, &exe, &info);
        assert_eq!(plan.program, exe.to_string_lossy());
        assert!(plan.args.is_empty(), "no cargo, no relink: {:?}", plan.args);
        assert_eq!(plan.cwd, root);
        assert_eq!(plan.env, desktop_plan(&root, &info).unwrap().env);
    }

    #[test]
    fn an_exe_plan_spawns_through_the_injected_runner() {
        let root = PathBuf::from("/tmp/project");
        let exe = PathBuf::from("/tmp/fat/app");
        let runner = FakeProcessRunner::new().with_stream(
            "/tmp/fat/app",
            ["frust-devtools listening on 4000 token abc"],
            true,
        );
        let plan = desktop_exe_plan(&root, &exe, &build_info(BuildMode::Debug));
        let mut handle = spawn_desktop_plan(&runner, &plan).unwrap();
        let lines: Vec<String> = handle.lines.iter().collect();
        assert_eq!(lines, vec!["frust-devtools listening on 4000 token abc"]);
        assert!(handle.wait());
        assert_eq!(runner.recorded_cwd(), Some(root));
    }

    /// A project dir whose `Cargo.toml` depends on the facade as
    /// `dependencies` (a `[dependencies]` table body).
    fn project_with_deps(tag: &str, dependencies: &str) -> PathBuf {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "frust-drive-desktop-run-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n{dependencies}"
            ),
        )
        .unwrap();
        dir
    }

    /// An app keyed `frust-ui` gets every facade feature spelled with that
    /// key; the app's own `lean` is not a facade feature and stays as is.
    #[test]
    fn a_frust_ui_keyed_app_gets_frust_ui_features() {
        let root = project_with_deps("frust-ui", "frust-ui = \"0.6.0\"\n");
        let plan = desktop_plan(&root, &build_info(BuildMode::Debug)).unwrap();
        assert_eq!(
            plan.args,
            vec![
                "run",
                "--features",
                "frust-ui/perf-trace",
                "--features",
                "frust-ui/devtools",
            ]
        );
        assert_eq!(
            desktop_plan(&root, &build_info(BuildMode::Release))
                .unwrap()
                .args,
            vec!["run", "--release", "--features", "lean"]
        );
        // A caller-resolved list (a `--features` passthrough included) is
        // mapped the same way.
        assert_eq!(
            desktop_plan_with_features(
                &root,
                &build_info(BuildMode::Debug),
                &["frust/devtools", "frust-material/extra"],
            )
            .unwrap()
            .args,
            vec![
                "run",
                "--features",
                "frust-ui/devtools",
                "--features",
                "frust-material/extra",
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The scaffolded `frust = { package = "frust-ui" }` key spells exactly
    /// what the canonical literals already say.
    #[test]
    fn the_scaffolded_frust_key_is_byte_identical() {
        let root = project_with_deps(
            "scaffolded",
            "frust = { package = \"frust-ui\", version = \"0.6.0\" }\n",
        );
        for mode in [BuildMode::Debug, BuildMode::Profile, BuildMode::Release] {
            assert_eq!(
                desktop_plan(&root, &build_info(mode)).unwrap().args,
                desktop_plan(Path::new("/tmp/project"), &build_info(mode))
                    .unwrap()
                    .args,
                "{mode:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Two facade keys: every builder (and the spawn) reports it.
    #[test]
    fn an_ambiguous_key_is_an_error_where_the_plan_can_fail() {
        let root = project_with_deps(
            "ambiguous",
            "frust = { package = \"frust-ui\", version = \"0.6.0\" }\n\
             ui = { package = \"frust-ui\", version = \"0.6.0\" }\n",
        );
        let info = build_info(BuildMode::Debug);
        let err = desktop_plan_with_features(&root, &info, info.mode.cargo_features()).unwrap_err();
        assert!(matches!(err, FacadeKeyError::Ambiguous { .. }), "{err:?}");
        let err = desktop_plan(&root, &info).unwrap_err();
        assert!(matches!(err, FacadeKeyError::Ambiguous { .. }), "{err:?}");
        let runner = FakeProcessRunner::new();
        let err = spawn_desktop_session(&runner, &root, &info, &mut |_| {})
            .err()
            .expect("an ambiguous key refuses to spawn");
        let message = format!("{err:#}");
        assert!(message.contains("more than one key"), "{message}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_feature_hint_fires_for_a_missing_feature_in_debug_and_profile_only() {
        let stderr = "error: the package 'app' does not contain this feature: frust/devtools";
        assert_eq!(
            facade_feature_hint(BuildMode::Debug, stderr),
            Some(FacadeKey::hint())
        );
        assert_eq!(
            facade_feature_hint(BuildMode::Profile, stderr),
            Some(FacadeKey::hint())
        );
        assert_eq!(facade_feature_hint(BuildMode::Release, stderr), None);
        assert_eq!(
            facade_feature_hint(BuildMode::Debug, "error[E0425]: cannot find value"),
            None
        );
    }

    #[test]
    fn spawn_desktop_session_reports_the_project_root_as_cwd() {
        let root = PathBuf::from("/tmp/project");
        let runner = FakeProcessRunner::new()
            .with("cargo metadata --format-version 1", resolved())
            .with_stream(
                "cargo run --features frust/perf-trace --features frust/devtools",
                Vec::<&str>::new(),
                true,
            );
        let mut handle =
            spawn_desktop_session(&runner, &root, &build_info(BuildMode::Debug), &mut |_| {})
                .unwrap();
        handle.wait();
        assert_eq!(runner.recorded_cwd(), Some(root));
    }

    /// A successful `cargo metadata` reply.
    fn resolved() -> Output {
        Output {
            success: true,
            stdout: "{}".to_string(),
            stderr: String::new(),
        }
    }

    /// A [`FakeProcessRunner`] that also logs every invocation in order, as
    /// `run <key>`/`stream <key>`/`spawn <key>`, so a test can assert what ran
    /// and in which order.
    struct CallLog {
        inner: FakeProcessRunner,
        calls: std::sync::Mutex<Vec<String>>,
    }

    impl CallLog {
        fn over(inner: FakeProcessRunner) -> Self {
            Self {
                inner,
                calls: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn log(&self, kind: &str, cmd: &str, args: &[&str]) {
            let mut call = format!("{kind} {cmd}");
            for arg in args {
                call.push(' ');
                call.push_str(arg);
            }
            self.calls.lock().unwrap().push(call);
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl ProcessRunner for CallLog {
        fn run(&self, cmd: &str, args: &[&str]) -> anyhow::Result<Output> {
            self.log("run", cmd, args);
            self.inner.run(cmd, args)
        }

        fn run_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&Path>,
            env: &[(&str, &str)],
            on_line: &mut dyn FnMut(&str),
        ) -> anyhow::Result<Output> {
            self.log("stream", cmd, args);
            self.inner.run_streaming(cmd, args, cwd, env, on_line)
        }

        fn spawn_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&Path>,
            env: &[(&str, &str)],
        ) -> anyhow::Result<StreamHandle> {
            self.log("spawn", cmd, args);
            self.inner.spawn_streaming(cmd, args, cwd, env)
        }
    }

    /// A Debug session resolves the graph once, first, under exactly the
    /// facade-mapped features its `cargo run` passes, then spawns the build.
    #[test]
    fn a_debug_session_resolves_the_graph_under_the_plans_features_before_it_spawns() {
        let root = project_with_deps("preflight-debug", "frust-ui = \"0.6.0\"\n");
        let manifest = root.join("Cargo.toml");
        let runner = CallLog::over(
            FakeProcessRunner::new()
                .with("cargo metadata --format-version 1", resolved())
                .with_stream(
                    "cargo run --features frust-ui/perf-trace --features frust-ui/devtools",
                    ["Compiling app v0.1.0"],
                    true,
                ),
        );
        let mut announced = Vec::new();
        let mut handle =
            spawn_desktop_session(&runner, &root, &build_info(BuildMode::Debug), &mut |line| {
                announced.push(line.to_string())
            })
            .unwrap();
        assert!(handle.wait());
        assert_eq!(
            runner.calls(),
            vec![
                format!(
                    "stream cargo metadata --format-version 1 --manifest-path {} \
                     --features frust-ui/perf-trace --features frust-ui/devtools",
                    manifest.display()
                ),
                "spawn cargo run --features frust-ui/perf-trace --features frust-ui/devtools"
                    .to_string(),
            ]
        );
        assert!(announced.is_empty(), "no refresh, no line: {announced:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A Profile session resolves under its own feature list too.
    #[test]
    fn a_profile_session_resolves_the_graph_before_it_spawns() {
        let root = PathBuf::from("/tmp/project");
        let runner = CallLog::over(
            FakeProcessRunner::new()
                .with("cargo metadata --format-version 1", resolved())
                .with_stream(
                    "cargo run --profile profile --features frust/perf-trace --features frust/devtools",
                    Vec::<&str>::new(),
                    true,
                ),
        );
        let mut handle =
            spawn_desktop_session(&runner, &root, &build_info(BuildMode::Profile), &mut |_| {})
                .unwrap();
        handle.wait();
        let calls = runner.calls();
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert!(
            calls[0].starts_with("stream cargo metadata --format-version 1 --manifest-path ")
                && calls[0].ends_with("--features frust/perf-trace --features frust/devtools"),
            "{calls:?}"
        );
        assert!(
            calls[1].starts_with("spawn cargo run --profile profile "),
            "{calls:?}"
        );
    }

    /// A graph that does not resolve fails the launch with cargo's own text,
    /// and `cargo run` never starts.
    #[test]
    fn a_debug_session_whose_graph_does_not_resolve_never_spawns() {
        let root = PathBuf::from("/tmp/project");
        let runner = CallLog::over(
            FakeProcessRunner::new()
                .with(
                    "cargo metadata --format-version 1",
                    Output {
                        success: false,
                        stdout: String::new(),
                        stderr: "error: the graph does not resolve".to_string(),
                    },
                )
                .with_stream(
                    "cargo run --features frust/perf-trace --features frust/devtools",
                    Vec::<&str>::new(),
                    true,
                ),
        );
        let err = spawn_desktop_session(&runner, &root, &build_info(BuildMode::Debug), &mut |_| {})
            .err()
            .expect("an unresolvable graph refuses to spawn");
        assert_eq!(format!("{err:#}"), "error: the graph does not resolve");
        let calls = runner.calls();
        assert!(
            calls.iter().all(|call| !call.starts_with("spawn ")),
            "{calls:?}"
        );
    }

    /// A Release session adds no crate, so it resolves nothing.
    #[test]
    fn a_release_session_resolves_nothing() {
        let root = PathBuf::from("/tmp/project");
        let runner = CallLog::over(FakeProcessRunner::new().with_stream(
            "cargo run --release --features lean",
            Vec::<&str>::new(),
            true,
        ));
        let mut handle =
            spawn_desktop_session(&runner, &root, &build_info(BuildMode::Release), &mut |_| {})
                .unwrap();
        handle.wait();
        assert_eq!(
            runner.calls(),
            vec!["spawn cargo run --release --features lean"]
        );
    }

    /// A project dir holding `frust.toml` with `extra` appended to its `[app]`.
    fn project_with_manifest(tag: &str, extra: &str) -> PathBuf {
        let dir = project_with_deps(tag, "frust = \"0.6.0\"\n");
        std::fs::write(
            dir.join("frust.toml"),
            format!("[app]\nname = \"app\"\norg = \"dev.f0x\"\n{extra}"),
        )
        .unwrap();
        dir
    }

    const PROBE: &str = "[[native-library]]\nname = \"probe\"\npackage = \"probe\"\n";

    fn lib_dir(env: &[(String, String)]) -> Option<&str> {
        env.iter()
            .find(|(key, _)| key == NATIVE_LIBRARY_DIR_ENV)
            .map(|(_, value)| value.as_str())
    }

    #[test]
    fn the_library_dir_is_in_the_env_only_when_a_library_is_declared() {
        let info = build_info(BuildMode::Debug);
        let none = project_with_manifest("env-none", "");
        assert_eq!(lib_dir(&desktop_child_env(&none, &info)), None);
        assert_eq!(desktop_child_env(&none, &info), desktop_env(&info));
        assert_eq!(
            lib_dir(&desktop_child_env(Path::new("/nonexistent/x"), &info)),
            None
        );

        let declared = project_with_manifest("env-declared", PROBE);
        let env = desktop_child_env(&declared, &info);
        let expected = declared.join("build").join("desktop").join("run");
        assert_eq!(lib_dir(&env), Some(expected.to_string_lossy().as_ref()));
        assert!(Path::new(lib_dir(&env).unwrap()).is_absolute());
        assert_eq!(
            lib_dir(&desktop_plan(&declared, &info).unwrap().env),
            lib_dir(&env)
        );
        assert_eq!(
            lib_dir(&desktop_exe_plan(&declared, Path::new("/x/app"), &info).env),
            lib_dir(&env)
        );

        let mut defined = info.clone();
        defined
            .defines
            .insert(NATIVE_LIBRARY_DIR_ENV.into(), "/mine".into());
        assert_eq!(
            lib_dir(&desktop_child_env(&declared, &defined)),
            Some("/mine")
        );
        let _ = std::fs::remove_dir_all(&none);
        let _ = std::fs::remove_dir_all(&declared);
    }

    fn carries_dev_feature(args: &[String]) -> bool {
        args.windows(2)
            .any(|pair| pair[0] == "--features" && pair[1] == DEV_NATIVE_LIBRARY_DIR_FEATURE)
    }

    /// A declaring project's Debug, Profile and Release plans each carry both
    /// the variable and the feature that reads it, the feature last and after
    /// a caller's filtered list; a project declaring nothing carries neither
    /// and keeps the argv it always had.
    #[test]
    fn the_library_dir_and_its_feature_travel_together_in_every_mode() {
        let declared = project_with_manifest("feature-declared", PROBE);
        let none = project_with_manifest("feature-none", "");
        for mode in [BuildMode::Debug, BuildMode::Profile, BuildMode::Release] {
            let info = build_info(mode);
            let baseline = desktop_plan(Path::new("/tmp/project"), &info).unwrap();

            let plan = desktop_plan(&declared, &info).unwrap();
            assert!(lib_dir(&plan.env).is_some(), "{mode:?}");
            let mut expected = baseline.args.clone();
            expected.extend([
                "--features".to_string(),
                DEV_NATIVE_LIBRARY_DIR_FEATURE.into(),
            ]);
            assert_eq!(plan.args, expected, "{mode:?}");
            assert!(plan_features(&plan).contains(&DEV_NATIVE_LIBRARY_DIR_FEATURE.to_string()));

            // A legacy release app's filtered (empty) list still gets it.
            let filtered = desktop_plan_with_features(&declared, &info, &[]).unwrap();
            assert!(carries_dev_feature(&filtered.args), "{mode:?}");

            let plain = desktop_plan(&none, &info).unwrap();
            assert_eq!(lib_dir(&plain.env), None, "{mode:?}");
            assert_eq!(plain.args, baseline.args, "{mode:?}");
            assert!(!carries_dev_feature(&plain.args), "{mode:?}");
        }
        let _ = std::fs::remove_dir_all(&declared);
        let _ = std::fs::remove_dir_all(&none);
    }

    /// The feature follows the variable, whoever set it, and is never doubled.
    #[test]
    fn dev_run_features_follow_the_variable() {
        let base = ["frust/perf-trace", "frust/devtools"];
        assert_eq!(dev_run_features(&base, &[]), base.to_vec());
        let other = vec![("A_KEY".to_string(), "1".to_string())];
        assert_eq!(dev_run_features(&base, &other), base.to_vec());
        let set = vec![(NATIVE_LIBRARY_DIR_ENV.to_string(), "/staged".to_string())];
        assert_eq!(
            dev_run_features(&base, &set),
            vec![
                "frust/perf-trace",
                "frust/devtools",
                DEV_NATIVE_LIBRARY_DIR_FEATURE
            ]
        );
        assert_eq!(
            dev_run_features(&[DEV_NATIVE_LIBRARY_DIR_FEATURE], &set),
            vec![DEV_NATIVE_LIBRARY_DIR_FEATURE]
        );
        assert_eq!(
            dev_run_features(&[], &set),
            vec![DEV_NATIVE_LIBRARY_DIR_FEATURE]
        );

        // A `--define` of the variable alone also compiles the read in.
        let mut info = build_info(BuildMode::Debug);
        info.defines
            .insert(NATIVE_LIBRARY_DIR_ENV.into(), "/mine".into());
        let plan = desktop_plan(Path::new("/tmp/project"), &info).unwrap();
        assert!(carries_dev_feature(&plan.args), "{:?}", plan.args);
    }

    /// An exe plan over a resolved environment spawns exactly that
    /// environment, and `desktop_exe_plan` is that over its own.
    #[test]
    fn an_exe_plan_with_env_keeps_the_given_environment() {
        let root = PathBuf::from("/tmp/project");
        let exe = PathBuf::from("/tmp/fat/app");
        let env = vec![(NATIVE_LIBRARY_DIR_ENV.to_string(), "/staged".to_string())];
        let plan = desktop_exe_plan_with_env(&root, &exe, env.clone());
        assert_eq!(plan.env, env);
        assert!(plan.args.is_empty());
        let info = build_info(BuildMode::Debug);
        assert_eq!(
            desktop_exe_plan(&root, &exe, &info),
            desktop_exe_plan_with_env(&root, &exe, desktop_child_env(&root, &info))
        );
    }

    /// `frust build`'s desktop compile never passes the feature, even for a
    /// project declaring a library: the compile is the first cargo build the
    /// bundle runs, and the bundle stops after it here (no binary).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_desktop_bundle_compile_never_selects_the_feature() {
        for mode in [BuildMode::Debug, BuildMode::Release] {
            let root = project_with_manifest(&format!("bundle-{mode:?}"), PROBE);
            let runner = CallLog::over(
                FakeProcessRunner::new()
                    .with(graph_read_key(&root), app_only_graph(&root))
                    .with("cargo build", resolved())
                    .with("cargo build -p probe --lib", resolved()),
            );
            let _ = crate::desktop_build::build_with_env(
                &runner,
                &crate::doctor::FakeEnv::new(),
                &root,
                &build_info(mode),
                DesktopBundleTarget::Linux,
                &mut |_| {},
            );
            let calls = runner.calls();
            let compile = calls
                .iter()
                .find(|call| call.starts_with("stream cargo build") && !call.contains(" -p "))
                .unwrap_or_else(|| panic!("{mode:?}: no app compile in {calls:?}"));
            assert!(!compile.contains("dev-native-library-dir"), "{compile}");
            assert!(
                calls
                    .iter()
                    .all(|call| !call.contains("dev-native-library-dir")),
                "{calls:?}"
            );
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// The feature is selected in the run-plan code only: its spelling lives
    /// in `build_info`, and only the plan builders here and the hot session
    /// name the constant, so no `frust build` lane can pass it.
    #[test]
    fn only_the_run_plan_code_names_the_feature() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![src.clone()];
        let mut literal = Vec::new();
        let mut constant = Vec::new();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let rel = path
                    .strip_prefix(&src)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if text.contains(&format!("\"{DEV_NATIVE_LIBRARY_DIR_FEATURE}\"")) {
                    literal.push(rel.clone());
                }
                if text.contains("DEV_NATIVE_LIBRARY_DIR_FEATURE") {
                    constant.push(rel);
                }
            }
        }
        literal.sort();
        constant.sort();
        assert_eq!(literal, ["build_info.rs"]);
        assert_eq!(
            constant,
            ["build_info.rs", "desktop_run.rs", "hotpatch/session.rs"]
        );
    }

    #[test]
    fn staging_with_nothing_declared_runs_nothing_and_creates_nothing() {
        let root = project_with_manifest("stage-none", "");
        let staged = stage_native_libraries_for(
            &FakeProcessRunner::new(),
            &crate::doctor::FakeEnv::new(),
            &root,
            &build_info(BuildMode::Debug),
            Some(DesktopBundleTarget::Linux),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(staged, None);
        assert!(!root.join("build").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn staging_builds_each_package_and_copies_it_into_build_desktop_run() {
        let root = project_with_manifest("stage-probe", PROBE);
        let built = root.join("target").join("debug").join("libprobe.so");
        std::fs::create_dir_all(built.parent().unwrap()).unwrap();
        std::fs::write(&built, b"cdylib").unwrap();
        let stale = root
            .join("build")
            .join("desktop")
            .join("run")
            .join("libold.so");
        std::fs::create_dir_all(stale.parent().unwrap()).unwrap();
        std::fs::write(&stale, b"stale").unwrap();
        let runner = FakeProcessRunner::new()
            .with(graph_read_key(&root), app_only_graph(&root))
            .with(
                "cargo build -p probe --lib",
                Output {
                    success: true,
                    stdout: "Finished".to_string(),
                    stderr: String::new(),
                },
            );
        let mut lines = Vec::new();
        let staged = stage_native_libraries_for(
            &runner,
            &crate::doctor::FakeEnv::new(),
            &root,
            &build_info(BuildMode::Debug),
            Some(DesktopBundleTarget::Linux),
            &mut |line| lines.push(line.to_string()),
        )
        .unwrap()
        .unwrap();
        assert_eq!(staged, root.join("build").join("desktop").join("run"));
        assert_eq!(
            std::fs::read(staged.join("libprobe.so")).unwrap(),
            b"cdylib"
        );
        assert!(!stale.exists());
        assert!(lines.contains(&"[cargo] Finished".to_string()), "{lines:?}");
        assert!(
            lines.iter().all(|line| !line.starts_with("warning:")),
            "{lines:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// With nothing declared and a readable graph, staging runs the one graph
    /// read and nothing else, and creates nothing.
    #[test]
    fn staging_with_a_readable_graph_and_nothing_declared_runs_only_the_graph_read() {
        let root = project_with_manifest("stage-none-graph", "");
        let runner = CallLog::over(
            FakeProcessRunner::new().with(graph_read_key(&root), app_only_graph(&root)),
        );
        let mut lines = Vec::new();
        let staged = stage_native_libraries_for(
            &runner,
            &crate::doctor::FakeEnv::new(),
            &root,
            &build_info(BuildMode::Debug),
            Some(DesktopBundleTarget::Linux),
            &mut |line| lines.push(line.to_string()),
        )
        .unwrap();
        assert_eq!(staged, None);
        assert_eq!(
            runner.calls(),
            vec![format!("run {}", graph_read_key(&root))]
        );
        assert!(lines.is_empty(), "{lines:?}");
        assert!(!root.join("build").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A development run whose graph cannot be read warns once with cargo's
    /// text, stages the app's own library, and leaves a library an earlier
    /// run staged for a plugin in place.
    #[test]
    fn staging_with_an_unreadable_graph_warns_and_keeps_earlier_libraries() {
        let root = project_with_manifest("stage-degraded", PROBE);
        let built = root.join("target").join("debug").join("libprobe.so");
        std::fs::create_dir_all(built.parent().unwrap()).unwrap();
        std::fs::write(&built, b"cdylib").unwrap();
        let earlier = root.join("build/desktop/run/libvendor.so");
        std::fs::create_dir_all(earlier.parent().unwrap()).unwrap();
        std::fs::write(&earlier, b"plugin").unwrap();
        let runner = CallLog::over(
            FakeProcessRunner::new()
                .with(graph_read_key(&root), unreadable_graph())
                .with("cargo build -p probe --lib", resolved()),
        );
        let mut lines = Vec::new();
        let staged = stage_native_libraries_for(
            &runner,
            &crate::doctor::FakeEnv::new(),
            &root,
            &build_info(BuildMode::Debug),
            Some(DesktopBundleTarget::Linux),
            &mut |line| lines.push(line.to_string()),
        )
        .unwrap()
        .unwrap();
        assert_eq!(runner.calls()[0], format!("run {}", graph_read_key(&root)));
        let warnings: Vec<_> = lines.iter().filter(|l| l.starts_with("warning:")).collect();
        assert_eq!(warnings.len(), 1, "{lines:?}");
        assert!(warnings[0].contains(CARGO_TEXT), "{lines:?}");
        assert!(warnings[0].contains("declared by plugins"), "{lines:?}");
        assert_eq!(
            std::fs::read(staged.join("libprobe.so")).unwrap(),
            b"cdylib"
        );
        assert_eq!(std::fs::read(&earlier).unwrap(), b"plugin");
        let _ = std::fs::remove_dir_all(&root);
    }

    // ── Declared assets ─────────────────────────────────────────────────

    const ASSETS: &str = "[assets]\ninclude = [\"notes.txt\", \"img/\"]\n";

    /// A project declaring `extra` in `frust.toml` with the two assets
    /// [`ASSETS`] names, the directory holding one hidden file.
    fn project_with_assets(tag: &str, extra: &str) -> PathBuf {
        let root = project_with_manifest(tag, extra);
        std::fs::write(root.join("notes.txt"), b"hello").unwrap();
        std::fs::create_dir_all(root.join("img/sub")).unwrap();
        std::fs::write(root.join("img/a.png"), b"png").unwrap();
        std::fs::write(root.join("img/sub/b.bin"), b"bin").unwrap();
        std::fs::write(root.join("img/.hidden"), b"secret").unwrap();
        root
    }

    fn asset_dir(env: &[(String, String)]) -> Option<&str> {
        env.iter()
            .find(|(key, _)| key == ASSET_DIR_ENV)
            .map(|(_, value)| value.as_str())
    }

    fn feature_pairs(args: &[String]) -> Vec<&str> {
        args.windows(2)
            .filter(|pair| pair[0] == "--features")
            .map(|pair| pair[1].as_str())
            .collect()
    }

    #[test]
    fn the_asset_dir_is_in_the_env_only_when_assets_are_declared() {
        let info = build_info(BuildMode::Debug);
        let none = project_with_manifest("assets-env-none", "");
        assert_eq!(asset_dir(&desktop_child_env(&none, &info)), None);
        assert_eq!(desktop_child_env(&none, &info), desktop_env(&info));

        // A section whose set is empty declares nothing.
        let empty = project_with_manifest("assets-env-empty", "[assets]\ninclude = []\n");
        assert_eq!(asset_dir(&desktop_child_env(&empty, &info)), None);

        let declared = project_with_assets("assets-env-declared", ASSETS);
        let env = desktop_child_env(&declared, &info);
        let expected = declared.join("build/desktop/run/frust_assets");
        assert_eq!(asset_dir(&env), Some(expected.to_string_lossy().as_ref()));
        assert!(Path::new(asset_dir(&env).unwrap()).is_absolute());
        assert_eq!(lib_dir(&env), None);
        assert_eq!(
            asset_dir(&desktop_exe_plan(&declared, Path::new("/x/app"), &info).env),
            asset_dir(&env)
        );

        // A declaration that fails to collect still sets it, so staging runs
        // and reports the failure before anything spawns.
        let broken = project_with_manifest(
            "assets-env-broken",
            "[assets]\ninclude = [\"missing.txt\"]\n",
        );
        assert!(asset_dir(&desktop_child_env(&broken, &info)).is_some());

        let mut defined = info.clone();
        defined.defines.insert(ASSET_DIR_ENV.into(), "/mine".into());
        assert_eq!(
            asset_dir(&desktop_child_env(&declared, &defined)),
            Some("/mine")
        );
        for root in [none, empty, declared, broken] {
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// For each mode: a project declaring assets carries the asset pair, one
    /// declaring a library only the library pair, one declaring both both
    /// (the library feature first), and one declaring nothing neither, with
    /// its argv unchanged.
    #[test]
    fn each_directory_and_its_feature_travel_together_in_every_mode() {
        let assets = project_with_assets("pairs-assets", ASSETS);
        let library = project_with_manifest("pairs-library", PROBE);
        let both = project_with_assets("pairs-both", &format!("{PROBE}{ASSETS}"));
        let none = project_with_manifest("pairs-none", "");
        for mode in [BuildMode::Debug, BuildMode::Profile, BuildMode::Release] {
            let info = build_info(mode);
            let baseline = desktop_plan(Path::new("/tmp/project"), &info).unwrap();
            let base = feature_pairs(&baseline.args);
            let with = |extra: &[&'static str]| {
                let mut all = base.clone();
                all.extend_from_slice(extra);
                all
            };

            let plan = desktop_plan(&assets, &info).unwrap();
            assert!(asset_dir(&plan.env).is_some(), "{mode:?}");
            assert_eq!(lib_dir(&plan.env), None, "{mode:?}");
            assert_eq!(
                feature_pairs(&plan.args),
                with(&[DEV_ASSET_DIR_FEATURE]),
                "{mode:?}"
            );
            let filtered = desktop_plan_with_features(&assets, &info, &[]).unwrap();
            assert_eq!(feature_pairs(&filtered.args), [DEV_ASSET_DIR_FEATURE]);

            let plan = desktop_plan(&library, &info).unwrap();
            assert!(lib_dir(&plan.env).is_some(), "{mode:?}");
            assert_eq!(asset_dir(&plan.env), None, "{mode:?}");
            assert_eq!(
                feature_pairs(&plan.args),
                with(&[DEV_NATIVE_LIBRARY_DIR_FEATURE]),
                "{mode:?}"
            );

            let plan = desktop_plan(&both, &info).unwrap();
            assert!(lib_dir(&plan.env).is_some() && asset_dir(&plan.env).is_some());
            assert_eq!(
                feature_pairs(&plan.args),
                with(&[DEV_NATIVE_LIBRARY_DIR_FEATURE, DEV_ASSET_DIR_FEATURE]),
                "{mode:?}"
            );

            let plain = desktop_plan(&none, &info).unwrap();
            assert_eq!(asset_dir(&plain.env), None, "{mode:?}");
            assert_eq!(lib_dir(&plain.env), None, "{mode:?}");
            assert_eq!(plain.args, baseline.args, "{mode:?}");
        }
        for root in [assets, library, both, none] {
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn dev_run_features_follow_the_asset_variable() {
        let base = ["frust/perf-trace"];
        let set = vec![(ASSET_DIR_ENV.to_string(), "/staged".to_string())];
        assert_eq!(
            dev_run_features(&base, &set),
            vec!["frust/perf-trace", DEV_ASSET_DIR_FEATURE]
        );
        assert_eq!(
            dev_run_features(&[DEV_ASSET_DIR_FEATURE], &set),
            vec![DEV_ASSET_DIR_FEATURE]
        );
        let both = vec![
            (ASSET_DIR_ENV.to_string(), "/a".to_string()),
            (NATIVE_LIBRARY_DIR_ENV.to_string(), "/l".to_string()),
        ];
        assert_eq!(
            dev_run_features(&[], &both),
            vec![DEV_NATIVE_LIBRARY_DIR_FEATURE, DEV_ASSET_DIR_FEATURE]
        );
    }

    /// The asset feature, like the library one, is named in the run-plan code
    /// only, so no `frust build` lane can pass it.
    #[test]
    fn only_the_run_plan_code_names_the_asset_feature() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![src.clone()];
        let mut literal = Vec::new();
        let mut constant = Vec::new();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let rel = path
                    .strip_prefix(&src)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if text.contains(&format!("\"{DEV_ASSET_DIR_FEATURE}\"")) {
                    literal.push(rel.clone());
                }
                if text.contains("DEV_ASSET_DIR_FEATURE") {
                    constant.push(rel);
                }
            }
        }
        literal.sort();
        constant.sort();
        assert_eq!(literal, ["build_info.rs"]);
        assert_eq!(
            constant,
            ["build_info.rs", "desktop_run.rs", "hotpatch/session.rs"]
        );
    }

    /// Every file under `dir`, relative and `/`-joined, sorted.
    fn files_under(dir: &Path) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(next) = stack.pop() {
            for entry in std::fs::read_dir(&next).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    let rel = path.strip_prefix(dir).unwrap();
                    let parts: Vec<String> = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    out.push(parts.join("/"));
                }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn declared_assets_are_staged_into_the_run_directory() {
        let root = project_with_assets("stage-assets", ASSETS);
        let mut lines = Vec::new();
        let staged = stage_run_assets(&root, &mut |line| lines.push(line.to_string()))
            .unwrap()
            .unwrap();
        let expected = root.join("build/desktop/run/frust_assets");
        assert_eq!(staged, expected);
        assert_eq!(
            files_under(&staged),
            [
                "files/img/a.png",
                "files/img/sub/b.bin",
                "files/notes.txt",
                "manifest.txt"
            ]
        );
        assert!(
            lines.iter().any(|l| l.contains("skipped 1 hidden")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("assets: staged 3 file(s)")),
            "{lines:?}"
        );
        // A changed asset is copied again on the next stage; a removed one
        // disappears.
        std::fs::write(root.join("notes.txt"), b"changed!").unwrap();
        std::fs::remove_file(root.join("img/sub/b.bin")).unwrap();
        stage_run_assets(&root, &mut |_| {}).unwrap();
        assert_eq!(
            std::fs::read(staged.join("files/notes.txt")).unwrap(),
            b"changed!"
        );
        assert!(!staged.join("files/img/sub/b.bin").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn declaring_no_assets_stages_nothing_and_removes_a_stale_directory() {
        let root = project_with_manifest("stage-assets-none", "");
        assert_eq!(stage_run_assets(&root, &mut |_| {}).unwrap(), None);
        assert!(!root.join("build").exists());

        let run = root.join("build/desktop/run");
        std::fs::create_dir_all(run.join("frust_assets/files")).unwrap();
        std::fs::write(run.join("frust_assets/manifest.txt"), b"stale").unwrap();
        std::fs::write(run.join("libprobe.so"), b"cdylib").unwrap();
        let mut lines = Vec::new();
        let staged = stage_run_assets(&root, &mut |line| lines.push(line.to_string())).unwrap();
        assert_eq!(staged, None);
        assert!(!run.join("frust_assets").exists());
        assert!(run.join("libprobe.so").is_file(), "libraries untouched");
        assert!(lines.is_empty(), "{lines:?}");

        // No `frust.toml` at all declares nothing either.
        let bare = project_with_deps("stage-assets-bare", "");
        assert_eq!(stage_run_assets(&bare, &mut |_| {}).unwrap(), None);
        assert!(!bare.join("build").exists());
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&bare);
    }

    #[test]
    fn an_invalid_asset_declaration_fails_the_staging() {
        let root = project_with_manifest(
            "stage-assets-invalid",
            "[assets]\ninclude = [\"missing.txt\"]\n",
        );
        let err = stage_run_assets(&root, &mut |_| {}).unwrap_err();
        assert!(format!("{err:#}").contains("missing.txt"), "{err:#}");
        assert!(!root.join("build").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A project whose `frust.toml` is not valid TOML.
    fn project_with_broken_manifest(tag: &str) -> PathBuf {
        let root = project_with_manifest(tag, "");
        std::fs::write(root.join("frust.toml"), "[app\nname = ").unwrap();
        root
    }

    #[test]
    fn a_broken_frust_toml_is_an_error_naming_it_in_all_three_readers() {
        let root = project_with_broken_manifest("broken-readers");
        let err = declares_assets(&root).unwrap_err();
        assert!(format!("{err:#}").contains("frust.toml"), "{err:#}");
        let err = declared_libraries(&FakeProcessRunner::new(), &root).unwrap_err();
        assert!(format!("{err:#}").contains("frust.toml"), "{err:#}");
        let err = stage_run_assets(&root, &mut |_| {}).unwrap_err();
        assert!(format!("{err:#}").contains("frust.toml"), "{err:#}");
        let err = stage_desktop_run_for(
            &FakeProcessRunner::new(),
            &crate::doctor::FakeEnv::new(),
            &root,
            &build_info(BuildMode::Debug),
            Some(DesktopBundleTarget::Linux),
            &mut |_| {},
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("frust.toml"), "{err:#}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_absent_frust_toml_still_declares_nothing() {
        let bare = project_with_deps("absent-readers", "");
        assert!(!declares_assets(&bare).unwrap());
        assert!(
            declared_libraries(&FakeProcessRunner::new(), &bare)
                .unwrap()
                .libraries
                .is_empty()
        );
        assert_eq!(stage_run_assets(&bare, &mut |_| {}).unwrap(), None);
        let _ = std::fs::remove_dir_all(&bare);
    }

    #[test]
    fn a_broken_frust_toml_leaves_the_staged_assets_in_place() {
        let root = project_with_broken_manifest("broken-keeps-staged");
        let staged = root.join("build/desktop/run/frust_assets");
        std::fs::create_dir_all(staged.join("files")).unwrap();
        std::fs::write(staged.join("manifest.txt"), b"earlier").unwrap();
        stage_run_assets(&root, &mut |_| {}).unwrap_err();
        stage_desktop_run_for(
            &FakeProcessRunner::new(),
            &crate::doctor::FakeEnv::new(),
            &root,
            &build_info(BuildMode::Debug),
            Some(DesktopBundleTarget::Linux),
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(
            std::fs::read(staged.join("manifest.txt")).unwrap(),
            b"earlier"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Staging both, twice (a relaunch that stages again): the library
    /// staging's directory reset keeps the assets, and the asset staging
    /// leaves the libraries, so neither is lost.
    #[test]
    fn staging_again_keeps_both_the_libraries_and_the_assets() {
        let root = project_with_assets("stage-both", &format!("{PROBE}{ASSETS}"));
        let built = root.join("target").join("debug").join("libprobe.so");
        std::fs::create_dir_all(built.parent().unwrap()).unwrap();
        std::fs::write(&built, b"cdylib").unwrap();
        let runner = FakeProcessRunner::new()
            .with(graph_read_key(&root), app_only_graph(&root))
            .with("cargo build -p probe --lib", resolved());
        for round in 0..2 {
            let staged = stage_desktop_run_for(
                &runner,
                &crate::doctor::FakeEnv::new(),
                &root,
                &build_info(BuildMode::Debug),
                Some(DesktopBundleTarget::Linux),
                &mut |_| {},
            )
            .unwrap();
            let run = root.join("build/desktop/run");
            assert_eq!(staged.libraries.as_deref(), Some(run.as_path()), "{round}");
            assert_eq!(
                staged.assets.as_deref(),
                Some(run.join("frust_assets").as_path()),
                "{round}"
            );
            assert_eq!(
                files_under(&run),
                [
                    "frust_assets/files/img/a.png",
                    "frust_assets/files/img/sub/b.bin",
                    "frust_assets/files/notes.txt",
                    "frust_assets/manifest.txt",
                    "libprobe.so"
                ],
                "{round}"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The MCP session path stages a project's assets (and no library) before
    /// it spawns the app, whose plan carries the asset pair.
    #[test]
    fn a_session_stages_declared_assets_before_it_spawns() {
        let root = project_with_assets("session-assets", ASSETS);
        let run = format!("cargo run --release --features lean --features {DEV_ASSET_DIR_FEATURE}");
        let staged = root.join("build/desktop/run/frust_assets/manifest.txt");
        let runner = CallLog::over(
            FakeProcessRunner::new()
                .with(graph_read_key(&root), app_only_graph(&root))
                .with_stream(&run, ["Running"], true),
        );
        let mut handle =
            spawn_desktop_session(&runner, &root, &build_info(BuildMode::Release), &mut |_| {})
                .unwrap();
        assert!(handle.wait());
        assert!(staged.is_file());
        let calls = runner.calls();
        assert_eq!(calls.last(), Some(&format!("spawn {run}")), "{calls:?}");
        assert!(
            calls.iter().all(|c| !c.contains("cargo build")),
            "{calls:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
