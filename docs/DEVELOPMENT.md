# Frust - Development Guide

This is the shared index — prerequisites, build/run/test gates, benchmarks, instrumentation, the
version-pin *policy*, platform-support floors, known issues; the canonical test-tier, golden-image,
headless GPU and Android emulator runbook is `docs/TESTING.md`. Per-unit device gates, template
work, and the version-pin rows each unit owns live in its spoke (WIDGETS, NATIVE_WIDGETS and
DEVTOOLS have none — everything they need is here; AI's live in
[AI_ARCHITECTURE.md](AI_ARCHITECTURE.md)):

| Unit | Development spoke | Holds |
|------|-------------------|-------|
| CORE | [CORE_DEVELOPMENT.md](CORE_DEVELOPMENT.md) | `reactive_graph`/`any_spawner`/`tokio`, `clean-signals`, `accesskit` pins |
| RENDER | [RENDER_DEVELOPMENT.md](RENDER_DEVELOPMENT.md) | `wgpu`, `image`, `vello_common`/`glifo`, `vello_cpu`, `parley_engine`/`fontique`/`parlance` pins |
| SHELLS | [SHELLS_DEVELOPMENT.md](SHELLS_DEVELOPMENT.md) | deep-link and safe-area/keyboard/back manual tests; `muda`, `windows-sys` pins |
| PLUGINS | [PLUGINS_DEVELOPMENT.md](PLUGINS_DEVELOPMENT.md) | per-plugin manual tests (shared-preferences, secure-storage, camera, IAP, file dialogs, …); `ndk-context`, `objc2*`, CameraX, OpenIAP, `keyring-core`, `arboard` (shared with the desktop shell), `rfd`, `reqwest`/`rustls`/`webpki-roots` pins |
| CLI | [CLI_DEVELOPMENT.md](CLI_DEVELOPMENT.md) | template development; `notify` pin |
| TUI | [TUI_DEVELOPMENT.md](TUI_DEVELOPMENT.md) | `ratatui`/`crossterm`/`ansi-to-tui`, `toml_edit` pins |


Detail lives in topic files under `docs/development/`; each opens with its purpose, owning crates
and a "Read when" line. Read only the one your task touches.

## Prerequisites

- [build-and-environment.md](development/build-and-environment.md) — Rust, Android, iOS, web and database host prerequisites. Read when setting up a machine.

## Build

`cargo build --workspace --locked`; `--locked` always passes. Build output lands under `build/`.

- [build-and-environment.md](development/build-and-environment.md) — lockfile rule, dev-profile overrides, design-system features, Build Output Layout. Read when changing a profile or output path.

## Run

- [run-and-web.md](development/run-and-web.md) — manual visual gates, `frust run` per target, `--features`, TUI workbench. Read when running an app.

## Web

- [run-and-web.md](development/run-and-web.md) — `frust build web`, `frust run -d web`, the manual web gate (section Web). Read when targeting the browser.

## Dev Loop

- [dev-loop-and-release.md](development/dev-loop-and-release.md) — `frust run --watch` hot-patching and restart rules. Read when diagnosing a restart.

## Release Builds

- [dev-loop-and-release.md](development/dev-loop-and-release.md) — APK, bundle, iOS and clean command shapes (section Release Builds). Read when cutting a build.

## Test

```bash
cargo build --workspace --locked \
  && cargo test --workspace \
  && cargo clippy --workspace --all-targets -- -D warnings \
  && cargo fmt --check
```

- [test-gates.md](development/test-gates.md) — the verify gate, standalone-workspace chain, feature and CI gates. Read when verifying a change.
- [compile-and-manual-gates.md](development/compile-and-manual-gates.md) — Android, iOS, wasm, Windows, macOS, Linux compile gates; `--ignored` tests; per-unit device gates. Read when adding a platform crate.

## Instrumentation

- [instrumentation.md](development/instrumentation.md) — the shell and frame-path `FRUST_*` dials and the trace output (engine dials: RENDER_DEVELOPMENT.md). Read when tracing or switching a feature off.

## Version-Pin Policy

Pins are LAW: never bump one independently. Pin rows live with the owning unit (table of owners in the topic file).

- [version-pins.md](development/version-pins.md) — owner table and the rules binding every pin. Read when touching a dependency or lockfile.

## Platform-Support Policy

- [platform-support.md](development/platform-support.md) — floors per OS and why Android is 29. Read when adding a module or target.
- [migrating-scaffolded-apps.md](development/migrating-scaffolded-apps.md) — minSdk bump, `build/` layout and yanked-0.5.0 recipes. Read when upgrading an older app.

### Migrating an already-scaffolded app to the build/ layout

Recipe: [migrating-scaffolded-apps.md](development/migrating-scaffolded-apps.md).

## Known Issues

- [known-issues.md](development/known-issues.md) — emulator GPU, Simulator alignment clamp, `--define` drop, `DYLD_LIBRARY_PATH`, Windows Smart App Control blocking unsigned binaries, bitmap emoji. Read when chasing a host-specific failure.

## Website

Site source: [frust-rs/website](https://github.com/frust-rs/website), cloned at `apps/website`
(gitignored, never a submodule — see `.gitignore`). It's a Docusaurus site whose gates run in Docker
since this toolchain has no Node; `apps/website/CONTRIBUTING.md` is the canonical gate definition —
install (`pnpm install --frozen-lockfile`), typecheck (`pnpm typecheck`), lint (`pnpm lint`), and
build (`pnpm build`), each via `docker compose run --rm dev`. The production image is compose's
`web` service: `docker compose up --build web` (serves `:8080`; image
`ghcr.io/frust-rs/website:local`). Content is authored there and cites frust files at the SHA in its `SOURCE_REVISION` file;
`docs/` here stays contributor documentation under `DOC_POLICY.md` budgets and is not mirrored.
Brand assets: `docs/assets/branding/` (source of truth, copied by the site). API reference tree:
`scripts/api-docs.sh` (rustdoc for the root workspace). Widget preview PNGs:
`scripts/widget-snapshots.sh` (the `frust-testing` `widget-snapshots` CPU-oracle generator over
`examples/gallery`'s case registry — see `docs/TESTING.md`), rsynced into `static/preview/`.
