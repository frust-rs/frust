# Frust - DEVTOOLS Architecture

## Overview

DEVTOOLS is the framework's in-app debug service and its wire protocol — the Frust analogue of the
Flutter/Dart VM service: a running app hosts a small local server that external tooling
(`frust-drive`/`frust-tui`) connects to for widget-tree inspection, frame-stats streaming, and input
injection. Two crates split the two sides of the wire: `frust-devtools-protocol` is the sanctioned,
dependency-free leaf both sides share; `frust-devtools` is the framework-side service a shell hosts.
Tooling and framework never depend on each other — they meet only at the protocol leaf.

See [ARCHITECTURE.md](ARCHITECTURE.md) for how DEVTOOLS relates to the other units.

The unit is documented as this index plus topic files in `docs/devtools/`. Each topic file opens
with its purpose, owning crates and a "Read when" line; read only the one your task touches.

## Module Structure

- [protocol-and-backend.md](devtools/protocol-and-backend.md) — `frust-devtools-protocol`, `frust-devtools::{backend, service, token, server, dispatch, frame_stats, hop}`, `frust-shell-common::devtools`, `frust-drive::devtools_client`. Read when changing the wire or the service.

## Layer Dependencies

- [isolation-and-trust.md](devtools/isolation-and-trust.md) — the protocol-leaf charter, framework-side isolation, the tooling side, the trust model and the bind-failure line. Read when changing a dependency or the handshake.

## Data Flow

- [runtime-flows.md](devtools/runtime-flows.md) — discovery, request/response, the UI-thread hop, frame stats and the build-mode funnel. Read when changing how a request reaches the app.
- [hot-patch-lane.md](devtools/hot-patch-lane.md) — the hot-patch flow. Read when changing patch upload or apply.

## Key Types

- [protocol-and-backend.md](devtools/protocol-and-backend.md) — the protocol, backend, service and client types.
- [hot-patch-lane.md](devtools/hot-patch-lane.md) — `HotpatchInfo`, `PatchChunkParams`, `ApplyPatchParams`, `JumpTableWire`, `PatchFile`, `PatchOutcome`.

## See Also

- [ARCHITECTURE.md](ARCHITECTURE.md) — root index, tooling-isolation charter
- [SHELLS_ARCHITECTURE.md](SHELLS_ARCHITECTURE.md) — the shell-side hop and frame pipeline it plugs into
- [CLI_ARCHITECTURE.md](CLI_ARCHITECTURE.md) — the tool-side client's crate boundary
