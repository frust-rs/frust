# Watch and Hot Sessions in the Workbench

The per-session source watcher, the hot-patch effects and outcomes, and how a hot session is
launched and relaunched.

Owning crates: `frust-tui`, `frust-drive`

Read when: changing `W`, `r` or `R` on a session, `supervise::watch`, `HotSessions`,
`launch_hot_sessions`, or the run dialog's hot options.

## Embedded MCP Surface

'Watch: hot patch on save' (`Message::ToggleWatch`, key `W`, or the palette row) runs on a desktop,
Android-device or iOS-simulator app session (`SessionTarget::supports_watch`); any other session
refuses with a toast. `ToggleWatch` flips the session's watch flag and asks `runner` to start/stop
its `supervise::watch` watcher (`Effect::WatchSet { id, on }`). A settled save-burst's
`Message::WatchTriggered` is a no-op unless the session still has watch on and no restart is already
pending (`close_on_exit`) — the guard that keeps one save-burst to one relaunch. A live hot session
then becomes `Effect::HotPatch { session, paths }`: that session's `HotSessions` worker runs
`frust-drive`'s `HotSession::on_change` off the UI thread and posts `Message::HotPatchOutcome {
session, outcome }`, which `hot_patch_outcome` toasts — `patched in N ms`, no change, a compile
failure (diagnostics appended to the log, the app untouched) or `restart required: <reason>`
verbatim — a `RestartRequired` falling through to the restart below. A `Patched` answer also stamps
`SessionView::hot_patch_flash`, which tints the session's tab background, the whole tab-bar header
and the watch status segment toward the theme's success colour for ten ticks (500 ms) while
`AppState::animating()` keeps the tick alive. Between a request and its answer
`SessionView::hot_patches_pending` counts the patch in flight (one per
`Effect::HotPatch`/`HotPatchNow`, one off per outcome, zeroed when the session ends): the tab glyph
spins and the phase line shows a shimmering `Hot patching…` with its elapsed time. `r`
(`Message::HotPatchNow`, palette row 'Hot patch now') asks for the same patch without a save:
`Effect::HotPatchNow` makes the session's worker scan the shared watch set for files changed since
its watermark (`watch::changed_since`), so it works with or without a watcher; a `RestartRequired`
answer to it restarts even an unwatched session. On a cold app session `r` restarts with a toast. A
session that is not hot, or has already ended, restarts directly. Every such restart and `R`'s
`RestartSession` route through one shared pure-core step, `restart_session_at` (`engine::update`),
so the `close_on_exit`/re-registration/focus handling above is written once.

A hot session is the runner's, not the supervisor's. `launch_hot_sessions` — reached from the
run-config modal and 'Run on all devices' (`Effect::LaunchHotSessions { specs, auto_apply }`) and
from every relaunch of a hot session in `apply_effect`'s `RestartSession` arm, after the replaced
session's watcher and hot session are dropped — starts each spec that passes
`SessionSpec::hot_precondition` (a Debug desktop, Android-device or iOS-simulator build) as a
`HotSessions` entry, sending `RegisterSession`, then `Message::EnableWatch { session }` only when
`auto_apply` asks for a watcher, then `Message::HotSessionStarted { session }` before its worker
runs the fat build and launch; a spec that fails it launches through the supervisor,
restart-on-save, with an Info toast naming why it runs cold. The run dialog's 'Auto-apply on save'
checkbox (`o` opens the dialog; on by default) is `auto_apply`: off, the session still runs hot and
`r` applies edits on demand; 'Run on all devices' launches with it on. A 'Run hot' checkbox above it
(default on) launches everything cold, with no toast, when off. `W` toggles the watcher on a running
session. `R` on a hot session is a full restart that re-fats and relaunches hot, with a watcher only
if it had one. MCP's `restart_app` and DAP's `frustRestart` bypass `restart_session_at` (the runner
stops a hot session they name), so their replacement starts unwatched through the supervisor. The
replaced session's own watcher does not linger: `on_session_event` turns `watch` off for any session
landing `SessionState::Killed` regardless of which path killed it (an `Exited` build failure keeps
watch on, so the next save relaunches it; Killed tabs stay parked, see
`tui-mcp-sessions-tab-uncapped`), and `close_tab` clears it immediately on its own stop paths (see
[LIMITATIONS.md](../LIMITATIONS.md)'s `no-hot-reload-restart-is-a-rebuild`).
