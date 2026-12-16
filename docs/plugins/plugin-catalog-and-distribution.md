# Plugin Catalog and Distribution

How `frust-drive`'s plugin catalog finds built-in and manifest-described plugins and applies their
OS-side integration to an app.

Owning crates: `frust-drive` (consumer), every plugin crate

Read when: changing how a plugin's Gradle module, Swift package or manifest data reaches an app, or
the plugin catalog.

## Data Flow

- Plugin catalog: `frust-drive`'s `PluginCatalog` is the one list every consumer looks a plugin up
  in (`frust plugin add`/`list`/`sync`, the machine-local wiring, the desktop-lane scan, and the
  TUI's Add Plugin dialog, which opens on the built-in cards and merges in the discovered ones). It
  holds the built-in registry's entries plus the
  plugins `project_catalog` discovers: packages in the app's resolved dependency graph that describe
  themselves under `[package.metadata.frust.plugin]`, read through one `cargo metadata` call. Each
  entry carries a `PluginOrigin` (`BuiltIn`, or `Manifest` with the package directory cargo
  resolved); a built-in id always wins over a discovered one, and a broken or ambiguous manifest
  skips that package with a warning, never a failure. A manifest declares the same kinds an
  out-of-tree plugin needs on mobile: Gradle module, permissions, Maven repositories, the NDK's
  shared C++ runtime, Swift package, frameworks, libraries, plist keys, entitlements, optional
  features, and an optional `theme-parent` (its `android` table). It cannot contribute a
  desktop-lane entry, an app-crate macro or a scaffold file, and trust rules bound its data
  ([PLUGINS_CODE_STANDARDS.md](../PLUGINS_CODE_STANDARDS.md)). The schema is the `frust-drive`
  `plugin::manifest` module rustdoc; the worked example is
  `crates/frust-drive/tests/fixtures/external-plugin`
  ([README](../../crates/frust-drive/tests/fixtures/external-plugin/README.md)).
- A plugin's native modules (Gradle module, Swift package) ship inside its own crate and are located
  from the directory cargo resolved the package to: a built-in one through `frust-drive`'s
  `packages::locate` in registry and `--frust-path` mode alike, a manifest one from its catalog
  entry's package directory (module paths are relative to it). `platform_wiring` wires them as
  `frust.plugin.<module>.dir` in the project's gitignored `android/local.properties` and an
  `ios/<Package>` symlink, so no tracked file carries a machine path; `frust run`/`frust build`
  refresh that wiring and stop when a manifest plugin's tracked edits are still pending (see
  [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)).

- Plugin distribution: `frust-drive`'s plugin registry applies each plugin's OS-side integration
  (Gradle module, Swift package, Info.plist key, manifest permission, Cargo dependency) onto a
  scaffolded app, driven by the `frust` TUI's Add Plugin dialog or manually per plugin README (see
  [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md) and [TUI_ARCHITECTURE.md](../TUI_ARCHITECTURE.md)).
  Four further kinds, each idempotent: `PlistArrayEntry` inserts a key with an `<array>` of strings
  into `Info.plist` (a present key is never merged into); `IosEntitlement`
  (`Bool`/`String`/`StringArray`) writes a key into `ios/Runner/Runner.entitlements`, created when
  absent, and sets `CODE_SIGN_ENTITLEMENTS` in every build configuration of the Runner target (one
  that already names another file keeps it and the key goes there; the CLI scaffold writes and
  replaces `com.apple.developer.associated-domains`, so a plugin contributing the same key is
  skipped); `MavenRepository` writes a group-filtered `exclusiveContent` block at the `//
  frust:plugin-repositories` marker of `android/settings.gradle.kts`, idempotent by url;
  `AndroidThemeParent` (`native-widgets`' Material 3 parent, or a manifest's `theme-parent`) sets
  the parent of the
  app-owned `FrustAppTheme` style unless it already leads to a Material theme, and refuses an app
  whose activity uses neither a defined `FrustAppTheme` nor a Material theme
  ([CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)). A `PluginSpec`/`FeatureSpec` may state
  `min_ios`/`min_android_sdk`; the add checks the app's lowest `IPHONEOS_DEPLOYMENT_TARGET` and its
  `minSdk` against them and refuses rather than raising either.

## Key Types

| Type | Purpose |
|------|---------|
| `PluginCatalog` / `CatalogEntry` / `PluginOrigin` | `frust-drive`'s plugin lookup list: built-in registry entries plus manifest-described ones, each entry a `PluginSpec` tagged with where it came from |
