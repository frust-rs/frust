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

## Adding the `Embed Frust bundle` phase by hand

An app scaffolded before native libraries (`[[native-library]]`) lacks the Runner target's
`Embed Frust bundle` script phase, which copies the frameworks `frust build`/`frust run` stage under
`build/ios/bundle/<sdk>` into `Runner.app/Frameworks`. `frust build ios`/`frust run` add it
automatically once the app declares a library. When they report that they could not (a project
Xcode has rewritten into a shape the editor does not parse), add it in
`ios/Runner.xcodeproj/project.pbxproj`:

1. Copy the `ABCDABCDABCDABCDABCD0028 /* Embed Frust bundle */ = { … };` object from a fresh
   `frust create` into the `PBXShellScriptBuildPhase` section, after `Build Rust staticlib`. If your
   project already uses that id, pick an unused 24-digit hex id and use it in both places.
2. Append `ABCDABCDABCDABCDABCD0028 /* Embed Frust bundle */,` as the **last** entry of the Runner
   target's `buildPhases` list, after `Resources`.
3. Keep `alwaysOutOfDate = 1;` and `shellPath = /bin/bash;` as copied: the phase must run on every
   build, and it signs each framework with the build's identity before Xcode signs the app.
4. Run `frust build ios` once; it prints nothing about the phase when it finds it.

Or in Xcode: Runner target, Build Phases, `+`, New Run Script Phase named `Embed Frust bundle`,
moved last, shell `/bin/bash`, "Based on dependency analysis" unchecked, script copied from a fresh
project.

## Adding the Android assets source directory by hand

An app scaffolded before `[assets]` does not package the assets `frust build`/`frust run` stage
under `build/android/assets/frust_assets`. The Android lanes add the lines to
`android/app/build.gradle.kts` once the app declares assets; when they report that they could not
(no `sourceSets.getByName("main").jniLibs` line to add them after), add them inside `android { }`:

```
    sourceSets.getByName("main").assets.srcDir("../../build/android/assets")
    androidResources.ignoreAssetsPatterns += "!.*"
```

The first adds the staged directory beside the default `src/main/assets`, which still packages.
The second packages every asset whose name does not start with `.`: AAPT's default pattern also
drops directories whose name starts with `_`. Run `frust build apk` once; it prints nothing about
the script when it finds both lines.

## Updating the Android signing block by hand

An app scaffolded before the current block reads only `android/key.properties`. The current block
also reads `android/.frust-signing.properties` (written by `frust build`/`frust run`) and the
`ANDROID_STORE_FILE`, `ANDROID_STORE_PASSWORD`, `ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD`
variables. An old block has no `frustSigning` function in `android/app/build.gradle.kts`. With it,
a release configured through the environment or `frust.toml` `[signing]` is debug-signed, and the
CLI refuses it. In `android/app/build.gradle.kts`, take these from a fresh `frust create` project:

1. The `frustSigningProperties` val, the `keystoreProperties` val and the `frustSigning` and
   `signingValue` functions, above `android { }`.
2. The `signingConfigs` block, which resolves each value with `frustSigning(...)` first.
3. The release build type's signing selection, with its `[FRUST-SIGNING-FALLBACK]` warning. The
   CLI looks for that marker; keep it.

Leave the rest alone, including your `applicationId` and any signing lookups you added. Add
`android/.frust-signing.properties` to `.gitignore` if it is not there.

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
