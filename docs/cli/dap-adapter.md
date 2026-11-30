# DAP Orchestration Library

The `frust-dap` protocol codec, loopback server, orchestration adapter, client registry and IDE
launch-config generation.

Owning crates: `frust-dap`

Read when: changing the DAP server, `OrchestrationAdapter`, `ide_config` generators, or the DAP
dependency set.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-dap::protocol` | Content-Length-framed JSON codec (10MB message cap, 4KB header-line cap) plus a `DapMessage`/`LaunchArguments`/`Capabilities` surface trimmed to orchestration-v1 — no breakpoint/stack/variable types |
| `frust-dap::server` | `serve_embedded`/`serve_tcp` — the loopback accept loop (4-client semaphore cap, `127.0.0.1`-only, hard-coded) binding `DEFAULT_DAP_PORT` (4849, a fixed default rather than an OS-assigned ephemeral one, so an editor's launch config can name it ahead of time) unless the embedder overrides it, plus the per-connection session state machine: `initialize` enforced first, a writer task stamps monotonic `seq`, the session itself emits only the `initialized` event (the adapter owns `output`/`exited`/`terminated`), and `on_disconnect` fires exactly once per connection so adapter teardown can assume idempotency. 30s pre-handshake timeout; no idle timeout by design. `serve_embedded(backend, registry, bind_port, ready, cancel)` is the direct counterpart of `frust_mcp::serve_embedded`, down to argument shape — it carries no `project_root` of its own, since the backend answers `SessionBackend::project_root()` live, per launch; the embedder's (`frust-tui`'s) `CancellationToken` stops the accept loop *and* every live session, each spawned under a child token |
| `frust-dap::clients` | `DapClientRegistry`/`DapClientEntry`/`DapClientGuard` — an RAII-tracked, `frust_mcp::ClientRegistry`-shaped record of connected editors. A guard is minted at accept (before a client has said who it is) and named once `initialize` arrives; `Drop` is the only disconnect signal, matching `frust-mcp`'s own guard discipline |
| `frust-dap::sanitize` | `console_safe` — replaces every control character (`char::is_control`) with U+FFFD before a client-supplied string reaches a rendered console: the ignored-`projectRoot` note and the client name/id the registry records, both destined for a raw-mode terminal an ANSI escape could otherwise repaint |
| `frust-dap::adapter` | `OrchestrationAdapter`, implementing the server's `DapAdapter` seam over the **host's own** `frust_mcp::SharedBackend` — one app per connection, launched from whatever directory `SessionBackend::project_root()` answers **at launch time** (no injected/cached root; a `None` answer refuses the launch in-band); a client's `launchArguments.projectRoot` is never honored (an ignored value is echoed back, sanitized, as a Debug Console note — see [LIMITATIONS.md](../LIMITATIONS.md) `dap-tcp-unauthenticated-v1`). `on_initialize` (sync) names the connection in the registry; a log-subscription pump forwards lines as `output` events, an exit watch turns a terminal session into `exited` then `terminated`; teardown stops only the app *this connection* launched, never the backend itself; also answers the `frustRestart`/`frustWidgetTree` custom requests |
| `frust-dap::ide_config` | Generates/merges the client-side DAP launch config an editor needs to attach: `detect_parent_ide` (nine `ParentIde` variants — VS Code family, Cursor, Zed, IntelliJ/Android Studio, Neovim, Emacs, Helix — sniffed from seven environment variables) plus one generator per IDE (`vscode`'s `launch.json`, shared by Neovim; `zed`'s `.zed/debug.json` naming a best-effort/**unverified** `"Delve"` adapter, mirroring fdemon; `emacs`'s `.frust/dap-emacs.el`; `helix`, which always reports `Skipped` — Helix has no spawnable-adapter transport this server can satisfy). `WriteMode` (`Refresh`, the dialog's explicit generate, which replaces an existing frust entry; `IfAbsent`, the automatic path, which leaves one already present untouched) decides how a generator treats an existing file; `run_generator` owns all file I/O so each generator stays a pure string-in/string-out function |

## Layer Dependencies

`frust-dap` is this unit's fourth tool surface, and — like `frust-tui` — depends on the `frust-mcp`
tooling crate itself, but the other way round from `frust-mcp`'s own reference implementation: it
consumes **`SessionBackend`**, not `SessionEngine`, so it supervises no sessions of its own and an
embedder's own supervisor (`frust-tui`'s) is what a launch actually drives. Its dependency set is
`frust-drive` + `frust-mcp` plus `tokio`/`tokio-util`/`serde`/`serde_json`/`log`/`thiserror` — no
`frust-devtools-protocol` (it never speaks the devtools wire directly; every widget-tree pull goes
through the backend) and no new external crate beyond the workspace's existing pins (`tokio` gains
only `rt`/`io-util`/`net`/`sync`/`macros`/`time` — no `rt-multi-thread` or `signal`, since the
runtime and the process's signal handling both belong to the embedder). Print-free contract:
`frust-dap` carries the strictest of the unit's three tripwires — a **zero** allowlist, the same
raw-mode-host-terminal reason `frust-drive`/`frust-mcp` carry, only stricter because it has no
stdout of its own at all to fall back on (see [REVIEW_FOCUS.md](../REVIEW_FOCUS.md)).

## Key Types

| Type | Purpose |
|------|---------|
| `DapAdapter` seam (`AdapterResponse`, `EventSender`) | The trait `frust-dap::server` defines and `OrchestrationAdapter` implements: per-request response shape plus the cloneable handle an adapter pushes `output`/`exited`/`terminated` events through |
| `DapClientRegistry` / `DapClientEntry` / `DapClientGuard` | The connected-editor registry `serve_embedded`'s caller reads to show who is attached, RAII-removed on disconnect |
| `ParentIde` / `IdeConfigResult` / `ConfigAction` | `frust-dap::ide_config`'s detected-or-overridden IDE, and the outcome of generating that IDE's DAP launch config (`Created`/`Updated`/`Skipped(reason)`) |
