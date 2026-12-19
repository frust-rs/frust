# Assets Shipped With an App

Shipping asset files with an app: the `frust.toml` declaration, where each platform places the
files, how the app reads them at run time, and how `frust` stages them.

Owning crates: `frust-assets` (the run-time reader, re-exported as `frust::assets`), `frust-drive`
(`assets`, `project_wiring`, `desktop_run`, `desktop_build`, `android_build`, `ios_build`,
`web_build`), `frust-cli`

Read when: declaring assets, changing how a lane stages or packages them, or reading one from app
code.

## What It Is For

Data that should stay files: a database seed, a model, a font or image set, a directory tree, or
anything large. `include_bytes!` remains the right tool for a few small files the code always
needs, since it adds no run-time lookup and cannot fail. The playground's `assets/probe/`
directory and its `Assets` section (deep link `frustplay://section/Assets`) are the worked
example.

## Declaring Assets

In the app's `frust.toml`:

```toml
[assets]
include = ["config/defaults.json", "images/"]
```

A path ending in `/` is a directory, included recursively; any other path is one file. A
directory path without the slash, or a file path with it, is an error. The path is the key: keys
are the project-relative paths with forward slashes, so `images/logo.png` is read as
`images/logo.png`.

A path must be non-empty, free of control characters and `\`, relative, and must not contain `..`.
It must exist and, after following symlinks, stay inside the project. A file name must be UTF-8
and hold no tab or line break. The same key reached twice is an error. Unknown keys inside
`[assets]` are errors; a misspelt section name is ignored, as any unknown section is.

Files and directories whose name starts with a dot are skipped inside an included directory, with
one build note giving the count. A declared path with a dot-named component (`config/.env`,
`.hidden/`) is an error, and so is one that resolves to the project root (`./`, `.`). A leading `./`
is dropped from the key, so `./assets/` has the key prefix `assets`. A file name inside an included
directory must not hold a backslash or control character; the error names the file. A
missing `[assets]` section or an empty `include` ships nothing, and a lane then removes any
bundle it staged earlier.

## Where They Land

Every platform carries one directory named `frust_assets` holding `manifest.txt` and
`files/<key>`:

| Platform | Placement |
|----------|-----------|
| Android | `assets/frust_assets` in the APK or App Bundle, from `build/android/assets/frust_assets` |
| iOS | `Runner.app/frust_assets`, from `build/ios/bundle/<sdk>/frust_assets` |
| macOS | `Contents/Resources/frust_assets` |
| Linux, Windows | `data/frust_assets` in the bundle directory, beside the executable |
| `.deb` | `usr/lib/<binary>/frust_assets`, `<binary>` being the main executable's file name |
| AppImage | `usr/bin/data/frust_assets` inside the image |
| Web | `frust_assets/` beside `index.html` in the build directory |

`manifest.txt` is UTF-8 with `\n` line endings. Line 1 is `frust-assets 1 <stamp>`; each further
line is `<size in bytes><TAB><key>`, sorted by key. The stamp is 16 hex digits of a SHA-256 over
every key and content, so it changes whenever the bundle does. Only keys the manifest lists are
read.

An installer never ships without declared assets: a bundle lacking the staged directory, or an
installer format that cannot place it where the run-time lookup looks, fails the build.

## At Run Time

```rust
let bytes = frust::assets::load("config/defaults.json")?;   // blocking
let bytes = frust::assets::load_async("images/logo.png").await?;
let keys = frust::assets::list()?;                           // sorted
```

| Call | Result |
|------|--------|
| `load(key)` | the bytes, read on the calling thread |
| `load_async(key)` | the bytes; on native targets it runs `load` on a blocking thread, so the reactive runtime must be up (it is under every shell) |
| `list()` | every key, sorted |
| `exists(key)` | whether the key is valid and listed; `false` when nothing is bundled |
| `path(key)` | a real file holding the asset |
| `dir(prefix)` | a real directory holding every asset under the prefix, laid out by key; a trailing `/` is optional and `""` is all assets |
| `stamp()` | the manifest's stamp |

`AssetError` is `#[non_exhaustive]`; match with a wildcard arm. Its variants are `NotBundled` (no
bundle or manifest found), `NotFound { key }` (the key or prefix is not bundled), `InvalidKey
{ key }`, `Unsupported { what }`, `Io { key, source }` and `Manifest { reason }`. A key is valid
when it is non-empty, does not start with `/`, holds no `\` or control character, and has no
empty, `.` or `..` component. A trailing `/` is accepted by `dir` only.

Assets work with the existing APIs through their bytes:

```rust
let image = frust::ImageSource::decode(&frust::assets::load("images/logo.png")?)?;
frust::register_app_fonts(frust::assets::load("fonts/Body.ttf")?);
```

The video player plugin takes a key directly: `VideoSource::Asset("clips/intro.mp4")` resolves the
declared key first and falls back to a file placed by hand in the platform project (Android and
Apple).

### Getting a Real Path

On iOS, macOS, Linux and Windows `path` and `dir` point straight into the bundle. On Android the
files live inside the APK, so the first request for a file (`path`) or prefix (`dir`) extracts
it into `<data dir>/frust_assets/<stamp>/files`, where `<data dir>` is `frust::paths::data_dir()`.
The extraction is kept across restarts, and an update that changes the stamp extracts again and
removes the older stamp directories. It doubles the storage of what was extracted, and each asset
is streamed to disk in 64 KiB chunks, its byte count checked against the manifest (a mismatch is an
`Io` error and leaves no file). `path` and `dir` block on the first request for a prefix, so call
them from a background task, never the UI thread; later calls for an extracted prefix are cheap.
`load` never extracts.

### Web

A page cannot read files synchronously, so `load`, `path` and `dir` are `Unsupported`. Use
`load_async`: its first call fetches and caches `manifest.txt`. Before that call `list` and
`stamp` return `Unsupported` and `exists` returns `false`; afterwards they answer from the cache.

## Build Behaviour

`frust-drive` stages the declared files before the platform tool runs, copying only files whose
size or modification time changed and deleting staged files no longer declared (a staged file gives
way to a directory of the same name), so Gradle and Xcode only package what is staged. A
build started from Android Studio or Xcode packages whatever the last `frust` run staged.

- **Android.** `frust build apk|appbundle` and `frust run -d <android>` stage into
  `build/android/assets/frust_assets`, which the app module's Gradle script adds to its assets
  source set.
- **iOS.** Every `xcodebuild` flow stages into `build/ios/bundle/<sdk>/frust_assets`, beside the
  staged frameworks; the Runner target's `Embed Frust bundle` phase copies it into `Runner.app`.
- **Desktop bundles.** `frust build macos|linux|windows` stages into the assembled bundle; see
  [signing-and-desktop-bundles.md](signing-and-desktop-bundles.md) for installers.
- **Web.** `frust build web` and `frust run -d web` stage into the artifact directory; see
  [web-build.md](web-build.md).
- **Desktop development runs.** `frust run` (plain and `--watch`), the terminal workbench and a hot
  session stage once per run into `build/desktop/run/frust_assets`, set `FRUST_ASSET_DIR` to it
  and compile in the opt-in `frust` feature `dev-asset-dir`. The variable is read only with that
  feature, only on macOS, Linux and Windows, and must be an absolute path; an empty or relative
  value is ignored. `frust build` and installers never add the feature, so a built or installed
  app ignores the variable, and a bare `cargo run` finds no bundle and gets `NotBundled`.
  Staging happens once per run: an edit to an asset during `--watch` shows on the next run, not on
  a relaunch or a hot patch. A `frust.toml` that cannot be parsed stops the run with the parse
  error. A hot session that cannot start falls back to a cold run that
  stages once first. The shared pattern, including the rebuild when the feature
  flips, is in [native-libraries.md](native-libraries.md) § Build Behaviour.

### The One-Time Project Hooks

Both hooks are in new apps. An app scaffolded earlier gets them from the first lane that needs
them (the CLI lanes and the terminal workbench's Android and iOS device runs, plain or hot), once
the app declares assets, with one printed line; assets are declared in `frust.toml` alone, so no
dependency graph is read.

- **iOS** needs the `Embed Frust bundle` script phase, which `frust build ios|ipa` and `frust run`
  on a simulator or device add to `ios/Runner.xcodeproj/project.pbxproj`. The phase is shared with
  [native-libraries.md](native-libraries.md) § The Xcode Embed Phase.
- **Android** needs two lines in `android/app/build.gradle.kts`, added by the Android lanes:
  `sourceSets.getByName("main").assets.srcDir("../../build/android/assets")` and
  `androidResources.ignoreAssetsPatterns += "!.*"`. The second keeps AAPT from dropping
  directories whose name starts with `_`, which declared assets may use. It also applies to the
  app's own `src/main/assets`: only names starting with a dot are ignored there now, and AAPT's
  other default ignores (such as `_*` directories, `*~` and `thumbs.db`) no longer apply.

Both have manual recipes in
[migrating-scaffolded-apps.md](../development/migrating-scaffolded-apps.md) for a project file the
edit cannot parse. The CLI stops on that error; the workbench prints it as a `warning:` line and
runs on without the hook.

## Limits

- No per-platform or per-flavor filters, no transformers, no resolution variants and no store
  asset packs: every declared file goes to every platform.
- The registered limits and their ids are in
  [cli-scaffolding.md](../limitations/cli-scaffolding.md): Android's extraction cost, the web's
  async-only reads, desktop runs staging once, and the Android ignore-pattern change.
