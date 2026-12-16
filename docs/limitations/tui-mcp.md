# Limitations: TUI and MCP server

The terminal workbench and the MCP server.

### `tui-devtools-desktop-metrics-unavailable` — system-metrics sampling never starts on desktop or iOS

**Observed**: `frust-tui`'s DevTools System/Network tabs, and `frust-mcp`'s `metrics` tool, sample
process metrics for Android sessions only. `frust-drive::process::StreamHandle` never exposes a
spawned child's pid, and extending it is out of scope for either feature, so a desktop or iOS
session's identity (`MetricsIdentity` in `frust-tui`; `SessionSnapshot::metrics_sampling` in `frust-mcp`)
never resolves past "not Android" — `frust-tui`'s tabs render a permanent "sampling unavailable"
state, and `frust-mcp`'s `metrics` tool reports `system.available: false` with a reason, never a
zeroed reading, for the life of the session.

**Applies to**: desktop and iOS sessions in the DevTools System/Network tabs and in `frust-mcp`
sessions. Android sessions are unaffected — their identity resolves from lines the session's own
log already carries (`Launching {pkg}…` / `Streaming logs (pid {pid})`).

**Why accepted**: threading a pid out of `StreamHandle` is a `frust-drive` process-plumbing change
unrelated to the System/Network tabs feature itself; deferred as a named follow-up rather than
folded in here.

**Evidence**: `crates/frust-tui/src/engine/devtools.rs`'s `MetricsIdentity` doc (desktop honesty
note); `crates/frust-mcp/src/engine/metrics.rs`'s module doc ("Android only, and why");
desktop/iOS sampling is unavailable because the pid is not exposed.

### `mcp-server-unauthenticated-v1` — the MCP server has no authentication beyond the loopback bind

**Observed**: `frust-mcp` binds `127.0.0.1` only and relies on rmcp's default Host-header guard
against DNS rebinding and an Origin allowlist that accepts a browser page on a loopback http origin of any port and refuses one on any other origin, but
the MCP protocol layer itself has no login, token, or capability check — any local process that can
reach the port can list, launch, drive, and stop sessions of the server's configured project. There
is no per-call project override: that argument was removed
after review, so a session can never be pointed at an arbitrary filesystem path.

**Applies to**: every `frust-mcp` session, on every platform.

**Why accepted**: a deliberate v1 stance matched to the threat model of a
loopback developer tool: the bind is not reachable off-host, and the devtools handshake token
still protects the app-side service itself. Server-side auth (e.g. a bearer token) is a named
follow-up, not a v1 requirement.

**Evidence**: `crates/frust-mcp/src/config.rs`'s `McpConfig` doc comment (bind address is never
configurable); `crates/frust-mcp/src/server.rs`'s `serve_embedded` (the `allowed_hosts`/`allowed_origins` comment and
the `with_allowed_origins` call);
`crates/frust-mcp/src/engine.rs`'s `run_app` doc comment (no per-call project override).

### `mcp-no-headless-entry-point` — the MCP server has no headless/CI entry point

**Observed**: `frust-cli`'s `mcp` subcommand (and its `frust-drive`→`frust-mcp` dependency) was
removed; `frust_mcp::run`/`serve_embedded` remain library-only entry points, with `frust-tui`'s
embedded server as their only caller in this repo. Reaching an MCP server therefore means starting
an interactive `frust-tui` session and toggling its server on — there is no way to run one headless,
so CI or a remote/headless automation pipeline cannot attach an MCP agent to a Frust app.

**Applies to**: any workflow wanting MCP access to a Frust app outside an interactive `frust-tui`
session.

**Why accepted**: the v1 design chose one session world — the workbench is the single source of
truth for what is running, and a second headless engine driving the same project would either
diverge from it or race it. A standalone headless mode is a named follow-up, not a v1 requirement.

**Evidence**: `crates/frust-cli/src/commands/mod.rs` and `Cargo.toml` carry no `mcp` command or
`frust-mcp` dependency; `crates/frust-mcp/src/lib.rs`'s `run`/`serve_embedded` are `pub` with no
binary consumer in this repo besides `crates/frust-tui/src/engine/mod.rs` (its
`frust_mcp::serve_embedded` spawn).

### `mcp-embedded-client-registry-coarse` — connected-MCP-client tracking is coarse and can go stale

**Observed**: `frust-mcp`'s `ClientRegistry` (the TUI's MCP panel reads it live) tracks only
a count (a sessionless 2026-07-28 request is one transient entry for the life of the request), a
mint-order opaque `id`, and a connect time per session — no client name, version, or capabilities.
Disconnection has exactly one signal: the per-session `ClientGuard`'s `Drop`, fired
when rmcp tears the session down. The Streamable-HTTP transport exposes nothing lower-level to
build a better signal from, so a client that vanishes without a clean teardown (a killed process, a
network drop rmcp doesn't notice) leaves its entry — and the panel showing it as connected — until
the server itself stops.

**Applies to**: `frust-mcp`'s `ClientRegistry` in both `serve` and `serve_embedded` modes; the TUI's
MCP panel client list.

**Why accepted**: the transport offers no better signal to build on. Per-client name/version display is a named follow-up, gated on confirming rmcp actually exposes an
`Implementation` the registry could read.

**Evidence**: `crates/frust-mcp/src/clients.rs` module doc ("the guard's Drop is consequently the
*only* disconnect signal this crate has... a documented limitation, not a bug to chase here");
`crates/frust-tui/src/ui/views/mcp/mod.rs`.

### `mcp-embedded-devtools-unavailable` — embedded-mode driving/diagnosis tools needing a devtools client are always refused

**Observed**: `frust-tui`'s `TuiSessionBackend` (the embedded server's `SessionBackend`) always
reports a session's `devtools_client` as absent — the devtools socket lives inside
`supervise::DevtoolsBridge`'s own thread inside the workbench, with no shareable handle to give an
MCP tool call. Every driving tool (`tap`/`scroll`/`enter_text`) and every diagnosis tool needing a
live devtools request (`widget_tree`/`widget_props`/`find_widgets`; `screenshot`'s devtools-first
path) returns a typed in-band refusal rather than attempting the call. Tools reading data the
workbench already retains (`app_logs`, `list_sessions`, `run_app`/`stop_app`/`restart_app`,
`performance`, `metrics`) are unaffected.

**Applies to**: every MCP session run through `frust-tui`'s embedded server — not the standalone
`SessionEngine` backend, which owns its devtools connection directly.

**Why accepted**: handing the tool layer a foreign thread's socket would need its own lock/hop
protocol, or a second connection to the same app's devtools service; neither exists yet, and an
honest refusal is the interim contract rather than a silent no-op or an invented reading. Session
snapshots still report `devtools_port` deliberately (an agent may want it for its own tooling) —
this is safe because the retained log ring redacts the discovery line's handshake token at the push
edge (`SessionView::push_line_at`), so the token needed to actually use that port is unobtainable
via `app_logs`; only the port number itself is exposed.

**Evidence**: `crates/frust-tui/src/supervise/mcp_backend.rs` module doc ("What this backend
deliberately cannot do", `DEVTOOLS_OWNED_BY_WORKBENCH`); `crates/frust-tui/tests/mcp_embedded.rs`'s
`devtools_backed_tools_report_the_embedded_mode_refusal` test.

### `tui-device-stop-app-termination-residual` — a device session's OS-level app termination is best-effort and physical-iOS-absent

**Observed**: stopping a device session's stream (the user's stop keypress, or MCP's `stop_app`/
`restart_app`) also dispatches a best-effort OS-level app termination on a tracked detached thread
— `adb shell am force-stop <package>` on Android, `xcrun simctl terminate <udid> <bundle_id>` on an
iOS Simulator. A physical iOS device has no termination call at all: `TerminationTarget` has no
variant for it (`devicectl` app termination is not implemented), so its stop remains stream-only —
the workbench's own view of the session goes to `Killed`/`Exited`, but the app itself is left
running on the device until the user closes it by hand.

**Applies to**: `frust-tui`'s `Supervisor` for every device session; physical-iOS sessions
specifically for the missing termination call.

**Why accepted**: `am force-stop`/`simctl terminate` cover the two platforms with a straightforward
CLI termination path; `devicectl`'s physical-device app-termination surface is a separate,
unresearched integration and a physical iOS device was already the workbench's least-verified
target (see `devtools-ios-physical-forward-deferred`). The termination call is best-effort by design
on every platform it exists for — a device that has gone away or an app that already exited are
normal outcomes of a stop, not failures to report.

**Evidence**: `crates/frust-tui/src/supervise/supervisor.rs`'s `TerminationTarget` enum and module
doc ("Stopping the app" section); `stopping_an_android_session_force_stops_the_app`,
`stopping_an_ios_simulator_session_terminates_the_app` tests in the same file.

### `tui-mcp-sessions-tab-uncapped` — session tabs have no automatic cap, and an evicted MCP record's tab stays until closed by hand

**Observed**: `frust-tui`'s `AppState::sessions` map — one entry per session tab — has no automatic
eviction: a tab, finished or killed, stays parked until a user closes it (`X`, the palette's "Close
tab" or the tab's context menu; closing a live session stops it first). MCP-driven growth is bounded
one layer down: `supervise::mcp_backend::McpSessionRecords` caps its own retained launch records at
`MCP_RECORD_CAP` (oldest-terminal evicted first, live never evicted) and `run_app`/`restart_app`
refuse once that cap of live MCP sessions is reached — but the *tab* an evicted record backed is not
removed with it, so it stays in the UI, un-restartable, until closed by hand: `restart_app` on its id
reports `EmbeddedError::NoSuchSession`, diverging from `frust-mcp`'s own reference `SessionEngine`,
which evicts its terminal-session record and its tab-equivalent state together. A keyboard restart
(`R` / palette 'Restart session') of such a tab surfaces a Warn toast ('no launch record for this
session — relaunch it with o'). `runner::apply_effect` reconciles `McpSessionRecords` with the engine
after every `update()` (`observe`/`mark_closed`), so a record whose tab was closed or replaced by a
restart counts as finished and is evictable.

**Applies to**: `frust-tui`'s `AppState::sessions` for the whole session lifetime; the MCP-launched
subset's *record* (not tab) is capped as described above.

**Why accepted**: closing a tab a user might still want to scroll back through is a UX decision, not
a memory-safety one, so nothing closes one automatically. Growth in the human-driven case is bounded
by how many sessions a person opens in one sitting, and the records-layer cap covers the unattended
MCP path.

**Evidence**: `crates/frust-tui/src/engine/update.rs`'s `close_tab`;
`crates/frust-tui/src/supervise/mcp_backend.rs` module doc ("What this backend deliberately cannot
do" — "An evicted MCP record's tab still exists"); `McpSessionRecords::retain_bounded`;
`run_app_refuses_bookkeeping_free_once_the_cap_of_live_sessions_is_reached` test.

### `tui-widget-tree-refusal-code-loss` — an embedded `widget_tree` failure loses its original error code

**Observed**: `TuiSessionBackend::fetch_widget_tree` classifies a pull failure into
`TreeRefusal::Unavailable` (a typed `NOT_SUPPORTED`) or `TreeRefusal::Failed(String)` — and the
latter is built from `supervise::DevtoolsBridge`'s already-stringified error
(`engine::InspectorEvent::Failed`), so the *original* devtools error code (e.g. `unauthorized`) is
not recoverable by the time it reaches the trait method. A pull that failed because the app's
devtools token went stale arrives as plain prose rather than the classified error a caller reading
`devtools_client` directly would get — `frust-dap`'s `frustWidgetTree` request sees the narrowed
version when the host is `frust-tui`'s embedded backend (`frust-mcp`'s own `widget_tree` tool never
reaches `fetch_widget_tree`: it asks `devtools_client` and gets the embedded-mode refusal, see
`mcp-embedded-devtools-unavailable`).

**Applies to**: `fetch_widget_tree` calls served through `frust-tui`'s embedded `TuiSessionBackend`
only — the standalone `frust_mcp::SessionEngine` backend returns the original typed
`DevtoolsRpcError` and is unaffected.

**Why accepted**: the bridge's own event channel (`InspectorEvent`) is string-typed by the time it
crosses from `DevtoolsBridge`'s thread into engine state — reclassifying it would mean carrying a
richer error type across that channel, a larger change than reading it back out again. The source
itself records this as "a real narrowing, recorded rather than papered over by guessing a code back
from the text," not an oversight.

**Evidence**: `crates/frust-tui/src/supervise/mcp_backend.rs`'s `TreeRefusal::Failed` doc comment.

### `tui-dap-enabled-file-only` — `[dap].enabled` has no dialog control

**Observed**: `engine::persist::DapPrefs::enabled` ("start the server on every launch, IDE or not")
is fully read and written through `tui.toml`'s `[dap]` table, but the DAP settings dialog exposes no
control for it — only `auto_start_in_ide`, `auto_configure_ide`, `port`, and `ide_override` are
editable from the dialog (`engine::dap_settings::DapFocus` has no variant for it). A user who wants
the server always on, not just when a parent IDE is detected, must hand-edit the config file.

**Applies to**: the DAP settings dialog only; `enabled` is otherwise fully functional — loaded at
startup and consulted in the `enabled || (auto_start_in_ide && detected)` auto-start check.

**Why accepted**: documented as deliberate in the source itself — `enabled` targets an
always-on user already comfortable editing `tui.toml` directly, while the dialog's own
`auto_start_in_ide`/`auto_configure_ide` pair covers the common IDE-detected case a dialog control
would otherwise duplicate.

**Evidence**: `crates/frust-tui/src/engine/persist.rs`'s `save_dap_enabled` doc comment ("The
dialog exposes no control for it"); `crates/frust-tui/src/engine/dap_settings.rs`'s `DapFocus`
(no `Enabled` variant).

### `tui-physical-ios-app-death-undetected` — a physical iOS device session can outlive the app it is watching

**Observed**: `frust-tui` detects neither the app being stopped from the workbench nor the app dying
on the device for a physical-iOS session. Android gets a liveness prober (`spawn_liveness_prober`)
that asks `adb ... pidof` every `LIVENESS_PROBE_INTERVAL`, closing the session with `APP_GONE_NOTE`
after `LIVENESS_STRIKES` consecutive misses; the iOS Simulator needs no prober because its
`simctl launch --console-pty` bridge exits when the app does, because its console pipe is bound to the app process. A
physical iOS device has neither: `TerminationTarget` has no variant for it (`devicectl` exposes no
app-termination call this crate uses), so a workbench-initiated stop is stream-only, and no prober
exists for it because `devicectl`'s console behavior on app death is unverified on real hardware — a
physical-iOS session can therefore linger as `Running` after the app is gone until the user closes
its tab by hand.

**Applies to**: `frust-tui`'s `Supervisor` for a device session whose `TerminationTarget` is a
physical iOS device (the Simulator and Android targets are both covered as described above).

**Why accepted**: a prober needs a signal to poll, and `devicectl`'s behavior on app death has not
been measured on real hardware — building one on a guess risks a false "gone" on a device that is
still running fine. This is the same least-verified-target gap `devtools-ios-physical-forward-
deferred` and `tui-device-stop-app-termination-residual` already record for physical iOS. This entry
would be removed once a verified `devicectl` console-exit behavior (or a real-hardware process-list
probe) lands and a prober or termination call can be built on it.

**Evidence**: `crates/frust-tui/src/supervise/supervisor.rs`'s module doc ("Detecting the app dying
(Android liveness prober)" and the physical-iOS paragraph that follows it), `spawn_liveness_prober`/
`probe_liveness`/`TerminationTarget`.

### `tui-clipboard-osc52-terminal-support` — an SSH/headless copy depends on the terminal's own OSC 52 support

**Observed**: the workbench picks its clipboard backend once at startup (`clipboard::detect`): the
OS clipboard (`arboard`) when a display server is reachable, an OSC 52 escape sequence over SSH or on
a headless tty, and disabled (with a startup warning) when neither applies; `FRUST_TUI_CLIPBOARD=
system|osc52|off` overrides the detection. Over SSH the copy therefore relies entirely on the
terminal emulator relaying OSC 52 — tmux needs `set -g set-clipboard on`, iTerm2 needs Preferences →
General → Selection → "Applications in terminal may access clipboard", and GNU screen only accepts
the sequence DCS-wrapped (`write_osc52`'s `screen` chunking). A terminal that does not implement OSC
52 at all drops the copy silently — there is no error path back to the workbench, since the escape
sequence is fire-and-forget to stdout.

**Applies to**: every `y`/"Copy selection", `v`→`y` line-selection copy, and context-menu "Copy line"
/"Copy artifact path(s)" action running in `ClipboardMode::Osc52` (SSH sessions and headless ttys
under `ClipboardMode::Auto`).

**Why accepted**: OSC 52 is the only clipboard channel that can reach a local machine from inside a
remote SSH session at all — there is no local display server to hand `arboard` — so the alternative
to "silently ignored by an unsupporting terminal" is no remote-copy capability whatsoever. No removal
is planned: this is a property of the terminal the user chose, not something `frust-tui` can detect
or work around from inside the pty.

**Evidence**: `crates/frust-tui/src/clipboard.rs`'s module doc, `ClipboardMode`/`detect`/`write`/
`write_osc52`.
