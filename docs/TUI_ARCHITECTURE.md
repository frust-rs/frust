# Frust - TUI Architecture

## Overview

TUI is `frust-tui`, a mouse-first `ratatui` TEA (The Elm Architecture) terminal workbench for
driving Frust app projects — scaffold/build/run/doctor/clean as supervised sessions across
desktop/Android/iOS. It is a library with no binary of its own, consumed by `frust-cli` (bare
`frust` in an interactive terminal, or the explicit `tui` subcommand); it depends on `frust-drive` +
`frust-devtools-protocol` + `frust-mcp` + `frust-dap`, with zero dependency on any framework
rendering crate, mirroring `frust-cli`'s tooling-isolation charter (see
[ARCHITECTURE.md](ARCHITECTURE.md)'s Cross-Unit Layer Dependencies — tooling may depend on the
`frust-mcp` tooling crate). The workbench can embed an MCP server and/or a DAP server over its own
sessions — an AI agent and an IDE's debugger each drive the exact sessions a human sees in the
terminal, and both embeds are optional, off by default, and independently toggled.

See [ARCHITECTURE.md](ARCHITECTURE.md) for how TUI relates to the other units.

The unit is documented as this index plus topic files in `docs/tui/`. Each topic file opens with
its purpose, owning crates and a "Read when" line; read only the one your task touches.

## Module Structure

Each module is a row in the Module Structure section of the topic file for its subject:

- [tea-core-and-ui.md](tui/tea-core-and-ui.md) — `engine`, `ui`, `runner`, `lib.rs`. Read when changing the model, a view or the event loop.
- [supervision-and-sessions.md](tui/supervision-and-sessions.md) — `supervise` (progress, bridges, `mcp_backend`, `session_feeds`, `dap_server`, `watch`). Read when changing session supervision.

## Layer Dependencies

- [tea-core-and-ui.md](tui/tea-core-and-ui.md) — crate dependencies, the TEA layering contract, `Theme`. Read when adding a dependency or moving logic between layers.

## Embedded MCP Surface

- [embedded-mcp.md](tui/embedded-mcp.md) — `TuiSessionBackend`, the shared restart contract, server state and generations. Read when changing the embedded MCP server.
- [hot-patch-watch.md](tui/hot-patch-watch.md) — Watch, hot-patch effects and hot-session launch. Read when changing `W`, `r`, `R` or `HotSessions`.

## Embedded DAP Surface

- [embedded-dap.md](tui/embedded-dap.md) — the DAP server over the same backend, settings dialog, auto-start and IDE config. Read when changing the embedded DAP server.

## Data Flow

Each flow is a bullet in the Data Flow section of the topic file that owns its subject:

- [tea-core-and-ui.md](tui/tea-core-and-ui.md) — terminal input to `Message` to `Effect` to repaint.
- [supervision-and-sessions.md](tui/supervision-and-sessions.md) — session lifecycle, clean session, launch guard, quit, tab closing, build sessions.
- [session-log-view.md](tui/session-log-view.md) — follow-tail, line selection, copy, clipboard, build-phase labels, log styling, perf, DevTools.
- [project-workflows.md](tui/project-workflows.md) — recent projects, bootstrap/doctor, scaffold, add-plugin (built-in plugins plus those a project dependency declares).

## Key Types

Each type is a row in the Key Types section of the topic file that owns its subject; search
`docs/tui/` for the type name. Model and rendering types: `tea-core-and-ui`; session types:
`supervision-and-sessions`; MCP and DAP handles: `embedded-mcp`, `embedded-dap`; log and DevTools
types: `session-log-view`.
