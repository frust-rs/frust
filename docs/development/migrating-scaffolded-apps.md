# Migrating an Already-Scaffolded App

The migration recipes for apps scaffolded before a platform-floor bump or the `build/` output
root, and for apps scaffolded by the yanked 0.5.0.

Owning crates: `frust-drive` scaffold templates

Read when: upgrading an existing generated project, or a legacy-layout warning.

## Platform-Support Policy

### Migrating an already-scaffolded app

An app scaffolded against an older floor carries a lower `minSdk` (24 or 26). **The bump is
mandatory** — a scaffolded app consumes the embedding as a Gradle *project* dependency, so an app
below 29 against the 29 library fails the manifest merger outright. Set `minSdk = 29` in
`app/build.gradle.kts`; there is no other migration step. **Verifying a floor change:** `cargo` sees
none of this — from an app dir:

```
./gradlew :app:processDebugMainManifest   # catches an app-below-library mismatch (hard error)
./gradlew compileDebugKotlin lintDebug    # catches API usage above the floor, as InlinedApi/NewApi
```

`lintDebug` reports API-above-floor usage at **warning** severity, so a green exit code does **not**
mean clean — read the SARIF/HTML report under `build/reports/`, or raise the severity, before
concluding anything.

### Migrating an already-scaffolded app to the build/ layout

An app scaffolded before the `build/` root migration still writes Gradle/Xcode/desktop output into
its own source tree; `frust build`/`frust run` keep working against that layout (Android falls back
to it read-only, with a one-time warning), but migrating gets every artifact under the one root
`frust clean` removes wholesale:

1. Add `.cargo/config.toml` with `[build]` / `target-dir = "build/rust"`.
2. `android/settings.gradle.kts`: replace the `:frust-embedding`-only `buildDirectory` redirect with
   the `when (path)` block redirecting root, `:app`, `:frust-embedding`, and every `:frust-<plugin>`
   module — copy the block from a fresh `frust create`.
3. `android/app/build.gradle.kts`: point cargo-ndk's `-o` at `../../build/android/jniLibs`, and
   replace the main source set's `jniLibs` with
   `sourceSets.getByName("main").jniLibs.setSrcDirs(listOf("../../build/android/jniLibs"))`.
4. `ios/Runner.xcodeproj/project.pbxproj`: replace the `cp "target/$TRIPLE/..."` line with the
   `TARGET_DIR` resolution (`CARGO_TARGET_DIR` or `cargo metadata --format-version 1 --no-deps`)
   from a fresh scaffold.
5. `windows/build.rs`: read `build/desktop/windows/icon.ico`, not the project-root
   `windows/icon.ico`.
6. `.gitignore`: ignore `/build` (keep `/target`).
7. Run `frust clean` once — it also removes the legacy paths (`android/app/build`, `android/build`,
   `android/.gradle`, `android/app/src/main/jniLibs`, `dist/`).

Until step 7 runs, `frust build`/`frust run` print the one-time legacy-layout warning, and a stale
`android/app/src/main/jniLibs` would otherwise ship packaged alongside the migrated output. See
[SHELLS_DEVELOPMENT.md](../SHELLS_DEVELOPMENT.md) § "Migrating an already-scaffolded app to
edge-to-edge" for the separate Android theme migration.

## Migrating an app scaffolded by the yanked 0.5.0

A project scaffolded by the yanked 0.5.0 `frust-cli`/`frust-tui` depends on `frust` by a path into
a framework checkout. Its tracked `android/gradle.properties` (`frust.embedding.dir`) and
`ios/Runner.xcodeproj/project.pbxproj` (the `FrustEmbedding` package `relativePath`) hold machine
paths into that checkout, as do the `settings.gradle.kts` plugin-module lines (`projectDir =
file("<checkout>/…/plugins/<p>/platform/android")`, written by 0.5.0 plugin apply). `frust
run`/`frust build` (`platform_wiring::sync_with`) refreshes only an existing `gradle.properties`
`frust.embedding.dir`; it never rewrites `Cargo.toml`, those `settings.gradle.kts` lines or the
pbxproj `relativePath`, and no `frust` command migrates the rest. 0.5.1 and later scaffold registry
projects with no machine path in a tracked file. Re-scaffold with 0.5.1+ and move the app's sources
over, or edit by hand:

1. `Cargo.toml`: replace the `frust` path dependency (and any `frust-*` plugin path dependencies)
   with the registry form `frust = { package = "frust-ui", version = "<release>" }` and
   `frust-<plugin> = "<release>"`.
2. `android/gradle.properties`: leave `frust.embedding.dir` to be refreshed by `frust run` or
   `frust build apk` (it remains a tracked machine path).
3. `project.pbxproj`: set the `XCLocalSwiftPackageReference "FrustEmbedding"` `relativePath` to
   `"FrustEmbedding"`, so the `ios/FrustEmbedding` symlink that `frust run -d <ios device>`/`frust
   build ios` creates resolves it.
4. `android/settings.gradle.kts`: copy the `frustLocalDir` helper block (the
   `frustLocalPropertiesFile`/`frustLocalProperties` vals and `fun frustLocalDir(key: String)`) from
   a freshly scaffolded 0.5.1+ project above the plugin blocks, then replace each plugin
   `projectDir = file("<checkout>/…")` line with
   `project(":<module>").projectDir = frustLocalDir("frust.plugin.<module>.dir")`.
5. `.gitignore`: add `/ios/Frust*`.
6. Run `frust run` once.
