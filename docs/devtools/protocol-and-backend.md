# Wire Protocol, Backend Trait and Service

The NDJSON JSON-RPC wire types, the `DevtoolsBackend` seam a shell implements, the in-app service
and the tool-side client.

Owning crates: `frust-devtools-protocol`, `frust-devtools`, `frust-shell-common`, `frust-drive`

Read when: changing a wire type, a `Method`, `DevtoolsBackend`, `Service`, the token module or
`DevtoolsClient`.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-devtools-protocol` | NDJSON JSON-RPC 2.0 wire types: `Request`/`Response`/`Notification`/`Incoming`, the typed v1 `Method` set with per-method param/result structs, `encode_line`/`decode_line` framing, `HandshakeParams`/`RpcError::UNAUTHORIZED`, and `format_discovery_line`/`parse_discovery_line -> Discovery` — the single source of truth for the discovery-line and handshake-token contract both sides use. `redact_discovery_token(line) -> Cow<str>` masks a discovery line's token (borrowing, no allocation, when there is none to redact) for any caller that must retain the line itself rather than just the parsed `Discovery`. The hot-patch methods (`hotpatch_info`, `patch_chunk`, `apply_patch`) are capability-gated on `Capability::HotPatch`; `ApplyPatchParams::file` is the only filesystem path any wire type carries |
| `frust-devtools::backend` | `DevtoolsBackend` trait a shell implements (`widget_tree`, `widget_props`, `metrics_snapshot`, `inject_tap`/`inject_scroll`/`inject_text`, `screenshot` defaulting to `NotSupported`; under the `hotpatch` feature `hotpatch_info`, `patch_chunk` (decodes one chunk's base64), `patch_file` (the checked read of a hand-off file) and `apply_patch`, each defaulting to a refusal), plus `AppInfo` and `BackendError` |
| `frust-devtools::service` | `Service::start`/`ServiceHandle`: binds `127.0.0.1:0`, owns a small internal current-thread tokio runtime, logs the discovery line (with token), and exposes `publish_frame_stats` (bounded, drop-oldest, never blocks the caller) |
| `frust-devtools::token` | Mints the per-process handshake token from the OS CSPRNG (`/dev/urandom` on unix, `BCryptGenRandom` on Windows), with a documented non-cryptographic fallback when that fails, and reports the source (`TokenSource`) the hot-patch gate reads |
| `frust-devtools::{server,dispatch,frame_stats,hop}` | The accept loop (rejects any pre-`handshake` method without a valid token), request→backend-call dispatch, the frame-stats broadcast bus, and the backend-thread hop that carries every backend call through one 1s-timeout channel round trip. `dispatch` also owns the per-connection `patch_chunk` reassembly and the hot-patch lane (see Data Flow) |
| `frust-shell-common::devtools` (feature `devtools`) | The shell-side `DevtoolsBackend` implementation: maps `RenderRoot::inspect()` output into protocol types, hops backend calls to each shell's UI thread, and drives service start/pump/frame-stats publish. Under `hotpatch` it offers `HotPatch` and applies a patch through `frust-hotpatch`, answering after the next frame each shell reports through `frame_submitted` |
| `frust-drive::devtools_client` | The tool-side client: blocking `std::net::TcpStream` request/response plus a frame-stats subscription, token-aware `connect`/`handshake`, the hot-patch calls (`hotpatch_info`, `upload_patch` over `patch_chunks`, `upload_table` over `table_chunk`, `apply_patch`; chunk uploads are pipelined, up to four requests in flight; a request line over the cap fails as `RequestTooLarge` before sending), `adb_forward_ephemeral`/`adb_forward_remove` for Android, and discovery-line parsing reused from the protocol leaf |

## Key Types

| Type | Purpose |
|------|---------|
| `Method` / `Request` / `Response` / `Notification` / `Incoming` | The typed v1 NDJSON JSON-RPC message set and framing discriminator (`frust-devtools-protocol`) |
| `Discovery` / `HandshakeParams` / `RpcError::UNAUTHORIZED` | Auth wire types: the parsed discovery line (port + optional token), the client's handshake token, and the rejection code for any method sent before a valid token (`frust-devtools-protocol`); `redact_discovery_token` masks the token in a retained raw line without needing to parse it |
| `WidgetTreeDump` / `WidgetNode` / `WidgetProps` | The wire shape of an inspected widget tree and one widget's props |
| `DevtoolsBackend` | The trait a shell implements to answer every devtools request; the seam decoupling the service from `frust-core` |
| `Service` / `ServiceHandle` / `ServiceConfig` | The framework-side server: start/stop, `publish_frame_stats`, its 1s backend-call timeout, and (`ServiceConfig::require_token`, `ServiceHandle::token()`) the per-process auth token |
| `DevtoolsUi` | `frust-shell-common`'s per-shell view the hop's per-frame `pump` drains against |
| `DevtoolsClient` | `frust-drive`'s blocking tool-side client: `connect(addr, timeout, token)`, typed requests including `screenshot`/`capabilities` and the hot-patch calls, a `subscribe_frame_stats` receiver, and `DevtoolsRpcError`/`is_unauthorized`/`is_not_supported`/`is_method_not_found` for rejection detection. Shared by `frust-tui` and `frust-mcp` (see [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)) |
