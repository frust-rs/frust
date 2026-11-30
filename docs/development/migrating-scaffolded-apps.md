# Migrating an Already-Scaffolded App

The two migration recipes for apps scaffolded before a platform-floor bump or the `build/` output
root.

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
6. `.gitignore`: track `/build` (keep `/target`).
7. Run `frust clean` once — it also removes the legacy paths (`android/app/build`, `android/build`,
   `android/.gradle`, `android/app/src/main/jniLibs`, `dist/`).

Until step 7 runs, `frust build`/`frust run` print the one-time legacy-layout warning, and a stale
`android/app/src/main/jniLibs` would otherwise ship packaged alongside the migrated output. See
[SHELLS_DEVELOPMENT.md](../SHELLS_DEVELOPMENT.md) § "Migrating an already-scaffolded app to
edge-to-edge" for the separate Android theme migration.
