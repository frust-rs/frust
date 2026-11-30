# Embedded DAP Surface

How `frust-dap` runs over the workbench's own backend, the DAP settings dialog and its persisted
preferences, auto-start and IDE auto-configuration.

Owning crates: `frust-tui`, `frust-dap`

Read when: changing the DAP settings dialog, `[dap]` persistence, auto-start, IDE config writing, or
`session_feeds`.

## Embedded DAP Surface

`frust_dap::serve_embedded` runs over the **same** `TuiSessionBackend` and the **same** `Supervisor`
the embedded MCP server drives — one shared backend, handed to both — so a debug session an IDE
launches and a session the user launches by hand are indistinguishable to the workbench once
running, and stopping one from either side stops the app, never the other front end. Two of
`frust-dap`'s three `SessionBackend`-only methods are what make this possible without a second
supervision layer (the third, `project_root`, is a live field read needing none):
`subscribe_session_events` is served from `supervise::session_feeds`' `SessionSubscribers` (seeded
from a session's retained log, then kept live as `crate::runner` replays each `Message::Session`
transition's new lines and, on the session's end, its terminal state as a `SessionEvent::Exited`);
`fetch_widget_tree` is served **live** through the workbench's own `DevtoolsBridge` connection via
`PendingWidgetTrees`, with the bridge's own 3s per-request timeout comfortably inside
`mcp_backend`'s 5s `REPLY_DEADLINE` so a live pull always lands before the caller's own deadline
would fire.

`Engine::start_dap`/`stop_dap` and `AppState::dap` (`DapServerHandle`/`DapStatus`) mirror
`start_mcp`/`stop_mcp`/`AppState::mcp` exactly, including the monotonic **generation** tag
(`next_dap_generation`, a separate counter from MCP's) that gates `DapListening`/`DapStopped`
reports against a stopping server's late arrival, and the client registry
(`frust_dap::DapClientRegistry`) the DAP settings dialog and sidebar read live at render time.
`ActiveModal::DapSettings` (key `D`; `s` inside the dialog toggles the server, `g` generates the IDE
config, `Esc` closes) is backed by `engine::dap_settings::DapSettings` — loaded once at startup from
the persisted `[dap]` table (`enabled`, `auto_start_in_ide`, `auto_configure_ide`, `port`,
`ide_override`, `intro_seen`) in `~/.config/frust/tui.toml`, not created and dropped with the
dialog, so two effects fire whether or not anyone ever opens it: at startup, `Message::DapAutoStart`
starts the server when `enabled || (auto_start_in_ide && a parent IDE is detected)`; and, with
`auto_configure_ide` on (default), `frust_dap::ide_config` writes the detected/overridden IDE's DAP
launch config automatically at two points — every workbench app launch (one write per distinct
project root among the launched sessions, batched after `Effect::LaunchSessions`) and, on a fresh
server bind, for the active session's project alone — always in `WriteMode::IfAbsent`, which leaves
a file that already carries the frust entry untouched rather than rewriting it. Only the dialog's
own `g` (`WriteMode::Refresh`) replaces an existing entry, e.g. after the bound port changes;
sessions launched through the embedded MCP/DAP backend (`supervise::mcp_backend`) never trigger this
automatic write, since the client that launched them already has a config to connect with. That
auto-start is **gated once per install**: the first `DapAutoStart` that would otherwise have bound
silently instead opens this dialog carrying a one-time notice (`DapSettings::intro_port`/
`intro_notice`) naming the port, starts nothing itself, and persists `intro_seen = true` immediately
— so the notice is spent even if the user quits without acting, and on that run only the dialog's
own Start action binds a listener. Every later launch is the silent auto-start the defaults ask for.
`intro_seen` is burned only when the gate actually fires, so an install whose early launches are
outside an IDE still gets the notice on its first launch inside one (see
[LIMITATIONS.md](../LIMITATIONS.md)'s `dap-tcp-unauthenticated-v1` for why this asymmetry with MCP —
which has no auto-start path at all — is disclosed rather than removed). `start_dap` refuses (a
retained reason, no server started) when no project is open in the workbench, since a debug launch
needs a directory to build from. Once running, the server needs no restart across a project switch:
`TuiSessionBackend::project_root` answers live from the workbench's current state, so each launch
builds from whichever project is open *at that moment*, not whichever was open when the server
started.

## Key Types

| Type | Purpose |
|------|---------|
| `DapServerHandle` / `DapStatus` | The DAP server's own cancel/registry handle (`AppState::dap`) and status, shaped identically to `McpServerHandle`/`McpStatus` — same generation-gating discipline, same `Stopped`/`Starting`/`Listening{port, clients}` shape |
| `SessionSubscribers` / `PendingWidgetTrees` | `supervise::session_feeds`'s two deferred-answer registries backing `TuiSessionBackend`'s DAP-only methods: live `SessionEventFeed` senders replayed from each session transition, and in-flight `frustWidgetTree` pulls awaiting the devtools bridge's own reply |
| `DapSettings` / `DapFocus` / `DapPrefs` | The DAP settings dialog's model (`engine::dap_settings`) and its persisted backing (`engine::persist`'s `[dap]` table: `enabled`/`auto_start_in_ide`/`auto_configure_ide`/`port`/`ide_override`/`intro_seen`) — loaded once at startup, consulted for auto-start and auto-configure whether or not the dialog is ever opened; `intro_seen` is the one-time first-run auto-start notice's spent flag |
