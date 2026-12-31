# Doctor, Devices, Package Location and Platform Wiring

Toolchain validators, device discovery, how a frust package directory is located for a project, and
the machine-local native wiring that follows.

Owning crates: `frust-drive`, `frust-cli`

Read when: changing `frust doctor`, device discovery, `PackageLocator`, the facade dependency key,
or `platform_wiring`.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-drive::packages` | `PackageLocator` — the one answer to "which directory holds this frust package for this project", by `cargo metadata` of the project (`CargoLocator`, `AllowUpdate` by default so it resolves as the next `cargo build` would, or `Locked`; `CachedLocator` runs cargo once per answer; `StubLocator` under the `test-util` feature). `locate`/`locate_many` return a `PackagesError` (`NoManifest`, `CargoUnavailable`, `MetadataFailed`/`MetadataUnreadable` carrying cargo's own text, `PackageAbsent`, `Ambiguous` when two versions are reachable and the project root's dependency closure cannot pick one). Every consumer needing a frust package directory goes through it, in registry and path mode alike: `web_build`'s host page/embedder, plugin apply, `platform_wiring`, and `frust doctor`'s web row |
| `frust-drive::platform_wiring` | `sync`/`sync_with(&dyn PackageLocator)`/`resolve` and its `Report`: writes every machine-local native location into untracked files — `frust.embedding.dir` (the Android embedding inside `frust-shell-android`) and `frust.plugin.<module>.dir` per plugin Gradle module the manifest depends on into the gitignored `android/local.properties` (`android_build::local_properties`, which the generated `settings.gradle.kts` reads through `frustLocalDir(key)`; a legacy `gradle.properties` key is refreshed if present, never added, and left as written when it already resolves to the embedding directory), and one gitignored `ios/<Package>` symlink (`ios/FrustEmbedding`, one per plugin package) that `project.pbxproj` references as `relativePath = "<Package>"`. No tracked file of a generated project carries a machine path. `frust run`/`frust build` write only machine-local, untracked files — these, the app identity keys in `android/local.properties` and the iOS identity passed to `xcodebuild` (see [CLI_DEVELOPMENT.md](../CLI_DEVELOPMENT.md) § Identifiers and flavors) — and never edit `Cargo.toml`, `settings.gradle.kts`, `Info.plist`, the entitlements file or the Xcode project; tracked edits happen only in `frust plugin add` and `frust plugin sync`, as anchor insertions, so app-owned edits outside the frust markers survive (for a manifest plugin's Swift package they also append `/ios/<Package>` to the root `.gitignore`, and that line counts as a pending edit). Before any build process they stop (`prepare_native_build`) when a discovered manifest plugin still has tracked edits pending, pointing at `frust plugin sync`. Idempotent; a platform directory the project lacks is skipped |
| `frust-drive::host_path` | Windows verbatim-path (`\\?\`) simplification and portable (forward-slash) path rendering, shared by the scaffold pipeline above and, for `same_path`/`is_under`, the TUI's recent-projects and launch-guard identity checks (see [TUI_ARCHITECTURE.md](../TUI_ARCHITECTURE.md)). `home_dir_from` is the single pure `HOME` → `USERPROFILE` → `HOMEDRIVE`+`HOMEPATH` resolver, delegated to by `frust-tui`'s persisted-config path, `frust-dap`'s VS Code workspace detection, and this crate's own Android Gradle-home note, so the three no longer hand-roll the same fallback chain |
| `frust-drive::doctor` | Pluggable environment validators plus a structured, non-blocking toolchain report; `CargoPackagerValidator` checks the pinned `cargo-packager` version and is non-fatal (`Partial` at worst — only `frust build --installer` needs it). `WasmTargetValidator` ("wasm32 target"), `WasmBindgenCliValidator` ("wasm-bindgen CLI"), and `WasmOptValidator` ("wasm-opt") check the browser toolchain the same non-fatal way — never worse than `Partial`, since a host that will never build for the browser is not a broken host. `default_validators_for_host` registers `XcodeValidator` only on a macOS host, matching `build_report`'s own iOS-area gate, so the flat validator list carries no permanent `Xcode` row on Linux/Windows. The component-level `build_report` groups these into a non-core "Web" area alongside Prerequisites/Android/iOS/Desktop, with runnable fixes for the target (`rustup target add`) and the CLI (`cargo install -f wasm-bindgen-cli`) and install guidance for `wasm-opt` (binaryen ships as a platform package, not one invocation). `plugin_findings` → `PluginFinding` is the project-aware half: the built-in plugins an app depends on whose edits are still pending, judged by `plugin::pending_contributions` (no Gradle or XML parsing of its own) |
| `frust-drive::devices` | Pluggable per-platform device discovery, aggregated non-fatally |
| `frust-drive::facade_key` | Resolves the app's dependency key for the `frust-ui` package (`FacadeKey`), since cargo resolves `--features <dep>/<feature>` against the key, not the package name: `cargo metadata --no-deps` through the existing `CargoLocator` seam, falling back to the manifest's `[dependencies]`/`[target.*.dependencies]` tables (which cannot see a workspace-inherited rename), default `frust`; two keys is an error (`FacadeKeyError::Ambiguous`). `map` rewrites a canonical `frust/<feat>` to `<key>/<feat>` at the argv boundary; `FacadeKey::hint()` is the line front-ends append to a cargo feature error |

## Data Flow

- `doctor`/`devices`: `dispatch` runs `frust-drive`'s independent, non-fatal `Validator`/
  `DeviceDiscovery` sets through the injected runner; the CLI renders the resulting report. `doctor`
  also prints a "Platform packages" section: the directory the project resolves for android, ios,
  and web through one `PackageLocator`, or the resolution error. The Android area reads the NDK's
  `Pkg.Revision`: ok at r28 or later, a warning below it (not 16 KB aligned). A last "Plugins"
  heading, printed only inside a project with something to report, lists each `PluginFinding`: a
  plugin's pending edits, the limitation explaining one, and the add command — preceded by the hand
  edits (`PendingContribution::manual_edits`) when the add would refuse — or a note on a check that
  could not be made. Informational: it never moves `doctor`'s exit code.
- **CLI and app versions** (`frust-drive::doctor::check_frust_version`): the CLI's own version is
  compared, as an exact string, with the `frust-ui` entry of the `Cargo.lock` at the app's
  workspace root. No lock file, no entry, a path or git source, or a lock version that is not a
  semantic version give "unknown". A difference within one `major.minor` series reads as a
  note; another series reads as a stronger warning. Inside a project
  (a `frust.toml`), `doctor` ends with one row: same, differs, or not compared and why. `frust
  build` and `frust run` print one `warning:` line before any lane when the versions differ, and
  nothing otherwise. It never fails a command or moves an exit code.
- **iOS bundle name** (`frust-drive::doctor::check_ios_bundle_name`): for a project with an
  `ios/Runner/Info.plist`, one row warns when `CFBundleName` is still `$(PRODUCT_NAME)`, which
  system prompts show as "Runner". Informational.

## Key Types

| Type | Purpose |
|------|---------|
| `Validator` / `DoctorReport` | The doctor subsystem's pluggable checks and its structured report, grouped into areas (Prerequisites, Android, iOS on macOS hosts, Desktop, Web) the TUI bootstrap wizard and titlebar toolchain chip render |
| `DeviceDiscovery` / `Device` | Device discovery abstraction and its result shape |
