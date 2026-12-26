# Run and Build Pipelines: Android, iOS and Desktop Preview

The build-mode funnel, the compile, install and launch pipelines, the `--features` passthrough and
the runtime observation helpers.

Owning crates: `frust-drive`, `frust-cli`

Read when: changing `frust run`/`frust build` for Android or iOS, the desktop preview launch plan,
feature passthrough, `frust clean`, or the devtools client and metrics sampler.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-drive::ios_run::devicectl` | `launch` runs `xcrun devicectl device process launch --device <udid> --console --terminate-existing <bundle>` through `run_streaming_with_stderr`: `frust run` on a physical iPhone prints the app's stdout lines to stdout and its stderr lines to stderr live, while the app runs, instead of holding stderr until the launch exits. A failed launch shows that stderr once |
| `frust-drive::build_info` | The debug/profile/release + flavor funnel shared by run and build; `BuildMode::cargo_features()` also selects the canonical `frust/perf-trace`+`frust/devtools` cargo-feature pair for Debug/Profile, and `session_cargo_features(hot)` adds `frust/hotpatch` (`HOTPATCH_FEATURE`) for a Debug hot session only — never Profile or Release (see [DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md)). Canonical names stay `frust/..` inside `BuildMode`; `cargo_features_for` / `session_cargo_features_for` are the command-line mapping of that list through a `FacadeKey` |
| `frust-drive::lock_refresh` | `ensure_resolves` preflights a Debug/Profile or hot build: one `cargo metadata` with the build's facade-mapped `--features`, because the debug-only crates (`frust-hotpatch`, `frust-devtools`, `frust-devtools-protocol`) are absent from app lockfiles and cargo resolves new optional packages from a possibly stale local index. On `failed to select a version for the requirement` naming a `frust-*` crate it runs one `cargo add .. --dry-run` refresh (skipped offline) and retries once, else `PreflightError::StaleIndex` carries a one-line hint (the exact command, or the `frust-debug` `[features]` line); never writes `Cargo.toml` or `CARGO_HOME`. Callers: `hotpatch::session::start_desktop`, `frust-cli`'s `run_desktop_fallback`, `android_run::prepare_session_with`, `android_build::build`, `ios_build::resolve_features_b64_preflighted`, `desktop_run::spawn_desktop_session` (frust-mcp) and the TUI's `Supervisor`; Release skips it |
| `frust-drive::devtools_client` | Blocking NDJSON client for the devtools wire protocol (`widget_tree`/`widget_props`/`metrics_snapshot`/`screenshot`/`tap`/`scroll`/`text`/frame-stats subscription, and the hot-patch `hotpatch_info`/`upload_patch`/`upload_table`/`apply_patch`) plus `adb forward` helpers for Android — the tool-side half of [DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md) |
| `frust-drive::metrics` | Pure `/proc`/`/sys`/`adb` parsers plus a `MetricsSampler` background-thread stream, feeding `frust-tui`'s DevTools System/Network tabs and `frust-mcp`'s `metrics` tool (Linux desktop + Android only in v1, no build-feature gate). Honest about scope: network counters are namespace-wide (desktop) or device-wide (Android), never per-process — see [LIMITATIONS.md](../LIMITATIONS.md) |
| `frust-drive` Android/iOS pipelines | The four platform pipelines: compile → install → launch/stream; `android_run::spawn_session` and the iOS pipelines' `spawn_session`/`spawn_physical_session` return the launched app's identity (`AndroidLaunch{stream, package}` / `IosLaunch`) so a caller can address that exact app later without re-deriving it — `frust-tui`'s `Supervisor` uses both to best-effort terminate the app on stop (see [TUI_ARCHITECTURE.md](../TUI_ARCHITECTURE.md)), and `frust-mcp`'s iOS-Simulator teardown uses `IosLaunch` the same way. Each resolves `identity` and hands the stated parts to the build (Android: `frust.applicationId`/`frust.appLabel` in `local.properties`, after checking the Gradle script reads them; iOS: `PRODUCT_BUNDLE_IDENTIFIER`/`FRUST_DISPLAY_NAME` on the `xcodebuild` line), refusing a flavor declared both natively and in `[flavors]`, then checks the built APK/`.app` against them (`check_built_identity`). Both `android_build` and `android_run` invoke `./gradlew` with a leading absolute `--project-cache-dir <project>/build/android/.gradle` (`BuildLayout::android_gradle_cache`) so a hand-run `./gradlew` from `android/` never shares state with the CLI's own build |
| `frust-drive::desktop_run` | The workspace's single desktop-preview launch-plan construction site: `DesktopPlan` (program, argv, cwd, and child env together, since a `--profile` preview needs both `--features <key>/perf-trace` and `FRUST_TRACE=1`). The plan spells features with the app's facade key: every builder surfaces an unresolvable facade key as an error. Consumed by `frust-cli run`'s desktop fallback, `frust-tui`'s supervisor (reshaped into its own `LaunchPlan`), and `frust-mcp`'s `spawn_desktop_session` — no front-end resolves its own invocation |
| `frust-drive::build_dirs` | `BuildLayout` — the single source of truth for every platform's project-relative output path under `build/` (Android/iOS/web/desktop); `CLEAN_DIRS`/`LEGACY_CLEAN_DIRS`, the directory lists `clean` removes. `frust build apk`/`frust run` pass `--project-cache-dir <project>/build/android/.gradle` to Gradle, so only a Gradle run Frust did not launch (Android Studio, a hand-run `./gradlew`) recreates `android/.gradle`; `frust clean` removes it wherever it reappears. Never resolves cargo's actual `target` dir itself — see [build-and-environment.md](../development/build-and-environment.md)'s Build Output Layout for the `CARGO_TARGET_DIR` precedence every pipeline resolves through `cargo metadata` instead |
| `frust-drive::clean` | `run` — `cargo clean` then removes `CLEAN_DIRS` then `LEGACY_CLEAN_DIRS`, reporting a symlinked entry as unlinked (never followed) and an entry resolving outside the project as skipped; `CleanReport` carries whether `cargo clean` itself succeeded, which `frust-cli`/`frust-tui` map onto their own exit code/session outcome |

## Data Flow

- `run`/`build`: CLI args become a `BuildInfo`, which drives `frust-drive`'s Android/iOS pipelines
  (compile → install → launch/stream) through the same `ProcessRunner`; desktop falls back to a
  `cargo run` passthrough (via `desktop_run`) with an optional `--watch` loop (below). `-d
  android|ios` first runs `platform_wiring::sync` (a failure warns and the build proceeds), so a
  project made with `--no-sync`, moved to another machine, or advanced by `cargo update` builds
  without a manual step; the project's own lockfile, not the `frust` binary's version, decides which
  embedding and plugin modules a build uses. There is no render-tier flag: `--render-tier` is a
  rejected argument now (`crates/frust-cli/src/cli.rs`'s `rejects_the_retired_render_tier_flag`
  test) — `frust-render` contains exactly one renderer, not a choice (see
  [RENDER_ARCHITECTURE.md](../RENDER_ARCHITECTURE.md)). `--define <KEY=VALUE>` remains the general
  compile-time-constant passthrough onto the spawned `cargo run` (e.g. `FRUST_TRACE=1`), unrelated
  to rendering specifically.

- `--features <spec>` (`build apk`/`appbundle`/`ios`/`ipa`, and `run`): `BuildFlags` is a `clap`
  wrapper flattening `BuildArgs` plus this repeatable, comma/space-splittable passthrough
  (`BuildFlags::extra_features`, cargo's own `--features` syntax). Resolved at the handler boundary
  — never inside `BuildInfo`'s mode/flavor/defines funnel. The app version is separate:
  `build_info::resolve_version` picks `--build-name`/`--build-number`, else `[app]
  version`/`build-number`, else the platform default (a `ResolvedVersion` recording each value's
  `VersionSource`). On the four `build` lanes only (`apk`, `appbundle`, `ios`, `ipa`, in any build
  mode), `extra_features()`'s output is charset-validated (`feature_token_charset_ok`/
  `validate_feature_token_charset`, cargo's own `[A-Za-z0-9_.-]+`, optionally `<pkg>/`-prefixed;
  `crates/frust-cli/src/cli.rs`) and then refused outright if any token would enable the in-app
  devtools listener (`refuse_devtools_features`, `crates/frust-cli/src/commands/build.rs`;
  `is_devtools_token` matches `devtools`, `hotpatch` (it implies devtools), any `*/devtools` or
  `*/hotpatch`, plus a one-level app alias via `cargo_manifest::feature_enables_devtools` under
  `frust` or the cargo-resolved key, `?/` too, failing closed to any key when cargo cannot resolve
  it) — release artifacts must keep the listener compiled out (see
  [DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md)'s Trust model); `frust run` skips both
  checks. The surviving list is threaded into
  `frust-drive::cargo_manifest::resolve_release_features(.., extra)`, which appends it strictly
  *after* the build mode's own `frust/perf-trace`+`frust/devtools`/`lean` selection.
  Debug/profile/hot builds spell the mode's features `<key>/perf-trace`, `<key>/devtools`,
  `<key>/hotpatch` (`<key>` from `frust-drive::facade_key`). Reaches `android_build` (base64
  `-Pfrust.cargoFeatures` CSV), `ios_build` (`FRUST_FEATURES` CSV; the shared step is
  `ios_build::resolve_features_b64`) — both carry the mapped names — `android_run`, `ios_run`, and
  the desktop `cargo run` plan. `build macos|windows|linux|web` refuses it outright
  (`reject_unplumbed_features`) — neither `desktop_build::build`'s entry point nor the web pipeline
  carries a parameter for it, so silently dropping the flag would compile an artifact without the
  feature the caller asked for.

- Native libraries: `[[native-library]]` entries are staged before the platform tool, never by it.
  The Android lanes (`build apk|appbundle`, `run -d <android>`) run `native_libs::android::stage`
  before Gradle, into `build/android/jniLibs/<abi>` for the ABIs Gradle packages, after removing the
  directories of the ABIs the build does not target. They hold a per-project lock
  (`build/android/.staging.lock`) from before they write the app identity, the version or the
  signing file until the APK is read back or installed, so a second Android build or run of the same
  project waits. The iOS lanes
  run `native_libs::ios::stage` before every `xcodebuild`, writing frameworks under
  `build/ios/bundle/<sdk>/Frameworks` for the Runner target's `Embed Frust bundle` phase, which runs
  before Xcode signs the app. Only the iOS lanes (build ios and ipa, run on a
  simulator or device) run `project_wiring::ensure_ios_embed_phase`, adding that phase to an app
  scaffolded earlier once it declares a library; Android builds never edit the Xcode project. The
  desktop preview (`frust run`, `--watch`, the workbench) stages once per run into
  `build/desktop/run`, points `FRUST_NATIVE_LIBRARY_DIR` there and compiles in the opt-in
  `dev-native-library-dir` feature that reads it; a hot session stages at start. See
  [native-libraries.md](native-libraries.md).
- Declared `[assets]` stage the same way: Android lanes into `build/android/assets/frust_assets`
  (`android_build::stage_assets`), iOS lanes into `build/ios/bundle/<sdk>/frust_assets`, and the
  desktop preview into `build/desktop/run/frust_assets` with `FRUST_ASSET_DIR` and the
  `dev-asset-dir` feature. `prepare_native_build` adds the Gradle assets lines or the Xcode embed
  phase to an app scaffolded earlier. See [assets.md](assets.md).

## Key Types

| Type | Purpose |
|------|---------|
| `BuildInfo` / `BuildMode` | The debug/profile/release + flavor funnel shared by run and build; `cargo_features()` per mode, and `session_cargo_features(hot)` adding `frust/hotpatch` for a Debug hot session only (canonical names; `*_for(.., &FacadeKey)` map them) |
| `BuildFlags` | Wraps `BuildArgs` plus the `--features` cargo-feature passthrough (`extra_features()`), deliberately outside the `BuildInfo` funnel — see Data Flow |
