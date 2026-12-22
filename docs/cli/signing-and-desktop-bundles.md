# Release Signing, Desktop Bundles and Installers

Android release-signing resolution and its backstop, plus desktop bundle assembly, plugin
contributions and installers.

Owning crates: `frust-drive`, `frust-cli`

Read when: changing `frust build --release` signing, `build macos|windows|linux`, `--installer`, or
a desktop-lane plugin contribution.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-drive::desktop_build` | macOS/Windows/Linux bundle assembly (`DesktopBundleTarget`, host-locked) via `cargo build` + `ProcessRunner`, and its `installer` submodule (`cargo-packager` shell-out for `.dmg`/NSIS/WiX/`.deb`/`.AppImage`; `.rpm` is a typed refusal, not a supported format) |
| `frust-drive::desktop_build::contributions` | Merges installed plugins' desktop-lane `Contribution`s into the just-assembled bundle (`Info.plist`, `<identifier>.desktop`, a generated entitlements file), between assembly and codesign — see Data Flow below |

## Data Flow

- `build macos|windows|linux`: `BuildTarget::{Macos, Windows, Linux}` each carry a shared
  `BuildArgs` plus an `--installer` flag (release-default; no `--no-codesign` — signing is `[macos]
  signing-identity`-driven). The handler calls `frust_drive::desktop_build::build` directly; the
  host-lock refusal (`DesktopBuildError::HostMismatch`) happens inside that call, before
  `frust.toml` is even read, so no separate CLI-side gate exists. Between assembly and codesign,
  `desktop_build::contributions` merges every installed plugin's desktop-lane `Contribution`
  (`MacosPlistEntry`/`MacosEntitlement` on macOS, `LinuxDesktopEntry` on Linux; no Windows variant
  exists in v1) into the bundle's `Info.plist`/`<identifier>.desktop`, and a generated
  `build/desktop/macos/<binary>.entitlements` file when an entitlement is contributed on
  a **signed** build — an unsigned build skips entitlements entirely with a
  `BundleNote::EntitlementsSkippedUnsigned`, since an entitlement without a signature does nothing.
  A key already present in the target file always wins (`BundleNote::PluginEntryPresent`); a
  contribution that cannot be inserted is a hard `DesktopBuildError::ContributionUnappliable` rather
  than a silent skip, since the failure mode otherwise is the OS killing the app at runtime in front
  of a user instead of the developer at build time. Detection
  (`frust_drive::plugin::desktop_contributions`) scans only a plugin's **base** contributions — one
  behind an opt-in `FeatureSpec` is invisible to it in v1, since `add_plugin`'s feature selection is
  never persisted (see [LIMITATIONS.md](../LIMITATIONS.md)). `--installer` then calls
  `build_installer` once per `InstallerFormat::for_target` — which scrubs the packaging child's
  Apple credential env vars by default and passes them through only for `[macos] notarize = true`
  (see [LIMITATIONS.md](../LIMITATIONS.md)) — rendering each `BundleNote`/`InstallerReport` line the
  same way `build_android`/`build_ios` render their own artifacts.

- Native libraries on desktop: `build macos|windows|linux` places each declared library in the
  assembled bundle (`Contents/Frameworks/lib<name>.dylib` on macOS, `lib/lib<name>.so` on Linux,
  `<name>.dll` beside the exe on Windows). On macOS each library gets the install name
  `@rpath/lib<name>.dylib` and, with a `signing-identity`, is signed before the `.app`, without
  `--deep`. `--installer` carries the libraries in all five formats through the pinned
  `cargo-packager`'s own fields: `macos.frameworks` for dmg, `resources` for NSIS and WiX,
  `deb.files` (at `usr/lib/<binary>/`) and `appimage.files` (at `usr/bin/lib/`) for deb and
  AppImage. A declared library missing from the bundle fails the installer build, naming the format
  and asking for a fresh `frust build`. See [native-libraries.md](native-libraries.md).

- A `.dmg` built with a non-Apple `[macos] signing-identity` skips the packager's own signing (it
  always asks for a timestamp). The executable copy handed to the packager is ad-hoc signed
  (`codesign --force --sign -`, no Hardened Runtime), so the app in the image starts on the Mac that
  built it and Gatekeeper blocks it elsewhere until it is signed with a Developer ID; the build
  prints a note saying so. The signature covers the executable only, so `codesign --verify --deep
  --strict` fails on that app, as on a build with no identity. Bundled libraries keep the
  identity's signature.

- A `.deb` takes its Description from `[app] description`, its Maintainer from `[linux]
  maintainer` and its Depends from `[linux] depends`. Without a maintainer frust writes
  `<display name> <noreply@localhost>` and prints a note; without `depends` no Depends line is
  written and frust adds no default dependencies.

- An installer links against the build machine's glibc, so build on the oldest distribution the
  app targets: a `.deb` built on a rolling distribution installs on Debian 13, then fails to
  start with `GLIBC_2.x not found`.

- Declared `[assets]` are staged into the bundle's `frust_assets` directory (`Contents/Resources/`
  on macOS, `data/` on Linux and Windows) and carried into every installer format: dmg and
  NSIS/WiX as `resources`, `.deb` at `usr/lib/<binary>/frust_assets`, AppImage at
  `usr/bin/data/frust_assets`. A bundle lacking them fails the installer build. See
  [assets.md](assets.md).

- `build --release` (Android): `android_build::signing` resolves the four release-signing values
  (`storeFile`/`storePassword`/`keyAlias`/`keyPassword`) **once**, from the properties file named by
  `frust.toml`'s `[signing]` section (default `android/key.properties`, optionally key-prefixed)
  with `[signing.env]`-named env-var fallbacks (blank counts as absent; the four `ANDROID_*` names
  apply when `[signing.env]` is absent), confirming the resolved `storeFile` lands on a real file.
  It does not parse `build.gradle.kts` — instead the pipeline hands Gradle exactly what it resolved:
  `write_resolved` serialises the same material to `android/.frust-signing.properties` (unprefixed
  keys, absolute `storeFile`, owner-only), and the generated Gradle template reads that
  file *first*. Gate and artifact see the identical values by construction, not by a predicate that
  can drift. The file exists only for the Gradle invocation — a `Drop` guard removes it on return,
  and `frust-drive::interrupt` (the process's single SIGINT/SIGTERM/SIGHUP + panic-hook owner)
  scrubs it on a signal or an abort-panic release build too, so the plaintext passwords never
  outlive the build that needed them. **Backstop:** the by-construction guarantee has one
  precondition nothing can check up front — that the project's `build.gradle.kts` actually contains
  the generated-file read. A project whose template predates it (there is no `frust upgrade`) falls
  through to Gradle's debug signing config and exits 0. Both release pipelines
  (`android_build::build_with_env` and `android_run::prepare_session`, so `frust run --release`
  refuses before install) grep the captured Gradle output of a *successful* build for the template's
  fallback marker (`FRUST-SIGNING-FALLBACK`, or the legacy prose `release build is debug-signed`
  that every template Frust has shipped carries, so the installed base is covered too) and hard-fail
  — no `build.gradle.kts` parsing, keyed only on what Gradle actually reported it did. Renaming the
  template's warning without moving the matcher breaks this contract. `[signing] external = true`
  waives both the gate and the backstop for signing Frust cannot inspect (CI, a Gradle signing
  plugin) and warns on every release build instead of promising a signature it can't verify.
  `key.properties` + the four `ANDROID_*` variables remain as a fallback for a hand-run `./gradlew`
  (e.g. from Android Studio) — that path carries no Frust promise.

- `--debug-signed` (`run --release` on an Android device, `build apk --release`) signs that release
  build with the Android debug key, for your own device. The artifact carries the debug certificate
  and must not be distributed. It waives the gate and the backstop, writes no generated file and
  warns (saying so too when release signing material is configured and passed over). It pins the
  debug keystore with the Android Gradle plugin's `android.injected.signing.*` properties, which
  override the project's `signingConfig`s. The keystore is the first `debug.keystore` found under
  `ANDROID_USER_HOME`, `ANDROID_SDK_HOME/.android`, then `~/.android`. With none, Gradle's debug
  fallback creates one, except that the build is refused when `[signing] external = true`, a
  generated file is left over, or `android/key.properties` or the `ANDROID_*` variables would
  release-sign; run `frust build apk --debug` once first. The flag is refused without `--release`
  (`build apk` needs it spelled out), with `--watch`, on the desktop preview, iOS and web targets
  of `run`, and by every other `build` target, app bundles included.

## Key Types

| Type | Purpose |
|------|---------|
| `DesktopContribution` / `desktop_contributions` | `frust-drive::plugin`'s desktop-lane detection seam: the installed-plugin, base-contributions-only row list `desktop_build::contributions` merges at build time |
| `DesktopBundleTarget` / `BundleReport` / `BundleNote` / `DesktopBuildError` | The desktop bundle-assembly contract: host-locked target enum, the report of what was written plus non-fatal typed notes (icon/signing/generated-file/plugin-contribution observations), and the typed failure enum (host mismatch, manifest, compile, codesign, plugin-contribution collection/application). `BundleReport::entitlements: Option<PathBuf>` is the exact file this build's `codesign` step signed with (`None` on an unsigned or entitlement-free build); `build_installer` threads it into the `.dmg` packager's own signing config verbatim, falling back to a filesystem probe only when `None` |
| `InstallerFormat` / `InstallerReport` / `InstallerError` / `InstallerNote` | `desktop_build::installer`'s format enum (`Dmg`/`NsisExe`/`WixMsi`/`Deb`/`AppImage`), its per-run artifact report (carrying `InstallerNote`s — e.g. non-Apple `[macos] signing-identity` kept out of the packager's own `.dmg` signing pass), and its typed failures (tool missing/version mismatch, format-target mismatch, `.rpm` refusal, packager failure) |
| `ResolvedSigning` / `GeneratedProperties` | The signing gate's one resolved-material value, and the owner-only generated-properties guard that writes/deletes it around a Gradle invocation |
