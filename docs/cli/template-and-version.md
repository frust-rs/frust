# Template Development and App Version

How the embedded app template is developed and tested, and how a build resolves its version name and
build number.

Owning crates: `frust-drive`, `frust-cli`

Read when: editing `crates/frust-drive/templates/app/`, running the scaffold end-to-end tests, or
changing version or build-number handling.

## Template development

`frust create` embeds `crates/frust-drive/templates/app/` into the binary at compile time; the
hidden, development-only `--template-dir <path>` flag iterates on template files without rebuilding
the embedded copy. Every scaffold also gets a default launcher icon set and the platform-specific
edge-to-edge/safe-area/keyboard-inset and back-navigation glue the generated app needs — see
[SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)'s cross-cutting host-signal flow.

`--arch clean-signals` scaffolds a clean-architecture variant (controller + use-case + `async_view`
over `clean-signals-frust`, whose loading/data/error closures return plain `impl View` with no
`any()`) instead of the default single-file counter template (`src/lib.rs`); `clean-signals` is a
crates.io dependency (see [CORE_DEVELOPMENT.md](../CORE_DEVELOPMENT.md)'s version pins), so the
scaffold builds on any machine with no sibling checkout required.

A generated app ships the `build/` root layout by construction — `.cargo/config.toml`'s `[build]
target-dir = "build/rust"`, the Gradle build-directory redirect, the jniLibs source set, and the
`.gitignore` entries all render pre-migrated; see
[build-and-environment.md](../development/build-and-environment.md)'s Build Output
Layout for the shape and *Migrating an already-scaffolded app to the build/ layout* for a
pre-existing app that predates it. `crates/frust-cli/tests/profile_sync.rs`'s
`android_cargo_config_identical_between_root_and_template` test compares the template's
`.cargo/config.toml` against the repo root's structurally, not byte-for-byte: their `[target.*]`
rustflags tables must match, and the template's `[build]` table must be exactly `target-dir =
"build/rust"` — the root's config deliberately carries no `[build]` table, since this checkout's own
`target/` is referenced directly by docs and CI and must not move.

**The iOS app's names.** The scaffold's `Info.plist` sets `CFBundleName`, like
`CFBundleDisplayName`, to `$(FRUST_DISPLAY_NAME)`, so system prompts that use the bundle name show
the app's own. The target, scheme and product stay `Runner`. Nothing rewrites an existing app: edit
`ios/Runner/Info.plist` by hand, setting `CFBundleName` to `$(FRUST_DISPLAY_NAME)` if it is
`$(PRODUCT_NAME)`, or to the app's name if `project.pbxproj` defines no `FRUST_DISPLAY_NAME`.

**Platform embedding modules ship inside the shell crates, not templated.**
`crates/frust-shell-android/platform/android/frust-embedding` and
`crates/frust-shell-ios/platform/ios/FrustEmbedding` (each shell crate packages its embedding, so a
project built from the published crates can resolve it) are reached by a scaffolded project through
`packages::locate` and `platform_wiring::sync`, never through a tracked path. The Android location
(`frust.embedding.dir`, plus `frust.plugin.<module>.dir` per plugin module) lives in the gitignored
`android/local.properties`, read by `settings.gradle.kts`'s `frustLocalDir(key)`; the iOS one is a
gitignored `ios/FrustEmbedding` symlink (one `ios/<Package>` per plugin package) that
`project.pbxproj` references by relative path. In path mode (`--frust-path`) an edit to the
checkout's embedding rebuilds without re-scaffolding. `frust create` runs the sync after rendering
(`--no-sync` skips it); `frust run`/`frust build` with `-d android|ios` refresh it before building;
`frust doctor`'s "Platform packages" section prints the resolved directories. `frust clean` also
removes the redirected Gradle output.

The scaffold's own end-to-end tests are `#[ignore]`d (`crates/frust-cli/tests`) and listed with the
other manual/gated tests in
[compile-and-manual-gates.md](../development/compile-and-manual-gates.md):

```
cargo test -p frust-cli --test create_e2e -- --ignored    # path mode (also build_e2e; create_ios on macOS)
cargo test -p frust-cli --test create_e2e scaffolded_project_builds_from_the_registry -- --ignored
```

The first checks the local.properties and symlink wiring (`assert_path_mode_wiring`); the second
builds a registry-mode project and needs the release on crates.io. The facade package is `frust-ui`
([lloydmeta/frunk#258](https://github.com/lloydmeta/frunk/issues/258) — crates.io `frust` is another
project's); `frust create` writes `frust = { package = "frust-ui", .. }`. Debug/profile/hot builds
enable `<key>/perf-trace`, `<key>/devtools` and `<key>/hotpatch`, where `<key>` is the app's
dependency key for `frust-ui`, resolved by `frust-drive::facade_key` from cargo metadata (fallback:
manifest read; default `frust`).

## App version and build number

Each build resolves its version name and build number independently, in this order: `--build-name` /
`--build-number`, then `[app] version` / `build-number` in `frust.toml`
(`frust-drive::build_info::resolve_version`), then the platform default below. `frust create` writes
`version = "1.0.0"` and `build-number = 1`.

`version` is one to three dot-separated non-negative integers (`2`, `2.3`, `2.3.4`); a suffix such
as `1.0.0-beta` is rejected when `frust.toml` is read, because the same string becomes the Android
`versionName` and the iOS `CFBundleShortVersionString`. `build-number` in `frust.toml` must be
between 1 and 2100000000 (Android's maximum `versionCode`); `--build-number` is only checked for `>=
1`.

| Target | Name / number when neither is set |
|---|---|
| Android (`build apk`, `appbundle`; `run -d <android>`) | `1.0` / `1`, written to `android/local.properties` |
| iOS (`build ios`, `ipa`; `run` on a device) | Nothing is passed, so the Xcode project's own values apply (the scaffold ships `1.0` / `1`) |
| macOS bundle with a generated `Info.plist` | `0.1.0` / `1` (a scaffolded project ships its own plist at `1.0.0` / `1`, matching its `frust.toml`) |
| Installer (`--installer`) | Name `0.1.0`; the build number is not used |
| Windows `.exe` | Fixed in the project's `windows/build.rs`; flags and `[app]` do not reach it |
| Linux bundle, web | No version is embedded (an installer still takes the name) |

A release `frust build apk` or `appbundle` prints `warning: app version not set: building <name>
(<number>); ...` when either value fell to its default. A release `ipa` prints `warning: app version
not set: the Xcode project's own version applies for the unset value; ...`, naming no numbers. Both
end with a hint to set `[app] version` and `build-number` or pass the flags. Debug and profile
builds, `build ios`, other targets and `frust run` stay silent.

A project that ships its own `macos/Info.plist` has it copied verbatim and never rewritten. If its
`CFBundleShortVersionString` or `CFBundleVersion` differs from a value that came from a flag or
`frust.toml`, the build reports a mismatch note; edit the plist or the setting to agree.

`frust run` on an iOS simulator passes no version, so the Xcode project's values apply there.
