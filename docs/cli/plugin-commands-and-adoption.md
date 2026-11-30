# Plugin Commands and Adding android/ and ios/ to an Existing Crate

The `frust plugin` subcommands as a user runs them, and the manual procedure for giving an existing
crate native platform directories.

Owning crates: `frust-drive`, `frust-cli`

Read when: documenting or testing `frust plugin add|list|sync`, or adopting `frust` in a crate that
was not scaffolded by `frust create`.

## Plugin commands

`frust plugin` works on the project in the current directory. `add <id> [--feature <f>]...` adds a
built-in or discovered plugin; `list` shows the built-in plugins and those the app's dependencies
describe in their own `[package.metadata.frust.plugin]`, each with its origin and, for one the app
depends on, `added` or `N pending`; `sync` applies the pending tracked edits of every discovered
plugin the app depends on and is idempotent. `frust run` and `frust build` (Android and iOS lanes)
wire the machine-local locations of every plugin module (`android/local.properties`, `ios/<Package>`
links) and then stop before any Gradle or `xcodebuild` run when a discovered plugin has tracked
edits pending, naming the plugin and the items and telling you to run `frust plugin sync`. The
authoring guide, the fixture and its device gate live in
[PLUGINS_DEVELOPMENT.md](../PLUGINS_DEVELOPMENT.md) (§ Writing a plugin outside this repository).
Tests: `crates/frust-drive/tests/external_plugin.rs` drives discovery, sync and wiring against the
fixture; `crates/frust-cli/tests/plugin_add.rs` covers the subcommands.

## Adding android/ and ios/ to an existing crate

No command does this. The CLI commands are `create`, `doctor`, `devices`, `clean`, `plugin`, `tui`,
`run` and `build`, and `frust create` refuses a non-empty directory unless `--overwrite` is passed.
This procedure was run on 2026-11-12 on a Linux host (Manjaro) against a checkout, with
`--frust-path` and no network. Run from the crate directory; `<name>` is the crate name and `<org>`
its reverse-DNS prefix:

```
frust create /tmp/scaffold --project-name <name> --org <org> --frust-path <checkout>
cp -r /tmp/scaffold/android /tmp/scaffold/ios /tmp/scaffold/frust.toml /tmp/scaffold/assets .
cp -r /tmp/scaffold/.cargo .             # optional: Android link flags, build/rust target dir
rm -f android/local.properties ios/FrustEmbedding   # machine-local, rewritten below
frust build apk       # first step writes the wiring; stops at the signing gate until keys exist
frust doctor          # "Platform packages" lists the resolved embedding directories
```

1. Scaffold a throwaway app with the same `--project-name` and `--org` as the crate (the Kotlin
   package, `applicationId`, bundle id and `-l<name>` link flag are derived from them). Omit
   `--frust-path` for a registry release.
2. Copy `android/`, `ios/`, `frust.toml` and `assets/` (the icon named in `frust.toml`). Copy
   `.cargo/config.toml` and the `.gitignore` entries from the scaffold if you want the same Android
   link flags, `build/rust` target dir and ignored machine-local files.
3. In the crate's `Cargo.toml`, set `[lib] crate-type = ["cdylib", "staticlib", "rlib"]`: the
   `cdylib` is the Android library, the `staticlib` is what Xcode links. The library name must equal
   the name in `android/app/src/main/AndroidManifest.xml` (`dev.frust.nativeLibrary`) and the iOS
   `-l<name>` flag. Depend on `frust-ui` as the generated manifest does (`frust = { package =
   "frust-ui", .. }`).
4. End `src/lib.rs` with `frust::app!(RootComponent, setup = { .. })`. It generates the Android JNI
   exports and the iOS C-ABI exports. Desktop preview also needs the scaffold's `src/main.rs` (not
   tested here).
5. Wire the machine-local paths: `frust run -d <android|ios>` and `frust build` refresh
   `android/local.properties` and the `ios/FrustEmbedding` symlink from `cargo metadata`, as `frust
   create` does. `frust build apk` was used here: it printed the two wiring lines and then stopped
   at the release-signing gate, before Gradle.

If the crate is a member of a workspace with path dependencies, the generated app needs no
`[workspace]` table of its own and none is added. The same steps worked from a member crate (`app`,
depending on a sibling `core` crate by path). Two differences: cargo ignores `[profile.*]` tables in
a member's manifest (and warns), so keep them in the workspace root, and `Cargo.lock` lives at the
workspace root. The wiring reads `cargo metadata`, so it does not depend on where the target
directory is.
