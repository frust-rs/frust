# Scaffolding, Manifest and App Identity

How `frust create` renders a project, the shared `frust.toml` reader, app identity resolution and
desktop icons.

Owning crates: `frust-drive`, `frust-cli`

Read when: changing `frust create`, a template, `frust.toml` parsing, identifier or flavor
resolution, or icon generation.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-drive::manifest` | The shared `frust.toml` reader (`[app]` — identity plus the optional `display-name`, `description` (the packager's description for every installer format, the `.deb` Description; blank is absent, line breaks become spaces) and the grammar-validated `version` and `build-number` — then `[android]`/`[ios]` (`identifier`), `[flavors.<name>]` (kept raw; `Manifest::flavor(name)` validates `app-id-suffix`/`app-name-suffix` for the selected flavor only), `[signing]`/`[desktop]`/`[macos]`/`[windows]`/`[linux]` (optional `maintainer` string `Name <email>` and `depends` array of Debian dependency strings, both for the `.deb`; empty entries and control characters are refused)/`[web]`/`[hotpatch]`, the `[[native-library]]` array (`name`, `package`, `profile`, `prebuilt`; unknown keys are errors — see [native-libraries.md](native-libraries.md)), the `[assets]` table (`include`, a list of project-relative files and `/`-terminated directories; unknown keys are errors — see [assets.md](assets.md)), `[macos]`'s `notarize` key gating Apple-notarization opt-in — see [LIMITATIONS.md](../LIMITATIONS.md)), replacing the duplicate deserialisers the Android/iOS run pipelines used to each carry |
| `frust-drive::identity` | `resolve(manifest, platform, flavor)` → `AppIdentity`: the application id / bundle identifier and, only when `[app] display-name` or a flavor `app-name-suffix` gives one, the display name a build must produce (`[android]`/`[ios]` `identifier` or the `org`/`name` derivation, plus a declared flavor's suffixes), with flags for whether the identifier is stated and the flavor declared. Pure; shared by `android_build`, `android_run`, `ios_build` and `ios_run`; see [CLI_DEVELOPMENT.md](../CLI_DEVELOPMENT.md) |
| `frust-drive::icons` | PNG → `.icns`/`.ico`/hicolor-tree pipeline for `[desktop] icon`; a rejected or missing source degrades to a typed note, never a build failure (`desktop_build` consumes it) |
| `frust-drive::scaffold` | Manifest-driven template rendering that produces a new Frust project tree (and, for `--deeplink-https-host`, the iOS associated-domains entitlement via the plugin entitlement writer); the template tree lives in-crate and is embedded into the published crate with `include_dir!` — an app from `crates/frust-drive/templates/app/` (`TemplateContext`), or, under `--design-system`, a design-system crate from `crates/frust-drive/templates/design-system/` (`DesignSystemContext`, a strict field subset). The framework dependency is a `FrustDependency`: `Registry { version }` by default (the CLI's own version — the generated manifest reads `frust = { package = "frust-ui", version = "<version>" }` beside `frust-material` (plus `clean-signals-frust` under `--arch clean-signals`) at that version), or, under `--frust-path <checkout>` (the framework-development mode), `Path`/`PathPackage` rendering `frust = { package = "frust-ui", path = "<checkout>/crates/frust" }`. The facade is published as `frust-ui` and imported as `frust` because crates.io `frust` belongs to another project ([lloydmeta/frunk#258](https://github.com/lloydmeta/frunk/issues/258)); `resolve_frust_checkout` accepts a checkout whose facade package is named `frust-ui` or the older `frust` and renders the matched name. `frust create` always writes the `frust = { package = "frust-ui", .. }` key; an existing app may key the facade differently (see `frust-drive::facade_key`). A path is rendered portable forward-slash (`host_path::to_portable_string`) so a Windows checkout's `Cargo.toml` stays parseable. The renderer keeps a template's trailing newline (minijinja `keep_trailing_newline`); each app template declares a `frust-debug` feature (`frust/perf-trace`, `frust/devtools`, `frust/hotpatch`) that frust never passes, so the debug-only crates are pinned in `Cargo.lock` |

## Data Flow

- `create`: CLI args convert into `frust-drive::scaffold::generate`, which renders the embedded
  `crates/frust-drive/templates/app/` tree against a `TemplateContext` — a pure file-write, no
  `ProcessRunner` involved — then `platform_wiring::sync` writes the Android/iOS wiring (one `cargo
  metadata` run, which downloads the frust crates on first use in registry mode, so the network is
  needed once; `--no-sync`, `cli::CreatePlatformArgs`, defers the step to the next `frust
  run`/`frust build`). `--frust-path <checkout>` selects path mode: a relative value is resolved
  against the invoking directory (`resolve_frust_checkout`; an unreadable current directory is
  `FrustPathError::NoCurrentDir`) and written into the new project's `Cargo.toml` relative to the
  project directory (`FrustCheckout::manifest_path`, absolute when the two share no root); an
  absolute value is written as given. The plugin dependency paths derive from it, folded lexically
  (`frust_plugins_dir`). `--deeplink-https-host <HOST>` (a bare DNS name, validated and lower-cased;
  allowed without `--deeplink-scheme`) adds a second Android intent filter with `autoVerify` for
  `https` + host and, when iOS is scaffolded, writes `ios/Runner/Runner.entitlements` with
  `applinks:` and `webcredentials:` entries and `CODE_SIGN_ENTITLEMENTS` on the Runner
  configurations; scaffold calls the plugin entitlement writer's replace variant for this (a
  scaffold-to-plugin edge inside `frust-drive`), so `--overwrite` with another host rewrites it. The
  association files (`assetlinks.json`, `apple-app-site-association`) are the app owner's to host.
  The rendered app depends on `frust-material` and calls `frust_material::install()` from
  `app!(setup = { .. })`, so a freshly scaffolded app is Material-themed by default — swapping to
  Glyph or Cupertino is a manifest+setup-call edit the template's own comments walk through (see
  [PLUGINS_ARCHITECTURE.md](../PLUGINS_ARCHITECTURE.md)'s Design-System Plugins). `create
  --design-system` takes a separate path (`generate_design_system` / `DesignSystemContext`)
  rendering `crates/frust-drive/templates/design-system/` instead — a plain library crate with no
  platform manifest, so `--deeplink-scheme`/`--deeplink-host`/`--deeplink-https-host`/`--arch` are
  rejected outright rather than silently ignored; its README documents that the three built-ins are
  sibling plugin crates, not `frust` cargo features, so there is no "never re-enable a catalog
  feature" rule left to state — a design-system crate cannot turn one on by existing. The rendered
  app also ships a `.cargo/config.toml` (a verbatim `template_manifest.json` entry) holding the
  Android link flags, whose `[target.*]` tables match the repository root's copy and are kept so by
  `profile_sync` (only the template has `[build] target-dir = "build/rust"`) — a generated project
  sits outside any checkout, and with it beyond the reach of the root file Cargo would otherwise
  have merged in (see [build-and-environment.md](../development/build-and-environment.md)). The
  Android template's manifest names the app-owned `@style/FrustAppTheme` on both the application and
  the activity; `res/values/themes.xml` defines it over the platform
  `android:Theme.Material.NoActionBar`, and it is the one style a plugin's theme-parent edit
  touches.

## Key Types

| Type | Purpose |
|------|---------|
| `TemplateContext` | Render/path substitution variables for `frust create`'s scaffold |
| `Manifest` / `SigningSection` / `SigningEnv` | Parsed `frust.toml` shape (`[app]` with optional `display-name`/`version`/`build-number`, `[android]`/`[ios]`/`[flavors.<name>]`/`[signing]`/`[signing.env]`/`[desktop]`/`[macos]`/`[windows]`/`[linux]`/`[web]`/`[hotpatch]`) shared by every pipeline that reads the manifest |
