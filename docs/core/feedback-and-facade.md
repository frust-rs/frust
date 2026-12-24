# Haptic Feedback Seam and the Facade

The `feedback` haptic seam, the `frust` facade entry surface and its glue modules, and
`frust-paths` and `frust-assets`.

Owning crates: `frust-core`, `frust`, `frust-paths`, `frust-assets`

Read when: changing `frust::app!`, `frust::authoring`, `frust::testing`, `frust::paths`,
`RouteObserver` or `set_haptic_sink`.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-paths::lib` | Per-platform data/cache-dir resolution (including a macOS legacy-XDG read-through fallback and an Android install slot the Android shell fills from `Context.getFilesDir()`/`getCacheDir()` at `nativeInitPlatform`) and an atomic-write helper for desktop and mobile shells; `temp_dir` (a directory for files the app removes itself) and `available_bytes(path)` (bytes still writable on that volume); `data_dir`/`cache_dir`/`atomic_write`/`temp_dir`/`available_bytes` reach apps as `frust::paths` |
| `frust-assets::lib` | Run-time reads of the asset files the `frust` tool bundles, by key (`load`, `list`, `exists`, `path`, `dir`, `stamp`; `AssetError`); a leaf whose only `frust-*` dependency is `frust-paths`. The file backend serves iOS and desktop, the Android backend reads the APK through the asset manager the shell installs at `nativeInitPlatform` (`install_android_asset_manager`) and extracts under `data_dir()` for `path`/`dir`, and the web backend fetches beside the page. Reaches apps as `frust::assets`, whose `load_async` runs `load` through `spawn_blocking` on native targets; layout and API are in [assets.md](../cli/assets.md). The facade forwards the opt-in features `dev-asset-dir` and (for `frust-paths`) `dev-native-library-dir`, which only the `frust` tool enables, for development runs |
| `frust::lib` (facade) | Curates core/widgets/theme/reactive/shells into one flat API via `app!`/`run`/`Component`, plus `frust::authoring` — the widget-authoring vocabulary (trait lifecycle, child/event plumbing, geometry) an app needs to implement its own `View`/`Widget` pair without a direct dependency on `frust-core`/`frust-scene`/`frust-text`/`kurbo`/`peniko`, and `frust::paths` (the platform data/cache dirs, atomic write, `temp_dir` and `available_bytes`). The facade-only `test-support` feature (enabled from `[dev-dependencies]`) exposes `frust::testing`: `Tester`, a retained headless driver over the app's own state (the `frust-reactive` `test-support` virtual clock, `install_virtual_clock`/`advance`, driven by `pump`; scripted pointers; semantics finders), `Tester::repaint` (the headless paint-only frame), and the one-shot helpers `semantics_of` / `scene_of` / `scene_of_with`; a recorded `BackdropBlur` count is an upper bound on what counts toward the backdrop cap. The feature also forwards `frust-core/test-support` (`PaintCtx::for_test`), so an out-of-tree crate can test `Widget::semantics` and `paint`. With the `gpu` feature, `app!(Root, gpu_features = { .. }, ..)` (first key, combinable with `setup`/`desktop`) requests optional device features: desktop in the generated `main` before the run, web first in the state factory, Android/iOS through the `@pre_init` prefix of `android_app!`/`ios_app!` evaluated before shell init |

## Layer Dependencies

`frust-scene` exposes only `kurbo`/`peniko` types in its public API; this is the CORE side of the
scene-layer purity boundary enforced against `frust-render` (see
[ARCHITECTURE.md](../ARCHITECTURE.md)). `frust-paths` is consumed by shells, plugins and (through
the facade's `paths` module) apps; its leaf charter and cross-unit callers are in the index. On
macOS, `data_dir()`/`cache_dir()` resolve under `~/Library` (XDG vars never override it) and read
through, never migrating, to the legacy XDG location when only it holds the app's `app_stem()`
directory; `plugins/database` and the desktop pipeline cache use
`legacy_data_dir()`/`legacy_cache_dir()` for their own file-level read-through (only the database
site has run against a real `~/Library`). On Android they resolve the slot the shell installs at
`nativeInitPlatform` (`install_android_dirs`, first-wins, absolute paths only), answer `None` before
it and never consult `HOME`/`XDG_*`. The facade's dependency on WIDGETS and SHELLS crates is the
facade/plugin boundary described in the index; CORE itself never depends on either.

## Data Flow

- The `feedback` module is the haptic seam: a `#[non_exhaustive]` `HapticFeedback` vocabulary
  (`Selection`, `Light`, `Medium`, `Heavy`, `Success`, `Warning`, `Error`), a `HapticSink` fn
  pointer installed with the last-wins `set_haptic_sink`, and `perform_haptic()` (a no-op without a
  sink; `haptic_sink_installed()` probes). Core never links a platform plugin: the app wires one
  (see [PLUGINS_ARCHITECTURE.md](../PLUGINS_ARCHITECTURE.md)). Re-exported flat from the facade and
  `frust::authoring`.

- The `frust` facade re-exports core/widgets/theme/reactive as one flat API, bridging widgets and
  reactive via its own glue modules so neither depends on the other — e.g. `router_glue`'s
  `RouteObserver`, a `Copy`/`Send`/`Sync` reactive face over `frust-widgets`' signal-free
  route-state publish (`NavigatorView::on_route_change`), reachable via `provide_context` and
  attached with `.observe(view)`; `RouterDeepLinks::routes()` hands out the one wired to its own
  router.

## Key Types

| Type | Purpose |
|------|---------|
| `App` / `app!` / `run` / `Component` | The facade's canonical entry surface binding a root `Component` to all platforms |
| `RouteObserver` | Facade-level reactive face over a navigator's published route stack — see Data Flow |
