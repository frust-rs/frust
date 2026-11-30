# Embedded MCP Surface

The `TuiSessionBackend` that serves `frust-mcp` over the workbench's own sessions, the shared
restart contract and the server lifecycle state.

Owning crates: `frust-tui`, `frust-mcp`

Read when: changing `supervise::mcp_backend`, the MCP panel, `MCP_RECORD_CAP`, the restart guard, or
the embedded server start and stop.

## Embedded MCP Surface

`supervise::mcp_backend::TuiSessionBackend` implements `frust-mcp`'s `SessionBackend` over the
workbench's own `Supervisor` — one session world, two front ends: an MCP agent drives the exact
sessions the user sees, not a second headless engine. Each trait method posts an `McpCommand` onto
the engine's channel and blocks on a reply the runner sends back (a bounded 5s deadline degrades to
a typed `WorkbenchUnreachable` error rather than hanging an agent). Shapes with no honest workbench
equivalent are reported as explicit absences, never invented values: a session's `devtools_client`
is always `None` (the connection lives inside `DevtoolsBridge`'s own thread, so a tool needing the
client handle directly gets a typed refusal — the workbench owns that socket). `fetch_widget_tree`
is the one exception: it *is* answerable in embedded mode, by routing the pull through the
workbench's own bridge instead (`PendingWidgetTrees`, above) rather than exposing the client itself
— so both an MCP agent's `widget_tree` tool and a DAP client's `frustWidgetTree` request work
despite `devtools_client` reporting none. Ad-hoc and physical-iOS sessions are omitted from the MCP
session list (no `RunTarget` variant fits them); net metrics stay `None`. MCP-launched session
records are bounded at `MCP_RECORD_CAP` (mirroring `frust-mcp`'s own `TERMINAL_SESSION_CAP`, 32),
oldest-terminal evicted first and a live session never evicted. `run_app` checks the launch guard
(below) first: a live session already on this project root and target — started by hand or by a
previous agent call — refuses with a typed `EmbeddedError::AlreadyRunning`, checked *before* the
`MCP_RECORD_CAP` cap; only once that passes does the cap itself refuse with
`EmbeddedError::TooManySessions`. Neither refusal runs any bookkeeping, so a refusal can never
itself grow `AppState::sessions` (see [LIMITATIONS.md](../LIMITATIONS.md)); `restart_app` exempts
only the one session it is replacing from both checks, so a 1-for-1 relaunch is never refused by its
own predecessor while any other live session on that target still blocks it.

The same guard/stop/relaunch contract now has three callers: MCP's `restart_app`, DAP's
`frustRestart`, and the workbench's own keyboard `R` / palette 'Restart session' row (an app
session's `Message::RestartSession` → `Effect::RestartSession`, enacted by `runner`) —
`supervise::mcp_backend`'s `restart_app` doc comment cross-references the keyboard path as the
contract's other caller. `R` restarts only a session with a launch target; on an ad-hoc build/clean
tab it keeps its other job, `RefreshDevices` (the palette's 'Refresh devices' row carries the `R`
hint only when no app session is active). Unlike the two tooling callers, the keyboard path also
owns tab lifecycle: the replaced tab is marked `close_on_exit` (removed once its terminal event
lands, the same as `CloseTab`) or removed immediately if already terminal, and the relaunch
registers as its own tab and becomes the active one (`AppState::focus_next_registered`). The
keyboard path applies only the shared `live_session_for_excluding` duplicate guard; it has no cap of
its own — MCP keeps its `MCP_RECORD_CAP` check, and the keyboard's own `o` launches are uncapped
too. `runner::apply_effect` reconciles `McpSessionRecords` with the engine after every `update()`
(`observe` marks every record with a current tab; a restart's replaced record is also
`mark_closed`), so a record whose tab was registered and later removed counts terminal and is
evictable, while a launch not yet registered stays live (see [LIMITATIONS.md](../LIMITATIONS.md)'s
`no-hot-reload-restart-is-a-rebuild` for what a restart does and does not preserve, and
`tui-mcp-sessions-tab-uncapped` for the eviction race this reconciliation closes).

`AppState::mcp` holds the running server's handle (`None` = stopped); `mcp_panel_open`/`mcp_error`
back the MCP panel (§B13) and its retained failure reason. `Engine::start_mcp`/`stop_mcp` bind or
cancel a `frust_mcp::serve_embedded` task against a `ClientRegistry`; `Effect::StartMcpServer`/
`StopMcpServer` are how `update()` requests that (the handle is a live resource the pure core cannot
construct). Each `start_mcp` mints a monotonic **generation**, stamped on the handle and on both of
the server's reports (`McpListening`/`McpStopped`); `update()` applies a report only when its
generation names the currently-installed server, since a stopping server's task outlives the handle
drop (dropping its `CancellationToken` does not itself cancel an already-scheduled task) and an
ungated late report could otherwise clobber a successor. The MCP panel and the sidebar ACTIONS row
(`M` toggles the server; `m` opens the panel; `s` inside the panel toggles it) read the
connected-client list live off the registry at render time — nothing messages the engine when a
client connects or disconnects — so `AppState::animating()` keeps the redraw tick alive while the
panel is open.

## Key Types

| Type | Purpose |
|------|---------|
| `TuiSessionBackend` | `supervise::mcp_backend`'s `frust_mcp::SessionBackend` implementation over the workbench's own `Supervisor` — the one seam both the embedded MCP server and the embedded DAP server drive the workbench through |
| `McpServerHandle` / `McpStatus` | The running embedded server's cancel/registry handle (`AppState::mcp`), carrying the generation its `McpListening`/`McpStopped` reports are gated against, and the status (`Stopped`/`Starting`/`Listening{port, clients}`) it and the panel read; a `Stopped` status paired with `AppState::mcp_error` is the panel's failed state |
