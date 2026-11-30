# Limitations: CLI, scaffolding and plugin add

The frust CLI/TUI scaffolding, plugin add and manifest limits, build gaps and release-graph quirks.

### `pbxproj-id-budget` — Xcode object-id minting is capped at 255 ids per prefix

**Observed**: the scheme frust mints new Xcode project object ids under
(`ABCDABCDABCDABCDABCD00NN`) allocates a two-hex-digit suffix — 255 ids,
shared across **every** plugin's contributions in one generated app. Running
out fails a plugin apply loudly (a named error) rather than silently
corrupting or overwriting an id.

**Applies to**: iOS app scaffolding via `frust create`/`frust tui`'s Add
Plugin flow, specifically any `Contribution::SwiftPackageRef` (the six-site
pbxproj applier a plugin's local Swift package reference goes through) — a
project accumulating many plugin Swift packages over its lifetime.

**Why accepted**: ample for the app template's own ids (~30) plus a handful
of plugins in realistic use; failing loudly and leaving the file untouched
was chosen over silently guessing at a wider scheme.

**Evidence**: flagged during the camera plugin's implementation and review;
documented as a known constraint, not a regression.

### `plugin-platform-floor-checked-not-raised` — a plugin's minimum iOS / Android version is checked and reported, never raised, and the check reads two settings

**Observed**: `frust plugin add` compares a plugin's (and each requested feature's) `min_ios` and
`min_android_sdk` with the app and refuses with `PlatformFloorTooLow` when the app is lower; it
never edits the app's floor. The author raises it by hand and re-runs. The check reads only
the lowest `IPHONEOS_DEPLOYMENT_TARGET` over every build configuration of `ios/Runner.xcodeproj`
(project-level and target-level, so it is conservative), and `minSdkValue` or else a literal
`minSdk` in `android/app/build.gradle.kts`. It does not read a product flavor's own `minSdk`, an
`[sdk=...]`-conditioned deployment target, or a Swift package's own minimum. A floor it cannot
read is refused as a malformed project file, never guessed. A platform the app has no directory for
is skipped.

**Applies to**: any `frust plugin add` of a plugin that declares a floor, into an app whose floor
is lower or is set somewhere the check does not read.

**Why accepted**: raising a deployment target or `minSdk` drops devices, which is the app author's
decision, not a tooling side effect. Reading only the two canonical settings keeps the check
predictable; a flavor or SDK-conditioned override can still sit below the plugin's floor and fail
later in the platform build.

**Evidence**: `crates/frust-drive/src/plugin/apply.rs`'s `check_platform_floors`,
`lowest_ios_deployment_target` and `android_min_sdk`; `crates/frust-drive/src/plugin/mod.rs`'s
`PluginAddError::PlatformFloorTooLow` and `PluginSpec::min_ios` / `min_android_sdk`. Not run
through Gradle or Xcode.

### `plugin-repositories-marker-hand-added` — an app created before the Maven repository contribution must add one marker line by hand

**Observed**: a `Contribution::MavenRepository` is inserted at the `// frust:plugin-repositories`
line of `android/settings.gradle.kts`. An app created before that contribution existed has no such
line, so adding a plugin that contributes a Maven repository is refused with a
`MalformedProjectFile` error that quotes it: add `// frust:plugin-repositories` inside
`dependencyResolutionManagement { repositories { ... } }`, after `mavenCentral()`, then re-run.

**Applies to**: apps scaffolded before this change, adding a plugin whose registry entry carries a
Maven repository. Only the app template and `examples/playground` carry the marker.

**Why accepted**: the add edits by anchor insertion and never rewrites app-owned Gradle, so a file
without the anchor is refused rather than guessed at.

**Evidence**: `crates/frust-drive/src/plugin/apply.rs`'s `REPOSITORIES_ANCHOR`,
`missing_repositories_marker` and `apply_maven_repository`;
`crates/frust-drive/templates/app/android.tmpl/settings.gradle.kts.tmpl`;
`examples/playground/android/settings.gradle.kts`. A Gradle evaluation of a settings file with an
`exclusiveContent` block has not been run.

### `plugin-add-partially-atomic` — `frust plugin add` validates some contributions before its first write, and the older kinds are not

**Observed**: the add is not atomic across files. These checks run before the first write, so a
refusal leaves the tree untouched: unknown feature, `Cargo.toml` parse, the platform floors, the
native-path-inside-package rule, the iOS entitlement plan (when `ios/` exists; the pbxproj Runner
target and entitlements file are resolved in memory), the Maven repository url, groups and marker
(when `android/settings.gradle.kts` exists), and a missing sibling checkout. The older kinds
(manifest permission, plist entry, Gradle module, scaffold file, Swift package, iOS framework)
validate only as they apply, after `Cargo.toml` has been written. For example, in a project without
`ios/` a plugin with an iOS contribution fails with a missing-file error after `Cargo.toml` was
already edited. Re-running after fixing the project is safe, because every contribution is
idempotent.

**Applies to**: a project missing a platform tree or an anchor an older-kind contribution needs.

**Why accepted**: each applier is idempotent and writes its own file from an in-memory edit, so a
partial add is completed by a re-run; a project-wide pre-validation of every kind was not built.

**Evidence**: `crates/frust-drive/src/plugin/apply.rs`'s `add_spec_with` (the checks precede the
`Cargo.toml` write; `apply_contribution` runs the rest after it) and `plan_ios_entitlement`.

### `plugin-tui-add-dialog-built-in-only` — the TUI's Add Plugin dialog lists built-in plugins only

**Observed**: the dialog builds its selection cards from the built-in plugin catalog. A plugin that
a dependency declares in its own package manifest (`[package.metadata.frust.plugin]`) is not
listed, so it cannot be added or synced from the dialog. `frust plugin list` shows it, and
`frust plugin add <id>` or `frust plugin sync` applies it from the command line.

**Applies to**: `frust tui`'s Add Plugin flow, in a project that depends on a manifest-declared
plugin.

**Why accepted**: the dialog was left on the built-in catalog and does not run plugin discovery
for the project; the command line covers declared plugins.

**Evidence**: `crates/frust-tui/src/engine/add_plugin.rs`'s `build_entries`
(`PluginCatalog::built_in()`); `crates/frust-cli/src/commands/plugin.rs`'s `add`, `list` and `sync`
(the project catalog).

### `plugin-manifest-no-desktop-macro-scaffold` — a manifest-declared plugin cannot contribute desktop entries, an app-crate macro or a scaffold file

**Observed**: the `[package.metadata.frust.plugin]` schema has Android and iOS tables only (a Gradle
module, permissions, Maven repositories; a Swift package, frameworks, `Info.plist` keys and arrays,
entitlements) plus a Cargo feature per optional feature. It has no key for a macOS `Info.plist`
entry, a macOS entitlement, a Linux desktop entry, a macro invocation in the app crate, or a file
written into the app. An unknown key is an error that skips the whole plugin with a warning, so
such a key cannot be added by hand either. A declared plugin therefore contributes nothing to
`frust build macos` / `frust build linux` bundles.

**Applies to**: a plugin outside the frust repository that needs one of those contributions. The
built-in registry can still express all of them.

**Why accepted**: the manifest schema covers the Android and iOS project edits only. The app
author adds a desktop key, a macro call or a file by hand, following the plugin's own
documentation.

**Evidence**: `crates/frust-drive/src/plugin/manifest.rs`'s module documentation, `PluginTable`,
`AndroidTable` and `IosTable` (`deny_unknown_fields`) and its
`unknown_keys_are_refused_at_every_level` test; `crates/frust-drive/src/plugin/apply.rs`'s
`desktop_contributions_in`.

### `plugin-entitlement-capability-not-checked` — a plugin's iOS entitlement is written to the project, but the capability behind it is not checked

**Observed**: an entitlement a plugin contributes is written to the entitlements file of every
Runner build configuration, custom ones included, and `CODE_SIGN_ENTITLEMENTS` is set in each. An
unsigned build then succeeds. A signed build is refused when the entitlement is backed by a
capability (NFC tag reading, push, associated domains) that the provisioning profile does not
carry. The capability has to be enabled in the Apple developer account for each bundle identifier
the app signs with, flavor identifiers included: Xcode's automatic signing does that when an
account is signed in, by creating an explicit App ID profile; otherwise a manual explicit profile
is needed. frust does not check the account or the profile,
and does not warn at add or sync time.

**Applies to**: iOS, a signed build of an app with a plugin (built-in or manifest-declared) that
contributes a capability-backed entitlement.

**Why accepted**: capabilities and provisioning profiles live in the developer account, outside
the project files the plugin tooling edits. The refusal comes from Xcode's signing step.

**Evidence**: device gate 2026-11-19 (iPhone 13 mini), checks 8 and 9 in
[the external plugin fixture](../../crates/frust-drive/tests/fixtures/external-plugin/README.md): the
unsigned build succeeded; the signed build with the NFC tag reading entitlement was refused with
no account signed in to Xcode (the team's wildcard profile lacks the capability) and succeeded once
an account was signed in and automatic signing created an explicit App ID profile; and the setting
landed in Debug, Debug-Dev, Release
and Profile. `crates/frust-drive/src/plugin/apply.rs`'s `apply_ios_entitlement`.

### `plugin-theme-parent-built-in-only` — only a built-in plugin can set the app's Android theme parent

**Observed**: `Contribution::AndroidThemeParent` (the `FrustAppTheme` parent that
`frust plugin add native-widgets` writes) takes a `&'static str` parent, unlike the plugin model's
other string fields, which are `Cow<'static, str>` a manifest can fill, so only an entry of the
built-in registry can carry it. The `[package.metadata.frust.plugin]` schema has no key for it, and
an unknown key skips the whole plugin with a warning. A manifest-declared plugin whose Android views
need a Material theme cannot ask for one.

**Applies to**: a plugin outside the frust repository whose Android views need a theme family the
platform theme is not.

**Why accepted**: one plugin needs it today, and it is built in. The app author of an out-of-tree
plugin sets the `FrustAppTheme` parent in `android/app/src/main/res/values/themes.xml` by hand,
following that plugin's documentation.

**Evidence**: `crates/frust-drive/src/plugin/mod.rs`'s `Contribution::AndroidThemeParent` doc
("Built-in plugins only"); `crates/frust-drive/src/plugin/manifest.rs`'s `AndroidTable`
(`deny_unknown_fields`) and its `unknown_keys_are_refused_at_every_level` test.

### `plugin-theme-parent-unresolved-trusted` — a theme parent the add cannot resolve is trusted, not verified

**Observed**: when the app's `FrustAppTheme` already has a parent, `frust plugin add` follows it
through the styles defined in `android/app/src/main/res/values/themes.xml` until it reaches an
accepted Material theme (`Theme.Material3`, `Theme.Material3Expressive` or
`Theme.MaterialComponents`, or a style below one) or a platform theme (`android:…`,
`@android:style/…`). Only a missing parent or a platform ending is rewritten. A parent the file does not define (a style
in another resource file or a library), a cycle, or a chain longer than the walk's limit is treated
as app-owned and left alone, so the add reports the theme edit as present and `frust doctor` reports
nothing. If that style is not Material after all, the Material views fail at run time as
`native-chrome-android-material3-theme-required` describes.

**Applies to**: Android apps using native-widgets whose `FrustAppTheme` parent is a style defined
outside `themes.xml`.

**Why accepted**: the add reads one resource file and never rewrites a style the app owns; resolving
styles across every resource file and library would need the Android resource merger.

**Evidence**: `crates/frust-drive/src/plugin/apply.rs`'s `Ancestry::Unresolved`, `style_ancestry`
and `STYLE_CHAIN_LIMIT`; `crates/frust-drive/src/plugin/mod.rs`'s `Contribution::AndroidThemeParent`
doc ("one the file cannot resolve is left to the app").

### `tui-raw-mode-signing-scrub` — plaintext signing scrub unavailable from TUI session keyboard signal

**Observed**: a TUI session keeps the terminal in raw mode (via `cfmakeraw`,
clearing termios `ISIG`), so keyboard Ctrl-C is delivered as an input byte via
crossterm — it never raises SIGINT. When `frust tui` launches an Android
**release** build (via `frust-drive::android_build::signing::write_resolved` →
`interrupt::install()`), the signal handler installs without error, but is
inert for keyboard Ctrl-C. The plaintext `android/.frust-signing.properties`
scrub cannot fire via the signal path; the `Drop` guard still covers normal
returns, so the gap is signal-path-only. Bare `frust` defaults into the TUI,
which makes Android **release** builds more likely to be launched from a raw-mode session — the
TUI's build launcher drives `frust-drive::android_build::build` in-process
(`spawn_blocking`).

`kill <pid>` (SIGTERM) and terminal-close (SIGHUP) still scrub correctly in a
TUI process — the same `ctrlc` `termination` feature + `frust-drive::interrupt`
three-signal handler that covers the CLI; only the raw-mode-delivered keyboard
Ctrl-C byte is inert. That signal path exits via `std::process::exit`, which
bypasses the TUI's `ratatui::restore()`/mouse-capture teardown, so a
SIGTERM'd TUI scrubs the plaintext file correctly but leaves the terminal in
raw mode/alternate screen afterward (a shell `reset` recovers it).

See also `tui-both-streams-tty-gate` below for a related, deliberate TTY-gate
narrowing.

**Applies to**: every Android release build launched from a TUI session.
Keyboard Ctrl-C neither scrubs nor cancels the build, so the plaintext window
lasts until the build returns on its own; actual leakage still requires
SIGKILL or a machine crash — unchanged from the CLI. Desktop and iOS are
unaffected — only the Android release path materialises plaintext signing
material (`android_build::signing::write_resolved`, reached from the
android_build and android_run release pipelines alone); desktop and iOS
builds write no secret file, so a missed signal has nothing to leave behind.
Builds from the CLI (`frust build --release`, `frust run --release`) continue
to scrub via the normal signal path regardless.

**Why accepted**: the raw-mode/ISIG interaction has always existed when a TUI
terminal is in raw mode, and closing it was deferred by the maintainers (2026-08-04). The
exposure is real: many new users encounter the TUI first. Mitigation exists
(signal-based scrub is one of two layers; the `Drop` guard still covers normal
completion; SIGTERM/SIGHUP still scrub as above; actual leakage still
requires SIGKILL or a machine crash, unchanged from the CLI), but closing the
signal-path gap requires either breaking raw-mode semantics or introducing
OS-specific platform code to detect the shell's raw-mode state and install an
alternative cleanup mechanism — both deferred. The TUI-specific delta:
keyboard Ctrl-C (a) raises no SIGINT, and (b) for build sessions cancels
nothing — Ctrl-C maps to a stop-session effect that is a no-op for builds
because the build launcher never registers with `Supervisor::sessions`, so the
user believes the build was cancelled while it (and the plaintext file's open
window) runs to completion. This false-cancellation UX plausibly steers a
user toward a forceful kill (closing the terminal, `kill -9`) as the next
step — the one documented leak vector; this is plausible, not measured.

**Evidence**: manual testing on Darwin and Linux (2026-08-04) confirmed crossterm's
raw-mode ISIG clearing and raw-mode SIGINT immunity, that the CLI path scrubs via
signal and the TUI path does not, and that Ctrl-C is a no-op for the build launcher.

### `tui-both-streams-tty-gate` — the TUI's default-entry TTY gate requires both stdin and stdout

**Observed**: bare `frust`'s TTY-gated default (see `docs/CLI_ARCHITECTURE.md`'s
Data Flow) requires **both** stdin and stdout to be real terminals before it
resolves to `Command::Tui`. stdout is the hard requirement — frames and help
text render there; stdin is a deliberate conservative narrowing.
`frust tui </dev/null` (stdin redirected, stdout a real terminal) previously
worked via crossterm's `/dev/tty` fallback and is now refused by design. A
pty-allocating automation harness (`ssh -t`, `docker run -it`, an `expect`
script) still passes the gate by design — its stdin *is* a terminal — so a
scripted bare `frust` invocation under one of those opens the interactive TUI
rather than exiting 2.

**Applies to**: any non-interactive or scripted invocation of bare `frust`
that allocates a pty for stdin (the automation cases above), and any script
relying on the old `frust tui </dev/null` behavior.

**Why accepted**: chosen as the conservative both-streams gate over attempting
to support mixed-stream scenarios (see `tui-raw-mode-signing-scrub` above for
the related signal-handling gap). There is
deliberately no environment escape valve: `FRUST_NO_TUI` was considered and
rejected by the maintainers (2026-08-04) — "frust --args for CLI and frust for TUI should
cover everything."

**Evidence**: `crates/frust-cli/src/main.rs`'s `default_command` (`stdin_tty && stdout_tty`).

### `tui-shimmer-ansi16-degrade` — the build/install phase-line shimmer degrades to flat+BOLD at Ansi16

**Observed**: `themed_shimmer_spans` (`crates/frust-tui/src/ui/anim/shimmer.rs`) sweeps a
real color ramp at TrueColor (a live RGB lerp) and at Xterm256 (`Theme::SHIMMER_RAMP_X256`,
a fixed 5-entry palette-index table bucketed per character), but at `ColorDepth::Ansi16`
there are only the theme's two named ANSI colors to choose from — too coarse a palette for
a convincing color sweep between them. The head-tracking motion still plays: characters
near the sweep head get `Modifier::BOLD` against a flat `theme.muted()` foreground
everywhere else, rather than any color change.

**Applies to**: any Ansi16-depth terminal (`ColorDepth::detect()`'s conservative floor for
an unrecognized `$TERM`, `TERM=dumb`, or no `TERM` at all) rendering the build/install
phase-line shimmer.

**Why accepted**: Ansi16 has no intermediate hues between the theme's muted and accent
tokens to sweep through — a real color ramp needs a palette this depth doesn't have.
BOLD-only motion is still a visible, cheap sweep at any depth, and keeps the degrade
decision inside `themed_shimmer_spans` itself (dispatched on `theme.depth()`) rather than
pushed out to call sites.

**Evidence**: `crates/frust-tui/src/ui/anim/shimmer.rs`'s `themed_shimmer_spans`/
`shimmer_spans_flat_bold`; `crates/frust-tui/src/ui/theme.rs`'s `ColorDepth`/
`ThemeColor::resolve`.

### `windows-scaffold-pdb-filename-collision-warning` — a scaffolded app's Windows build warns about a `.pdb` filename collision

**Observed**: building a scaffolded app for Windows desktop prints a cargo `output filename
collision` warning for the `.pdb` symbol file, because the app's lib target (cdylib/staticlib/rlib)
and its bin target share a crate name — an upstream cargo limitation (rust-lang/cargo#6313), not a
Frust template defect.

**Applies to**: every scaffolded app built for Windows desktop.

**Why accepted**: the warning is harmless — cargo still produces both artifacts correctly — and
resolving it would mean renaming one of the two targets, which would ripple into every platform's
build for a cosmetic warning on one.

**Evidence**: a Windows 11 gate, 2026-09-24; rust-lang/cargo#6313.

**Trigger for removal**: cargo resolving the collision upstream (cargo#6313), or a future template
split of the lib/bin crate names.

### `cli-build-no-default-features-gap` — `frust build` forwards cargo `--features` only, never `--no-default-features`

**Observed**: `frust build`'s cargo passthrough (`crates/frust-cli/src/cli.rs`,
`crates/frust-cli/src/commands/build.rs`) carries `--features` only; there is no
`--no-default-features` passthrough. A no-db size measurement therefore cannot go through
`frust build apk` at all — the `frust_bench` no-db-feature APK used for that measurement is built
directly with `cargo-ndk` plus `./gradlew` instead — and `frust build apk --release` separately
refuses to run without real release-signing material
(`crates/frust-drive/src/android_build/signing.rs`) by design, so that measurement APK is a
debug-signed artifact outside the CLI's own release path.

**Accepted because**: the CLI's release-signing refusal is a deliberate guard against shipping an
unsigned release artifact; the missing `--no-default-features` passthrough is a real gap but has had
exactly one caller — this size measurement — to date.

**Trigger for removal**: a `--no-default-features` passthrough (or a dedicated measurement mode) on
`frust build`.

### `lean-android-hashbrown-split` — the lean Android release graph carries two `hashbrown` copies

**Observed**: `hashbrown` resolves to two versions on the lean Android release graph —
0.16.1 and 0.17.1. `parley_engine`, `fontique` and the registry `glifo`
(exact-pinned in the root `Cargo.toml`) already sit on 0.17.1; the 0.16.1 copy is held down by
`accesskit_consumer 0.38.0`, `gpu-allocator 0.28.0`, and `tree_arena 0.2.0`. `Cargo.lock` holds a
third version, 0.15.5, but only `object` (reached through the host-side `frust-drive` tooling) uses
it, so it is not on the Android graph.

**Applies to**: every Android release build (lean or full feature set) — the split is on the
resolved dependency graph, not behind a feature flag.

**Why accepted**: none of the three crates holding the graph at 0.16.1 is a pin this
workspace owns under [DEVELOPMENT.md](../DEVELOPMENT.md)'s Version-Pin Policy, so closing the
split means bumping `accesskit`/`accesskit_consumer`, `gpu-allocator`, or `tree_arena` on
their own schedule rather than frust-text's. Measured cost of the second copy is negligible
under this workspace's `lto = "fat"`/`codegen-units = 1` release profile plus the Android
`--icf=all` link flag (`.cargo/config.toml`): two near-identical hashing implementations fold
heavily under fat LTO's dead-code elimination and identical-code folding, leaving the second
`hashbrown` monomorphization set well under the noise floor of a full release build.

**Trigger for removal**: `accesskit_consumer`, `gpu-allocator`, or `tree_arena` moving to a
`hashbrown 0.17` requirement.

**Evidence**: `Cargo.lock` (the `hashbrown` entries and their reverse dependencies); the lean Android graph in `benchmarks/frust_bench`.

### `android-legacy-gradle-cache-recreated` — `android/.gradle` can still be recreated by a Gradle run Frust did not launch

**Observed**: `frust build apk`/`frust run` always pass `--project-cache-dir <project>/build/android/.gradle` to `./gradlew`, so their own invocations never write Gradle's per-project cache under `android/`. A hand-run `./gradlew` from the `android/` directory — Android Studio's own build, or a developer invoking Gradle directly — gets Gradle's own default cache location instead and recreates `android/.gradle`.

**Applies to**: any project opened in Android Studio, or any manual `./gradlew` invocation from `android/`.

**Why accepted**: Frust cannot intercept a build it did not launch; `--project-cache-dir` only affects an invocation Frust itself constructs. `android/.gradle` is one of `build_dirs::LEGACY_CLEAN_DIRS`, so `frust clean` removes it wherever it reappears — the fix is cleanup, not prevention.

**Evidence**: `crates/frust-drive/src/build_dirs.rs` (`LEGACY_CLEAN_DIRS`); `crates/frust-drive/src/android_run/gradle.rs` and `android_build/mod.rs` (`--project-cache-dir`).

### `create-registry-needs-network-once` — registry-mode `frust create` needs the network once before it can write the Android/iOS wiring

**Observed**: `frust create` (the default, registry mode) resolves the embedding and plugin native-module locations with one `cargo metadata` run, and in a project that has not built yet cargo downloads the frust crates to answer it. Offline, that run fails, so `android/local.properties` and the `ios/<Package>` symlinks are not written; the project itself is created (the TUI scaffold shows a warning toast).

**Applies to**: `frust create` and the TUI's new-project flow with an empty or unseeded cargo registry cache and no network; `--frust-path` projects whose checkout is local are not affected.

**Why accepted**: the wiring points at the directories cargo resolves for the project, which only exist once cargo has fetched the crates; writing a guess would put a machine path back into the project. `frust create --no-sync` skips the step for offline use and defers it: the next `frust run`/`frust build` with `-d android|ios` (online) performs it, and `frust doctor`'s "Platform packages" section shows what a project currently resolves.

**Trigger for removal**: none planned; the wiring depends on the resolved crate directories.

**Evidence**: `crates/frust-drive/src/platform_wiring.rs` and `crates/frust-drive/src/packages.rs` module docs; `cli::CreatePlatformArgs` (`--no-sync`); `crates/frust-tui/src/runner.rs`'s `scaffold_messages`.

### `scaffold-0.5.0-path-dependency` — projects scaffolded by frust-cli/frust-tui 0.5.0 (yanked) carry checkout paths and are not migrated automatically

**Observed**: a project scaffolded by the yanked 0.5.0 `frust-cli`/`frust-tui` depends on `frust` by a path into a framework checkout, and its tracked `android/gradle.properties` (`frust.embedding.dir`) and `ios/Runner.xcodeproj/project.pbxproj` (the `FrustEmbedding` package `relativePath`) hold machine paths into that checkout, as do the `settings.gradle.kts` plugin-module lines (`projectDir = file("<checkout>/…/plugins/<p>/platform/android")`, written by 0.5.0 plugin apply). `frust run`/`frust build` (`platform_wiring::sync_with`) refreshes only an existing `gradle.properties` `frust.embedding.dir`; it never rewrites `Cargo.toml`, those `settings.gradle.kts` lines or the pbxproj `relativePath`.

**Applies to**: projects created by 0.5.0 only; 0.5.1 and later scaffold registry projects with no machine path in a tracked file.

**Why accepted**: the set of affected projects is small (0.5.0 was yanked) and the edit is mechanical; an automatic migration would rewrite user-owned manifests.

**Workaround**: re-scaffold with 0.5.1+ and move the app's sources over, or edit by hand: in `Cargo.toml` replace the `frust` path dependency (and any `frust-*` plugin path dependencies) with the registry form `frust = { package = "frust-ui", version = "<release>" }` and `frust-<plugin> = "<release>"`; in `android/gradle.properties` leave `frust.embedding.dir` to be refreshed by `frust run`/`frust build -d android` (it remains a tracked machine path); in `project.pbxproj` set the `XCLocalSwiftPackageReference "FrustEmbedding"` `relativePath` to `"FrustEmbedding"` so the `ios/FrustEmbedding` symlink that `frust run`/`frust build -d ios` creates resolves it; copy the `frustLocalDir` helper block (the `frustLocalPropertiesFile`/`frustLocalProperties` vals and `fun frustLocalDir(key: String)`) from a freshly scaffolded 0.5.1+ project's `android/settings.gradle.kts` above the plugin blocks, then replace each plugin `projectDir = file("<checkout>/…")` line with `project(":<module>").projectDir = frustLocalDir("frust.plugin.<module>.dir")` (or re-scaffold), add `/ios/Frust*` to `.gitignore`, then run `frust run` once.

**Trigger for removal**: a `frust` migration command, or 0.5.0 projects falling out of use.

**Evidence**: the 0.5.0 templates (`crates/frust-drive/templates/app/` before the platform-wiring change).

### `android-release-internet-from-plugin-only` — a release scaffold declares `INTERNET` only when a plugin contributes it

**Observed**: `frust create` declares `android.permission.INTERNET` only in the debug and profile manifests. A release build gets it from `frust plugin add models` or `frust plugin add onnx`; an app that downloads for another reason, or adds the dependency by hand, must write the line itself or its release downloads fail with `Operation not permitted`.

**Applies to**: release builds on Android.

**Workaround**: add `<uses-permission android:name="android.permission.INTERNET" />` to `android/app/src/main/AndroidManifest.xml`.

**Why accepted**: the scaffold keeps a release app offline unless a plugin needs the network.

**Trigger for removal**: the scaffold declares it by option.

**Evidence**: `plugins/models/README.md`, `plugins/onnx/README.md`; the `models` and `onnx` registry entries.
