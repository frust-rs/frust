# Devtools Runtime Flows

Discovery, request and response, the UI-thread hop, the frame-stats bus and the build-mode funnel
that decides what compiles in.

Owning crates: `frust-devtools`, `frust-shell-common`, `frust-drive`

Read when: changing discovery-line handling, request dispatch, how a shell hops to its UI thread,
frame-stats publishing, or which build modes enable devtools.

## Data Flow

- **Discovery.** The service logs one line via `format_discovery_line(port, token)` on start
  (`DISCOVERY_PREFIX`, via `log::info!`); tooling recovers both via `parse_discovery_line ->
  Discovery { port, token }` (a substring match tolerant of timestamp/tag prefixes — the same module
  formats and parses, so the two sides can never drift; `token` is `None` for an auth-off server or
  a build predating the token). Android/iOS device access additionally routes through
  `frust-drive`'s `adb_forward_ephemeral`/`adb_forward_remove` (Android) to map a device-loopback
  port to a host-loopback one; iOS physical-device forwarding is not implemented in v1 (simulator
  and desktop connect directly over localhost) — see [LIMITATIONS.md](../LIMITATIONS.md). A caller
  that retains a captured discovery line rather than just the parsed `Discovery` redacts it with
  `redact_discovery_token` first, so the handshake token can never be read back out of stored logs:
  `frust-mcp::engine`'s session log ring (see [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)) and
  `frust-tui`'s own `SessionView::push_line_at` (see [TUI_ARCHITECTURE.md](../TUI_ARCHITECTURE.md))
  both redact at the ring's push edge, so a stored line — surfaced verbatim by the log view or by
  MCP's `app_logs` tool alike — never carries the token past that point.

- **Request/response.** A client connects over TCP, sends one NDJSON `Request` per line; the service
  decodes it, dispatches to the typed `Method`, and calls the corresponding `DevtoolsBackend` method
  on a dedicated backend thread (one call at a time, in arrival order), capped by a 1s timeout that
  returns an error response to the client rather than blocking it indefinitely. `handshake` bypasses
  the backend entirely, answered from state captured at startup, so a client can always identify
  even a wedged app.

- **The UI-thread hop.** Most backend calls need live app state, which only the UI thread owns.
  `frust-shell-common::devtools`'s `DevtoolsBackend` implementation pushes a request onto a
  process-wide queue and blocks on a reply channel; each shell drains that queue once per frame
  through its own hop mechanism — desktop wakes via its winit `EventLoopProxy`, Android and iOS have
  no wake and instead pump the queue at the top of every frame tick (their display loop already runs
  continuously while resumed). An injected tap/scroll/text event is dispatched through each shell's
  real input path (never called directly against widget code), so it passes the same hit-testing,
  capture, and focus routing real input does; a mobile shell also marks the event as having occurred
  so its frame gate cannot skip the frame that should show its effect. Injected text is a key press
  followed at once by its release, since the wire has no key-down/up pair; an injected tap or scroll
  carries no modifiers of its own and reads whatever chord the shell last pushed.

- **Frame stats.** `FrameStats::record`'s existing per-frame hook publishes to the devtools
  broadcast bus *ahead of* the `perf::enabled()` gate — subscribing to devtools frame stats is its
  own opt-in, independent of `FRUST_TRACE` (see [CODE_STANDARDS.md](../CODE_STANDARDS.md)). The bus
  is bounded and drop-oldest on every hop it crosses (service → client, and again in `frust-drive`'s
  client-side relay), so a slow subscriber never blocks the frame thread and only ever loses
  the *oldest* unread sample.

- **Build-mode funnel.** `BuildMode::cargo_features()` (`frust-drive::build_info`) selects
  `["frust/perf-trace", "frust/devtools"]` for Debug and Profile, `["lean"]` for Release; a Debug
  hot session alone adds `frust/hotpatch` (`session_cargo_features`), so the CLI never compiles the
  hot-patch path into a Profile or Release build; an app that enables `frust/hotpatch` itself still
  compiles it, and `service::hot_patch_gate`'s debug-build condition strips `HotPatch` at runtime.
  See [DEVELOPMENT.md](../DEVELOPMENT.md) and [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md).
