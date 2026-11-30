# Supervision, Session Lifecycle and Tab Management

The supervise layer over `frust-drive`, the session lifecycle, the launch guard, quit and tab-close
paths and build sessions.

Owning crates: `frust-tui`, `frust-drive`

Read when: changing `Supervisor`, a session launch or stop, the launch guard, tab closing, the quit
dialog, or the metrics and liveness helpers.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `supervise` | Session-supervision layer over `frust-drive`: drives per-session build/run lifecycles and bridges process output into engine messages. `supervise::progress` is a pure, side-effect-free build-phase-label extractor over streamed output lines, called from the drain path. `supervise::devtools_bridge`/`supervise::metrics_bridge` are DevTools' impure half, one thread per session each: the former owns a blocking devtools-protocol connection (token handshake, coalesced frame-stats, on-demand widget-tree/props pulls, `adb forward` on Android — see [DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md)); the latter is a local `frust-drive::metrics` sampler with no build-feature gate, started once a session's Android identity resolves rather than once a discovery line lands. A device session's `stop` additionally dispatches a best-effort OS-level app termination (`adb shell am force-stop` / `simctl terminate`) on a tracked detached thread the supervisor bounded-joins from `stop_all`/`Drop` — shared by the user's stop keypress and MCP's/DAP's `stop_app`/`restart_app`. An Android session also runs a liveness prober on its own tracked thread: `adb shell pidof` every 2s while streaming, and two consecutive not-alive answers close the logcat stream and land the session `Exited(false)` with an explanatory note line — the only way `adb logcat --pid` (which does not exit when its pid dies) reports an app's death. iOS needs no prober (a simulator session's console pty exits with the app); a physical iOS device's app death goes undetected (see [LIMITATIONS.md](../LIMITATIONS.md)'s `tui-physical-ios-app-death-undetected`). `supervise::mcp_backend` implements `frust-mcp`'s `SessionBackend` (fourteen methods, including the three `frust-dap`-only ones — `subscribe_session_events`, `fetch_widget_tree`, `project_root`) over this same supervise layer — see Embedded MCP Surface and Embedded DAP Surface below. `supervise::session_feeds` holds the two deferred-answer registries the first two of those need (`project_root` answers synchronously, from a field read, so it needs none): `SessionSubscribers` (live `SessionEventFeed` senders, fed by `crate::runner` replaying whatever a `Message::Session` transition appended) and `PendingWidgetTrees` (in-flight widget-tree pulls awaiting the devtools bridge's own async reply). `supervise::dap_server` is the DAP counterpart of `mcp_backend`'s server-handle half: `DapServerHandle`/`DapStatus`, deliberately shaped identically to `McpServerHandle`/`McpStatus`. `supervise::watch` (`SourceWatchers`) is "Watch: hot patch on save"'s per-session source watcher: a `notify` watcher over `<project_root>/src` (recursive) and its `Cargo.toml`, which for a hot session widens, off the UI thread, to the shared `frust_drive::hotpatch::watch::WatchSet` (the same set `frust run --watch` watches, built from the session graph — see [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md); when the graph cannot be resolved, `SessionSpec::hot_watch_set` falls back to `src/` and `Cargo.toml` and the reason is logged once in the session), feeding a debounce thread that collapses a save-burst into one `Message::WatchTriggered { session, paths, hot }` on `WATCH_DEBOUNCE`, re-exported from `frust-drive`, ignoring reads/`IN_OPEN` so a rebuild opening its own sources cannot re-trigger itself, and `target/`/`build/`/hidden paths (bar `.cargo/config`)/`~` backups |

## Data Flow

- Session lifecycle: `Supervisor` spawns a session via `frust-drive` (desktop `cargo run` — its plan
  resolved by `frust_drive::desktop_run`, the same construction site `frust-cli run` and `frust-mcp`
  use — or Android/iOS build → install → launch → logcat), streaming output back as `SessionState`
  transitions and log messages the engine consumes. A Debug/Profile cold desktop session first
  resolves the app's dependency graph (`frust_drive::lock_refresh`) on its own supervision thread,
  never the UI thread; a stop during it never spawns `cargo run`.

- Clean session: an ad-hoc, targetless session delegating straight to `frust_drive::clean::run`,
  streaming its lines into the session log the same way a build does. A failed `cargo clean` ends
  the session `Exited(false)` (failed), never succeeding silently — the same `CleanReport` contract
  `frust-cli`'s own exit code follows (see [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)).

- Launch guard: one live (non-terminal) session per `(project root, target)` —
  `AppState::live_session_for` (`live_session_for_excluding` for a restart, which exempts the
  session being replaced) is consulted by the run-config modal, run-on-all-devices, and the embedded
  MCP/DAP backend alike, so a user-started launch and an agent-started one refuse each other
  symmetrically. A refusal is a Warn toast ('<name>: already running here — stop it first') in the
  workbench and a typed `EmbeddedError::AlreadyRunning` over MCP/DAP; ad-hoc (targetless:
  build/clean/bootstrap-fix) and terminal sessions never occupy a target, and the guard is blind to
  build mode/flavor — only project root and target identity matter. Roots are compared via
  `host_path::same_path` — still purely lexical (no filesystem I/O) and case-/verbatim-insensitive
  on Windows, so a case-differing root can no longer defeat the guard there — but not canonicalised,
  so a symlink and its target, or a `..`-relative path resolving to the same place, still count as
  different projects and can each hold their own "live" session.

- Quit path: `Message::RequestQuit` (global `q`, the DevTools-pane `q`, Ctrl+C with no running
  session, or the palette's Quit) checks `AppState::live_session_count()`: zero live sessions quits
  immediately, otherwise `AppState.quit_confirm` opens a dialog warning that N running session(s)
  will be force-stopped; `Enter`/`y`/its Quit button confirm, `Esc`/`n`/Cancel close it.
  `Message::Quit` remains Ctrl+Q's deliberate bypass, routed before any modal so it still works with
  the dialog already open.

- Closing a tab: `Message::CloseTab(usize)`/`CloseActiveTab` (keyboard `X`; context menu 'Close tab'
  when terminal or 'Stop & close' when live; palette 'Close tab') removes a terminal session's view
  immediately; a live one is marked `close_on_exit` and stopped like `StopSession`, then removed
  once its terminal-state bookkeeping (toast, DevTools disconnect, metrics stop) has run. Index
  repair on removal: the active tab if it was the removed one moves to whatever now sits at that
  index, else the previous index, else none; an index before the active one shifts the active index
  down by one; an index after it leaves the active index unchanged. Any open context menu is closed
  on a session removal — not only one targeting the closed tab, since a removal can shift a
  positional tab index or invalidate a menu built against the session that was active when it
  opened; the supervisor's session map is not pruned. A device-list reload closes an open context
  menu targeting a device row the same way, leaving a menu on a session tab untouched.

- Build sessions: a picked `ArtifactKind` becomes a `BuildTargetSpec`; a desktop bundle target runs
  `frust_drive::desktop_build::build` under `spawn_blocking`, with each returned `BundleNote`
  (missing/undersized icon, generated `Info.plist`, unsigned bundle, …) appended as a `note:` log
  line rather than printed — the same pattern Android/iOS build sessions use.

## Key Types

| Type | Purpose |
|------|---------|
| `SessionSpec` / `SessionState` / `Supervisor` | Session vocabulary and the supervisor owning one thread per session, bridging process output into engine messages |
| `SessionTarget` | A session's launch identity (`Desktop` \| `Device { id, name, platform }`), distinct from its display label; devices compare by id alone. Backs the launch guard's `(project root, target)` key and `SessionView.target`/`Message::RegisterSession.target` |
