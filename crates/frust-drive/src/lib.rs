//! `frust-drive`: the shared drive logic behind the `frust` CLI — project
//! scaffolding, environment doctor, device discovery, and the
//! `run`/`build`/`clean` drive pipelines for Android and iOS.
//!
//! Extracted from `frust-cli` so a second front-end (the `frust-tui`
//! terminal UI) can consume the same pipelines without a package cycle
//! (`frust-cli` → `frust-tui` → `frust-drive`, acyclic). This crate holds
//! no clap surface — the `#[derive(clap::Args)]` layer stays in `frust-cli`
//! and converts into [`build_info::BuildArgs`] at the command-handler
//! boundary — and, like `frust-cli`, depends on none of the framework
//! crates (`docs/ARCHITECTURE.md`).

pub mod android_build;
pub mod android_id;
pub mod android_run;
/// Declared app asset files (`[assets]`): collecting them and staging them
/// into the `frust_assets` layout every platform ships.
pub mod assets;
/// Single source of truth for where a Frust app's build output lives under
/// `build/`, and the directories [`clean`] removes ([`build_dirs::CLEAN_DIRS`]
/// plus the pre-migration [`build_dirs::LEGACY_CLEAN_DIRS`]).
pub mod build_dirs;
pub mod build_info;
pub mod cargo_manifest;
/// Print-free `frust clean` core: `cargo clean` via the injected
/// [`process::ProcessRunner`], then [`build_dirs::CLEAN_DIRS`]/
/// [`build_dirs::LEGACY_CLEAN_DIRS`] removal, reporting through an `on_line`
/// sink — the shared implementation `frust-cli`'s `clean` command and
/// `frust-tui`'s clean session both call into.
pub mod clean;
/// Desktop bundle assembly (`cargo build` + the per-OS `.app`/dist-dir/bundle
/// layouts, icons, optional macOS codesign) — host-locked per target.
pub mod desktop_build;
/// The desktop `cargo run` launch plan shared by any front-end previewing a
/// Frust project on the host (`frust-tui`'s own desktop session builder is
/// not converged onto this module yet — see the module doc).
pub mod desktop_run;
pub mod devices;
pub mod devtools_client;
pub mod doctor;
/// The dependency key an app's `Cargo.toml` gives the framework facade
/// (`frust`, `frust-ui`, or any rename), and the mapping from the drive's
/// canonical `frust/<feature>` literals to the spelling that app's cargo
/// accepts.
pub mod facade_key;
/// Windows verbatim-path (`\\?\...`) simplification and portable
/// (forward-slash) path rendering shared by every scaffold-time `frust`-path
/// resolver, the generated-file paths plugin apply writes, and
/// (`same_path`/`is_under`) a front-end's own path-identity checks.
pub mod host_path;
/// The desktop hot-patch builder: rustc/linker capture with `frust` as
/// cargo's workspace wrapper, workspace replay, fat/thin linking and the
/// gates that decide whether a patch may be applied.
pub mod hotpatch;
pub mod icons;
/// The one function that answers what application id / bundle identifier and
/// display name a build of a project, platform and optional flavor produces.
pub mod identity;
/// Process-wide termination handling (the single SIGINT/SIGTERM/SIGHUP owner
/// and the secret-file scrub it runs). Internal: it is machinery the pipelines
/// arm, not a surface a front-end drives.
pub(crate) mod interrupt;
pub mod ios_build;
pub mod ios_id;
pub mod ios_run;
/// The cargo-resolve preflight a Debug/Profile build runs first: repairs the
/// stale local index entry the debug-only frust crates hit after a release
/// with one `cargo add --dry-run` refresh, then retries the resolve once.
pub mod lock_refresh;
pub mod manifest;
/// Streamable system-metrics collectors (per-process CPU/RSS/thermal,
/// coarse network counters), sampled tool-side via `/proc`+`/sys` on desktop
/// Linux or `adb` on Android — distinct from `devtools_client`'s in-app wire
/// protocol, this reads OS-level process/host stats a running app never
/// reports itself.
pub mod metrics;
/// Declared extra native dynamic libraries (`[[native-library]]`): the
/// resolved model, naming helpers and the per-platform staging modules.
pub mod native_libs;
/// Where a project's dependency packages live on disk (a framework crate's
/// shipped platform files, a plugin's Gradle module or Swift package), asked
/// of `cargo metadata` rather than derived from the project's `frust`
/// dependency — one answer for a checkout path and a crates.io version alike.
pub mod packages;
/// Writes a generated project's Android `frust.embedding.dir` and iOS
/// `ios/FrustEmbedding` link from the shell crates [`packages`] resolves —
/// run after `create` and before every Android/iOS `run`/`build`.
pub mod platform_wiring;
pub mod plugin;
pub mod process;
/// In-place edits that bring an already-scaffolded app's platform project up
/// to what a build now depends on (the iOS `Embed Frust bundle` phase).
pub mod project_wiring;
pub mod scaffold;
/// Browser build assembly (`cargo build --target wasm32-unknown-unknown` +
/// `wasm-bindgen` + an optional `wasm-opt` pass into a servable artifact
/// directory), the static development server that hands that directory to a
/// browser, and the host-toolchain preflight both depend on. The web tier's
/// counterpart to [`desktop_build`]; unlike it, host-independent — a browser
/// artifact is the same on every OS.
pub mod web_build;
