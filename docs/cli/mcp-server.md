# MCP Tooling Crate

The `frust-mcp` session seam, Streamable HTTP server, session engine and the 16 agent-facing tools.

Owning crates: `frust-mcp`

Read when: changing `SessionBackend`, the MCP server or its trust model, `SessionEngine`, or a tool.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-mcp::config` | `McpConfig` — port (`DEFAULT_MCP_PORT` 4848; `0` lets the OS assign an ephemeral one); bind address is hard-coded to `127.0.0.1`, never configurable |
| `frust-mcp::backend` | `SessionBackend` — the sync trait (fourteen methods) the tool layer drives via `Arc<dyn SessionBackend>` (`SharedBackend`). Sync by charter: no `async-trait`, so the async/blocking bridge (`spawn_blocking`) lives in the tool layer, not the trait. `SessionEngine` is this crate's own implementation; an embedder (`frust-tui`) supplies its own instead. `stop_app`/`restart_app`'s "Blocking" describes how long the *call* takes to return, not what has finished when it does — an implementer may treat a stop as a request, with the best-effort OS-level app termination still in flight. The last three methods carry default implementations that refuse honestly rather than forcing every embedder to implement them: `subscribe_session_events` (`None`; a push feed of log lines plus the session's end, `frust-dap`'s log-pump consumer), `fetch_widget_tree` (a typed not-supported error; one widget-tree dump for a backend whose devtools connection it does not expose), and `project_root` (`None`; the directory the *next* `run_app` would build from, read live rather than cached or injected — `frust-dap`'s launch path calls it per launch and refuses in-band on `None`). `SessionEventFeed::channel()` and the paired `SessionEventSink` are the public sending half an embedder builds its own feed from |
| `frust-mcp::clients` | `ClientRegistry`/`ClientEntry`/`ClientGuard` — an RAII-tracked count of connected MCP clients (opaque id, connect time) for `serve_embedded`'s caller to read. A guard's `Drop` is the only disconnect signal available (rmcp exposes none), so a client that vanishes without a clean teardown lingers in the registry until the server stops |
| `frust-mcp::server` | Binds `rmcp`'s `StreamableHttpService` at `/mcp` behind an `axum` router, speaking protocols 2024-11-05 through 2025-11-25 through stateful sessions (`Mcp-Session-Id`; unknown id 404, non-`initialize` request without a session 400; a request without a version header counts as 2025-03-26) and 2026-07-28 sessionless (no handshake or session id, each request runs its own handler and is one transient registry entry). rmcp's `allowed_hosts` Host-header guard stays at its loopback-only default, and an Origin allowlist (`http://127.0.0.1:*`, `http://localhost:*`, `http://[::1]:*`: any loopback http origin, any port) answers any other Origin 403; a request with no Origin passes. `serve` builds a fresh backend/registry and runs until cancelled; `serve_embedded(backend, registry, bind_port, ready, cancel)` is the runtime-toggled entry point an embedder starts and stops repeatedly against its own long-lived `ClientRegistry`. Logs the one endpoint line (`frust-mcp listening on http://127.0.0.1:<PORT>/mcp`) via `log::info!` once listening — `frust-mcp` is print-free, see Layer Dependencies below |
| `frust-mcp::handler` | `McpHandler` — the `ToolRouter`/`#[tool]` registrations for all 16 tools, holding an `Arc<dyn SessionBackend>` rather than a concrete engine. Dispatch is thin: each tool body forwards straight into `tools`, so tool logic is unit-tested without the rmcp stack |
| `frust-mcp::engine` | `SessionEngine` — launches and supervises app sessions (desktop/Android/iOS Simulator) headlessly; `run_app` returns a `SessionId` immediately, with a launch that can't even spawn landing as `SessionState::Failed` (a device launch's failure otherwise arrives minutes later). Retains a 10,000-line log ring (with the devtools handshake token redacted before it ever enters the ring — see [DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md)) and a 600-sample frame-stats ring per session, plus up to `TERMINAL_SESSION_CAP` (32) terminal sessions' worth of history — oldest-terminal eviction on insert, a live session is never evicted. Connects the in-app devtools service the same way `frust-drive::devtools_client`'s callers do: discovery-line parsing, `adb_forward_ephemeral`, handshake token. System-metrics sampling is Android-only (`StreamHandle` exposes no pid on desktop/iOS, so `SessionState::Exited` also carries a success flag rather than a real exit code). Teardown joins a session's threads with a bounded 5s wait, then detaches; `shutdown()` itself now joins every detached teardown before returning, so a stop is provably complete rather than possibly still killing in the background. iOS-Simulator teardown issues `simctl terminate <udid> <bundle_id>`, mirroring the Android `am force-stop` — the same lesson `frust-tui`'s own teardown carries. `subscribe_session_events` (the `SessionBackend` implementation) adds a bounded (4096-line), single-subscriber push feed over the same redacted ring — seeded then live under the ring's own lock, with in-band `[frust] <N> log line(s) dropped (…)` loss markers on overflow, and a terminal `Exited` event closing the feed when the session ends — `frust-dap`'s log pump is its consumer |
| `frust-mcp::tools` | The agent-facing surface, in three families over the backend: session (`list_devices`/`list_sessions`/`run_app`/`stop_app`/`restart_app`/`app_logs`), driving (`find_widgets`/`tap`/`scroll`/`enter_text`/`widget_props`), diagnosis (`widget_tree`/`performance`/`metrics`/`screenshot`) — plus `ping`. A tool taking `session_id` resolves it: explicit id, else the sole live session, else the sole session that ever ran, else an ambiguity error — reported differently for the two cases (several *live* sessions want a `session_id`; several *ended* ones mean nothing is running at all), since a dead session is never counted as running. `find_widgets` and a query-targeted `tap` fetch the widget tree exactly once and filter/resolve locally, never polling the app to "settle" a query. `screenshot` tries the app's own devtools capability first, falls back to `adb screencap` on Android, and refuses outright on desktop/iOS Simulator. `performance`/`metrics` report "unavailable" with a reason, never a zeroed reading, when there is nothing to report. Failures come back as in-band `ToolError`s (with candidate/session lists for disambiguation), not protocol errors |

## Layer Dependencies

`frust-mcp` is this unit's third tool surface, not reachable through `frust-cli` on its own. It is
async, unlike `frust-drive`, and owns no runtime of its own — `serve`/`serve_embedded` run on
whatever runtime the caller (a standalone binary, or `frust-tui`'s own runtime) drives them from;
every call it makes into `frust-drive` goes through `tokio::task::spawn_blocking`, never a runtime
worker directly. Its own dependency surface is `frust-drive` + `frust-devtools-protocol` (the same
sanctioned leaf) plus `rmcp`/`axum`/`tokio`/`tokio-util`/`base64`/`serde`/`log` — never
`frust-devtools`, never a framework crate, not even as a dev-dependency (the tooling-isolation rule
this widens is [ARCHITECTURE.md](../ARCHITECTURE.md)'s). Trust model: bound to `127.0.0.1` only,
guarded by rmcp's default Host-header check and an Origin allowlist (a page on any loopback http
origin is accepted; any other Origin gets 403), with **no MCP-level authentication** — any local
process that can reach the port can connect and drive apps through it, a deliberate v1 stance ported
from fdemon-pro (the devtools handshake token still protects the app-side service itself; see
[DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md)).

## Key Types

| Type | Purpose |
|------|---------|
| `SessionBackend` (`frust-mcp`) | The fourteen-method sync trait both `frust-mcp`'s tools and `frust-dap`'s adapter drive via `Arc<dyn SessionBackend>` — an embedder's own supervisor implements it once, for both |
