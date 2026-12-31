# Plugin Registry and the Plugin Commands

The static plugin registry, discovered manifest plugins, and the idempotent add and sync engine
behind `frust plugin`.

Owning crates: `frust-drive`, `frust-cli`

Read when: changing `frust plugin add|list|sync`, a registry entry, a `Contribution` variant, or
pending-edit reporting.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-drive::plugin` | Static plugin registry plus the idempotent project-mutation engine that applies it |
| `frust-drive::plugin::{catalog, manifest, pending}` | `catalog`: `PluginCatalog` (built-in registry plus discovered entries, each tagged with a `PluginOrigin`; a built-in id wins) and `project_catalog`/`project_catalog_or_built_in`, which return `CatalogWarning`s instead of printing. `manifest`: `discover` reads `[package.metadata.frust.plugin]` of the packages in the app's resolved graph through one `GraphLocator` call (schema in its module rustdoc). `pending`: `pending_contributions`, `sync_plugins`, `plugin_statuses` (what `frust plugin list` shows) and `pending_stop` (what stops `run`/`build`) |
| `frust-drive::packages` (graph) | `GraphLocator`/`PackageGraph`: the package set plus the root's dependency closure and direct normal dependencies from one `cargo metadata` run, which `discover` consumes beside the `PackageLocator` above |

## Data Flow

- Plugin list/sync: `frust plugin list` prints each catalog plugin (built-in, then discovered, with
  origin) and, for one the app depends on, `added` or `N pending`; `frust plugin sync` runs
  `sync_plugins`, applying the pending tracked edits of every discovered plugin the app depends on
  (built-in plugins stay `add`'s), after checking every plugin before the first write. See
  [PLUGINS_ARCHITECTURE.md](../PLUGINS_ARCHITECTURE.md) for what a manifest can declare.

- Plugin add (two callers: the `frust plugin add <id> [--feature <f>]...` subcommand and the TUI's
  Add Plugin dialog): `frust-drive::plugin::add_plugin`/`add_plugin_with` looks up a `PluginSpec`
  and applies its `Contribution`s as idempotent, format-preserving edits to a generated project (see
  [PLUGINS_ARCHITECTURE.md](../PLUGINS_ARCHITECTURE.md) for the plugins this distributes); a
  plugin's native module location is written through `platform_wiring` (`frust.plugin.<module>.dir`,
  `ios/<Package>`). Before the first write it checks the requested features, the platform floors,
  the native-path rule, an iOS entitlement plan, a Maven repository's marker, url and groups, that
  `android/app/build.gradle.kts` reads the `frust.cargoNdk.linkLibcxxShared` property (for
  `AndroidLibcxxShared`), and the Android app theme; a floor below the plugin's is
  `PlatformFloorTooLow` (the floor is never raised; `onnx`, at iOS 15.1, is the first registry entry
  with a `min_ios`) and a registry value that can never apply is `InvalidContribution`. The built-in
  registry's thirty-three top-level entries include the five design-system plugins (`glyph`/
  `material`/`cupertino`/`shadcn`/`beui`) — the TUI's Add Plugin dialog lists the built-in registry
  plus the plugins a project dependency declares in its own package manifest. The newest is
  `notifications` (the Cargo dependency, the plugin's own Gradle module, the `UserNotifications`
  framework link and the `frust_notifications::ios_exports!` app-crate macro under `cfg(target_os =
  "ios")`; no permission: Android's comes from `permissions`' `notifications` feature, added with
  `--feature notifications`; optional features `push`, the iOS `aps-environment` entitlement;
  `push-background`, that entitlement plus `remote-notification` in Info.plist `UIBackgroundModes`
  (an existing `UIBackgroundModes` key is left as it is); and `fcm`, the cargo feature plus a
  second Gradle module). Before it came
  `models` (the Cargo dependency plus the app's own `android.permission.INTERNET`, since the
  scaffold declares it only in its debug and profile manifests) and `onnx` (the dependency,
  `AndroidLibcxxShared`, the same permission, and on iOS `-lc++` as an `IosLibrary` plus the CoreML
  and Foundation frameworks; no Gradle module; it requires iOS 15.1), then `charts`
  (`CargoDep`-only, like `qr`; live charts over shared data handles that repaint on write), then
  `beui` (`CargoDep`-only, like the other design systems), then `background-task` (the Cargo
  dependency plus the plugin's own Gradle module carrying the short foreground service; the iOS
  assertion needs only the already-linked UIKit), then `photo-library` (the plugin's own Gradle
  module for the Photo Picker host and the `PhotosUI` and `ImageIO` framework links; no permission
  and no plist entry in the base, since the system pickers need neither; an existing project
  re-applies the plugin (`frust plugin add photo-library`) to get the `ImageIO` link; its optional
  `library` feature adds the Cargo feature, the Android `READ_MEDIA_*` permissions,
  `NSPhotoLibraryUsageDescription` and the `Photos` and `ImageIO` links (the latter for
  `asset_metadata`, the same value the base and `decode` write, so it is linked once);
  `library-images` and `library-videos` do the same for one media
  kind (the image or the video read permission, with `READ_MEDIA_VISUAL_USER_SELECTED` and
  `READ_EXTERNAL_STORAGE`); its optional `save` feature adds the Cargo feature,
  `NSPhotoLibraryAddUsageDescription` and the `Photos` link, repeating `permissions`' `photos-add`
  lines so both compose without duplicates, and no Android permission; its optional `decode` feature
  adds the Cargo feature and the `ImageIO` link, with no permission or plist entry), then
  `permissions` (the plugin's own Gradle module plus eight optional features — `photos`,
  `photos-images`, `photos-videos`, `photos-add`, `camera`, `microphone`, `media-location`,
  `notifications` — each carrying its app-side `ManifestPermission`s, Info.plist usage strings,
  framework links and, for camera/microphone, macOS entitlements; an entry the app already has, such
  as the `camera` plugin's `NSCameraUsageDescription`, is left alone), then `device-info` (a
  Cargo-dependency-only entry),
  then `material-i18n` and `connectivity`, then `share` (the Cargo dependency plus its own Gradle
  module, which carries the `FileProvider` behind `Share::files`; OS-capability entries), `qr`
  (`CargoDep`-only, like the design systems) and `file-dialogs` (the Cargo dependency, its own
  Gradle module for the Storage Access Framework host and the `UniformTypeIdentifiers` link; no
  permission or plist key); `network-image` is likewise `CargoDep`-only with an optional `webp`
  feature; `oauth-native` is likewise a pure-Rust, `CargoDep`-only OAuth 2.0 native-app helper
  sitting beside `auth-session` (PKCE S256, `state`, authorization URL, and callback/token-response
  parsing; no HTTP client, no `frust-*` dependency). Each design-system entry's base contribution is
  a single `CargoDep` (installing it is still a manual `<crate>::install()` call in `app!`, since a
  plugin add cannot know where an app wants theme setup to run). `Contribution::ScaffoldFile` is the
  registry's first file-*creating* contribution, rather than an edit anchored inside an existing
  file: it writes the target file only when absent (`Applied`), leaves an existing one untouched
  even if its contents differ (`AlreadyPresent`, never a content comparison), and refuses an
  absolute or `..`-containing `rel_path`. `i18n`'s entry is the first to use it — seeding a starter
  locale file — and its registry ordering puts that `ScaffoldFile` before the plugin's
  `AppCrateMacro` invocation, since the macro's generated code depends on the file it creates.
  `Contribution::IosFramework` (first used by `auth-session`) appends `-framework <name>` to every
  `OTHER_LDFLAGS` list of the Runner's pbxproj: a pure-`objc2` Apple arm's own `#[link(kind =
  "framework")]` never reaches Xcode's link of the iOS staticlib, so a framework symbol it
  references must be linked by the app. `Contribution::IosLibrary` (first used by `onnx`; a
  manifest's `libraries` key) appends `-l<name>` to the same lists. A manifest `libraries` name
  starting with `-` or `.` is refused. New apps are scaffolded at iOS 15.1.
  `Contribution::AndroidThemeParent` (`native-widgets` carries one beside its Cargo dependency and
  Gradle module and asks for `Theme.Material3.DayNight.NoActionBar`; a manifest-described plugin
  sets it with the `theme-parent` key of its `android` table; when two installed plugins want
  different parents, the one kept is the installed plugin whose parent `FrustAppTheme` already has,
  and the other is reported pending naming both; only while `FrustAppTheme` has no parent yet is the
  first installed manifest-described plugin by id kept; a parent no installed plugin declares is the
  app's own, so none is kept and no conflict is reported) is decided by the manifest's activity
  theme first: a `Theme.Material3`, `Theme.Material3Expressive` or `Theme.MaterialComponents` style
  is already satisfied; under `@style/FrustAppTheme` the parent is followed through the app's styles
  and rewritten when it is missing or ends in a platform theme, else (Material, unresolved) kept;
  any other manifest theme, or `FrustAppTheme` with no style defined, is refused with
  `PluginAddError::AndroidAppThemeMissing` before any write. `Contribution::AndroidLibcxxShared`
  (first used by `onnx`; a manifest's `link-libcxx-shared = true` under
  `[package.metadata.frust.plugin.android]`) sets `frust.cargoNdk.linkLibcxxShared=true` in
  `android/gradle.properties`, which the template's `cargoNdkBuild` turns into `cargo ndk
  --link-libcxx-shared` so the APK carries the NDK's `libc++_shared.so`; a build script that never
  reads the property is refused before any write, with the line to add. A contribution for a
  platform whose directory (`android/`, `ios/`) the project lacks is neither applied nor listed as
  already present; the pending report is recomputed from disk on every call, so contributions for a
  platform added later are reported pending then. A manifest plugin's `.gitignore` line for its iOS
  package link is its own report row, so `frust plugin sync` counts the same rows. A plugin's three
  desktop-lane `Contribution`s (`MacosPlistEntry`/`MacosEntitlement`/`LinuxDesktopEntry`) are the
  one family `add_plugin` never writes into a project file at all — `macos/Info.plist`,
  `macos/app.entitlements`, and `linux/app.desktop` are user-owned, hand-editable files a
  pre-desktop-shells project may not even have yet — so adding one only records
  `AddOutcome::AppliedAtBuild`; a later `frust build <os>` applies it fresh every time (see below).

## Key Types

| Type | Purpose |
|------|---------|
| `PluginSpec` / `Contribution` / `AddOutcome` | A plugin registry entry, the idempotent project edits it applies (three of which — the desktop lane — are never written to a project file, only recorded as `AddOutcome::AppliedAtBuild`), and the per-edit applied/already-present/applied-at-build outcome |
