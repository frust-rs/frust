# Limitations: CLI, scaffolding and plugin add

The frust CLI/TUI scaffolding, plugin add and manifest limits, build gaps and release-graph quirks.

### `pbxproj-id-budget` — Xcode object-id minting is capped at 256 ids per prefix

**Observed**: the scheme frust mints new Xcode project object ids under
(`ABCDABCDABCDABCDABCD00NN`) allocates a two-hex-digit suffix (`00`–`FF`, 256 values) upward from the highest one already in
the file, so a fresh template (highest `…0033`) leaves 204 ids, three per Swift package — shared
across **every** plugin's contributions in one generated app. Running
out fails a plugin apply loudly (a named error) rather than silently
corrupting or overwriting an id.

**Applies to**: iOS app scaffolding via `frust create`/`frust tui`'s Add
Plugin flow, specifically any `Contribution::SwiftPackageRef` (the six-site
pbxproj applier a plugin's local Swift package reference goes through) — a
project accumulating many plugin Swift packages over its lifetime.

**Why accepted**: ample for the app template's own ids (28) plus a handful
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
Maven repository. Only the app template, `examples/playground` and `examples/onnx-vision` carry the marker.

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
(when `android/settings.gradle.kts` exists), the shared C++ runtime's build-script reader, the
theme parent's app theme, and a missing sibling checkout. The older kinds
(manifest permission, plist entry, Gradle module, scaffold file, Swift package, iOS framework)
validate only as they apply, after `Cargo.toml` has been written. For example, in a project without
`ios/` a plugin with an iOS contribution fails with a missing-file error after `Cargo.toml` was
already edited. Re-running after fixing the project is safe, because every contribution is
idempotent.

**Applies to**: a project missing a platform tree or an anchor an older-kind contribution needs.

**Why accepted**: each applier is idempotent and writes its own file from an in-memory edit, so a
partial add is completed by a re-run; a project-wide pre-validation of every kind was not built.

**Evidence**: `crates/frust-drive/src/plugin/apply.rs`'s `prepare_add` and `add_entry_with` (the
checks precede the `Cargo.toml` write; `apply_contribution` runs the rest after it) and `plan_ios_entitlement`.

### `plugin-manifest-no-desktop-macro-scaffold` — a manifest-declared plugin cannot contribute desktop entries, an app-crate macro or a scaffold file

**Observed**: the `[package.metadata.frust.plugin]` schema has Android and iOS tables only (a Gradle
module, permissions, Maven repositories, the shared C++ runtime and a theme parent; a Swift
package, frameworks, libraries, `Info.plist` keys and arrays, entitlements) plus a Cargo feature per optional feature. It has no key for a macOS `Info.plist`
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

### `plugin-theme-parent-unresolved-trusted` — a theme parent the add cannot resolve is trusted, not verified

**Observed**: when the app's `FrustAppTheme` already has a parent, `frust plugin add` follows it
through the styles defined in `android/app/src/main/res/values/themes.xml` until it reaches an
accepted Material theme (`Theme.Material3`, `Theme.Material3Expressive` or
`Theme.MaterialComponents`, or a style below one) or a platform theme (`android:…`,
`@android:style/…`). Only a missing parent or a platform ending is rewritten. A parent the file does not define (a style
in another resource file or a library), a cycle, or a chain longer than the walk's limit is treated
as app-owned and left alone, so the add reports the theme edit as present and `frust doctor` reports
nothing. Plugin status reads it the same way: the plugin's theme parent counts as applied, and when
two installed plugins declare different parents no conflict is reported, because an app-owned
parent keeps neither. If that style is not Material after all, the Material views fail at run time as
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
`gpu-allocator 0.28.0` and `tree_arena 0.2.0` (`accesskit_consumer 0.39.2` already uses 0.17.1). `Cargo.lock` holds a
third version, 0.15.5, used by `object` (reached through the host-side `frust-drive` tooling, so not
on the Android graph) and by `imara-diff` (behind `frust-glyph`'s optional `chat` feature, so an
Android app that enables it carries a third copy).

**Applies to**: every Android release build (lean or full feature set) — the split is on the
resolved dependency graph, not behind a feature flag.

**Why accepted**: neither of the two crates holding the graph at 0.16.1 is a pin this
workspace owns under [DEVELOPMENT.md](../DEVELOPMENT.md)'s Version-Pin Policy, so closing the
split means bumping `gpu-allocator` or `tree_arena` on
their own schedule rather than frust-text's. Measured cost of the second copy is negligible
under this workspace's `lto = "fat"`/`codegen-units = 1` release profile plus the Android
`--icf=all` link flag (`.cargo/config.toml`): two near-identical hashing implementations fold
heavily under fat LTO's dead-code elimination and identical-code folding, leaving the second
`hashbrown` monomorphization set well under the noise floor of a full release build.

**Trigger for removal**: `gpu-allocator` and `tree_arena` moving to a `hashbrown 0.17`
requirement.

**Evidence**: `Cargo.lock` (the `hashbrown` entries and their reverse dependencies); the lean Android graph in `benchmarks/frust_bench`.

### `create-registry-needs-network-once` — registry-mode `frust create` needs the network once before it can write the Android/iOS wiring

**Observed**: `frust create` (the default, registry mode) resolves the embedding and plugin native-module locations with one `cargo metadata` run, and in a project that has not built yet cargo downloads the frust crates to answer it. Offline, that run fails, so `android/local.properties` and the `ios/<Package>` symlinks are not written; the project itself is created (the TUI scaffold shows a warning toast).

**Applies to**: `frust create` and the TUI's new-project flow with an empty or unseeded cargo registry cache and no network; `--frust-path` projects whose checkout is local are not affected.

**Why accepted**: the wiring points at the directories cargo resolves for the project, which only exist once cargo has fetched the crates; writing a guess would put a machine path back into the project. `frust create --no-sync` skips the step for offline use and defers it: the next `frust run`/`frust build` with `-d android|ios` (online) performs it, and `frust doctor`'s "Platform packages" section shows what a project currently resolves.

**Trigger for removal**: none planned; the wiring depends on the resolved crate directories.

**Evidence**: `crates/frust-drive/src/platform_wiring.rs` and `crates/frust-drive/src/packages.rs` module docs; `cli::CreatePlatformArgs` (`--no-sync`); `crates/frust-tui/src/runner.rs`'s `scaffold_messages`.

### `android-release-internet-from-plugin-only` — a release scaffold declares `INTERNET` only when a plugin contributes it

**Observed**: `frust create` declares `android.permission.INTERNET` only in the debug and profile manifests. A release build gets it from `frust plugin add models` or `frust plugin add onnx`, which add the line to the app manifest, or from `video-player`, whose Android library manifest declares it; an app that downloads for another reason, or adds the dependency by hand, must write the line itself or its release downloads fail with `Operation not permitted`.

**Applies to**: release builds on Android.

**Workaround**: add `<uses-permission android:name="android.permission.INTERNET" />` to `android/app/src/main/AndroidManifest.xml`.

**Why accepted**: the scaffold keeps a release app offline unless a plugin needs the network.

**Trigger for removal**: the scaffold declares it by option.

**Evidence**: `plugins/models/README.md`, `plugins/onnx/README.md`; the `models` and `onnx` registry entries;
`plugins/video-player/platform/android/src/main/AndroidManifest.xml`.

### `native-library-hot-patch` — a hot patch never rebuilds or reloads a native library

**Observed**: a hot patch carries only the app's own code. A desktop run or hot session stages the declared libraries once, when it starts; a relaunch or a hot patch does not rebuild them, so a change to a library's source shows only after a fresh `frust run`. On Android and iOS the library is built before Gradle or `xcodebuild` on each build, but a hot patch to a running app does not replace it.

**Applies to**: any app declaring `[[native-library]]` (or a plugin shipping one), run with hot patching or `--watch`; web has no native-library support at all.

**Workaround**: restart `frust run` after changing the library.

**Why accepted**: the library is a separate binary the loader has already mapped; patching it would be a second patch pipeline for a case the feature exists to keep out of the app's own build.

**Trigger for removal**: a hot-patch lane for a separately built library.

**Evidence**: `crates/frust-drive/src/desktop_run.rs` (`stage_native_libraries`); `crates/frust-cli/src/commands/run.rs` (`stage_desktop_libraries`); `docs/cli/native-libraries.md`.

### `native-library-macos-prebuilt-signature` — an unsigned macOS build invalidates a prebuilt library's own signature

**Observed**: every bundled macOS library is given the install name `@rpath/lib<name>.dylib` with `install_name_tool -id`. That rewrite invalidates a signature the file arrived with, and `frust` signs libraries only when `[macos] signing-identity` is set. An unsigned build therefore ships a prebuilt library whose vendor signature is no longer valid, and it is not re-signed.

**Applies to**: `frust build macos` without a signing identity, with a `prebuilt` library that was already signed.

**Workaround**: set `[macos] signing-identity` so the library is signed again before the app, or sign the bundle by hand.

**Why accepted**: an unsigned build is a development artifact; signing with a guessed identity would be worse than leaving the file visibly unsigned.

**Trigger for removal**: none planned.

**Evidence**: `crates/frust-drive/src/desktop_build/macos.rs` (`set_install_names`, `codesign`); `crates/frust-drive/src/desktop_build/mod.rs`.

### `native-library-ios-prebuilt-skipped` — an iOS prebuilt library with no file for the SDK is skipped with a warning

**Observed**: a `prebuilt` library that declares neither `ios` nor `ios-sim` for the SDK being built is left out of the iOS app and `frust` prints one warning, where desktop and Android builds treat a missing key for their target as an error. The app builds and runs without the library, and `frust::paths::native_library` returns `None` for it.

**Applies to**: `frust build ios|ipa` and `frust run -d <ios>` with a prebuilt library that lacks the key for that SDK.

**Workaround**: add the `ios` (device) or `ios-sim` (simulator) key.

**Why accepted**: a library shipped for the device only should not stop a simulator build, and the other lanes have no such partial-support case.

**Trigger for removal**: none planned.

**Evidence**: `crates/frust-drive/src/native_libs/ios.rs` (`library_binary`, the skipped-library warning and its test).

### `native-library-plugin-libraries-skipped` — a development run stages without plugin libraries when the graph cannot be read

**Observed**: plugin libraries come from the app's dependency graph, read with one `cargo metadata` run. `frust build` and installers fail when that read fails, with cargo's own text. A development run (`frust run`, the workbench, a hot session, an Android or iOS device or simulator run) prints one warning and stages only the app's own libraries, so the app starts without the plugin's library and `native_library` returns `None` (or, on Android, a loader error) at run time. A plugin whose `native-library` table is invalid is dropped from discovery like any plugin with a broken manifest, so its libraries are not staged and neither a build nor a run fails on them.

**Applies to**: development runs of apps depending on a plugin that ships a native library, when cargo cannot resolve the graph; any lane when the plugin's table is invalid.

**Workaround**: fix the graph or the plugin's table; `frust plugin list` shows whether the plugin was discovered.

**Why accepted**: discovery is the shared plugin path, where one bad plugin never fails the build of the others.

**Trigger for removal**: a typed refusal for a plugin that declares a library it cannot resolve.

**Evidence**: `crates/frust-drive/src/native_libs/mod.rs` (`resolve`, `resolve_with`); `crates/frust-drive/src/plugin/manifest.rs` (`plugin_native_libraries`).

### `native-library-android-build-flags` — the Android library build does not receive the app's defines or `--link-libcxx-shared`

**Observed**: a `package` library is built by its own `cargo ndk` call with the library's profile and the NDK platform level. The app's `--define KEY=VALUE` constants and the `--link-libcxx-shared` choice do not reach it, and the library is built for the ABIs Gradle packages. A build removes the `build/android/jniLibs` directories of ABIs it does not target, but deletes nothing inside a targeted ABI's directory, so a library removed from `frust.toml` stays there until `frust clean`.

**Applies to**: Android builds of an app with a `package` native library.

**Workaround**: set cargo-level configuration for the library in its own package (features, `build.rs` environment); run `frust clean` after removing a declaration.

**Why accepted**: the library is a separate binary with its own profile; sharing the app's compile-time constants would make it a second copy of the app.

**Trigger for removal**: none planned.

**Evidence**: `crates/frust-drive/src/native_libs/android.rs` (`stage`, `build_package`).

### `assets-android-extraction-cost` — Android `path` and `dir` extract assets, doubling their storage and blocking on first use

**Observed**: the files of an Android app live inside the APK, so `path(key)` and `dir(prefix)` write them to `<data dir>/frust_assets/<stamp>/files` on the first request for that file or prefix. The copy stays across restarts and is redone after an update changes the stamp, when the older stamp directories are removed. What was extracted is stored twice (APK and data directory). Each asset streams to disk in chunks, but the first call for a prefix blocks until it is extracted, and one process-wide lock serialises extractions. `load` never extracts and reads the APK directly.

**Applies to**: Android apps that call `path` or `dir` on large assets or large directories.

**Workaround**: read with `load` where bytes do; ask `dir` for the narrowest prefix; call `path`/`dir` off the UI thread.

**Why accepted**: a real path is the only way to hand an APK-resident file to code that needs one; one blocking extraction keeps the atomic rename simple.

**Trigger for removal**: a chunked extraction.

**Evidence**: `crates/frust-assets/src/android.rs` (`Bundle::path`, `Bundle::dir`, `extract`).

### `assets-web-async-only` — web assets are read with `load_async` only, and `list`, `exists` and `stamp` wait for the first load

**Observed**: a page cannot read files synchronously, so `load`, `path` and `dir` return `Unsupported` on web. The manifest is fetched by the first `load_async`; until then `list` and `stamp` return `Unsupported` and `exists` returns `false`.

**Applies to**: web builds of apps that read assets.

**Workaround**: call `load_async` on any key first, then list.

**Why accepted**: the browser offers only asynchronous fetches; fetching the manifest at start-up would add a request to apps that never read an asset.

**Trigger for removal**: none planned.

**Evidence**: `crates/frust-assets/src/web.rs`.

### `assets-desktop-run-staged-once` — a desktop development run stages assets once, so an edit shows on the next run

**Observed**: `frust run` (plain and `--watch`), the workbench and a hot session copy the declared assets into `build/desktop/run/frust_assets` before the first launch. A relaunch or a hot patch does not stage again, so an asset edited during `--watch` is read from the old copy until the next run.

**Applies to**: desktop development runs that edit an asset.

**Workaround**: stop and start `frust run`.

**Why accepted**: staging once matches the native libraries and keeps a relaunch free of file copies.

**Trigger for removal**: none planned.

**Evidence**: `crates/frust-drive/src/desktop_run.rs` (`stage_run_assets`); `crates/frust-cli/src/commands/run.rs` (`stage_desktop_run`).

### `assets-android-ignore-pattern` — the Android asset ignore pattern also applies to the app's own `src/main/assets`

**Observed**: the scaffold and the lanes that wire an older app add `androidResources.ignoreAssetsPatterns += "!.*"` so declared assets in `_`-prefixed directories package. The setting is module-wide: in the app's own `src/main/assets` only names starting with a dot are ignored, and AAPT's other default ignores (`_*` directories, `*~`, `thumbs.db` and the like) no longer apply, so a file the old pattern dropped is packaged.

**Applies to**: Android apps that declare assets and keep files in `src/main/assets`.

**Workaround**: remove unwanted files from `src/main/assets`, or add the names to `ignoreAssetsPatterns` after the frust line.

**Why accepted**: the property is not scoped to one source directory.

**Trigger for removal**: none planned.

**Evidence**: `crates/frust-drive/templates/app/android.tmpl/app/build.gradle.kts.tmpl`; `crates/frust-drive/src/project_wiring.rs` (`ANDROID_ASSETS_PATTERN_STATEMENT`).

### `installer-nsis-uninstall-leaves-directories` — the NSIS uninstaller leaves empty asset directories and the install directory

**Observed**: after uninstalling an NSIS-installed app that declares assets, every installed file is gone, but the `data` directory, empty directories under `data\frust_assets` and the install directory itself remain. The uninstaller `cargo-packager` generates removes only the immediate parent directory of each installed resource file, not recursively and a parent before its child, and offers no uninstall hook.

**Applies to**: Windows NSIS installers (`.exe`) of apps that declare assets. A WiX `.msi` uninstall, checked on Windows 11, left nothing behind.

**Workaround**: delete the leftover install directory by hand, or ship the `.msi`.

**Why accepted**: the only fix is replacing the packager's NSIS template with one frust maintains, which would have to follow every packager release.

**Trigger for removal**: a `cargo-packager` release whose uninstaller removes resource directories recursively, or a decision to ship a frust-owned NSIS template.

**Evidence**: `crates/frust-drive/src/desktop_build/installer.rs` (`carry_assets`); `cargo-packager` 0.11.8, `src/package/nsis/installer.nsi` (Uninstall section) and `src/package/nsis/mod.rs` (`generate_resource_data`).
