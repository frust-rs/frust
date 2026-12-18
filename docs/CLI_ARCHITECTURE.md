# Frust - CLI Architecture

## Overview

CLI is the standalone `frust` command-line tool, the drive library behind it, and the MCP tooling
crate that exposes the same driving/diagnosis surface to AI agents. `frust-cli` ships the single
`frust` binary, which is also the TUI's front door: bare `frust` in an interactive terminal opens
the TUI workbench, and the explicit `tui` subcommand does the same. `frust-cli` is a thin `clap`
front-end with exactly one subcommand handler per command; `frust-drive` is the framework-free
library doing the actual work — scaffolding new Frust projects, validating the local toolchain,
discovering devices, and driving the Android/iOS run/build/clean pipelines. `frust-drive` has no
`clap` dependency so it can be shared as-is with `frust-tui` and `frust-mcp`; none of the three
depends on any framework crate — this unit drives Frust apps, it does not consume the framework.

`frust-mcp` is an MCP (Model Context Protocol) tooling crate: a session-supervision seam
(`SessionBackend`) plus 16 tools (session lifecycle, driving, diagnosis) exposed over the Streamable
HTTP transport, so an AI agent can launch, inspect, and drive a Frust app. `frust-cli` carries
no *direct* dependency on it and has no `mcp` subcommand — `frust-mcp` has no headless/CI entry
point in this unit. Its sole consumer for the MCP protocol itself is `frust-tui`, which embeds an
MCP server over its own sessions (see [TUI_ARCHITECTURE.md](TUI_ARCHITECTURE.md)); `SessionEngine`,
this crate's own `SessionBackend` implementation, is retained as the reference/test backend the
crate's own test suite drives.

`frust-dap` is this unit's fourth tool surface, but — unlike `frust-mcp` — it has **no standalone
process of its own**: there is no `frust dap` subcommand. It is a DAP (Debug Adapter Protocol)
launch-orchestration library `frust-tui` embeds and serves over loopback TCP from inside the
workbench (see [TUI_ARCHITECTURE.md](TUI_ARCHITECTURE.md)'s Embedded DAP Surface), letting an IDE
(VS Code + `editors/vscode-frust`, or any DAP-speaking client) drive the same session an editor's
user is looking at in the terminal. Stepping — breakpoints, stack, variables — is deliberately
absent: ruling D6 delegates that to native lldb tooling instead of reimplementing a debugger.
Reusing the host's own `frust_mcp::SessionBackend` — never a `SessionEngine` of its own — is what
makes an editor and the workbench's UI drive the same app sessions (see Layer Dependencies below).

See [ARCHITECTURE.md](ARCHITECTURE.md) for how CLI relates to the other units.

The unit is documented as this index plus topic files in `docs/cli/`. Each topic file opens with
its purpose, owning crates and a "Read when" line; read only the one your task touches.

## Module Structure

Each module is a row in the Module Structure section of the topic file for its subject:

- [cli-front-end.md](cli/cli-front-end.md) — `frust-cli::commands`, `process`, `interrupt`. Read when changing a handler or the process seam.
- [scaffold-and-manifest.md](cli/scaffold-and-manifest.md) — `manifest`, `identity`, `icons`, `scaffold`. Read when changing `frust create` or `frust.toml`.
- [doctor-and-package-resolution.md](cli/doctor-and-package-resolution.md) — `packages`, `platform_wiring`, `host_path`, `doctor`, `devices`, `facade_key`. Read when changing toolchain checks or package location.
- [android-ios-pipelines.md](cli/android-ios-pipelines.md) — `build_info`, `lock_refresh`, `devtools_client`, `metrics`, Android/iOS pipelines, `desktop_run`, `build_dirs`, `clean`. Read when changing `run`/`build`.
- [signing-and-desktop-bundles.md](cli/signing-and-desktop-bundles.md) — `desktop_build` and `desktop_build::contributions`. Read when changing bundles, installers or signing.
- [web-build.md](cli/web-build.md) — `web_build`, `web_build::serve`. Read when changing the browser tier.
- [native-libraries.md](cli/native-libraries.md) — `native_libs`, `project_wiring`, `frust::paths::native_library`. Read when changing how a native dynamic library is declared, staged, packaged or loaded.
- [assets.md](cli/assets.md) — `assets`, `frust::assets`. Read when changing how asset files are declared, staged, packaged or read.
- [hot-patch.md](cli/hot-patch.md) — `hotpatch` (capture, replay, gates, link, devices) and `hotpatch::session`. Read when changing hot patching.
- [plugins.md](cli/plugins.md) — `plugin`, `plugin::{catalog, manifest, pending}`, `packages` (graph). Read when changing the plugin registry.
- [mcp-server.md](cli/mcp-server.md) — `frust-mcp::{config, backend, clients, server, handler, engine, tools}`. Read when changing the MCP crate.
- [dap-adapter.md](cli/dap-adapter.md) — `frust-dap::{protocol, server, clients, sanitize, adapter, ide_config}`. Read when changing the DAP crate.

## Layer Dependencies

Each paragraph sits in the Layer Dependencies section of the topic file for its subject:

- [cli-front-end.md](cli/cli-front-end.md) — the `clap`/`frust-drive` charter, the `frust-tui` hand-off, `frust-drive` library dependencies, print-free and `ProcessRunner` contracts.
- [mcp-server.md](cli/mcp-server.md) — `frust-mcp` dependency surface and trust model.
- [dap-adapter.md](cli/dap-adapter.md) — `frust-dap` dependency surface and print-free tripwire.

## Data Flow

Each flow is a bullet in the Data Flow section of the topic file that owns its subject:

- [cli-front-end.md](cli/cli-front-end.md) — hot-patch wrapper check, `Cli` parsing and the TTY-gated default, the `tui` hand-off.
- [scaffold-and-manifest.md](cli/scaffold-and-manifest.md) — `create`, `--frust-path`, `--deeplink-https-host`, `--design-system`.
- [doctor-and-package-resolution.md](cli/doctor-and-package-resolution.md) — `doctor` and `devices`.
- [android-ios-pipelines.md](cli/android-ios-pipelines.md) — `run`/`build` and the `--features` passthrough.
- [signing-and-desktop-bundles.md](cli/signing-and-desktop-bundles.md) — `build macos|windows|linux` and `build --release` (Android signing).
- [web-build.md](cli/web-build.md) — `build web` and `run -d web`.
- [hot-patch.md](cli/hot-patch.md) — `run --watch`.
- [plugins.md](cli/plugins.md) — plugin list, sync and add, and every `Contribution` variant.

## Key Types

Each type is a row in the Key Types section of the topic file that owns its subject; search
`docs/cli/` for the type name. `ProcessRunner`, `Cli`/`Command`: `cli-front-end`; `BuildInfo`,
`BuildFlags`: `android-ios-pipelines`; `HotSession`: `hot-patch`; `PluginSpec`: `plugins`;
`SessionBackend`: `mcp-server`; the `Dap*` and `ParentIde` types: `dap-adapter`.
