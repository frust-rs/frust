# Native Host Code, Packaging and Runtime Libraries

How a plugin ships its Kotlin and Swift host code, manifest declarations, entitlements and native
runtime libraries.

Owning crates: every plugin with an Android Gradle module or Swift package

Read when: adding a plugin Gradle module, a manifest permission, an entitlement, a picked-content
cache or a native runtime library.

## Plugin Conventions

- **A store shared with the OS namespaces its keys `frust.`** (NSUserDefaults, Android
  SharedPreferences) so plugin keys can't collide with other libraries'.
- **`dev.frust` is the embedding module's exclusive package; a plugin's Android Kotlin ships as a
  subpackage inside its own Gradle module (`plugins/<name>/platform/android`, e.g.
  `dev.frust.securestorage`), wired by `Contribution::GradleModule` — never rendered from a template
  or copied into the app.** AGP's `namespace` scopes generated `R`/`BuildConfig` per module (a
  plugin's namespace must differ from `dev.frust`), and Kotlin's `internal` is module-scoped (an
  `internal` embedding type stays invisible to a plugin module even under the same source package) —
  two confirmed side-constraints this rule is built around.

- **A module manifest declares only the permissions that are the plugin's core function; a
  permission an app opts into, or that Play policy restricts, is an app-side `ManifestPermission`
  inside a `FeatureSpec`.** The module manifests of `camera`, `connectivity`, `secure-storage`,
  `video-player` and `background-task` declare theirs (merged only into apps that add the plugin; an
  app can drop one with `tools:node="remove"`); `frust-permissions`' declares none, and neither do
  `auth-session` or `iap`.
- **An optional hardware feature is declared in the plugin's own module manifest as `<uses-feature
  ... android:required="false"/>` and checked at runtime, never `required="true"`**: manifest
  merging ORs the attribute, so one plugin would hide the app from devices without the hardware.
- **A `MavenRepository` contribution names its groups** (an empty list is refused: a repository is
  never added unfiltered), so it serves only the artifacts its plugin needs.
- **An `IosEntitlement` is written to every Runner target configuration, so a capability-backed
  entitlement must be enabled for each bundle identifier a flavor signs with.**

- **A plugin that ships a native runtime library ships it inside the app, never downloads it at run
  time.** The library is linked into the app's own native library or packaged by the plugin's own
  Gradle module or Swift package; whatever the app must add to load it (`frust-onnx`'s
  `libc++_shared.so`, through `Contribution::AndroidLibcxxShared`) is a registry contribution, not a
  README step. Model data is different: it may be downloaded, through `frust-models`, checked
  against a pinned size and SHA-256 where one is known. The binding crate is pinned exactly in the
  root `Cargo.toml` and moves only with the plugin's gate suite, and none of its types appears in
  the plugin's public API ([AI_ARCHITECTURE.md](../AI_ARCHITECTURE.md)).
- **A plugin host launches Activity Result contracts** through the resumed `ComponentActivity`'s
  `activityResultRegistry`, under a plugin-prefixed key.
- **Content a plugin picks or shares is staged in a plugin-named cache subdirectory**
  (`frust-photo-library` picks, `frust-share/<uuid>/` copies), never linked to the original. A
  plugin's `FileProvider` is a subclass with its own authority that exposes only that staging
  directory, so it never collides with an app-declared provider.
- **A key one plugin's native host shares with another is named in both Kotlin sources and pinned by
  a source-scan test.** `frust-photo-library`'s `MediaStoreBrowser` writes `frust-permissions`'
  asked-flag `SharedPreferences` file and key prefix; each literal is annotated with its twin and
  `plugins/photo-library/tests/kotlin_contract.rs` fails if either side changes. Neither crate
  depends on the other.
