//! Terminal lifecycle and the tokio event loop.
//!
//! Owns everything the pure engine and render layers deliberately don't: raw
//! mode + mouse capture, a panic hook that restores the terminal before the
//! default hook prints, the tokio runtime's `select!` over the crossterm
//! `EventStream` / the engine channel / a tick interval, and the dirty-frame
//! skip (only `terminal.draw` when the state changed or something is
//! animating).

use std::collections::HashMap;
use std::io::{self, IsTerminal, Stdout};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use crossterm::event::EventStream;
use crossterm::event::{
    DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
    MouseButton as CtMouseButton, MouseEventKind,
};
use frust_drive::android_build::{self, AndroidArtifact};
use frust_drive::android_run;
use frust_drive::desktop_build;
use frust_drive::desktop_run;
use frust_drive::devices::{Device, Kind, Platform, default_discoverers, discover_all};
use frust_drive::devtools_client::adb_forward_remove;
use frust_drive::doctor::{self, DoctorCtx, RealEnv};
use frust_drive::hotpatch::session::{
    HotSession, Outcome as HotOutcome, RestartReason, StartError,
};
use frust_drive::hotpatch::watch::{WatchSet, changed_since};
use frust_drive::ios_build::{self, IosArtifact};
use frust_drive::ios_run;
use frust_drive::plugin::PluginCatalog;
use frust_drive::process::{ProcessRunner, RealProcessRunner, StreamHandle};
use frust_drive::scaffold::{self, TemplateContext};
use frust_mcp::SharedBackend;
use futures_util::StreamExt;
use ratatui::DefaultTerminal;
use tokio::sync::mpsc::UnboundedSender;

use crate::clipboard::{self, Backend as ClipboardBackend, ClipboardMode};
use crate::engine::{
    ActiveModal, AddPluginDialog, AddPluginStep, AppState, BootstrapNode, BootstrapWizard,
    BuildFocus, BuildSpec, BuildTargetSpec, DevtoolsLaunch, DevtoolsState, DoctorCheck, Effect,
    Engine, Message, Outcome, RegionId, RunFocus, Screen, SessionTarget, ToastKind, WizardStep,
};
use crate::supervise::mcp_backend::MAX_ADHOC_SESSION_ID;
use crate::supervise::{
    DeviceTarget, DevtoolsBridge, McpCommand, McpServeCtx, McpSessionRecords, MetricsBridge,
    PendingWidgetTrees, SessionEvent, SessionEventKind, SessionId, SessionSpec, SessionState,
    SessionSubscribers, SourceWatchers, Supervisor, Teardown, TuiSessionBackend, mcp_session_state,
    serve_command,
};
use crate::ui::mouse::MouseRegions;
use crate::ui::theme::Theme;

/// Frame tick cadence. Cheap because of the dirty-frame skip — a tick only
/// forces a draw while something is animating (the toast stack's own
/// auto-dismiss aging is the only thing that does today).
const TICK: Duration = Duration::from_millis(50);

/// Visible lines a `PageUp`/`PageDown` scrolls the log view (drawn rows, not
/// raw log indices — see `SessionView::visible_indices`). A fixed step (the
/// event translator has no viewport height); a comfortable page on typical
/// panes.
const PAGE_LINES: u64 = 10;

/// The workbench's cargo-feature passthrough: none. `frust build`'s
/// `--features` is a CLI flag surface, and the build modal offers no
/// counterpart, so a workbench build compiles exactly the features its mode
/// selects (`BuildMode::cargo_features`) — named rather than written inline so
/// the empty slice at each pipeline call reads as a decision, not an omission.
const NO_EXTRA_FEATURES: &[String] = &[];

/// Pure check: the TUI requires interactive stdin AND stdout. Testable without
/// a TTY.
///
/// Today a no-controlling-terminal launch (e.g. CI, a background job) panics
/// via `ratatui::init()`'s `.expect`; a piped-stdout launch with stdin still a
/// TTY *succeeds* into raw mode and garbles the pipe with raw ANSI. Stdout
/// must be a TTY because that is where the TUI's frames are written;
/// requiring stdin as well is a deliberate conservative narrowing on top of
/// that, not a technical necessity — `crossterm` 0.29's `tty_fd()` falls back
/// to opening `/dev/tty` when stdin isn't a TTY, so `frust tui </dev/null`
/// used to work. This predicate has a twin, `frust-cli`'s `default_command`
/// (`crates/frust-cli/src/main.rs`) — the two must move in lockstep — and
/// means that previously-working stdin-redirected/stdout-TTY configuration
/// is now refused by design.
fn ensure_interactive_terminal(stdin_tty: bool, stdout_tty: bool) -> Result<()> {
    if stdin_tty && stdout_tty {
        Ok(())
    } else {
        anyhow::bail!(
            "the frust TUI needs an interactive terminal (stdin and stdout must be TTYs); \
             run `frust <command>` for non-interactive use, or `frust --help`"
        )
    }
}

/// Run the TUI: set up the terminal, run the loop, and restore on the way out
/// (including on panic, via the installed hook).
pub async fn run() -> Result<()> {
    ensure_interactive_terminal(io::stdin().is_terminal(), io::stdout().is_terminal())?;

    let mut terminal = ratatui::init();
    install_panic_hook();
    if let Err(e) = enable_mouse_capture() {
        // Non-fatal: the whole UI has keyboard parity, so a terminal that
        // rejects mouse capture still works.
        eprintln!("frust-tui: mouse capture unavailable: {e}");
    }

    let result = run_loop(&mut terminal).await;

    let _ = disable_mouse_capture();
    ratatui::restore();
    result
}

/// The main event loop.
async fn run_loop(terminal: &mut DefaultTerminal) -> Result<()> {
    let theme = Theme::frust_dark();
    let mut engine = Engine::new(AppState::new());
    let mut rx = engine.take_receiver();
    // The session supervisor and the channel every supervised session feeds.
    // Sessions are started elsewhere (`launch_sessions`, driven by the
    // run-config modal / device panel / palette); this loop
    // wires the channel and the kill/copy effect path every start call rides.
    // On return the supervisor's `Drop` stops+joins every session.
    let (mut supervisor, mut session_rx) = Supervisor::new(Arc::new(RealProcessRunner));
    // The DevTools bridges (workbook §B12): one connection thread per session
    // that has opened DevTools, reporting into the same engine channel. On
    // return its `Drop` stops every thread and waits them out against one
    // bounded deadline (see `spawn_teardown`), so a torn-down bridge removes
    // the `adb` forwards it allocated without ever hanging the exit.
    let mut devtools = DevtoolsBridge::new(Arc::new(RealProcessRunner));
    // The metrics-sampling bridges (workbook §B12's System/Network tabs):
    // one sampler thread per session whose Android identity has resolved
    // and whose DevTools has been opened, reporting into the same engine
    // channel. On return its `Drop` stops every thread the same bounded way.
    let mut metrics = MetricsBridge::new(Arc::new(RealProcessRunner));
    // A cloneable handle background tasks (device discovery, session
    // registration) post `Message`s back through.
    let msg_tx = engine.sender();
    let mut regions = MouseRegions::new();
    let mut reader = EventStream::new();
    let mut tick = tokio::time::interval(TICK);
    let mut needs_redraw = true;
    // Ids for ad-hoc (build/clean) sessions that never go through
    // `Supervisor::start`, minted downward from `MAX_ADHOC_SESSION_ID` so they
    // can never collide with `Supervisor`'s own upward-counting ids for the
    // life of one run — see `apply_effect`'s `LaunchBuild`/`RunClean`
    // enactment. `u64::MAX` itself is reserved (`UNRESOLVED_SESSION`), so an
    // MCP `run_app` that finds no workbench left to answer it can name an id
    // no session will ever hold.
    let mut next_adhoc_id: u64 = MAX_ADHOC_SESSION_ID;
    // What each MCP-describable session was launched from — the backing store
    // for the embedded server's snapshots and its `restart_app`. Empty (and
    // untouched) while no MCP server is running.
    let mut mcp_records = McpSessionRecords::new();
    // The "Watch: hot patch on save" watchers (`crate::supervise::watch`): one
    // `notify` watcher + debounce thread per watched desktop session,
    // posting `Message::WatchTriggered` on the engine channel. Started and
    // stopped only through `apply_effect`; dropped (every thread stopped and
    // bounded-joined against one deadline) when this loop returns.
    let mut watchers = SourceWatchers::new(msg_tx.clone());
    // The hot sessions (`HotSessions`): every watched debug desktop or
    // Android device session, launched through the hot-patch session start
    // instead of the supervisor, with its `on_change` run off this thread.
    // Dropped (every app killed — a device app's forward removed and its
    // package force-stopped — every worker given one bounded wait) when this
    // loop returns.
    let mut hot = HotSessions::new(Arc::new(RealProcessRunner));
    // The embedded servers' two deferred-answer registries (see
    // `crate::supervise::session_feeds`): the open session-event feeds a DAP
    // client's output/exit pumps read, and the widget-tree pulls waiting on a
    // devtools-bridge report. Both are dropped when this loop returns, which
    // is what closes a DAP client's feeds instead of leaving them waiting on a
    // workbench that is gone.
    let mut subscribers = SessionSubscribers::new();
    let mut pending_trees = PendingWidgetTrees::new();
    // ONE backend, shared by both embedded servers. That sharing is the point:
    // a session an agent launched over MCP is the same session an editor sees
    // over DAP, and both are the tabs the user is looking at.
    let backend: SharedBackend = Arc::new(TuiSessionBackend::new(
        msg_tx.clone(),
        Arc::new(RealProcessRunner),
    ));
    // The clipboard backend (`crate::clipboard`): picked once here, since
    // stdout's TTY-ness is fixed for the process's life, and kept for the
    // whole run through `EffectCtx` rather than re-detected on every copy.
    // `FRUST_TUI_CLIPBOARD` (system|osc52|off; anything else/unset is auto)
    // overrides the environment-detected choice.
    let clipboard_mode = ClipboardMode::parse(std::env::var("FRUST_TUI_CLIPBOARD").ok().as_deref());
    let clipboard_backend = clipboard::detect(
        |name| std::env::var(name).ok(),
        io::stdout().is_terminal(),
        clipboard_mode,
        clipboard::HOST_ALWAYS_HAS_DISPLAY,
    );
    if let ClipboardBackend::Disabled { reason } = clipboard_backend {
        let _ = msg_tx.send(Message::Notify {
            level: ToastKind::Warn,
            text: format!("Clipboard unavailable: {reason}"),
        });
    }

    // Kick an initial device discovery + doctor preflight so the panel/chip
    // populate on open (the doctor run is the titlebar chip's cached
    // startup source, refreshed on demand via `d`/the chip/the panel re-run).
    let _ = msg_tx.send(Message::RefreshDevices);
    let _ = msg_tx.send(Message::RunDoctor);
    // The component-level report: seeds the titlebar toolchain-chip
    // rollup and the bootstrap wizard, and drives the fresh-machine auto-open
    // when the core toolchain is missing.
    let _ = msg_tx.send(Message::RunBootstrapReport);
    // Offer the DAP server the chance to start itself. The *decision* (the
    // persisted `enabled`/`auto_start_in_ide` pair against the IDE detected
    // when the model was built, and whether this install has yet been told
    // once that auto-start opens a listener) stays in the pure core — this
    // only asks.
    let _ = msg_tx.send(Message::DapAutoStart);
    // Record whichever project came up active at startup (cwd-detected, or
    // the persisted most-recently-opened one — see `AppState::new`) as the
    // most-recently-opened, so opening the TUI itself counts as a "use" for
    // the recency ordering, not just an explicit switch.
    if let Some(root) = engine.state.project_root.clone() {
        crate::engine::record_recent_project(&root);
    }

    while !engine.state.should_quit {
        if needs_redraw {
            regions.begin_frame();
            terminal
                .draw(|frame| {
                    let mut ctx = crate::ui::mouse::MouseCtx::new(&mut regions);
                    crate::ui::render(frame, &engine.state, &theme, &mut ctx);
                })
                .context("drawing a frame")?;
            needs_redraw = false;
        }

        tokio::select! {
            // `biased` makes the branches below poll in the order written,
            // never a random pick — so that order is a correctness decision,
            // not cosmetics. Each branch is placed deliberately:
            //
            // 1. `tick` first. It is ready at most once per `TICK` interval,
            //    so putting it ahead of everything else costs nothing (it is
            //    essentially never the reason another branch waits) while
            //    guaranteeing the reverse can't happen: a busier branch can
            //    never starve the tick into never firing, which would stall
            //    toast expiry for as long as that branch stays busy.
            // 2. `reader.next()` (terminal input) next, ahead of both
            //    internal channels, so keystrokes stay responsive even while
            //    an MCP client or a launched session is generating traffic.
            // 3. `rx` (the engine channel) before `session_rx`: a launch
            //    posts its `RegisterSession` on `rx`, but the session's own
            //    drain thread starts sending on `session_rx` immediately, so
            //    by the time this `select!` next runs, both can already be
            //    queued together. `update` drops a session event for an id
            //    it hasn't registered yet, so if `session_rx` ever won that
            //    race, the tab would sit in `Configuring` forever. Polling
            //    `rx` first makes registration win every time, not just on
            //    average.
            // 4. `session_rx` last. A chatty child process is the branch
            //    most likely to stay continuously ready, and with `biased` a
            //    continuously-ready branch starves every branch *after* it —
            //    so the potentially-busiest branch goes last, where it can
            //    only ever delay itself, never input, MCP commands, or the
            //    tick. The trade this accepts: a burst on the branches ahead
            //    of it delays `session_rx`, but only for the burst's length —
            //    every iteration where they're not ready still falls through
            //    to `session_rx`, so this loop is never idle while the
            //    receiver lives. If a burst is long enough to fill the
            //    channel first, it's the supervisor's own overflow policy
            //    that protects correctness, not this ordering (see
            //    `crate::supervise::supervisor`'s module docs):
            //    non-terminal events are dropped-newest and counted, a
            //    terminal state gets a bounded blocking retry instead.
            //    That's the same outcome this loop already lived with
            //    before this change, and it takes a sustained flood to
            //    reach — engine-channel traffic (MCP commands, internal
            //    messages) is internal and bursty, not continuous.
            biased;
            _ = tick.tick() => {
                // Only touch the model while something is animating (a live
                // toast) — the dirty-frame skip keeps an idle workbench from
                // aging/redrawing anything. The Tick transition drops expired
                // toasts and reports whether the visible set changed.
                if engine.state.animating() {
                    let out = engine.handle(Message::Tick);
                    needs_redraw |= out.redraw;
                    apply_effect(
                        out.effect,
                        &mut EffectCtx {
                            engine: &mut engine,
                            supervisor: &mut supervisor,
                            devtools: &mut devtools,
                            metrics: &mut metrics,
                            tx: &msg_tx,
                            next_adhoc_id: &mut next_adhoc_id,
                            records: &mut mcp_records,
                            watchers: &mut watchers,
                            hot: &mut hot,
                            backend: &backend,
                            clipboard: clipboard_backend,
                        },
                    );
                }
            }
            maybe_event = reader.next() => {
                match maybe_event {
                    Some(Ok(event)) => {
                        for msg in translate_event(event, &engine.state, &regions) {
                            let out = dispatch(&mut engine, msg, &mut FeedCtx {
                                subscribers: &mut subscribers,
                                pending_trees: &mut pending_trees,
                                records: &mcp_records,
                            });
                            needs_redraw |= out.redraw;
                            apply_effect(
                                out.effect,
                                &mut EffectCtx {
                                    engine: &mut engine,
                                    supervisor: &mut supervisor,
                                    devtools: &mut devtools,
                                    metrics: &mut metrics,
                                    tx: &msg_tx,
                                    next_adhoc_id: &mut next_adhoc_id,
                                    records: &mut mcp_records,
                                    watchers: &mut watchers,
                                    hot: &mut hot,
                                    backend: &backend,
                                    clipboard: clipboard_backend,
                                },
                            );
                        }
                    }
                    // A read error (rare) is logged and ignored — the loop
                    // keeps running rather than tearing the terminal down.
                    Some(Err(e)) => eprintln!("frust-tui: terminal read error: {e}"),
                    None => break,
                }
            }
            Some(msg) = rx.recv() => {
                // An embedded MCP server's command is served here rather than
                // in `update`: answering it needs the `Supervisor` and the
                // launch records the pure core deliberately cannot reach.
                // Nothing it changes bypasses the model — a launch registers
                // itself with `RegisterSession` like every other one.
                if let Message::Mcp(command) = msg {
                    // A hot session is the runner's, not the supervisor's, so
                    // an agent's stop/restart of one is completed here.
                    let hot_stop = hot_session_named(&command, &hot);
                    let launched_before = supervisor.session_ids().count();
                    serve_command(command, &mut McpServeCtx {
                        state: &engine.state,
                        supervisor: &mut supervisor,
                        records: &mut mcp_records,
                        tx: &msg_tx,
                        next_adhoc_id: &mut next_adhoc_id,
                        subscribers: &mut subscribers,
                        devtools: &mut devtools,
                        pending_trees: &mut pending_trees,
                    });
                    match hot_stop {
                        Some((session, true)) => hot.stop(session),
                        // A restart stops the session only once it actually
                        // relaunched (a refused restart leaves it running).
                        Some((session, false))
                            if supervisor.session_ids().count() > launched_before =>
                        {
                            hot.stop(session);
                        }
                        _ => {}
                    }
                } else {
                    let out = dispatch(&mut engine, msg, &mut FeedCtx {
                        subscribers: &mut subscribers,
                        pending_trees: &mut pending_trees,
                        records: &mcp_records,
                    });
                    needs_redraw |= out.redraw;
                    apply_effect(
                        out.effect,
                        &mut EffectCtx {
                            engine: &mut engine,
                            supervisor: &mut supervisor,
                            devtools: &mut devtools,
                            metrics: &mut metrics,
                            tx: &msg_tx,
                            next_adhoc_id: &mut next_adhoc_id,
                            records: &mut mcp_records,
                            watchers: &mut watchers,
                            hot: &mut hot,
                            backend: &backend,
                            clipboard: clipboard_backend,
                        },
                    );
                }
            }
            Some(ev) = session_rx.recv() => {
                let out = dispatch(&mut engine, Message::Session(ev), &mut FeedCtx {
                    subscribers: &mut subscribers,
                    pending_trees: &mut pending_trees,
                    records: &mcp_records,
                });
                needs_redraw |= out.redraw;
                apply_effect(
                    out.effect,
                    &mut EffectCtx {
                        engine: &mut engine,
                        supervisor: &mut supervisor,
                        devtools: &mut devtools,
                        metrics: &mut metrics,
                        tx: &msg_tx,
                        next_adhoc_id: &mut next_adhoc_id,
                        records: &mut mcp_records,
                        watchers: &mut watchers,
                        hot: &mut hot,
                        backend: &backend,
                        clipboard: clipboard_backend,
                    },
                );
            }
        }
    }

    // Quit: cancel whichever embedded servers are running, so their listeners
    // close here rather than only when the runtime is torn down. Both are
    // no-ops while nothing has started one.
    engine.stop_mcp();
    engine.stop_dap();
    // …and stop every source watcher and hot session now, while the
    // terminal is still ours, rather than whenever the locals happen to drop.
    drop(watchers);
    drop(hot);

    Ok(())
}

/// Everything the deferred-answer registries need around one `update` call —
/// see [`crate::supervise::session_feeds`] for why the fan-out lives here
/// rather than inside the pure transition.
struct FeedCtx<'a> {
    /// The open session-event feeds.
    subscribers: &'a mut SessionSubscribers,
    /// The widget-tree pulls waiting on a bridge report.
    pending_trees: &'a mut PendingWidgetTrees,
    /// The launch records a session's `frust-mcp` terminal state is derived
    /// from — read-only here.
    records: &'a McpSessionRecords,
}

/// Apply one message, feeding the deferred-answer registries around it.
///
/// Two messages are more than a state transition to an embedded server:
///
/// - `Message::Session` may append log lines or end the session, both of
///   which a [`SessionEventFeed`](frust_mcp::engine::SessionEventFeed)
///   subscriber is owed. The cursor is taken **before** `update` runs and the
///   delta replayed **after**, so what a subscriber receives is exactly what
///   the model retained — already token-redacted by
///   `SessionView::push_line_at`, with no second redaction path to keep in
///   step.
/// - `Message::DevtoolsInspector` may be the answer to a `widget_tree` pull a
///   backend caller is blocked on. It is read, never consumed: the Inspector
///   tab still gets it through `update` exactly as before.
///
/// Every other message goes straight through.
fn dispatch(engine: &mut Engine, msg: Message, feeds: &mut FeedCtx<'_>) -> Outcome {
    match &msg {
        Message::DevtoolsInspector(session, event) => {
            feeds.pending_trees.resolve(*session, event);
            engine.handle(msg)
        }
        Message::Session(event) => {
            let session = event.id;
            let cursor = SessionSubscribers::cursor(&engine.state, session);
            let out = engine.handle(msg);
            if let Some(cursor) = cursor {
                let records = feeds.records;
                feeds.subscribers.replay(&engine.state, cursor, |view| {
                    mcp_session_state(records, view)
                });
                if !cursor.was_terminal && session_is_terminal(engine, session) {
                    // The bridge is torn down with the session, so a pull
                    // queued on it may never be served; the waiter is told
                    // rather than left to time out.
                    feeds
                        .pending_trees
                        .refuse(session, "the session ended before its widget tree arrived");
                }
            }
            out
        }
        _ => engine.handle(msg),
    }
}

/// Whether the workbench currently holds `session` in a terminal state.
fn session_is_terminal(engine: &Engine, session: SessionId) -> bool {
    engine
        .state
        .sessions
        .iter()
        .any(|view| view.id == session && view.state.is_terminal())
}

/// Everything enacting one [`Effect`] needs from [`run_loop`]'s scope —
/// bundled the same way [`McpServeCtx`] bundles the MCP-command path's
/// handles, and constructed fresh at each call site so the borrows live no
/// longer than the enactment itself.
struct EffectCtx<'a> {
    /// The engine — needed only by the two MCP-server effects, which own a
    /// live server handle rather than a value (see
    /// [`crate::engine::Engine::start_mcp`]).
    engine: &'a mut Engine,
    /// The session supervisor (launch/stop).
    supervisor: &'a mut Supervisor,
    /// The per-session DevTools connection threads.
    devtools: &'a mut DevtoolsBridge,
    /// The per-session metrics sampler threads.
    metrics: &'a mut MetricsBridge,
    /// The engine channel every off-thread task reports back through.
    tx: &'a UnboundedSender<Message>,
    /// The ad-hoc session-id counter (see [`run_loop`]).
    next_adhoc_id: &'a mut u64,
    /// The MCP launch records a started session is recorded in.
    records: &'a mut McpSessionRecords,
    /// The per-session "Watch: hot patch on save" source watchers, keyed by
    /// session id alongside `records` (whose spec gives a watcher its root).
    watchers: &'a mut SourceWatchers,
    /// The hot sessions — watched debug desktop, Android device and iOS
    /// simulator sessions the runner launched through the hot-patch session
    /// start, keyed by session id.
    hot: &'a mut HotSessions,
    /// The one [`TuiSessionBackend`] both embedded servers are started over —
    /// built once per run, so an MCP agent and a DAP client drive the same
    /// session world rather than two backends over the same supervisor.
    backend: &'a SharedBackend,
    /// The clipboard backend `run_loop` picked once at startup (see
    /// `crate::clipboard`'s module doc) — kept for the whole run rather than
    /// re-detected on every copy.
    clipboard: ClipboardBackend,
}

/// Enact an engine-requested [`Effect`] — the runner owns the side effects the
/// pure engine can't perform: killing a session through the supervisor, writing
/// the system clipboard, discovering devices off-thread, and launching
/// sessions.
///
/// Every `update()` application in [`run_loop`] is followed by exactly one
/// call here, so this is also where the launch records catch up with the
/// model: [`McpSessionRecords::observe`] runs first, because the pure engine
/// removes tabs (close, restart) without any way to tell the runner-owned
/// records, and a record whose tab is gone must stop counting as live.
fn apply_effect(effect: Option<Effect>, ctx: &mut EffectCtx<'_>) {
    let EffectCtx {
        engine,
        supervisor,
        devtools,
        metrics,
        tx,
        next_adhoc_id,
        records,
        watchers,
        hot,
        backend,
        clipboard: clipboard_backend,
    } = ctx;
    records.observe(&engine.state);
    match effect {
        Some(Effect::StopSession(id)) => {
            supervisor.stop(id);
            hot.stop(id);
            spawn_teardown(watchers.stop(id));
        }
        // The keyboard restart's enactment: `update()` has already applied
        // its guard (`crate::supervise::mcp_backend::restart_app`'s doc
        // names the shared contract this mirrors), so this only needs the
        // retained spec to stop-then-relaunch. The replaced record is marked
        // closed first so it stops counting as live however its tab goes.
        //
        // A missing record IS reachable: `McpSessionRecords::retain_bounded`
        // evicts the oldest terminal records across the whole shared map on
        // every MCP launch/restart, so a keyboard-launched record can be
        // evicted while an MCP agent is active (the keyboard face of
        // LIMITATIONS `tui-mcp-sessions-tab-uncapped`). A launch-error record
        // (an ad-hoc failure tab) is already screened by `update()`'s target
        // guard. Either way there is nothing to relaunch, and the tab may
        // already be gone, so the user is told with a toast — stderr is
        // invisible under the raw-mode TUI.
        //
        // A watched session's flag survives the relaunch here, in the runner
        // (the pure core has no id for the relaunch until it registers): the
        // replaced session's watcher is stopped and, if it had one, the new
        // session is sent `EnableWatch` right after its `RegisterSession` —
        // same channel, so the engine always sees the registration first —
        // which flips its flag and asks for a fresh watcher (`WatchSet`).
        // A watched or hot session's relaunch runs hot (`launch_hot_sessions`):
        // a fresh hot-patch session start, fat build included — so `R` on a
        // hot session is the full reset it always was, and a hot session
        // launched without a watcher ("Auto-apply on save" off) relaunches
        // hot and still unwatched.
        Some(Effect::RestartSession(id)) => {
            let watched = watchers.contains(id);
            let was_hot = hot.contains(id);
            spawn_teardown(watchers.stop(id));
            match records.get(id) {
                Some(record) if record.launch_error.is_none() => {
                    let spec = record.spec.clone();
                    records.mark_closed(id);
                    supervisor.stop(id);
                    hot.stop(id);
                    if watched || was_hot {
                        launch_hot_sessions(
                            vec![spec],
                            watched,
                            &mut LaunchCtx {
                                supervisor,
                                hot,
                                next_adhoc_id,
                                tx,
                                records,
                            },
                        );
                    } else {
                        launch_sessions(vec![spec], supervisor, tx, records);
                    }
                }
                _ => {
                    let _ = tx.send(Message::Notify {
                        level: ToastKind::Warn,
                        text: "no launch record for this session — relaunch it with o".to_string(),
                    });
                }
            }
        }
        Some(Effect::Copy(text)) => match clipboard::write(*clipboard_backend, &text) {
            Ok(clipboard::CopyOutcome::Complete) => {}
            Ok(clipboard::CopyOutcome::Truncated { kept_bytes }) => {
                let _ = tx.send(Message::Notify {
                    level: ToastKind::Info,
                    text: format!("Copied (shortened to {} KB)", kept_bytes / 1024),
                });
            }
            Err(reason) => {
                let _ = tx.send(Message::Notify {
                    level: ToastKind::Warn,
                    text: format!("Copy failed: {reason}"),
                });
            }
        },
        Some(Effect::RefreshDevices) => spawn_device_discovery(tx.clone()),
        Some(Effect::LaunchSessions(specs)) => {
            launch_sessions(specs, supervisor, tx, records);
        }
        Some(Effect::LaunchHotSessions { specs, auto_apply }) => {
            launch_hot_sessions(
                specs,
                auto_apply,
                &mut LaunchCtx {
                    supervisor,
                    hot,
                    next_adhoc_id,
                    tx,
                    records,
                },
            );
        }
        Some(Effect::WatchSet { id, on: true }) => {
            // The launch record's root is the spec the session runs; the
            // tab's own root is the fallback for a record since evicted.
            let root = records
                .get(id)
                .map(|record| record.spec.project_root.clone())
                .or_else(|| {
                    engine
                        .state
                        .sessions
                        .iter()
                        .find(|s| s.id == id)
                        .map(|s| s.project_root.clone())
                });
            match root {
                Some(root) => {
                    let (started, replaced) = watchers.start(id, &root, hot.contains(id));
                    spawn_teardown(replaced);
                    if let Err(reason) = started {
                        let _ = tx.send(Message::WatchFailed {
                            session: id,
                            reason,
                        });
                    }
                }
                None => {
                    let _ = tx.send(Message::WatchFailed {
                        session: id,
                        reason: "the session is gone".to_string(),
                    });
                }
            }
        }
        Some(Effect::WatchSet { id, on: false }) => spawn_teardown(watchers.stop(id)),
        // The patch itself runs on the hot session's own worker thread: this
        // only queues the burst, and the answer comes back as
        // `Message::HotPatchOutcome`. A session that is not (or no longer)
        // hot answers a restart at once, so the burst is never lost.
        Some(Effect::HotPatch { session, paths }) => {
            if !hot.patch(session, paths) {
                let _ = tx.send(Message::HotPatchOutcome {
                    session,
                    outcome: HotOutcome::RestartRequired(RestartReason::HotPatchUnavailable {
                        reason: "the session is not running as a hot-patch session".to_string(),
                    }),
                });
            }
        }
        // `r`: the same queue, asking the worker to find the changed paths
        // itself (`HotRequest::Now`) — so the same answer comes back the same
        // way, and a session that is no longer hot answers the same restart.
        Some(Effect::HotPatchNow { session }) => {
            if !hot.patch_now(session) {
                let _ = tx.send(Message::HotPatchOutcome {
                    session,
                    outcome: HotOutcome::RestartRequired(RestartReason::HotPatchUnavailable {
                        reason: "the session is not running as a hot-patch session".to_string(),
                    }),
                });
            }
        }
        Some(Effect::RecordRecentProject(path)) => crate::engine::record_recent_project(&path),
        Some(Effect::ProbeCleanSignals) => {
            // Neither the create wizard's arch cards nor the Add Plugin
            // dialog's registry cards are sibling-gated —
            // clean-signals is a crates.io dependency, so there is no
            // `../clean-signals-rs` checkout to probe for. Reply immediately rather than
            // touching disk for a check nothing acts on.
            let _ = tx.send(Message::CleanSignalsProbed(true));
        }
        Some(Effect::ScaffoldProject {
            directory,
            project_name,
            arch,
        }) => scaffold_project(directory, project_name, arch, tx.clone()),
        Some(Effect::RunDoctor) => spawn_doctor_run(tx.clone()),
        Some(Effect::LaunchBuild(spec)) => {
            let id = next_adhoc_session_id(next_adhoc_id);
            launch_build_session(spec, id, tx.clone());
        }
        Some(Effect::RunClean(root)) => {
            let id = next_adhoc_session_id(next_adhoc_id);
            launch_clean_session(root, id, tx.clone());
        }
        Some(Effect::RunBootstrapReport) => spawn_bootstrap_report(tx.clone()),
        Some(Effect::RunBootstrapCommand {
            program,
            args,
            label,
        }) => {
            let id = next_adhoc_session_id(next_adhoc_id);
            launch_bootstrap_fix_session(program, args, label, id, tx.clone());
        }
        Some(Effect::DiscoverPlugins { project_root }) => {
            // No arch card or registry card is sibling-gated (see
            // `ProbeCleanSignals`), so answer that probe here too.
            let _ = tx.send(Message::CleanSignalsProbed(true));
            spawn_discover_plugins(project_root, tx.clone());
        }
        Some(Effect::AddPlugin {
            project_root,
            id,
            catalog,
            features,
        }) => spawn_add_plugin(project_root, id, catalog, features, tx.clone()),
        // The bridge only *spawns* and *signals* here: the `adb forward`, the
        // TCP connect, the handshake and the frame-stats pump all run on its
        // own thread, and a teardown's wait is handed to `spawn_teardown`
        // below — so a slow, unreachable, or wedged service never stalls this
        // loop.
        Some(Effect::DevtoolsConnect(target)) => {
            spawn_teardown(devtools.connect(target, tx.clone()));
        }
        Some(Effect::DevtoolsDisconnect(session)) => spawn_teardown(devtools.disconnect(session)),
        // Inspector pulls only *queue* here: the bridge thread serves them
        // between frame windows over its own blocking client.
        Some(Effect::DevtoolsFetchTree { session }) => devtools.fetch_tree(session, tx),
        Some(Effect::DevtoolsFetchProps { session, id }) => devtools.fetch_props(session, id, tx),
        // Metrics sampling has the same shape — and the sharper teardown
        // hazard, since its `adb` probes are unbounded (see `spawn_teardown`).
        Some(Effect::MetricsStart(target)) => spawn_teardown(metrics.start(target, tx.clone())),
        Some(Effect::MetricsStop(session)) => spawn_teardown(metrics.stop(session)),
        // The embedded MCP server (workbook §B13). Only the runner can start
        // one: the backend it serves is built over *this* loop's supervisor,
        // and the server itself is spawned on the runtime this loop runs on.
        // Everything the server then reports (its bound port, a bind failure)
        // travels back as an ordinary `Message`.
        Some(Effect::StartMcpServer) => {
            engine.start_mcp(Arc::clone(backend), crate::engine::DEFAULT_MCP_PORT);
        }
        Some(Effect::StopMcpServer) => {
            engine.stop_mcp();
        }
        // The embedded DAP server (the same shape, one crate over): the
        // backend is the *same* one the MCP server gets, and the project root
        // is the workbench's own — a DAP client never chooses one (see
        // `frust_dap::serve_embedded`).
        Some(Effect::StartDapServer { port }) => {
            engine.start_dap(Arc::clone(backend), port);
        }
        Some(Effect::StopDapServer) => {
            engine.stop_dap();
        }
        Some(Effect::SaveDapSetting(setting)) => crate::engine::save_dap_setting(setting),
        // IDE-config generation reads and writes real files under the project
        // root, so it goes to the blocking pool like every other filesystem
        // effect here and reports back as an ordinary `Message`.
        Some(Effect::GenerateIdeConfig(request)) => {
            spawn_ide_config_generation(request, tx.clone());
        }
        Some(Effect::Batch(effects)) => {
            for effect in effects {
                apply_effect(
                    Some(effect),
                    &mut EffectCtx {
                        engine,
                        supervisor,
                        devtools,
                        metrics,
                        tx,
                        next_adhoc_id,
                        records,
                        watchers,
                        hot,
                        backend,
                        clipboard: *clipboard_backend,
                    },
                );
            }
        }
        Some(Effect::SetMouseCapture(on)) => set_mouse_capture(on),
        Some(Effect::SaveSidebarWidth(width)) => crate::engine::save_sidebar_width(width),
        None => {}
    }
    // Reconcile the watchers with the model *after* the effect: a watched tab
    // can leave without an effect naming it (a terminal tab closed on the
    // spot), and its watcher must not outlive it. Running after the match
    // (not before, like `observe`) lets the restart arm above read a
    // just-removed tab's watcher to carry its flag over first.
    let watched = |id: SessionId| engine.state.sessions.iter().any(|s| s.id == id && s.watch);
    for teardown in watchers.retain(watched) {
        spawn_teardown(Some(teardown));
    }
    // The same for hot sessions, whose app must not outlive its tab.
    hot.reconcile(|id| engine.state.sessions.iter().any(|s| s.id == id));
}

/// Post [`Message::EnableWatch`] for every desktop session in `started` — the
/// carry-over of "Watch: hot patch on save" onto the cold relaunch of a
/// watched session that cannot run hot. Sent after `launch_sessions` has
/// already sent each session's `RegisterSession`, so the engine always has
/// the tab first.
fn enable_watch_on(started: &[(SessionId, bool)], tx: &UnboundedSender<Message>) {
    for &(session, desktop) in started {
        if desktop {
            let _ = tx.send(Message::EnableWatch { session });
        }
    }
}

/// Write (or refresh) an IDE's DAP client config off the UI thread, posting
/// the outcome back as [`Message::DapIdeConfig`].
///
/// `generate_ide_config` merges into whatever the editor already has on disk,
/// so it reads, parses, creates directories and writes — none of which belongs
/// on the event loop. `request.mode` decides what an existing file gets (see
/// `frust_dap::ide_config::WriteMode`). Every ending the request
/// [`reports`](crate::engine::IdeConfigRequest::reports) is posted back: a
/// written/updated/skipped file, the IDE that has no DAP config format at all
/// (`Ok(None)`, which only the JetBrains pair reaches here — the pure core
/// refuses the others before asking for this effect), and a failure, which is
/// retained and shown rather than dropped. The one ending not posted is an
/// automatic (`IfAbsent`) write's plain skip — the ordinary "already
/// configured" case on every launch. An automatic write's report is posted
/// tagged with its project and IDE
/// ([`posted`](crate::engine::IdeConfigRequest::posted)), so the pure core can
/// limit a repeating stale-port or failure toast to once per run.
///
/// **Serialized per root.** Two triggers (a fresh bind and an app launch, or
/// an explicit `g` racing either) can ask for the same files at once, and each
/// generation is a read-merge-write. Every generation therefore holds
/// [`with_ide_config_lock`] for its whole run, so two never interleave on the
/// same files; requests wait their turn and none is dropped — an explicit
/// refresh queued behind an automatic write still runs, after it.
fn spawn_ide_config_generation(
    request: crate::engine::IdeConfigRequest,
    tx: UnboundedSender<Message>,
) {
    tokio::task::spawn_blocking(move || {
        let key = ide_config_lock_key(&request.project_root);
        let report =
            with_ide_config_lock(key, || {
                match frust_dap::ide_config::generate_ide_config(
                    Some(request.ide),
                    request.port,
                    &request.project_root,
                    request.mode,
                ) {
                    Ok(Some(result)) => crate::engine::DapIdeReport::Written {
                        ide: request.ide,
                        result,
                    },
                    Ok(None) => crate::engine::DapIdeReport::Unsupported(request.ide),
                    Err(e) => crate::engine::DapIdeReport::Failed(e.to_string()),
                }
            });
        if let Some(report) = request.posted(report) {
            let _ = tx.send(Message::DapIdeConfig(report));
        }
    });
}

/// The key IDE-config generations for `project_root` serialize on: the
/// detected workspace root (canonical), not the project root itself — VS
/// Code's `launch.json` and Neovim's `.nvim-dap.lua` live at the workspace
/// root, which two projects of one monorepo share, and every other generated
/// file lives under the project, hence under that same key. Falls back to the
/// project root as given when it cannot be resolved.
fn ide_config_lock_key(project_root: &Path) -> PathBuf {
    let workspace = frust_dap::ide_config::vscode::detect_workspace_root(project_root);
    workspace.canonicalize().unwrap_or(workspace)
}

/// Run `generate` while holding the IDE-config lock for `key`, blocking until
/// any other generation holding it finishes.
///
/// One mutex per key, handed out from a process-wide map (a handful of
/// entries: one per distinct workspace a run configures). Nothing is ever
/// skipped or coalesced — every caller runs `generate`, in turn. A panicked
/// holder poisons nothing here: the lock guards no data, only exclusion.
fn with_ide_config_lock<T>(key: PathBuf, generate: impl FnOnce() -> T) -> T {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock, PoisonError};

    type Locks = Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>;
    static LOCKS: OnceLock<Locks> = OnceLock::new();

    let lock = {
        let mut locks = LOCKS
            .get_or_init(Locks::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Arc::clone(locks.entry(key).or_default())
    };
    let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
    generate()
}

/// Wait out a stopped DevTools bridge thread off the event loop.
///
/// Both bridges hand a signalled (and, for devtools, already muted) thread
/// back as a [`Teardown`] instead of joining it, because a bridge thread can
/// be parked in a call this side cannot bound — an `adb` probe against an
/// unresponsive device has no wall-clock timeout at all. Waiting for one here
/// would freeze the whole workbench: no repaint, no input, not even quit, on
/// a path every Android session's terminal transition takes. So the wait goes
/// to `spawn_blocking`, the same pool the other blocking effects in
/// `apply_effect` use (`LaunchSessions`, `RunDoctor`, the ad-hoc build/clean
/// sessions), and degrades to a lagging background task instead.
///
/// Only the *waiting* is deferred: each bridge's own bookkeeping already
/// happened synchronously above, in effect order, so two effects for the same
/// session can never be reordered by the blocking pool.
///
/// **Quit.** On the way out of [`run_loop`] each bridge's `Drop` signals every
/// remaining thread and then waits *inline* against one shared deadline —
/// there is no loop left to protect, and a torn-down bridge must not leave an
/// `adb forward` behind if it can help it. Any teardown still parked in the
/// blocking pool is waited out the same bounded way by the runtime's own
/// shutdown. So quitting with a wedged device costs a bounded pause (a
/// fraction of a second), never a hang.
fn spawn_teardown(teardown: Option<Teardown>) {
    if let Some(teardown) = teardown {
        tokio::task::spawn_blocking(move || teardown.wait());
    }
}

/// Enact a mouse-capture toggle: a failure (a terminal that rejects
/// the sequence) is logged and ignored — the whole UI has keyboard parity, so
/// capture is never load-bearing.
fn set_mouse_capture(on: bool) {
    let result = if on {
        enable_mouse_capture()
    } else {
        disable_mouse_capture()
    };
    if let Err(e) = result {
        eprintln!("frust-tui: toggling mouse capture failed: {e}");
    }
    // The terminal-level toggle and the persisted
    // preference always travel together (this effect only ever fires from
    // `Message::ToggleMouseCapture`) — best-effort, like every other
    // settings write.
    crate::engine::save_mouse_capture(on);
}

/// Mint an id for an ad-hoc (build/clean) session — see `run_loop`'s
/// `next_adhoc_id` doc comment for why this never collides with a
/// `Supervisor`-issued id.
fn next_adhoc_session_id(next_adhoc_id: &mut u64) -> SessionId {
    let id = SessionId(*next_adhoc_id);
    *next_adhoc_id = next_adhoc_id.saturating_sub(1);
    id
}

/// Run `frust-drive`'s validator set off the UI thread (blocking `rustc`/
/// `cargo-ndk`/`xcrun` invocations), posting the flattened results back as
/// [`Message::DoctorResults`] — the titlebar chip's live source.
fn spawn_doctor_run(tx: UnboundedSender<Message>) {
    tokio::task::spawn_blocking(move || {
        let env = RealEnv;
        let ctx = DoctorCtx {
            runner: &RealProcessRunner,
            env: &env,
            is_macos: cfg!(target_os = "macos"),
        };
        let validators = doctor::default_validators();
        let results = doctor::run_all(&ctx, &validators)
            .into_iter()
            .map(|(name, validation)| DoctorCheck {
                name,
                status: validation.status,
                messages: validation.messages,
            })
            .collect();
        let _ = tx.send(Message::DoctorResults(results));
    });
}

/// Run `frust-drive`'s component-level report off the UI thread (the same
/// blocking probes `spawn_doctor_run` runs, reshaped by `build_report` into the
/// grouped Prerequisites/Android/iOS/Desktop components + fix commands the
/// bootstrap wizard consumes), posting it back as [`Message::BootstrapReport`]
/// — the titlebar chip's rollup source.
fn spawn_bootstrap_report(tx: UnboundedSender<Message>) {
    tokio::task::spawn_blocking(move || {
        let env = RealEnv;
        let ctx = DoctorCtx {
            runner: &RealProcessRunner,
            env: &env,
            is_macos: cfg!(target_os = "macos"),
        };
        let report = doctor::build_report(&ctx);
        let _ = tx.send(Message::BootstrapReport(report));
    });
}

/// Run a bootstrap wizard's guided fix command off the UI thread as a
/// supervised session — one command, never chained (the wizard only ever emits
/// an `auto_runnable` fix). It streams through the same ad-hoc-session machinery
/// [`launch_clean_session`] uses (`RegisterSession` + a `run_streaming` line
/// sink into the session's log tab, never the raw-mode tty), and on exit
/// re-runs the preflight report ([`Message::RunBootstrapReport`]) so the chip
/// and wizard reflect the now-fixed component — the fresh-machine flow.
fn launch_bootstrap_fix_session(
    program: String,
    args: Vec<String>,
    label: String,
    id: SessionId,
    tx: UnboundedSender<Message>,
) {
    // Bootstrap fixes (`rustup target add …`, `cargo install cargo-ndk`) are
    // machine-global — no project root, so the session groups under a synthetic
    // "toolchain" root that keeps its tab distinct from any project's sessions.
    let root = PathBuf::from("toolchain");
    let _ = tx.send(Message::RegisterSession {
        id,
        project_root: root,
        target_label: format!("fix: {label}"),
        // A toolchain fix runs `rustup`/`cargo`, not the app — there is no
        // devtools service to reach.
        devtools: DevtoolsLaunch::unavailable(),
        // …and it occupies no run target, so it neither blocks nor is
        // blocked by a launch.
        target: None,
    });
    tokio::task::spawn_blocking(move || {
        let _ = tx.send(session_state(id, SessionState::Building));
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let result = {
            let mut on_line = |line: &str| {
                let _ = tx.send(session_line(id, line.to_string()));
            };
            RealProcessRunner
                .run_streaming(&program, &arg_refs, None, &[], &mut on_line)
                .with_context(|| format!("failed to run `{program}`"))
        };
        let terminal = match result {
            Ok(out) if out.success => SessionState::Exited(true),
            Ok(out) => {
                if !out.stderr.trim().is_empty() {
                    let _ = tx.send(session_line(id, out.stderr.trim().to_string()));
                }
                SessionState::Exited(false)
            }
            Err(err) => {
                let _ = tx.send(session_line(id, format!("error: {err:#}")));
                SessionState::Exited(false)
            }
        };
        let _ = tx.send(session_state(id, terminal));
        // Re-preflight so the chip/wizard pick up the fixed component.
        let _ = tx.send(Message::RunBootstrapReport);
    });
}

/// Drive a resolved build off the UI thread directly through `frust-drive`'s
/// `android_build`/`ios_build` pipelines (never shelling out itself),
/// reporting progress as a session reusing the tab/log-view machinery: a
/// `RegisterSession` gives it a home, each built artifact path arrives as a
/// `"Built: {path}"` line (`SessionView::built_artifact_paths` parses it back
/// out), and the pipeline's `Result` becomes the terminal `Exited` state.
fn launch_build_session(spec: BuildSpec, id: SessionId, tx: UnboundedSender<Message>) {
    let _ = tx.send(Message::RegisterSession {
        id,
        project_root: spec.project_root.clone(),
        target_label: format!("build {}", build_target_label(&spec.target)),
        // A build session produces an artifact; nothing is running to inspect,
        // and nothing occupies a run target.
        devtools: DevtoolsLaunch::unavailable(),
        target: None,
    });
    tokio::task::spawn_blocking(move || {
        let _ = tx.send(session_state(id, SessionState::Building));
        // The drive build cores are print-free: their streamed gradle/
        // xcodebuild output arrives through this `on_line` sink (routed into
        // the build session's log tab) instead of `println!`ing to the raw-mode
        // TUI terminal, which would garble the whole screen (the tty-garbling
        // fix). Scoped so the `&tx` borrow ends before `tx` is reused below.
        let result = {
            let mut on_line = |line: &str| {
                let _ = tx.send(session_line(id, line.to_string()));
            };
            run_build(&RealProcessRunner, &spec, &mut on_line)
        };
        let terminal = match result {
            Ok(paths) => {
                for path in paths {
                    let _ = tx.send(session_line(id, format!("Built: {}", path.display())));
                }
                SessionState::Exited(true)
            }
            Err(err) => {
                let _ = tx.send(session_line(id, format!("error: {err:#}")));
                SessionState::Exited(false)
            }
        };
        let _ = tx.send(session_state(id, terminal));
    });
}

/// The blocking build call, dispatching on the resolved [`BuildTargetSpec`]
/// into `android_build::build`/`ios_build::build`. `on_line` is the print-free
/// drive cores' line sink — the caller routes it into the build session's log
/// tab (never the raw-mode tty; the tty-garbling fix).
///
/// [`NO_EXTRA_FEATURES`] is passed to both mobile pipelines: the workbench's
/// build modal exposes mode/flavor/defines/version, not cargo features, so a
/// TUI build compiles exactly what the mode selects — the `--features`
/// passthrough is a CLI flag surface only.
fn run_build(
    runner: &dyn ProcessRunner,
    spec: &BuildSpec,
    on_line: &mut dyn FnMut(&str),
) -> Result<Vec<PathBuf>> {
    match &spec.target {
        BuildTargetSpec::Apk {
            split_per_abi,
            abis,
        } => {
            let target = AndroidArtifact::Apk {
                split_per_abi: *split_per_abi,
                abis: abis.clone(),
            };
            android_build::build(
                runner,
                &spec.project_root,
                &spec.info,
                &target,
                NO_EXTRA_FEATURES,
                on_line,
            )
            .map(|artifacts| artifacts.paths)
        }
        BuildTargetSpec::Appbundle => android_build::build(
            runner,
            &spec.project_root,
            &spec.info,
            &AndroidArtifact::Appbundle,
            NO_EXTRA_FEATURES,
            on_line,
        )
        .map(|artifacts| artifacts.paths),
        BuildTargetSpec::IosApp {
            simulator,
            codesign,
        } => {
            let target = IosArtifact::App {
                simulator: *simulator,
                codesign: *codesign,
            };
            ios_build::build(
                runner,
                &spec.project_root,
                &spec.info,
                &target,
                NO_EXTRA_FEATURES,
                on_line,
            )
            .map(|artifacts| artifacts.paths)
        }
        BuildTargetSpec::Ipa { export_method } => {
            let target = IosArtifact::Ipa {
                export_method: export_method.clone(),
            };
            ios_build::build(
                runner,
                &spec.project_root,
                &spec.info,
                &target,
                NO_EXTRA_FEATURES,
                on_line,
            )
            .map(|artifacts| artifacts.paths)
        }
        // The desktop pipeline reports non-fatal observations (a missing or
        // too-small icon, a generated Info.plist, an unsigned .app) as typed
        // notes on its report rather than printing them — this is the one
        // place they become log lines. Its failures are a typed
        // `DesktopBuildError` (host lock, manifest, compile, codesign), which
        // `?` carries to the caller's `error: {err:#}` line: never a raw
        // stderr dump into the workbench's raw-mode terminal.
        BuildTargetSpec::DesktopBundle { target } => {
            let report =
                desktop_build::build(runner, &spec.project_root, &spec.info, *target, on_line)?;
            for note in &report.notes {
                on_line(&format!("note: {note}"));
            }
            Ok(vec![report.root, report.executable])
        }
    }
}

/// The build-session tab label per artifact kind (`build apk`/`build ios`/
/// `build linux`/…).
fn build_target_label(target: &BuildTargetSpec) -> &'static str {
    match target {
        BuildTargetSpec::Apk { .. } => "apk",
        BuildTargetSpec::Appbundle => "appbundle",
        BuildTargetSpec::IosApp { .. } => "ios",
        BuildTargetSpec::Ipa { .. } => "ipa",
        BuildTargetSpec::DesktopBundle { target } => target.as_str(),
    }
}

/// Run `cargo clean` + remove the generated Android/iOS build directories for
/// `project_root` off the UI thread, reporting progress the same way
/// [`launch_build_session`] does.
fn launch_clean_session(project_root: PathBuf, id: SessionId, tx: UnboundedSender<Message>) {
    let _ = tx.send(Message::RegisterSession {
        id,
        project_root: project_root.clone(),
        target_label: "clean".to_string(),
        // A clean session removes build output; nothing is running to inspect,
        // and nothing occupies a run target.
        devtools: DevtoolsLaunch::unavailable(),
        target: None,
    });
    tokio::task::spawn_blocking(move || {
        let _ = tx.send(session_state(id, SessionState::Building));
        let terminal = match run_clean(&RealProcessRunner, &project_root, &tx, id) {
            Ok(()) => SessionState::Exited(true),
            Err(err) => {
                let _ = tx.send(session_line(id, format!("error: {err:#}")));
                SessionState::Exited(false)
            }
        };
        let _ = tx.send(session_state(id, terminal));
    });
}

/// The blocking clean call: delegates to [`frust_drive::clean::run`] via the
/// injected [`ProcessRunner`], reporting each step as a session line.
///
/// See [`frust_drive::build_dirs`] for the directory list. The streaming
/// path's `on_line` sink is forwarded straight into the session's log tab:
/// `cargo clean`'s own stdout now streams live into the log.
///
/// `CleanReport` contract: [`launch_clean_session`] maps `Ok`/`Err` from this
/// function straight onto `SessionState::Exited(true)`/`Exited(false)`, so a
/// [`frust_drive::clean::CleanReport::Cleaned`]`{ cargo_clean_succeeded:
/// false }` must come back as an `Err` here — a bare `let _ =` discarding the
/// report would silently land a failed `cargo clean` at `Exited(true)`. The
/// failure line itself (`` `cargo clean` failed:\n... ``) is already pushed
/// into the log by `frust_drive::clean::run`'s own `on_line` sink above,
/// before this function ever returns, so nothing here re-prints it — the
/// `Err` this returns exists purely to drive the session-state mapping.
/// [`frust_drive::clean::CleanReport::NotAFrustProject`] and a successful
/// clean both stay `Ok(())`.
fn run_clean(
    runner: &dyn ProcessRunner,
    project_dir: &Path,
    tx: &UnboundedSender<Message>,
    id: SessionId,
) -> Result<()> {
    let report = frust_drive::clean::run(runner, project_dir, &mut |line: &str| {
        let _ = tx.send(session_line(id, line.to_string()));
    })?;
    if let frust_drive::clean::CleanReport::Cleaned {
        cargo_clean_succeeded: false,
    } = report
    {
        anyhow::bail!("`cargo clean` failed");
    }
    Ok(())
}

/// One single-line [`SessionEventKind::Lines`] batch message for `id`.
fn session_line(id: SessionId, text: String) -> Message {
    Message::Session(SessionEvent {
        id,
        kind: SessionEventKind::Lines(vec![text]),
    })
}

/// One [`SessionEventKind::State`] message for `id`.
fn session_state(id: SessionId, state: SessionState) -> Message {
    Message::Session(SessionEvent {
        id,
        kind: SessionEventKind::State(state),
    })
}

/// Apply a catalog plugin's contributions to `project_root` off the UI thread
/// via [`frust_drive::plugin::add_plugin_from`] over `catalog` — the catalog
/// the dialog showed, so a plugin a dependency declares applies (format-preserving file edits, so
/// cheap), posting [`Message::AddPluginSucceeded`] with the per-edit report, or
/// [`Message::AddPluginFailed`] with the typed error rendered — the Add Plugin
/// dialog's apply step.
fn spawn_add_plugin(
    project_root: PathBuf,
    id: String,
    catalog: PluginCatalog,
    features: Vec<String>,
    tx: UnboundedSender<Message>,
) {
    tokio::task::spawn_blocking(move || {
        let feature_refs: Vec<&str> = features.iter().map(String::as_str).collect();
        let msg =
            match frust_drive::plugin::add_plugin_from(&project_root, &catalog, &id, &feature_refs)
            {
                Ok(report) => Message::AddPluginSucceeded(report),
                Err(e) => Message::AddPluginFailed(e.to_string()),
            };
        let _ = tx.send(msg);
    });
}

/// Discover the plugins `project_root`'s dependencies declare off the UI thread
/// (`cargo metadata` runs), posting [`Message::AddPluginDiscovered`]. A failed
/// discovery posts the built-in catalog and one warning.
fn spawn_discover_plugins(project_root: PathBuf, tx: UnboundedSender<Message>) {
    tokio::task::spawn_blocking(move || {
        let _ = tx.send(discover_plugins(&RealProcessRunner, project_root));
    });
}

/// The [`Message::AddPluginDiscovered`] for `project_root`, read through
/// `runner` — the same call the command line makes.
fn discover_plugins(runner: &dyn ProcessRunner, project_root: PathBuf) -> Message {
    let found = frust_drive::plugin::project_catalog_or_built_in(
        &frust_drive::packages::CargoLocator::new(runner),
        &project_root,
    );
    Message::AddPluginDiscovered {
        project_root,
        catalog: found.catalog,
        warnings: found.warnings.iter().map(ToString::to_string).collect(),
    }
}

/// Scaffold a new project off the UI thread via
/// `frust_drive::scaffold::generate` (the template is embedded, so this is
/// cheap), then wire its Android/iOS projects to the resolved shell crates
/// ([`frust_drive::platform_wiring::sync`], one `cargo metadata` run).
/// Posts [`Message::ScaffoldSucceeded`] with the new project's absolute root,
/// or [`Message::ScaffoldFailed`] with a rendered error chain; a wiring
/// failure does not fail the scaffold — it follows as a warn toast.
fn scaffold_project(
    directory: String,
    project_name: String,
    arch: Option<String>,
    tx: UnboundedSender<Message>,
) {
    tokio::task::spawn_blocking(move || {
        let wire = |root: &Path| frust_drive::platform_wiring::sync(root).map(|_| ());
        let messages = match do_scaffold(&directory, &project_name, arch.as_deref(), &wire) {
            Ok((project_root, wiring)) => scaffold_messages(project_root, wiring),
            Err(e) => vec![Message::ScaffoldFailed(format!("{e:#}"))],
        };
        for msg in messages {
            let _ = tx.send(msg);
        }
    });
}

/// What a successful scaffold reports: the success itself, then — when the
/// platform wiring failed — a warn toast saying the project is fine and that
/// launching it on Android/iOS (or `frust run`/`frust build`) redoes the
/// wiring. Stderr is invisible under the raw-mode TUI, so a toast is the only
/// place the failure can surface.
fn scaffold_messages(
    project_root: PathBuf,
    wiring: Result<(), frust_drive::platform_wiring::SyncError>,
) -> Vec<Message> {
    let mut messages = vec![Message::ScaffoldSucceeded { project_root }];
    if let Err(err) = wiring {
        messages.push(Message::Notify {
            level: ToastKind::Warn,
            text: format!(
                "project created, but its Android/iOS wiring failed: {err} — `frust run` / \
                 `frust build` for Android or iOS retry it"
            ),
        });
    }
    messages
}

/// The blocking scaffold: resolve `directory` against the process cwd, render
/// the embedded template with a default org/description and the crates.io
/// `frust` release, run `wire` on the generated project, and return the new
/// project's absolute root beside the wiring's outcome. Only a scaffold
/// failure is an `Err`; the project exists whatever `wire` answers.
fn do_scaffold(
    directory: &str,
    project_name: &str,
    arch: Option<&str>,
    wire: &dyn Fn(&Path) -> Result<(), frust_drive::platform_wiring::SyncError>,
) -> Result<(PathBuf, Result<(), frust_drive::platform_wiring::SyncError>)> {
    let dest = resolve_dest(directory)?;
    let ctx = TemplateContext {
        title_case_name: scaffold::title_case(project_name),
        project_name: project_name.to_string(),
        // The wizard doesn't collect org/description yet — use the same
        // defaults the CLI's `frust create` applies.
        org: "com.example".to_string(),
        description: "A new Frust application.".to_string(),
        frust_version: env!("CARGO_PKG_VERSION").to_string(),
        // The TUI always scaffolds the published crates.io release (the
        // workspace version is shared with the CLI). Path mode is not offered
        // here; framework developers use `frust create --frust-path`.
        frust: frust_drive::scaffold::FrustDependency::Registry {
            version: env!("CARGO_PKG_VERSION").to_string(),
        },
        deeplink_scheme: None,
        deeplink_host: None,
    };
    scaffold::generate(&dest, &ctx, None, false, arch)
        .with_context(|| format!("scaffolding into `{}`", dest.display()))?;
    // `canonicalize` alone returns a Windows verbatim (`\\?\C:\...`) path on
    // that host; `canonicalize_simplified` strips it back to the plain
    // drive form so the toast/sidebar (and whatever persists this root next)
    // never carry it forward.
    let root = frust_drive::host_path::canonicalize_simplified(&dest).unwrap_or(dest);
    let wiring = wire(&root);
    Ok((root, wiring))
}

/// Resolve the wizard's directory string against the process cwd (an absolute
/// path is used as-is).
fn resolve_dest(directory: &str) -> Result<PathBuf> {
    let dir = Path::new(directory);
    if dir.is_absolute() {
        Ok(dir.to_path_buf())
    } else {
        let cwd = std::env::current_dir().context("reading current directory")?;
        Ok(cwd.join(dir))
    }
}

/// Discover devices off the UI thread (the `frust-drive` discoverer set is
/// blocking — `adb`/`xcrun` invocations), posting the result back as
/// [`Message::DevicesLoaded`]. A dropped receiver (shutdown) just drops the
/// send.
fn spawn_device_discovery(tx: UnboundedSender<Message>) {
    tokio::task::spawn_blocking(move || {
        let discoverers = default_discoverers();
        let (devices, _notes) = discover_all(&RealProcessRunner, &discoverers);
        let _ = tx.send(Message::DevicesLoaded(devices));
    });
}

/// Launch one supervised session per spec (the run-config modal's checked
/// targets), registering each successfully-started session back into the model
/// so its events have a home. A spec that fails to start (e.g. a Release
/// desktop `cargo run` that can't spawn) is skipped and reported as a warn
/// toast — stderr is invisible under the raw-mode TUI, and on the restart path
/// the tab being replaced is already gone, so a silent skip would leave the
/// user with no tab and no explanation. A device pipeline that fails mid-build,
/// and a Debug/Profile desktop session whose dependency-graph resolve or
/// late `cargo run` spawn fails on its own thread, instead surface the error
/// as a line in their own session tab.
fn launch_sessions(
    specs: Vec<SessionSpec>,
    supervisor: &mut Supervisor,
    tx: &UnboundedSender<Message>,
    records: &mut McpSessionRecords,
) -> Vec<(SessionId, bool)> {
    let mut started = Vec::with_capacity(specs.len());
    for spec in specs {
        match supervisor.start(&spec) {
            Ok(id) => {
                started.push((id, matches!(spec.target, DeviceTarget::Desktop)));
                let _ = tx.send(Message::RegisterSession {
                    id,
                    project_root: spec.project_root.clone(),
                    target_label: target_label(&spec.target),
                    devtools: devtools_launch(&spec),
                    // An app launch owns its target until it goes terminal —
                    // what `AppState::live_session_for` reads to refuse a
                    // second launch of this project onto the same place.
                    target: Some(SessionTarget::of(&spec.target)),
                });
                // Record the launch even with no MCP server running: an agent
                // that connects later must see the sessions the *user*
                // started, not only its own (one session world), and nothing
                // can reconstruct a spec after the fact.
                records.insert(id, spec);
            }
            Err(err) => {
                let _ = tx.send(Message::Notify {
                    level: ToastKind::Warn,
                    text: format!(
                        "failed to start {}: {err:#} — relaunch it with o",
                        target_label(&spec.target)
                    ),
                });
            }
        }
    }
    started
}

/// The launch-side handles [`launch_hot_sessions`] needs from
/// [`apply_effect`]'s context.
struct LaunchCtx<'a> {
    /// Launches what cannot run hot.
    supervisor: &'a mut Supervisor,
    /// Launches what can.
    hot: &'a mut HotSessions,
    /// Mints a hot session's id: like an ad-hoc session, it never goes
    /// through `Supervisor::start`, so it takes an id from the same downward
    /// range that can never collide with the supervisor's.
    next_adhoc_id: &'a mut u64,
    /// The engine channel.
    tx: &'a UnboundedSender<Message>,
    /// The launch records each session is recorded in.
    records: &'a mut McpSessionRecords,
}

/// Launch specs hot — the hot-capable specs of a run-config or
/// run-on-all-devices launch (`Effect::LaunchHotSessions`), and every
/// relaunch of a hot or watched session.
///
/// A spec that can run hot ([`SessionSpec::hot_precondition`]: a debug
/// desktop, Android device or iOS simulator build) becomes a
/// [`HotSessions`] entry: registered, recorded, sent `EnableWatch` when
/// `auto_apply` asks for a watcher ("Auto-apply on save", or a watched
/// session's relaunch), and marked hot (`HotSessionStarted`) here,
/// synchronously and in that order, and only then started, so the engine
/// has the tab (and its flags) before the worker's first event. Its start —
/// the fat build, then the fat image spawned directly, on Android packaged,
/// installed and launched, or on an iOS simulator built through the Xcode
/// fat build, `simctl install`ed and `simctl launch`ed — runs on the
/// worker's own thread. Anything else launches exactly as
/// [`launch_sessions`] does; with `auto_apply` it keeps restart-on-save,
/// with an Info toast naming the precondition that kept a watchable target
/// cold.
fn launch_hot_sessions(specs: Vec<SessionSpec>, auto_apply: bool, ctx: &mut LaunchCtx<'_>) {
    let mut cold = Vec::new();
    for spec in specs {
        match spec.hot_precondition() {
            Ok(()) => {
                let id = next_adhoc_session_id(ctx.next_adhoc_id);
                let _ = ctx.tx.send(Message::RegisterSession {
                    id,
                    project_root: spec.project_root.clone(),
                    target_label: target_label(&spec.target),
                    devtools: devtools_launch(&spec),
                    target: Some(SessionTarget::of(&spec.target)),
                });
                ctx.records.insert(id, spec.clone());
                if auto_apply {
                    let _ = ctx.tx.send(Message::EnableWatch { session: id });
                }
                let _ = ctx.tx.send(Message::HotSessionStarted { session: id });
                if let Err(err) = ctx.hot.start(id, spec, ctx.tx) {
                    let _ = ctx.tx.send(session_line(
                        id,
                        format!("error: spawning the hot session thread failed: {err}"),
                    ));
                    let _ = ctx.tx.send(session_state(id, SessionState::Exited(false)));
                }
            }
            Err(reason) => {
                if auto_apply && SessionTarget::of(&spec.target).supports_watch() {
                    let _ = ctx.tx.send(Message::Notify {
                        level: ToastKind::Info,
                        text: format!("Watch restarts this session on save: {reason}"),
                    });
                }
                cold.push(spec);
            }
        }
    }
    if !cold.is_empty() {
        let started = launch_sessions(cold, ctx.supervisor, ctx.tx, ctx.records);
        if auto_apply {
            enable_watch_on(&started, ctx.tx);
        }
    }
}

/// The hot session an embedded MCP server's `stop_app` (`true`) or
/// `restart_app` (`false`) names, when it names one. `serve_command` stops
/// through the supervisor only, which does not own a hot session, so the
/// runner completes the stop itself.
fn hot_session_named(command: &McpCommand, hot: &HotSessions) -> Option<(SessionId, bool)> {
    let (id, stop) = match command {
        McpCommand::StopApp { id, .. } => (id.0, true),
        McpCommand::RestartApp { id, .. } => (id.0, false),
        _ => return None,
    };
    let session = SessionId(id);
    hot.contains(session).then_some((session, stop))
}

/// What a launched app session's own config says about reaching its devtools
/// service (workbook §B12): the build mode decides whether the listener is
/// even compiled in, and an Android target additionally needs its `adb`
/// serial so the bridge can forward the device-loopback port to the host.
fn devtools_launch(spec: &SessionSpec) -> DevtoolsLaunch {
    let android_serial = match &spec.target {
        DeviceTarget::Device(device) if device.platform == Platform::Android => {
            Some(device.id.clone())
        }
        DeviceTarget::Device(_) | DeviceTarget::Desktop => None,
    };
    DevtoolsLaunch::from_launch(spec.build.mode, android_serial)
}

/// The short tab label for a launch target (`desktop`, or the device name).
fn target_label(target: &DeviceTarget) -> String {
    match target {
        DeviceTarget::Desktop => "desktop".to_string(),
        DeviceTarget::Device(device) => device.name.clone(),
    }
}

/// Translate one crossterm event into zero or more engine messages, using the
/// current frame's mouse regions for hit-testing.
fn translate_event(event: Event, state: &AppState, regions: &MouseRegions) -> Vec<Message> {
    match event {
        Event::Key(key) => {
            if key.kind == KeyEventKind::Release {
                return vec![];
            }
            translate_key(key.code, key.modifiers, state)
        }
        Event::Mouse(m) => {
            let (x, y) = (m.column, m.row);
            match m.kind {
                MouseEventKind::Moved => vec![Message::HoverChanged(regions.hover_at(x, y))],
                // Right-click opens a context menu for the row/pane under the
                // cursor; over empty space it closes an open menu.
                MouseEventKind::Down(CtMouseButton::Right) => match regions.context_at(x, y) {
                    Some(target) => vec![Message::OpenContextMenu { x, y, target }],
                    None if state.context_menu.is_some() => vec![Message::CloseContextMenu],
                    None => vec![],
                },
                MouseEventKind::Down(CtMouseButton::Left) => {
                    // A press on a drag region (splitter / scrollbar thumb)
                    // begins a drag and immediately applies the pressed
                    // position (a click on the scrollbar track jumps to it).
                    if let Some(kind) = regions.drag_at(x, y) {
                        vec![Message::DragStart(kind), Message::DragMove(x, y)]
                    } else if regions.hover_at(x, y) == Some(RegionId::CreateButton) {
                        vec![Message::CreatePressed]
                    } else {
                        vec![]
                    }
                }
                // A held-button move drives an in-progress drag.
                MouseEventKind::Drag(CtMouseButton::Left) => {
                    if state.active_drag.is_some() {
                        vec![Message::DragMove(x, y)]
                    } else {
                        vec![]
                    }
                }
                MouseEventKind::Up(CtMouseButton::Left) => {
                    if state.active_drag.is_some() {
                        vec![Message::DragEnd]
                    } else if state.create_pressed {
                        if regions.hover_at(x, y) == Some(RegionId::CreateButton) {
                            vec![Message::CreateActivate]
                        } else {
                            vec![Message::CreateCancel]
                        }
                    } else if let Some(msg) = regions.click_at(x, y) {
                        vec![msg]
                    } else if state.context_menu.is_some() {
                        // A left click outside the open menu dismisses it.
                        vec![Message::CloseContextMenu]
                    } else {
                        vec![]
                    }
                }
                MouseEventKind::ScrollDown => regions.scroll_at(x, y, true).into_iter().collect(),
                MouseEventKind::ScrollUp => regions.scroll_at(x, y, false).into_iter().collect(),
                _ => vec![],
            }
        }
        Event::Resize(w, h) => vec![Message::Resize(w, h)],
        _ => vec![],
    }
}

/// Translate one key press into engine messages, honoring the current mode
/// (search overlay open vs. normal) and screen (welcome vs. workbench).
///
/// Every log-view / tab action here has a mouse counterpart (tab click, wheel
/// scroll) — keyboard is the primary path, mouse additive (CODE_STANDARDS' TUI
/// keyboard-parity policy).
fn translate_key(code: KeyCode, mods: KeyModifiers, state: &AppState) -> Vec<Message> {
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    let alt = mods.contains(KeyModifiers::ALT);

    // Ctrl+Q always quits, even while typing a search or in a modal.
    if ctrl && matches!(code, KeyCode::Char('q')) {
        return vec![Message::Quit];
    }

    // Alt+m toggles mouse capture from anywhere — off hands the
    // terminal its native text selection back; keyboard operation stays whole.
    if alt && matches!(code, KeyCode::Char('m')) {
        return vec![Message::ToggleMouseCapture];
    }

    // An open context menu captures navigation keys — it sits on the top
    // z-layer above everything, so route to it before any modal/screen keys.
    if state.context_menu.is_some() {
        return match code {
            KeyCode::Esc => vec![Message::CloseContextMenu],
            KeyCode::Up => vec![Message::ContextMenuCursorUp],
            KeyCode::Down => vec![Message::ContextMenuCursorDown],
            KeyCode::Enter => vec![Message::ContextMenuActivate],
            _ => vec![],
        };
    }

    // While a modal is open it captures every other key. `active_modal` is
    // the single priority source — an exhaustive match here means a new
    // modal variant that isn't handled fails to compile rather than silently
    // falling through to the keys below.
    if let Some(modal) = state.active_modal() {
        return match modal {
            ActiveModal::Palette(palette) => translate_palette_key(code, mods, palette),
            ActiveModal::CreateWizard(wizard) => translate_wizard_key(code, mods, wizard.step),
            ActiveModal::Bootstrap(wizard) => translate_bootstrap_key(code, wizard),
            ActiveModal::AddPlugin(dialog) => translate_add_plugin_key(code, dialog),
            ActiveModal::RunConfig(modal) => translate_modal_key(code, mods, modal),
            ActiveModal::ProjectSwitcher => translate_switcher_key(code, state),
            // Modal exclusivity — see `crate::ui::render`'s
            // workbench-modal dispatch, which shares this same priority order.
            ActiveModal::DoctorPanel => translate_doctor_key(code),
            ActiveModal::McpPanel => translate_mcp_key(code),
            ActiveModal::DapSettings(settings) => translate_dap_settings_key(code, settings.focus),
            ActiveModal::BuildLauncher(launcher) => translate_build_key(code, mods, launcher),
            ActiveModal::CleanConfirm(_) => translate_clean_confirm_key(code),
            ActiveModal::QuitConfirm => translate_quit_confirm_key(code),
            ActiveModal::HelpOverlay => translate_help_key(code),
        };
    }

    // While the search overlay is open, keys edit the query.
    if state.search.open {
        return match code {
            KeyCode::Esc => vec![Message::SearchCancel],
            KeyCode::Enter => vec![Message::SearchCommit],
            KeyCode::Backspace => vec![Message::SearchBackspace],
            KeyCode::Char(c) if !ctrl => vec![Message::SearchInput(c)],
            _ => vec![],
        };
    }

    // Line-selection mode owns the whole key namespace for the active
    // session while it is engaged (see `translate_select_key`) — checked
    // after the blocks above, which are the surfaces that sit *over* the log
    // pane (an open context menu, a modal, the search overlay), and before
    // every other key below.
    if state.active_session().is_some_and(|s| s.select_mode) {
        return translate_select_key(code);
    }

    // `?` opens the keyboard/help overlay from either top-level screen —
    // checked here, after the modal/search-capture blocks above (so it
    // never fires while typing `?` into a text field) and before every other
    // key below.
    if !ctrl && !alt && matches!(code, KeyCode::Char('?')) {
        return vec![Message::OpenHelpOverlay];
    }

    let has_active_session = state.active_session().is_some();
    // An active tab with a launch target — the only kind `R` can restart.
    let has_app_session = state.active_session().is_some_and(|s| s.target.is_some());
    let active_running = state
        .active_session()
        .is_some_and(|s| !s.state.is_terminal());

    // Ctrl+C stops the active running session, else asks to quit (like `q`,
    // not the `Ctrl+Q` bypass — no running session here doesn't mean no live
    // session elsewhere, e.g. a background build tab).
    if ctrl && matches!(code, KeyCode::Char('c')) {
        return if active_running {
            vec![Message::StopSession]
        } else {
            vec![Message::RequestQuit]
        };
    }

    // `Ctrl+P` opens the fuzzy command palette from either screen (mouse
    // parity: the titlebar ⌘ affordance / status-bar hint); `:` is the vim-ish
    // shorthand, handled in the match below.
    if ctrl && matches!(code, KeyCode::Char('p')) {
        return vec![Message::OpenPalette];
    }

    let workbench = matches!(state.screen, Screen::Workbench);
    // `Ctrl+O` opens the titlebar project switcher (mouse parity: the ▾
    // chevron). Only meaningful once a workbench is open — the welcome
    // screen has no project to switch away from.
    if ctrl && matches!(code, KeyCode::Char('o')) && workbench {
        return vec![Message::ToggleProjectSwitcher];
    }
    // DevTools mode owns the whole normal-mode key namespace for the active
    // session tab while it is open (workbook §B12's full-screen namespace
    // swap, the same shape the doctor panel's own key map takes over with):
    // the session-level keys below (`r`/`b`/`x`/`/`/`f`/`z`/`l`) are out of
    // scope inside it, so it defines its own small map from a clean slate.
    // The global chords above (`Ctrl+Q`, `⌥m`, `Ctrl+C`, `Ctrl+P`, `?`) and
    // session-tab switching (`Tab`/`Shift+Tab`) deliberately still apply —
    // except `Tab` on the connected Performance tab, which `Message`s its
    // own chart↔breakdown focus cycle instead (see
    // `translate_devtools_key`'s doc).
    if let Some(devtools) = state.active_session().map(|s| &s.devtools)
        && devtools.open
    {
        return translate_devtools_key(code, state, devtools);
    }

    // Keyboard focus heuristic (this crate has no true focus system yet): with no
    // session open the devices panel owns the arrows/Space/Enter; once a
    // session is running the log view owns them (devices stay mouse- and
    // `o`-driven).
    let devices_focused = workbench && !has_active_session;

    match code {
        // Global quit — asks first with a live session (see `RequestQuit`);
        // `Ctrl+Q` above is the only unconditional bypass.
        KeyCode::Char('q') => vec![Message::RequestQuit],

        // `i` opens the Doctor panel from either screen (mouse parity: the
        // sidebar "Doctor" action). Doctor has its own unconditional `i` key;
        // `d` is DevTools-only (active sessions only); toolchain setup (the
        // old `i` destination) is reachable from inside the panel (`t` / its
        // "Toolchain setup" button) or straight from the titlebar toolchain
        // chip.
        KeyCode::Char('i') => vec![Message::OpenDoctorPanel],

        // `a` opens the Add Plugin dialog from either screen (mouse parity: the
        // sidebar "Add plugin" action / the palette). Gated on an open project
        // in `update` (a warn toast surfaces the reason on the welcome screen).
        KeyCode::Char('a') => vec![Message::OpenAddPlugin],

        // `m` opens the MCP panel and `M` starts/stops the embedded MCP
        // server, from either screen (workbook §B13) — the server hosts the
        // *workbench*, not one project, so neither is workbench-gated. Mouse
        // parity: the sidebar ACTIONS "MCP" row toggles it, the palette's
        // "MCP server…" row opens the panel. `Alt+m` (mouse capture) is
        // matched far above, so the two never collide.
        KeyCode::Char('m') => vec![Message::OpenMcpPanel],
        KeyCode::Char('M') => vec![Message::ToggleMcpServer],

        // `D` opens the DAP settings dialog from either screen — the embedded
        // debug adapter serves the *workbench*, like MCP, so it isn't
        // workbench-gated either. `d` is already taken twice over (DevTools
        // with a session open, the doctor panel without one), so the dialog
        // takes the shifted key and the server toggle lives inside it (`s`)
        // rather than claiming a second top-level binding. Mouse parity: the
        // sidebar ACTIONS "DAP" row; the palette carries both rows.
        KeyCode::Char('D') => vec![Message::OpenDapSettings],

        // `:` opens the command palette from either screen (the `Ctrl+P`
        // shorthand above).
        KeyCode::Char(':') => vec![Message::OpenPalette],

        // Welcome keyboard parity: Enter / c activate the Create button.
        KeyCode::Char('c') if matches!(state.screen, Screen::Welcome) => activate_create(state),
        KeyCode::Enter if matches!(state.screen, Screen::Welcome) => activate_create(state),

        // ── Project switcher + devices panel + run-config (workbench) ──
        // `p` toggles the titlebar project switcher (mouse parity: the ▾
        // chevron / a sidebar project-row click carries `SwitchProject`
        // directly — see `translate_switcher_key` for the open-dropdown keys).
        KeyCode::Char('p') if workbench => vec![Message::ToggleProjectSwitcher],
        // `n` opens the create wizard from the workbench (mouse parity: the
        // sidebar ACTIONS "New project" row).
        KeyCode::Char('n') if workbench => vec![Message::OpenCreateWizard],
        // `o`/`Enter` open the run-config modal primed with the panel
        // selection. `r` hot-patches the active *app* session now (the
        // fdemon/Flutter reload key; the pure core restarts a session that
        // is not hot, with a toast saying so) and claims nothing without
        // one. `R` re-runs discovery (mouse parity: the ⟳ affordance) —
        // except with an app session active, where `R` restarts it instead
        // (the keyboard twin of MCP `restart_app` / DAP `frustRestart`). An
        // ad-hoc build/clean tab has nothing to relaunch, so there `R` keeps
        // its discovery job rather than claiming a key that only refuses.
        KeyCode::Char('o') if workbench => vec![Message::OpenRunConfig],
        KeyCode::Char('r') if has_app_session => vec![Message::HotPatchNow],
        KeyCode::Char('R') if has_app_session => vec![Message::RestartSession],
        KeyCode::Char('R') if workbench => vec![Message::RefreshDevices],
        // `W` toggles "Watch: hot patch on save" on the active session (mouse
        // parity: the palette row). Free in every session context; the pure
        // core refuses it (with the `frust run --watch` wording) on anything
        // but a desktop app session.
        KeyCode::Char('W') if has_active_session => vec![Message::ToggleWatch],
        KeyCode::Enter if devices_focused => vec![Message::OpenRunConfig],
        KeyCode::Char(' ') if devices_focused => vec![Message::ToggleDeviceSelect],
        KeyCode::Up if devices_focused => vec![Message::DeviceCursorUp],
        KeyCode::Down if devices_focused => vec![Message::DeviceCursorDown],
        // `d` opens DevTools for the active session tab (workbook §B12) and
        // does nothing without a session (Doctor moved to its own `i` key to
        // avoid this collision — see above, sidebar ACTIONS row, and palette).
        // `b` opens the build launcher (mouse parity: the sidebar "Build" row).
        KeyCode::Char('d') if has_active_session => vec![Message::DevtoolsToggle],
        KeyCode::Char('b') if workbench => vec![Message::OpenBuildLauncher],
        // `c` copies a build session's artifact path(s) when one is active
        // (mirroring the welcome screen's own `c` for Create, a different
        // screen/context) — this binding exists *only* while a session is
        // active: the sidebar ACTIONS "Clean" row still opens the
        // clean-confirm dialog on click then, it just drops its own `c`
        // keyhint (see `views::workbench::render_sidebar`) since the key
        // means something else in that context. Without a session, `c` opens
        // the clean-confirm dialog directly (mouse parity: the sidebar
        // ACTIONS "Clean" row).
        KeyCode::Char('c') if has_active_session => vec![Message::CopyBuiltArtifacts],
        KeyCode::Char('c') if workbench => vec![Message::OpenCleanConfirm],

        // `s` toggles the narrow-terminal sidebar overlay (the
        // responsive breakpoint) — harmless above the narrow width, where
        // the sidebar already renders inline (see `views::workbench::render`).
        KeyCode::Char('s') if workbench => vec![Message::ToggleSidebarOverlay],
        // The overlay (when open) closes on `Esc` before the log-view's own
        // Esc arm below gets a chance (a closed overlay never intercepts it).
        KeyCode::Esc if state.sidebar_overlay_open => vec![Message::ToggleSidebarOverlay],

        // ── Log-view / tab controls (only meaningful with a session open) ──
        KeyCode::Char('x') if has_active_session => vec![Message::StopSession],
        // `X` closes the active tab (`Message::CloseActiveTab`): a live
        // session is stopped and removed once it lands terminal, an already
        // terminal one is removed on the spot (mouse parity: the session
        // tab's context-menu "Close tab" / "Stop & close" entry).
        KeyCode::Char('X') if has_active_session => vec![Message::CloseActiveTab],
        // `t` toggles the active session's perf sparkline panel.
        KeyCode::Char('t') if has_active_session => vec![Message::TogglePerfPanel],
        KeyCode::Tab if has_active_session => vec![Message::NextTab],
        KeyCode::BackTab if has_active_session => vec![Message::PrevTab],
        KeyCode::Char(c @ '1'..='9') if has_active_session => {
            vec![Message::SelectTab(c as usize - '1' as usize)]
        }
        KeyCode::Char('/') if has_active_session => vec![Message::SearchOpen],
        KeyCode::Char('f') if has_active_session => vec![Message::ToggleFollow],
        KeyCode::Char('w') if has_active_session => vec![Message::ToggleWrap],
        // `l`/`L` cycle the log status bar's level-filter chip forward/back
        // (workbook §B11 proposed `f`/`Shift+f`, but `f` is already
        // `ToggleFollow` — `l`/`L` is the free key chosen instead); `z`
        // toggles the nearest panic/backtrace block's fold state (mouse
        // parity: a click on its `▶ n frames…` row).
        KeyCode::Char('l') if has_active_session => vec![Message::CycleLevelFilter(1)],
        KeyCode::Char('L') if has_active_session => vec![Message::CycleLevelFilter(-1)],
        KeyCode::Char('z') if has_active_session => vec![Message::ToggleNearestFold],
        // `v` enters line-selection mode (`translate_select_key` owns every
        // key from there until it is left); `y` copies whatever is selected.
        KeyCode::Char('v') if has_active_session => vec![Message::SelectEnter],
        KeyCode::Char('y') if has_active_session => vec![Message::CopySelection],
        KeyCode::Up if has_active_session => vec![Message::LogScrollUp(1)],
        KeyCode::Down if has_active_session => vec![Message::LogScrollDown(1)],
        KeyCode::PageUp if has_active_session => vec![Message::LogScrollUp(PAGE_LINES)],
        KeyCode::PageDown if has_active_session => vec![Message::LogScrollDown(PAGE_LINES)],
        KeyCode::Home if has_active_session => vec![Message::LogScrollToTop],
        KeyCode::End if has_active_session => vec![Message::LogScrollToBottom],
        _ => vec![],
    }
}

/// Translate one key press while the active session's log view is in
/// **line-selection mode** (`v`): the cursor keys move the selection's end
/// instead of scrolling the pane, `y` copies the range (and leaves the mode),
/// and `Esc` — or `v` again — leaves it.
///
/// | Key | Message |
/// |-----|---------|
/// | `↑` / `k` / `Shift+↑` | [`Message::SelectMove`]`(-1)` |
/// | `↓` / `j` / `Shift+↓` | [`Message::SelectMove`]`(1)` |
/// | `PageUp` / `PageDown` | [`Message::SelectPage`]`(∓1)` |
/// | `Home` / `End` | [`Message::SelectHome`] / [`Message::SelectEnd`] |
/// | `y` | [`Message::CopySelection`] |
/// | `Esc` / `v` | [`Message::SelectExit`] |
///
/// **Every other key is swallowed** (an empty `Vec`), the same full-namespace
/// takeover [`translate_devtools_key`] performs for the DevTools pane: a
/// modal-opening or session-mutating key pressed by reflex mid-selection must
/// not fire behind the highlight. The exceptions are the global chords
/// matched above this table — `Ctrl+Q` (quit) and `Alt+m` (mouse capture) —
/// plus an already-open context menu / modal / search overlay, all of which
/// `translate_key` routes before it reaches here.
///
/// `Shift+↑`/`Shift+↓` need no arm of their own: the modifier is not part of
/// the match, so they land on the plain arrow arms as aliases (the shifted
/// pair is what extended a selection before the mode existed, so the muscle
/// memory keeps working).
fn translate_select_key(code: KeyCode) -> Vec<Message> {
    match code {
        KeyCode::Up | KeyCode::Char('k') => vec![Message::SelectMove(-1)],
        KeyCode::Down | KeyCode::Char('j') => vec![Message::SelectMove(1)],
        KeyCode::PageUp => vec![Message::SelectPage(-1)],
        KeyCode::PageDown => vec![Message::SelectPage(1)],
        KeyCode::Home => vec![Message::SelectHome],
        KeyCode::End => vec![Message::SelectEnd],
        KeyCode::Char('y') => vec![Message::CopySelection],
        KeyCode::Esc | KeyCode::Char('v') => vec![Message::SelectExit],
        _ => vec![],
    }
}

/// Translate one key press while the active session tab is showing DevTools
/// (workbook §B12's own key table, binding): `d` always returns to the log,
/// `1`–`4` jump to a tab and `[`/`]` cycle them (connected only — there is no
/// strip to move through otherwise), `r` retries a failed connection, and
/// `Tab`/`Shift+Tab` still switch session tabs everywhere except the
/// Performance tab, where `Tab` instead cycles its own chart↔breakdown focus
/// (§B12's Performance-tab row) — a tab keeps its own log/DevTools state, so
/// leaving and coming back lands right where you were. Every row has a mouse
/// equivalent: a tab pill, the Retry button, a chart column, and the status
/// row's back affordance.
///
/// **`Esc` is two-stage inside the Performance tab, one beyond what §B12
/// draws**: with a frame scrubbed, the first `Esc` only drops back to the
/// live tail ([`Message::DevtoolsPerfClearSelection`]); a second `Esc` (or
/// the first, with nothing selected) leaves DevTools
/// ([`Message::DevtoolsClose`]) same as every other screen. Without this, a
/// scrub session's only way out would also blow away the pinned frame in the
/// same keystroke.
///
/// **`Tab` is per-tab-scoped**: it cycles the active tab's own panes where
/// that tab has any (Performance's chart↔breakdown, Inspector's tree↔props)
/// and otherwise keeps its workbench meaning of switching session tabs — one
/// `on_<tab>` gate each, so a third tab claiming `Tab` adds a gate rather
/// than rewriting the arm.
///
/// **`r` means refresh only on a connected Inspector**, and retry only on the
/// failed screen — §B12's "mutually exclusive contexts, no live collision".
/// The two live in different [`DevtoolsPhase`] arms below, so neither can
/// shadow the other.
///
/// The [`DevtoolsPhase`] match is exhaustive: a new screen has to decide what
/// its keys do rather than silently inheriting another screen's.
fn translate_devtools_key(
    code: KeyCode,
    state: &AppState,
    devtools: &DevtoolsState,
) -> Vec<Message> {
    use crate::engine::{DevtoolsPhase, DevtoolsTab};

    let on_performance = devtools.active_tab == DevtoolsTab::Performance;
    let on_inspector = devtools.active_tab == DevtoolsTab::Inspector;
    let connected = matches!(devtools.phase(), DevtoolsPhase::Connected);

    match code {
        KeyCode::Char('q') => return vec![Message::RequestQuit],
        KeyCode::Char('d') => return vec![Message::DevtoolsClose],
        KeyCode::Esc => {
            if on_performance && devtools.performance.has_selection() {
                return vec![Message::DevtoolsPerfClearSelection];
            }
            return vec![Message::DevtoolsClose];
        }
        KeyCode::Tab if connected && on_performance => {
            return vec![Message::DevtoolsPerfFocusCycle];
        }
        KeyCode::Tab if connected && on_inspector => {
            return vec![Message::DevtoolsInspectorFocusCycle];
        }
        KeyCode::Tab => return vec![Message::NextTab],
        KeyCode::BackTab => return vec![Message::PrevTab],
        _ => {}
    }
    match devtools.phase() {
        DevtoolsPhase::Connected => match code {
            KeyCode::Char(c @ '1'..='4') => {
                vec![Message::DevtoolsTab(c as usize - '1' as usize)]
            }
            KeyCode::Char(']') => vec![Message::DevtoolsTabCycle(1)],
            KeyCode::Char('[') => vec![Message::DevtoolsTabCycle(-1)],
            // `←`/`→` scrub the Performance chart's selection across its
            // 120-frame window (§B12's Performance-tab row); meaningless on
            // any other tab.
            KeyCode::Left if on_performance => vec![Message::DevtoolsPerfScrub(-1)],
            KeyCode::Right if on_performance => vec![Message::DevtoolsPerfScrub(1)],
            // The Inspector tree: move, expand/collapse, re-pull.
            KeyCode::Up | KeyCode::Char('k') if on_inspector => {
                vec![Message::DevtoolsInspectorSelect(-1)]
            }
            KeyCode::Down | KeyCode::Char('j') if on_inspector => {
                vec![Message::DevtoolsInspectorSelect(1)]
            }
            KeyCode::Right | KeyCode::Enter | KeyCode::Char(' ') if on_inspector => {
                vec![Message::DevtoolsInspectorExpand]
            }
            KeyCode::Left if on_inspector => vec![Message::DevtoolsInspectorCollapse],
            KeyCode::Char('r') if on_inspector => vec![Message::DevtoolsInspectorRefresh],
            _ => vec![],
        },
        // `r` retries only where a retry is offered: a live session whose
        // connection failed. A session that has already ended has no service
        // left to reach, and the failed screen drops its Retry button to match.
        DevtoolsPhase::Failed => match code {
            KeyCode::Char('r')
                if state
                    .active_session()
                    .is_some_and(|s| !s.state.is_terminal()) =>
            {
                vec![Message::DevtoolsRetry]
            }
            _ => vec![],
        },
        // Passive screens: they resolve on their own (or, for a release
        // build, never) — nothing to drive from here.
        DevtoolsPhase::Discovering | DevtoolsPhase::Connecting | DevtoolsPhase::Unavailable => {
            vec![]
        }
    }
}

/// Translate one key press while the run-config modal is open. `Esc` cancels,
/// `Enter` launches, `Tab`/arrows move focus, `Space` toggles the focused
/// target, `←`/`→` cycle the build mode (only on the mode row), and printable
/// characters edit the focused text field (flavor/defines). Mouse parity: the
/// modal registers a click region per control.
fn translate_modal_key(
    code: KeyCode,
    mods: KeyModifiers,
    modal: &crate::engine::RunConfig,
) -> Vec<Message> {
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    let text_field = matches!(modal.focus, RunFocus::Flavor | RunFocus::Defines);
    match code {
        KeyCode::Esc => vec![Message::CloseRunConfig],
        KeyCode::Enter => vec![Message::RunConfigLaunch],
        KeyCode::Tab => vec![Message::RunConfigFocusNext],
        KeyCode::BackTab => vec![Message::RunConfigFocusPrev],
        KeyCode::Up => vec![Message::RunConfigFocusPrev],
        KeyCode::Down => vec![Message::RunConfigFocusNext],
        KeyCode::Left if modal.focus == RunFocus::Mode => vec![Message::RunConfigCycleMode(-1)],
        KeyCode::Right if modal.focus == RunFocus::Mode => vec![Message::RunConfigCycleMode(1)],
        KeyCode::Backspace => vec![Message::RunConfigBackspace],
        // A space toggles the focused target, unless a text field is focused
        // (where it's a literal character — `defines` is space-separated).
        KeyCode::Char(' ') if !text_field => vec![Message::RunConfigToggleTarget],
        KeyCode::Char(c) if text_field && !ctrl => vec![Message::RunConfigInput(c)],
        _ => vec![],
    }
}

/// Translate one key press while the create wizard is open, honoring the
/// current step: the text steps (name/directory) edit their field, the arch
/// step moves the card highlight, and `Enter`/`Esc` advance/step-back
/// everywhere. Mouse parity: the wizard registers Next/Back/Cancel buttons and
/// a click region per arch card.
fn translate_wizard_key(code: KeyCode, mods: KeyModifiers, step: WizardStep) -> Vec<Message> {
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    match step {
        WizardStep::Name | WizardStep::Directory => match code {
            KeyCode::Esc => vec![Message::CreateWizardBack],
            KeyCode::Enter | KeyCode::Tab => vec![Message::CreateWizardAdvance],
            KeyCode::Backspace => vec![Message::CreateWizardBackspace],
            KeyCode::Char(c) if !ctrl => vec![Message::CreateWizardInput(c)],
            _ => vec![],
        },
        WizardStep::Arch => match code {
            KeyCode::Esc => vec![Message::CreateWizardBack],
            KeyCode::Enter => vec![Message::CreateWizardAdvance],
            KeyCode::Left | KeyCode::Up => vec![Message::CreateWizardArchMove(-1)],
            KeyCode::Right | KeyCode::Down => vec![Message::CreateWizardArchMove(1)],
            _ => vec![],
        },
        WizardStep::Error => match code {
            KeyCode::Esc => vec![Message::CreateWizardBack],
            KeyCode::Enter => vec![Message::CreateWizardAdvance],
            _ => vec![],
        },
        // The off-thread scaffold is running — only Esc (a no-op back) is live.
        WizardStep::Scaffolding => match code {
            KeyCode::Esc => vec![Message::CreateWizardBack],
            _ => vec![],
        },
    }
}

/// Translate one key press while the titlebar project switcher is open.
/// `Esc` closes it, `↑`/`↓` move the highlighted row, `Enter` switches to the
/// highlighted row, and digits `1`-`9` jump straight to a project by index
/// (mouse parity: a dropdown item / sidebar project-row click).
fn translate_switcher_key(code: KeyCode, state: &AppState) -> Vec<Message> {
    match code {
        KeyCode::Esc => vec![Message::CloseProjectSwitcher],
        KeyCode::Up => vec![Message::ProjectSwitcherCursorUp],
        KeyCode::Down => vec![Message::ProjectSwitcherCursorDown],
        KeyCode::Enter => vec![Message::SwitchProject(state.project_switcher_cursor)],
        KeyCode::Char(c @ '1'..='9') => vec![Message::SwitchProject(c as usize - '1' as usize)],
        _ => vec![],
    }
}

/// Translate one key press while the doctor panel is open. `Esc` closes it,
/// `r` re-runs the validator set (mouse parity: the panel's Re-run button /
/// the titlebar chip), and `t` closes the panel and opens the bootstrap
/// wizard (mouse parity: the panel's "Toolchain setup" button) — the
/// toolchain-setup route via the panel now that `i` opens the panel.
fn translate_doctor_key(code: KeyCode) -> Vec<Message> {
    match code {
        KeyCode::Esc => vec![Message::CloseDoctorPanel],
        KeyCode::Char('r') => vec![Message::RunDoctor],
        KeyCode::Char('t') => vec![Message::OpenToolchainFromDoctor],
        _ => vec![],
    }
}

/// Translate one key press while the MCP panel is open (workbook §B13):
/// `s` starts or stops the embedded server without leaving the panel, and
/// `Esc`/`m` close it — closing the panel is never a stop. Mouse parity: the
/// panel's own Start/Stop and Close buttons.
fn translate_mcp_key(code: KeyCode) -> Vec<Message> {
    match code {
        KeyCode::Esc | KeyCode::Char('m') => vec![Message::CloseMcpPanel],
        KeyCode::Char('s') => vec![Message::ToggleMcpServer],
        _ => vec![],
    }
}

/// Translate one key press while the DAP settings dialog is open.
///
/// `Tab`/`↓`/`↑` walk the controls, `Enter`/`Space` activate the focused one,
/// `←`/`→` cycle the IDE selector from anywhere (moving focus there, exactly
/// as the run-config modal's mode selector does), `s` starts/stops the server
/// (the MCP panel's own key), `g` generates the IDE config, and `Esc`/`D`
/// close — closing is never a stop. Mouse parity: every row and both action
/// buttons register a click region.
///
/// Typed characters reach the port field **only while it has focus**, so the
/// `s`/`g` shortcuts are never swallowed by a text field the user isn't in —
/// and a port field the user *is* in never turns `s` into a server toggle.
fn translate_dap_settings_key(code: KeyCode, focus: crate::engine::DapFocus) -> Vec<Message> {
    use crate::engine::DapFocus;
    match code {
        KeyCode::Esc => vec![Message::CloseDapSettings],
        KeyCode::Tab | KeyCode::Down => vec![Message::DapSettingsFocusNext],
        KeyCode::BackTab | KeyCode::Up => vec![Message::DapSettingsFocusPrev],
        KeyCode::Left => vec![Message::DapSettingsCycleIde(-1)],
        KeyCode::Right => vec![Message::DapSettingsCycleIde(1)],
        // `Space` activates rather than typing: a space is never part of a
        // port, so the checkbox meaning wins even inside the field.
        KeyCode::Enter | KeyCode::Char(' ') => vec![Message::DapSettingsActivate],
        KeyCode::Backspace => vec![Message::DapSettingsBackspace],
        KeyCode::Char(c) if focus == DapFocus::Port => vec![Message::DapSettingsInput(c)],
        KeyCode::Char('D') => vec![Message::CloseDapSettings],
        KeyCode::Char('s') => vec![Message::ToggleDapServer],
        KeyCode::Char('g') => vec![Message::DapSettingsGenerate],
        _ => vec![],
    }
}

/// Translate one key press while the bootstrap wizard is open, honoring the
/// selected step. `Esc` closes it, `↑`/`↓` move the step-tree cursor,
/// `Tab`/`Shift+Tab` move the detail-pane fix cursor, `Space`/`Enter` toggle a
/// selected `Platforms` header (else `Enter` runs the selected fix), and `r`/`c`
/// run/copy the selected fix. Mouse parity: the wizard registers a click region
/// per step row, per fix row, and for the Run/copy/close affordances.
fn translate_bootstrap_key(code: KeyCode, wizard: &BootstrapWizard) -> Vec<Message> {
    let on_header = matches!(wizard.current_node(), BootstrapNode::PlatformsHeader);
    match code {
        KeyCode::Esc => vec![Message::CloseBootstrapWizard],
        KeyCode::Up => vec![Message::BootstrapNavUp],
        KeyCode::Down => vec![Message::BootstrapNavDown],
        KeyCode::Tab => vec![Message::BootstrapFixDown],
        KeyCode::BackTab => vec![Message::BootstrapFixUp],
        KeyCode::Char(' ') => vec![Message::BootstrapToggleExpand],
        // Enter toggles a header, otherwise runs the selected fix.
        KeyCode::Enter if on_header => vec![Message::BootstrapToggleExpand],
        KeyCode::Enter => vec![Message::BootstrapRunFix],
        KeyCode::Char('r') => vec![Message::BootstrapRunFix],
        KeyCode::Char('c') => vec![Message::BootstrapCopyFix],
        _ => vec![],
    }
}

/// Translate one key press while the Add Plugin dialog is open, honoring the
/// current step. `Esc` steps back / closes
/// everywhere; the select step moves the card highlight and `Enter` chooses;
/// the options step moves the feature cursor, `Space` toggles the focused
/// feature, and `Enter` applies; the report/error steps advance on `Enter`.
/// During the off-thread apply only `Esc` (a no-op back) is live — the create
/// wizard's `Scaffolding` precedent. Mouse parity: the view registers a click
/// region per card, per feature row, and for the Back/Apply/Cancel/close
/// affordances.
fn translate_add_plugin_key(code: KeyCode, dialog: &AddPluginDialog) -> Vec<Message> {
    match dialog.step {
        AddPluginStep::Select => match code {
            KeyCode::Esc => vec![Message::AddPluginBack],
            KeyCode::Enter => vec![Message::AddPluginAdvance],
            KeyCode::Up | KeyCode::Left => vec![Message::AddPluginSelectMove(-1)],
            KeyCode::Down | KeyCode::Right => vec![Message::AddPluginSelectMove(1)],
            _ => vec![],
        },
        AddPluginStep::Options => match code {
            KeyCode::Esc => vec![Message::AddPluginBack],
            KeyCode::Enter => vec![Message::AddPluginAdvance],
            KeyCode::Char(' ') => vec![Message::AddPluginToggleFeature],
            KeyCode::Up => vec![Message::AddPluginFeatureMove(-1)],
            KeyCode::Down => vec![Message::AddPluginFeatureMove(1)],
            _ => vec![],
        },
        AddPluginStep::Report | AddPluginStep::Error => match code {
            KeyCode::Esc => vec![Message::AddPluginBack],
            KeyCode::Enter => vec![Message::AddPluginAdvance],
            _ => vec![],
        },
        // The off-thread apply is running — only Esc (a no-op back) is live.
        AddPluginStep::Applying => match code {
            KeyCode::Esc => vec![Message::AddPluginBack],
            _ => vec![],
        },
    }
}

/// Translate one key press while the build-launcher modal is open — the same
/// shape as [`translate_modal_key`] (run-config), widened with the artifact
/// kind row (`←`/`→` cycles it) and the kind-conditional toggle rows
/// (`Space`).
fn translate_build_key(
    code: KeyCode,
    mods: KeyModifiers,
    launcher: &crate::engine::BuildLauncher,
) -> Vec<Message> {
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    let text_field = matches!(
        launcher.focus,
        BuildFocus::Flavor | BuildFocus::Defines | BuildFocus::ExportMethod
    );
    let toggle_row = matches!(
        launcher.focus,
        BuildFocus::SplitPerAbi | BuildFocus::Simulator | BuildFocus::NoCodesign
    );
    match code {
        KeyCode::Esc => vec![Message::CloseBuildLauncher],
        KeyCode::Enter => vec![Message::BuildLaunch],
        KeyCode::Tab => vec![Message::BuildFocusNext],
        KeyCode::BackTab => vec![Message::BuildFocusPrev],
        KeyCode::Up => vec![Message::BuildFocusPrev],
        KeyCode::Down => vec![Message::BuildFocusNext],
        KeyCode::Left if launcher.focus == BuildFocus::Kind => vec![Message::BuildCycleKind(-1)],
        KeyCode::Right if launcher.focus == BuildFocus::Kind => vec![Message::BuildCycleKind(1)],
        KeyCode::Left if launcher.focus == BuildFocus::Mode => vec![Message::BuildCycleMode(-1)],
        KeyCode::Right if launcher.focus == BuildFocus::Mode => vec![Message::BuildCycleMode(1)],
        KeyCode::Backspace => vec![Message::BuildBackspace],
        KeyCode::Char(' ') if toggle_row => vec![match launcher.focus {
            BuildFocus::SplitPerAbi => Message::BuildToggleSplitPerAbi,
            BuildFocus::Simulator => Message::BuildToggleSimulator,
            BuildFocus::NoCodesign => Message::BuildToggleNoCodesign,
            _ => unreachable!("guarded by `toggle_row`"),
        }],
        KeyCode::Char(c) if text_field && !ctrl => vec![Message::BuildInput(c)],
        _ => vec![],
    }
}

/// Translate one key press while the clean-confirm dialog is open. `Esc`
/// cancels, `Enter`/`y` confirms (mouse parity: the dialog's Clean/Cancel
/// buttons).
fn translate_clean_confirm_key(code: KeyCode) -> Vec<Message> {
    match code {
        KeyCode::Esc => vec![Message::CloseCleanConfirm],
        KeyCode::Enter | KeyCode::Char('y') => vec![Message::ConfirmClean],
        _ => vec![],
    }
}

/// Translate one key press while the quit-confirm dialog is open. `Esc`/`n`
/// cancels, `Enter`/`y` confirms (mouse parity: the dialog's Quit/Cancel
/// buttons); everything else is swallowed. `Ctrl+Q` still wins over this —
/// it is matched at the very top of `translate_key`, before modal routing —
/// so the deliberate bypass works even with this dialog already open.
fn translate_quit_confirm_key(code: KeyCode) -> Vec<Message> {
    match code {
        KeyCode::Esc | KeyCode::Char('n') => vec![Message::CloseQuitConfirm],
        KeyCode::Enter | KeyCode::Char('y') => vec![Message::ConfirmQuit],
        _ => vec![],
    }
}

/// Translate one key press while the keyboard/help overlay is open —
/// read-only reference content, so `Esc` or `?` again are its only
/// bindings.
fn translate_help_key(code: KeyCode) -> Vec<Message> {
    match code {
        KeyCode::Esc | KeyCode::Char('?') => vec![Message::CloseHelpOverlay],
        _ => vec![],
    }
}

/// Translate one key press while the command palette is open. `Esc` (or
/// `Ctrl+P`) closes it, `Enter` executes the selection, `↑`/`↓` move it,
/// `Backspace` edits the query, and printable characters extend the fuzzy
/// query. Mouse parity: each ranked row is a click target executing it.
fn translate_palette_key(
    code: KeyCode,
    mods: KeyModifiers,
    _palette: &crate::engine::Palette,
) -> Vec<Message> {
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    if ctrl && matches!(code, KeyCode::Char('p')) {
        return vec![Message::ClosePalette];
    }
    match code {
        KeyCode::Esc => vec![Message::ClosePalette],
        KeyCode::Enter => vec![Message::PaletteExecute],
        KeyCode::Up => vec![Message::PaletteCursorUp],
        KeyCode::Down => vec![Message::PaletteCursorDown],
        KeyCode::Backspace => vec![Message::PaletteBackspace],
        KeyCode::Char(c) if !ctrl => vec![Message::PaletteInput(c)],
        _ => vec![],
    }
}

/// The Create action, emitted only from the welcome screen (keyboard parity
/// with the button click).
fn activate_create(state: &AppState) -> Vec<Message> {
    if matches!(state.screen, crate::engine::Screen::Welcome) {
        vec![Message::CreateActivate]
    } else {
        vec![]
    }
}

/// Install a panic hook that restores the terminal before the previous hook
/// runs. Hooks fire in install order here (we call the saved one last), so the
/// terminal is always usable by the time a backtrace prints.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_mouse_capture();
        ratatui::restore();
        previous(info);
    }));
}

fn stdout() -> Stdout {
    io::stdout()
}

fn enable_mouse_capture() -> io::Result<()> {
    crossterm::execute!(stdout(), EnableMouseCapture)
}

fn disable_mouse_capture() -> io::Result<()> {
    crossterm::execute!(stdout(), DisableMouseCapture)
}

// ── Hot sessions ───────────────────────────────────────────────────────────

/// How long dropping [`HotSessions`] waits for its workers before detaching
/// them — the same budget `crate::supervise`'s bridge teardowns get.
const HOT_TEARDOWN_DEADLINE: Duration = Duration::from_millis(500);

/// The most app output lines one hot-session log batch carries.
const HOT_LINE_BATCH: usize = 512;

/// What a running hot session answers a settled save-burst with — the seam a
/// [`HotSessions`] worker drives: `frust-drive`'s [`HotSession`] in
/// production, a fake in tests. `Send` because the worker that starts the
/// session owns it on its own thread.
trait HotPatcher: Send {
    /// Patch the running app with `paths`' changes, or say why it must
    /// restart. Blocks for the thin build.
    fn on_change(&mut self, paths: &[PathBuf]) -> HotOutcome;
}

impl HotPatcher for HotSession {
    fn on_change(&mut self, paths: &[PathBuf]) -> HotOutcome {
        HotSession::on_change(self, paths)
    }
}

/// A watched session whose hot start was refused before anything ran
/// (`StartError::RestartRequired`: debuginfo off, an ambiguous bin, a
/// builder surprise) and which therefore runs cold, as `cargo run`: every
/// change answers that same restart, which is restart-on-save.
struct RestartOnly(RestartReason);

impl HotPatcher for RestartOnly {
    fn on_change(&mut self, _paths: &[PathBuf]) -> HotOutcome {
        HotOutcome::RestartRequired(self.0.clone())
    }
}

/// How a hot session's start ended.
enum HotStart {
    /// The app is up: `patcher` answers its changes and `child`, when there
    /// is one, carries its output and lifetime. `notice` is toasted once —
    /// why this session can only restart, when it can only restart.
    /// `teardown` runs once the app's stream has ended (stopped or on its
    /// own): a device app's `adb forward --remove` and `am force-stop`.
    Running {
        patcher: Box<dyn HotPatcher>,
        child: Option<StreamHandle>,
        notice: Option<String>,
        teardown: Option<AppTeardown>,
    },
    /// Nothing is running: `detail` is logged and the session ends
    /// `Exited(false)`.
    Failed(String),
}

/// The blocking start a hot worker runs first ([`real_hot_start`] in
/// production), handed the line sink its output goes to and the session's
/// stop flag, which a device start honours at each pipeline phase boundary.
type HotStarter = Box<dyn FnOnce(&mut dyn FnMut(&str), &AtomicBool) -> HotStart + Send>;

/// What ending a hot session's app takes beyond killing its stream (see
/// [`HotStart::Running`]'s `teardown`).
type AppTeardown = Box<dyn FnOnce() + Send>;

/// The teardown of an app launched on the Android device `serial`: remove
/// the hot session's `adb forward` (when one was allocated) and force-stop
/// the launched package. Best-effort throughout, like the supervisor's own
/// stop: a device that went away or an app that already exited is a normal
/// end.
fn device_teardown(
    runner: Arc<dyn ProcessRunner + Send + Sync>,
    serial: String,
    package: String,
    forward_port: Option<u16>,
) -> AppTeardown {
    Box::new(move || {
        if let Some(port) = forward_port {
            let _ = adb_forward_remove(&*runner, &serial, port);
        }
        let _ = runner.run(
            "adb",
            &["-s", &serial, "shell", "am", "force-stop", &package],
        );
    })
}

/// The teardown of an app launched on the iOS simulator `udid`: `simctl
/// terminate` the bundle (killing the console stream stops only the
/// `simctl` bridge). Best-effort, like [`device_teardown`].
fn simulator_teardown(
    runner: Arc<dyn ProcessRunner + Send + Sync>,
    udid: String,
    bundle_id: String,
) -> AppTeardown {
    Box::new(move || ios_run::simctl::terminate(&*runner, &udid, &bundle_id))
}

/// Whether `device` is an iOS simulator: its app stops with `simctl
/// terminate`, not an Android teardown.
fn is_simulator(device: &Device) -> bool {
    device.platform == Platform::Ios && device.kind == Kind::Simulator
}

/// The toast for a session that runs but can only restart.
fn hot_unavailable_notice(reason: &str) -> String {
    format!("Hot patch unavailable, saves restart this session: {reason}")
}

/// The production [`HotStarter`]: [`SessionSpec::start_hot`] (the fat build,
/// then the fat image spawned directly — or, on an Android device or an iOS
/// simulator, installed and launched), falling back to the spec's cold
/// launch when the start refuses before building anything: `cargo run` on
/// the desktop, the non-hot device or simulator pipeline on a device. A
/// device app carries a teardown (forward removal and force-stop on
/// Android, `simctl terminate` on a simulator) the session runs when it
/// ends.
fn real_hot_start(spec: SessionSpec, runner: Arc<dyn ProcessRunner + Send + Sync>) -> HotStarter {
    Box::new(
        move |on_line, cancel| match spec.start_hot(Arc::clone(&runner), on_line, cancel) {
            Ok(launch) => {
                let notice = launch
                    .session
                    .restart_only_reason()
                    .map(hot_unavailable_notice);
                let simulator =
                    matches!(&spec.target, DeviceTarget::Device(device) if is_simulator(device));
                let teardown = launch.device.map(|app| {
                    if simulator {
                        simulator_teardown(Arc::clone(&runner), app.serial, app.package)
                    } else {
                        device_teardown(
                            Arc::clone(&runner),
                            app.serial,
                            app.package,
                            app.forward_port,
                        )
                    }
                });
                HotStart::Running {
                    patcher: Box::new(launch.session),
                    child: Some(launch.child),
                    notice,
                    teardown,
                }
            }
            Err(StartError::RestartRequired(reason)) => match &spec.target {
                DeviceTarget::Desktop => {
                    on_line(&format!(
                        "hot patching unavailable ({reason}); running `cargo run` instead"
                    ));
                    match spawn_cold(&*runner, &spec, on_line) {
                        Ok(child) => HotStart::Running {
                            notice: Some(hot_unavailable_notice(&reason.to_string())),
                            patcher: Box::new(RestartOnly(reason)),
                            child: Some(child),
                            teardown: None,
                        },
                        Err(err) => HotStart::Failed(format!("{err:#}")),
                    }
                }
                DeviceTarget::Device(device) if is_simulator(device) => {
                    on_line(&format!(
                        "hot patching unavailable ({reason}); running the simulator pipeline \
                         instead"
                    ));
                    match ios_run::spawn_session(
                        &*runner,
                        &spec.project_root,
                        device,
                        &spec.build,
                        on_line,
                        cancel,
                    ) {
                        Ok(Some(launch)) => HotStart::Running {
                            notice: Some(hot_unavailable_notice(&reason.to_string())),
                            patcher: Box::new(RestartOnly(reason)),
                            child: Some(launch.stream),
                            teardown: Some(simulator_teardown(
                                Arc::clone(&runner),
                                device.id.clone(),
                                launch.bundle_id,
                            )),
                        },
                        Ok(None) => HotStart::Failed(
                            "the session was stopped before the app launched".to_string(),
                        ),
                        Err(err) => HotStart::Failed(format!("{err:#}")),
                    }
                }
                // `hot_precondition` keeps every other device off this path.
                DeviceTarget::Device(device) if device.platform != Platform::Android => {
                    HotStart::Failed(reason.to_string())
                }
                DeviceTarget::Device(device) => {
                    on_line(&format!(
                        "hot patching unavailable ({reason}); running the device pipeline instead"
                    ));
                    match android_run::spawn_session(
                        &*runner,
                        &spec.project_root,
                        device,
                        &spec.build,
                        on_line,
                        cancel,
                    ) {
                        Ok(Some(launch)) => HotStart::Running {
                            notice: Some(hot_unavailable_notice(&reason.to_string())),
                            patcher: Box::new(RestartOnly(reason)),
                            child: Some(launch.stream),
                            teardown: Some(device_teardown(
                                Arc::clone(&runner),
                                device.id.clone(),
                                launch.package,
                                None,
                            )),
                        },
                        Ok(None) => HotStart::Failed(
                            "the session was stopped before the app launched".to_string(),
                        ),
                        Err(err) => HotStart::Failed(format!("{err:#}")),
                    }
                }
            },
            Err(err @ (StartError::FatBuildFailed { .. } | StartError::Launch { .. })) => {
                HotStart::Failed(err.to_string())
            }
        },
    )
}

/// Spawn `spec`'s cold desktop plan (`cargo run`) through `runner`, staging
/// its declared native libraries and assets first, exactly as the
/// workbench's cold desktop launch does (`Supervisor::start`): the refused
/// hot start returned before its own staging, and the plan's environment
/// and features already point the app at the staged files. A staging error
/// (a library that does not build, assets that do not stage, a `frust.toml`
/// that cannot be parsed) is returned and nothing is spawned; library build
/// output reaches `on_line`.
fn spawn_cold(
    runner: &dyn ProcessRunner,
    spec: &SessionSpec,
    on_line: &mut dyn FnMut(&str),
) -> Result<StreamHandle> {
    let plan = spec.launch_plan()?;
    if cold_run_stages(&plan.env, &spec.project_root) {
        desktop_run::stage_desktop_run(runner, &spec.project_root, &spec.build, on_line)?;
    }
    let args: Vec<&str> = plan.args.iter().map(String::as_str).collect();
    let env: Vec<(&str, &str)> = plan
        .env
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    runner
        .spawn_streaming(&plan.program, &args, Some(plan.cwd.as_path()), &env)
        .with_context(|| format!("failed to start `{}`", plan.program))
}

/// Whether a cold desktop run from `root` stages before it spawns — the
/// same decision the workbench's cold desktop launch makes: when the plan's
/// environment (`env`) points the app at a staging directory
/// ([`desktop_run::NATIVE_LIBRARY_DIR_ENV`] or [`desktop_run::ASSET_DIR_ENV`]),
/// or when `root`'s `frust.toml` cannot be read, so the staging reports that
/// error instead of the app running as if nothing were declared. A project
/// declaring nothing runs exactly the commands it always did.
fn cold_run_stages(env: &[(String, String)], root: &Path) -> bool {
    env.iter().any(|(key, _)| {
        key == desktop_run::NATIVE_LIBRARY_DIR_ENV || key == desktop_run::ASSET_DIR_ENV
    }) || frust_drive::manifest::load_optional(root).is_err()
}

/// `mutex`'s guard, through poisoning: a panicked holder leaves nothing a
/// stop or a drain could make worse.
fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// What the UI thread and one hot worker share: the stop flag, the app's
/// stream once it is up, and the app's teardown until it has run.
#[derive(Default)]
struct HotControl {
    stopped: AtomicBool,
    child: Mutex<Option<Arc<Mutex<StreamHandle>>>>,
    teardown: Mutex<Option<AppTeardown>>,
}

impl HotControl {
    /// Stop the session: no further patch is run or answered, and the app is
    /// killed if it is up. A stop that lands during the start takes effect
    /// when the start returns ([`Self::install`]): `start_desktop` has no
    /// cancel seam, so a fat build in progress runs to its end first.
    fn stop(&self) {
        let slot = lock_unpoisoned(&self.child);
        self.stopped.store(true, Ordering::SeqCst);
        if let Some(child) = slot.as_ref() {
            lock_unpoisoned(child).kill();
        }
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// Install the app's stream for [`Self::stop`] to reach — or, when a stop
    /// already arrived, kill it at once and return `None`. Checked and
    /// installed under the slot's lock, so no stop can fall between the two.
    fn install(&self, mut child: StreamHandle) -> Option<Arc<Mutex<StreamHandle>>> {
        let mut slot = lock_unpoisoned(&self.child);
        if self.is_stopped() {
            child.kill();
            return None;
        }
        let child = Arc::new(Mutex::new(child));
        *slot = Some(Arc::clone(&child));
        Some(child)
    }

    /// Hold the app's teardown until [`Self::finish`] runs it.
    fn set_teardown(&self, teardown: Option<AppTeardown>) {
        *lock_unpoisoned(&self.teardown) = teardown;
    }

    /// Run the app's teardown, once: called off the UI thread when the app's
    /// stream has ended (stopped or on its own) and when the worker ends.
    fn finish(&self) {
        let teardown = lock_unpoisoned(&self.teardown).take();
        if let Some(teardown) = teardown {
            teardown();
        }
    }
}

/// One request into a hot worker's queue.
#[derive(Debug, Clone, PartialEq, Eq)]
enum HotRequest {
    /// A settled save-burst: patch exactly these paths
    /// ([`Effect::HotPatch`]).
    Burst(Vec<PathBuf>),
    /// Patch whatever changed since the worker's watermark
    /// ([`Effect::HotPatchNow`], `r`): the worker scans its session's watch
    /// set ([`changed_since`]) for the paths itself.
    Now,
}

/// Resolves a hot session's [`WatchSet`] — run on its worker the first time
/// a [`HotRequest::Now`] needs it, never on the UI thread
/// ([`SessionSpec::hot_watch_set`] in production, which runs `cargo
/// metadata`). The second value is why the set fell back to the base scope,
/// when it did; the worker logs it once.
type WatchSetLoader = Box<dyn FnOnce() -> (WatchSet, Option<String>) + Send>;

/// One hot session: the request queue into its worker, the shared stop
/// control, and the worker itself.
struct HotWorker {
    /// Settled save-bursts and `r` requests, in order; dropping it ends the
    /// worker's loop.
    requests: mpsc::Sender<HotRequest>,
    control: Arc<HotControl>,
    worker: JoinHandle<()>,
    /// Whether the model has shown this session's tab yet — until it has, a
    /// missing tab means "not registered yet", not "closed".
    seen: bool,
}

/// Every hot session the runner launched, keyed by its session id.
///
/// One std thread per session (the engine has no tokio of its own) runs the
/// blocking start and then the patch loop: each [`Self::patch`] only queues
/// the burst, the worker runs `on_change` and posts
/// [`Message::HotPatchOutcome`]. A second thread per session drains the
/// app's output into the session's log, runs a device app's teardown
/// (`adb forward --remove`, `am force-stop`) once the output ends, and
/// reports its end; the worker joins it before returning, so the teardown
/// falls inside the worker's bounded wait at quit. Stopping kills the app's
/// stream (and cancels a device start at its next phase boundary); a worker
/// inside `on_change` finishes that call, drops its answer and returns.
struct HotSessions {
    /// Runs the starts' processes (and a refused start's cold fallback).
    runner: Arc<dyn ProcessRunner + Send + Sync>,
    live: HashMap<SessionId, HotWorker>,
}

impl HotSessions {
    fn new(runner: Arc<dyn ProcessRunner + Send + Sync>) -> Self {
        Self {
            runner,
            live: HashMap::new(),
        }
    }

    /// Whether `id` is a live hot session.
    fn contains(&self, id: SessionId) -> bool {
        self.live.contains_key(&id)
    }

    /// Start `spec` hot as session `id` ([`real_hot_start`]), reporting into
    /// `tx`. `id` must already be registered with the engine. The session's
    /// watch set, for `r`, is resolved from the same spec on the worker
    /// ([`SessionSpec::hot_watch_set`]).
    fn start(
        &mut self,
        id: SessionId,
        spec: SessionSpec,
        tx: &UnboundedSender<Message>,
    ) -> io::Result<()> {
        let starter = real_hot_start(spec.clone(), Arc::clone(&self.runner));
        let runner = Arc::clone(&self.runner);
        let watch_set: WatchSetLoader = Box::new(move || spec.hot_watch_set(&*runner));
        self.start_with_watch_set(id, starter, watch_set, tx)
    }

    /// [`Self::start`] over any starter, with an empty watch set (so `r`
    /// always finds nothing changed) — the seam the burst tests drive.
    #[cfg(test)]
    fn start_with(
        &mut self,
        id: SessionId,
        starter: HotStarter,
        tx: &UnboundedSender<Message>,
    ) -> io::Result<()> {
        self.start_with_watch_set(id, starter, Box::new(|| (WatchSet::default(), None)), tx)
    }

    /// [`Self::start`] over any starter and watch-set loader — the seam the
    /// `r` tests drive.
    fn start_with_watch_set(
        &mut self,
        id: SessionId,
        starter: HotStarter,
        watch_set: WatchSetLoader,
        tx: &UnboundedSender<Message>,
    ) -> io::Result<()> {
        let (requests, inbox) = mpsc::channel();
        let control = Arc::new(HotControl::default());
        let worker = {
            let control = Arc::clone(&control);
            let tx = tx.clone();
            thread::Builder::new()
                .name(format!("frust-tui-hot-{}", id.0))
                .spawn(move || run_hot_session(id, starter, watch_set, &inbox, &control, &tx))?
        };
        let entry = HotWorker {
            requests,
            control,
            worker,
            seen: false,
        };
        if let Some(replaced) = self.live.insert(id, entry) {
            replaced.control.stop();
        }
        Ok(())
    }

    /// Queue a settled burst for `id`'s worker. Never blocks: the answer
    /// comes back as [`Message::HotPatchOutcome`]. `false` when `id` is not a
    /// live hot session.
    fn patch(&self, id: SessionId, paths: Vec<PathBuf>) -> bool {
        self.request(id, HotRequest::Burst(paths))
    }

    /// Ask `id`'s worker to patch everything changed since its watermark
    /// (`r`). Never blocks, answers like [`Self::patch`]; `false` when `id`
    /// is not a live hot session.
    fn patch_now(&self, id: SessionId) -> bool {
        self.request(id, HotRequest::Now)
    }

    /// Queue `request` for `id`'s worker, unless it is gone or stopped.
    fn request(&self, id: SessionId, request: HotRequest) -> bool {
        match self.live.get(&id) {
            Some(entry) if !entry.control.is_stopped() => entry.requests.send(request).is_ok(),
            _ => false,
        }
    }

    /// Stop `id`, if it is a hot session: kill its app and let its worker
    /// wind down on its own (it holds nothing the UI thread waits for).
    fn stop(&mut self, id: SessionId) {
        if let Some(entry) = self.live.remove(&id) {
            entry.control.stop();
        }
    }

    /// Stop every hot session whose tab has come and gone — the runner's
    /// reconciliation against the model, like the watchers' sweep. A session
    /// whose tab the model has not shown yet is left alone: its
    /// `RegisterSession` is still in the channel.
    fn reconcile(&mut self, has_tab: impl Fn(SessionId) -> bool) {
        let mut gone = Vec::new();
        for (id, entry) in &mut self.live {
            if has_tab(*id) {
                entry.seen = true;
            } else if entry.seen {
                gone.push(*id);
            }
        }
        for id in gone {
            self.stop(id);
        }
    }
}

impl Drop for HotSessions {
    fn drop(&mut self) {
        // Quit: stop everything first so the apps die and the workers wind
        // down in parallel, then give them all one shared deadline.
        let workers: Vec<HotWorker> = self
            .live
            .drain()
            .map(|(_, entry)| {
                entry.control.stop();
                entry
            })
            .collect();
        let deadline = Instant::now() + HOT_TEARDOWN_DEADLINE;
        for HotWorker {
            requests, worker, ..
        } in workers
        {
            drop(requests);
            while !worker.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            if worker.is_finished() {
                let _ = worker.join();
            }
        }
    }
}

/// A hot worker's whole life: run the blocking start (its lines into the
/// session's log), hand the app's output to a drain thread, then answer
/// every queued request with `on_change` until the queue closes or the
/// session is stopped. Whichever way it ends, the drain thread is joined (a
/// stop has already killed the stream it drains) and the app's teardown has
/// run.
fn run_hot_session(
    id: SessionId,
    starter: HotStarter,
    watch_set: WatchSetLoader,
    inbox: &mpsc::Receiver<HotRequest>,
    control: &Arc<HotControl>,
    tx: &UnboundedSender<Message>,
) {
    let drain = serve_hot_session(id, starter, watch_set, inbox, control, tx);
    if let Some(drain) = drain {
        let _ = drain.join();
    }
    control.finish();
}

/// [`run_hot_session`]'s body, returning the drain thread (when one was
/// started) for it to join.
///
/// **The watermark.** The worker keeps the wall-clock time from which `r`
/// ([`HotRequest::Now`]) looks for changed files: read immediately *before*
/// the fat build starts, so an edit saved while it builds is replayed by the
/// first `r` rather than missed, and advanced — to the time read before the
/// scan and the `on_change` call — after every `Patched` or `NoChange`
/// answer (and an empty scan), so a patch's own inputs are never replayed
/// twice while an edit landing during the scan or that call still is. A
/// compile failure or a restart leaves it where it was. It is this worker's
/// value alone: the pure core reads no clock.
fn serve_hot_session(
    id: SessionId,
    starter: HotStarter,
    watch_set: WatchSetLoader,
    inbox: &mpsc::Receiver<HotRequest>,
    control: &Arc<HotControl>,
    tx: &UnboundedSender<Message>,
) -> Option<JoinHandle<()>> {
    let mut watermark = SystemTime::now();
    let _ = tx.send(session_state(id, SessionState::Building));
    let started = {
        let mut on_line = |line: &str| {
            let _ = tx.send(session_line(id, line.to_string()));
        };
        starter(&mut on_line, &control.stopped)
    };
    let mut drain_thread = None;
    let mut patcher = match started {
        HotStart::Failed(detail) => {
            let _ = tx.send(session_line(id, format!("error: {detail}")));
            let end = if control.is_stopped() {
                SessionState::Killed
            } else {
                SessionState::Exited(false)
            };
            let _ = tx.send(session_state(id, end));
            return None;
        }
        HotStart::Running {
            patcher,
            child,
            notice,
            teardown,
        } => {
            control.set_teardown(teardown);
            if let Some(child) = child {
                let Some(child) = control.install(child) else {
                    let _ = tx.send(session_state(id, SessionState::Killed));
                    return None;
                };
                let drain = {
                    let control = Arc::clone(control);
                    let tx = tx.clone();
                    let child = Arc::clone(&child);
                    thread::Builder::new()
                        .name(format!("frust-tui-hot-drain-{}", id.0))
                        .spawn(move || drain_hot_child(id, &child, &control, &tx))
                };
                match drain {
                    Ok(drain) => drain_thread = Some(drain),
                    Err(err) => {
                        lock_unpoisoned(&child).kill();
                        let _ = tx.send(session_line(
                            id,
                            format!("error: spawning the output thread failed: {err}"),
                        ));
                        let _ = tx.send(session_state(id, SessionState::Exited(false)));
                        return None;
                    }
                }
            }
            let _ = tx.send(session_state(id, SessionState::Running));
            if let Some(text) = notice {
                let _ = tx.send(Message::Notify {
                    level: ToastKind::Warn,
                    text,
                });
            }
            patcher
        }
    };
    // The session's watch set, resolved on the first `r` that needs it and
    // kept for the session's life.
    let mut load_watch_set = Some(watch_set);
    let mut watch_set: Option<WatchSet> = None;
    let mut warned_unreadable = false;
    while let Ok(request) = inbox.recv() {
        if control.is_stopped() {
            break;
        }
        // The watermark candidate, read BEFORE the scan: an edit that lands
        // while the scan or the patch runs carries a later mtime and is
        // offered by the next `r`, never lost between the two.
        let before = SystemTime::now();
        let mut skipped = false;
        let paths = match request {
            HotRequest::Burst(paths) => paths,
            HotRequest::Now => {
                let set = watch_set.get_or_insert_with(|| {
                    let (set, fallback) = load_watch_set
                        .take()
                        .map_or_else(|| (WatchSet::default(), None), |load| load());
                    if let Some(reason) = fallback {
                        // Visible in the session's log, once: `r` scans only
                        // the base scope.
                        let _ = tx.send(session_line(
                            id,
                            format!(
                                "warning: hot patch: the workspace graph could not be resolved \
                                 ({reason}); `r` scans only src/ and Cargo.toml"
                            ),
                        ));
                    }
                    set
                });
                let scan = changed_since(set, watermark);
                if !scan.skipped.is_empty() && !warned_unreadable {
                    warned_unreadable = true;
                    let first = scan.skipped[0].display();
                    let _ = tx.send(session_line(
                        id,
                        format!(
                            "warning: hot patch: {} path(s) could not be read while scanning \
                             for changes and were skipped (first: {first})",
                            scan.skipped.len()
                        ),
                    ));
                }
                // A scan that skipped unreadable entries keeps the watermark,
                // so an edit inside them is offered once they can be read.
                skipped = !scan.skipped.is_empty();
                if scan.changed.is_empty() {
                    // Nothing to patch: answer `NoChange` without a thin
                    // build, through the same outcome every `r` gets, so the
                    // session's request mark is cleared.
                    if !skipped {
                        watermark = before;
                    }
                    let _ = tx.send(Message::HotPatchOutcome {
                        session: id,
                        outcome: HotOutcome::NoChange,
                    });
                    continue;
                }
                scan.changed
            }
        };
        let outcome = patcher.on_change(&paths);
        if control.is_stopped() {
            // Stopped (restarted, closed) while patching: nobody is waiting
            // for this answer any more.
            break;
        }
        if !skipped && matches!(outcome, HotOutcome::Patched { .. } | HotOutcome::NoChange) {
            watermark = before;
        }
        let _ = tx.send(Message::HotPatchOutcome {
            session: id,
            outcome,
        });
    }
    drain_thread
}

/// Forward a hot session's app output into its log (batched like the
/// supervisor's drain), run the app's teardown, then report how it ended:
/// `Killed` when it was stopped, its own exit status otherwise.
fn drain_hot_child(
    id: SessionId,
    child: &Mutex<StreamHandle>,
    control: &HotControl,
    tx: &UnboundedSender<Message>,
) {
    let lines = lock_unpoisoned(child).lines.clone();
    while let Ok(first) = lines.recv() {
        let mut batch = vec![first];
        while batch.len() < HOT_LINE_BATCH {
            match lines.try_recv() {
                Ok(line) => batch.push(line),
                Err(_) => break,
            }
        }
        let _ = tx.send(Message::Session(SessionEvent {
            id,
            kind: SessionEventKind::Lines(batch),
        }));
    }
    let success = lock_unpoisoned(child).wait();
    control.finish();
    let end = if control.is_stopped() {
        SessionState::Killed
    } else {
        SessionState::Exited(success)
    };
    let _ = tx.send(session_state(id, end));
}

#[cfg(test)]
mod tests {
    #[test]
    fn discover_plugins_yields_the_card_a_dependency_declares() {
        use std::fs;
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../frust-drive/tests/fixtures/external-plugin")
            .canonicalize()
            .expect("fixture dir");
        let dir = std::env::temp_dir().join(format!("frust-tui-discover-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/lib.rs"), "").unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            format!(
                "[package]\nname = \"discover-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
                 [dependencies]\nfrust-ext-plugin-fixture = {{ path = {:?} }}\n",
                fixture.to_string_lossy()
            ),
        )
        .unwrap();
        let Message::AddPluginDiscovered {
            catalog, warnings, ..
        } = discover_plugins(&RealProcessRunner, dir.clone())
        else {
            panic!("expected AddPluginDiscovered");
        };
        let _ = fs::remove_dir_all(&dir);
        assert!(catalog.find("ext-fixture").is_some(), "{warnings:?}");
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn a_failed_discovery_falls_back_to_the_built_in_catalog_with_one_warning() {
        let dir = std::env::temp_dir().join(format!("frust-tui-nodiscover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "not a manifest [").unwrap();
        let Message::AddPluginDiscovered {
            catalog, warnings, ..
        } = discover_plugins(&RealProcessRunner, dir.clone())
        else {
            panic!("expected AddPluginDiscovered");
        };
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(catalog, PluginCatalog::built_in());
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }

    use super::*;
    use crossterm::event::{KeyEvent, MouseEvent};
    use frust_drive::build_info::{BuildArgs, BuildInfo, BuildMode};
    use frust_drive::desktop_build::DesktopBundleTarget;
    use frust_mcp::engine::{SessionEvent as McpSessionEvent, SessionState as McpSessionState};

    /// A fresh scratch directory for one watch test, under the OS temp dir —
    /// never the checkout. Removed first in case a previous run of the same
    /// test left it behind; the caller removes it again once done.
    fn watch_scratch_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "frust-tui-watch-runner-{label}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A minimal desktop-target [`SessionSpec`] rooted at `root`, matching
    /// `crate::supervise::supervisor`'s own `desktop_spec` test helper —
    /// its `launch_plan()` is the fixed `cargo run --features
    /// frust/perf-trace --features frust/devtools` invocation a
    /// `FakeProcessRunner` script below matches on.
    fn watch_desktop_spec(root: &Path) -> SessionSpec {
        use std::collections::HashMap;
        SessionSpec {
            project_root: root.to_path_buf(),
            target: DeviceTarget::Desktop,
            build: BuildInfo {
                mode: BuildMode::Debug,
                flavor: None,
                defines: HashMap::new(),
                build_name: None,
                build_number: None,
            },
        }
    }

    /// Generations on one key never overlap, and none is dropped: every
    /// caller runs, strictly one after another. Each holder records
    /// enter/exit around a sleep wide enough that an unserialized pair would
    /// interleave; with the lock, the log is enter/exit pairs back to back.
    #[test]
    fn ide_config_generations_on_one_key_are_serialized_and_none_is_dropped() {
        use std::sync::Mutex;

        const CALLERS: usize = 6;
        let key = std::env::temp_dir().join(format!(
            "frust-tui-ide-lock-serialized-{}",
            std::process::id()
        ));
        let log = Arc::new(Mutex::new(Vec::new()));
        let handles: Vec<_> = (0..CALLERS)
            .map(|i| {
                let (key, log) = (key.clone(), Arc::clone(&log));
                std::thread::spawn(move || {
                    with_ide_config_lock(key, || {
                        log.lock().unwrap().push(("enter", i));
                        std::thread::sleep(Duration::from_millis(15));
                        log.lock().unwrap().push(("exit", i));
                        i
                    })
                })
            })
            .collect();
        let mut ran: Vec<usize> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        ran.sort_unstable();
        assert_eq!(ran, (0..CALLERS).collect::<Vec<_>>(), "no caller dropped");

        let log = log.lock().unwrap();
        assert_eq!(log.len(), CALLERS * 2);
        for pair in log.chunks(2) {
            assert_eq!(pair[0].0, "enter", "{log:?}");
            assert_eq!(pair[1], ("exit", pair[0].1), "interleaved: {log:?}");
        }
    }

    /// Distinct keys do not wait on each other: a holder of one key can take
    /// another key's lock (were it one global lock, this would deadlock).
    #[test]
    fn ide_config_locks_on_distinct_keys_are_independent() {
        let base = std::env::temp_dir();
        let a = base.join(format!("frust-tui-ide-lock-a-{}", std::process::id()));
        let b = base.join(format!("frust-tui-ide-lock-b-{}", std::process::id()));
        let got = with_ide_config_lock(a, || with_ide_config_lock(b, || 7));
        assert_eq!(got, 7);
    }

    /// Two projects sharing a workspace (a monorepo) share the lock key,
    /// since both write the workspace's `.vscode/launch.json`.
    #[test]
    fn ide_config_lock_key_is_the_shared_workspace_root() {
        let workspace =
            std::env::temp_dir().join(format!("frust-tui-ide-lock-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&workspace);
        std::fs::create_dir_all(workspace.join(".vscode")).unwrap();
        std::fs::create_dir_all(workspace.join("app-a")).unwrap();
        std::fs::create_dir_all(workspace.join("app-b")).unwrap();
        assert_eq!(
            ide_config_lock_key(&workspace.join("app-a")),
            ide_config_lock_key(&workspace.join("app-b"))
        );
        assert_eq!(
            ide_config_lock_key(&workspace.join("app-a")),
            workspace.canonicalize().unwrap()
        );
        let _ = std::fs::remove_dir_all(&workspace);
    }

    /// The runner's own half of the session-event feed: `dispatch` is what
    /// turns an applied `Message::Session` into the lines and the ending a
    /// subscriber is owed. Driving it here rather than only through
    /// `SessionSubscribers` is the point — this is the wiring that would
    /// silently stop feeding a DAP client if a future refactor routed a
    /// session message around it.
    #[tokio::test]
    async fn dispatch_feeds_a_subscriber_the_lines_and_the_exit_a_session_produces() {
        let mut engine = Engine::new(AppState::default());
        let mut subscribers = SessionSubscribers::new();
        let mut pending_trees = PendingWidgetTrees::new();
        let records = McpSessionRecords::new();

        engine.handle(Message::RegisterSession {
            id: SessionId(0),
            project_root: std::path::PathBuf::from("/tmp/frust-tui-dispatch"),
            target_label: "desktop".to_string(),
            devtools: DevtoolsLaunch::unavailable(),
            target: Some(SessionTarget::Desktop),
        });
        let view = engine
            .state
            .sessions
            .first()
            .expect("the session registered");
        let feed = subscribers.subscribe(view, None);

        let mut feeds = FeedCtx {
            subscribers: &mut subscribers,
            pending_trees: &mut pending_trees,
            records: &records,
        };
        dispatch(
            &mut engine,
            Message::Session(SessionEvent {
                id: SessionId(0),
                kind: SessionEventKind::Lines(vec!["hello".to_string()]),
            }),
            &mut feeds,
        );
        assert_eq!(
            feed.try_recv(),
            Ok(McpSessionEvent::Log("hello".to_string())),
            "a line batch reaches the feed through the runner, not only through the model"
        );

        dispatch(
            &mut engine,
            Message::Session(SessionEvent {
                id: SessionId(0),
                kind: SessionEventKind::State(SessionState::Exited(true)),
            }),
            &mut feeds,
        );
        assert_eq!(
            feed.try_recv(),
            Ok(McpSessionEvent::Exited {
                state: McpSessionState::Exited { success: true }
            })
        );
        assert!(
            feed.try_recv().is_err(),
            "and the feed closes rather than going quiet"
        );
    }

    fn key(code: KeyCode) -> Event {
        Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn ensure_interactive_terminal_requires_both_streams() {
        assert!(ensure_interactive_terminal(true, true).is_ok());
        assert!(ensure_interactive_terminal(true, false).is_err());
        assert!(ensure_interactive_terminal(false, true).is_err());
        assert!(ensure_interactive_terminal(false, false).is_err());
    }

    #[test]
    fn ensure_interactive_terminal_error_names_requirement_and_escape_hatch() {
        let err = ensure_interactive_terminal(false, false).unwrap_err();
        let message = err.to_string();
        assert!(message.contains("interactive terminal"));
        assert!(message.contains("frust <command>"));
    }

    #[test]
    fn q_requests_quit() {
        let state = AppState::default();
        let regions = MouseRegions::new();
        assert_eq!(
            translate_event(key(KeyCode::Char('q')), &state, &regions),
            vec![Message::RequestQuit]
        );
    }

    #[test]
    fn ctrl_q_quits_unconditionally() {
        let state = AppState::default();
        let regions = MouseRegions::new();
        let ev = Event::Key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert_eq!(translate_event(ev, &state, &regions), vec![Message::Quit]);
    }

    /// `Ctrl+Q` is the deliberate bypass: it still quits unconditionally even
    /// with the quit-confirm dialog already open, where every other key is
    /// routed to `translate_quit_confirm_key` instead.
    #[test]
    fn ctrl_q_bypasses_the_quit_confirm_dialog() {
        let state = AppState {
            quit_confirm: true,
            ..AppState::default()
        };
        let regions = MouseRegions::new();
        let ev = Event::Key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert_eq!(translate_event(ev, &state, &regions), vec![Message::Quit]);
    }

    #[test]
    fn quit_confirm_dialog_keys() {
        let state = AppState {
            quit_confirm: true,
            ..AppState::default()
        };
        let regions = MouseRegions::new();
        assert_eq!(
            translate_event(key(KeyCode::Enter), &state, &regions),
            vec![Message::ConfirmQuit]
        );
        assert_eq!(
            translate_event(key(KeyCode::Char('y')), &state, &regions),
            vec![Message::ConfirmQuit]
        );
        assert_eq!(
            translate_event(key(KeyCode::Esc), &state, &regions),
            vec![Message::CloseQuitConfirm]
        );
        assert_eq!(
            translate_event(key(KeyCode::Char('n')), &state, &regions),
            vec![Message::CloseQuitConfirm]
        );
        assert_eq!(
            translate_event(key(KeyCode::Char('z')), &state, &regions),
            Vec::<Message>::new(),
            "everything else is swallowed"
        );
    }

    /// `Ctrl+C` with no running session asks to quit exactly like `q`,
    /// rather than the old unconditional `Quit`.
    #[test]
    fn ctrl_c_with_no_running_session_requests_quit() {
        let state = AppState::default();
        let regions = MouseRegions::new();
        let ev = Event::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert_eq!(
            translate_event(ev, &state, &regions),
            vec![Message::RequestQuit]
        );
    }

    #[test]
    fn enter_and_c_activate_create_on_welcome() {
        let state = AppState::default(); // welcome
        let regions = MouseRegions::new();
        assert_eq!(
            translate_event(key(KeyCode::Enter), &state, &regions),
            vec![Message::CreateActivate]
        );
        assert_eq!(
            translate_event(key(KeyCode::Char('c')), &state, &regions),
            vec![Message::CreateActivate]
        );
    }

    #[test]
    fn hover_move_reports_region_under_cursor() {
        let state = AppState::default();
        let mut regions = MouseRegions::new();
        {
            let mut ctx = crate::ui::mouse::MouseCtx::new(&mut regions);
            ctx.button(
                ratatui::layout::Rect::new(0, 0, 10, 3),
                RegionId::CreateButton,
            );
        }
        let ev = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: 2,
            row: 1,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(
            translate_event(ev, &state, &regions),
            vec![Message::HoverChanged(Some(RegionId::CreateButton))]
        );
    }

    #[test]
    fn press_then_release_inside_activates() {
        let mut state = AppState::default();
        let mut regions = MouseRegions::new();
        {
            let mut ctx = crate::ui::mouse::MouseCtx::new(&mut regions);
            ctx.button(
                ratatui::layout::Rect::new(0, 0, 10, 3),
                RegionId::CreateButton,
            );
        }
        let down = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(CtMouseButton::Left),
            column: 2,
            row: 1,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(
            translate_event(down, &state, &regions),
            vec![Message::CreatePressed]
        );
        state.create_pressed = true;
        let up = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Up(CtMouseButton::Left),
            column: 2,
            row: 1,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(
            translate_event(up, &state, &regions),
            vec![Message::CreateActivate]
        );
    }

    #[test]
    fn alt_m_toggles_mouse_capture_anywhere() {
        let state = AppState::default();
        let regions = MouseRegions::new();
        let ev = Event::Key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::ALT));
        assert_eq!(
            translate_event(ev, &state, &regions),
            vec![Message::ToggleMouseCapture]
        );
    }

    #[test]
    fn right_click_over_a_context_region_opens_the_menu() {
        let state = AppState::default();
        let mut regions = MouseRegions::new();
        {
            let mut ctx = crate::ui::mouse::MouseCtx::new(&mut regions);
            ctx.context(
                ratatui::layout::Rect::new(0, 0, 10, 1),
                crate::engine::ContextTarget::SessionTab(3),
            );
        }
        let ev = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(CtMouseButton::Right),
            column: 2,
            row: 0,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(
            translate_event(ev, &state, &regions),
            vec![Message::OpenContextMenu {
                x: 2,
                y: 0,
                target: crate::engine::ContextTarget::SessionTab(3),
            }]
        );
    }

    #[test]
    fn left_press_on_a_drag_region_starts_and_seeds_the_drag() {
        let state = AppState::default();
        let mut regions = MouseRegions::new();
        {
            let mut ctx = crate::ui::mouse::MouseCtx::new(&mut regions);
            ctx.drag(
                ratatui::layout::Rect::new(25, 3, 1, 20),
                crate::engine::DragKind::SidebarSplitter { body_left: 0 },
            );
        }
        let ev = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(CtMouseButton::Left),
            column: 25,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(
            translate_event(ev, &state, &regions),
            vec![
                Message::DragStart(crate::engine::DragKind::SidebarSplitter { body_left: 0 }),
                Message::DragMove(25, 10),
            ]
        );
    }

    #[test]
    fn held_drag_move_routes_while_active() {
        let state = AppState {
            active_drag: Some(crate::engine::DragKind::SidebarSplitter { body_left: 0 }),
            ..Default::default()
        };
        let regions = MouseRegions::new();
        let ev = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Drag(CtMouseButton::Left),
            column: 30,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(
            translate_event(ev, &state, &regions),
            vec![Message::DragMove(30, 10)]
        );
        // A release ends the drag.
        let up = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Up(CtMouseButton::Left),
            column: 30,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(
            translate_event(up, &state, &regions),
            vec![Message::DragEnd]
        );
    }

    #[test]
    fn context_menu_open_routes_nav_keys_and_left_click_outside_closes() {
        use crate::engine::{ContextMenu, ContextTarget, MenuEntry};
        let state = AppState {
            context_menu: Some(ContextMenu {
                x: 0,
                y: 0,
                target: ContextTarget::LogView { row: None },
                entries: vec![MenuEntry {
                    label: "Search logs…",
                    hint: "/",
                    message: Message::SearchOpen,
                    enabled: true,
                }],
                cursor: 0,
            }),
            ..Default::default()
        };
        let regions = MouseRegions::new(); // nothing registered (menu suppressed base)
        // Esc closes.
        assert_eq!(
            translate_event(key(KeyCode::Esc), &state, &regions),
            vec![Message::CloseContextMenu]
        );
        // Down navigates.
        assert_eq!(
            translate_event(key(KeyCode::Down), &state, &regions),
            vec![Message::ContextMenuCursorDown]
        );
        // A left click landing on no region closes the menu.
        let up = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Up(CtMouseButton::Left),
            column: 70,
            row: 20,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(
            translate_event(up, &state, &regions),
            vec![Message::CloseContextMenu]
        );
    }

    #[test]
    fn release_outside_pressed_cancels() {
        let state = AppState {
            create_pressed: true,
            ..Default::default()
        };
        let regions = MouseRegions::new(); // nothing under cursor
        let up = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Up(CtMouseButton::Left),
            column: 50,
            row: 50,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(
            translate_event(up, &state, &regions),
            vec![Message::CreateCancel]
        );
    }

    // ── Desktop bundle builds ─────────────────────────────────────────────────

    /// A project fixture for the desktop-bundle build arm: a temp directory
    /// with a `frust.toml` naming the app, and (optionally) the binary a
    /// successful `cargo build --release` would have produced.
    fn desktop_fixture(tag: &str, with_binary: Option<&str>) -> PathBuf {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "frust-tui-desktop-build-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("frust.toml"),
            "[app]\nname = \"my_app\"\norg = \"dev.f0x\"\n",
        )
        .unwrap();
        if let Some(binary) = with_binary {
            let out = dir.join("target").join("release");
            std::fs::create_dir_all(&out).unwrap();
            std::fs::write(out.join(binary), b"#!/bin/sh\ntrue\n").unwrap();
        }
        dir
    }

    fn desktop_spec(project_root: PathBuf, target: DesktopBundleTarget) -> BuildSpec {
        BuildSpec {
            project_root,
            info: BuildInfo::from_args(
                BuildArgs {
                    release: true,
                    ..BuildArgs::default()
                },
                BuildMode::Release,
            )
            .unwrap(),
            target: BuildTargetSpec::DesktopBundle { target },
        }
    }

    /// The one `cargo` invocation the desktop pipeline makes for a release
    /// build of a project whose `Cargo.toml` can't be read (the fixture's):
    /// the release-lean preflight fails open and keeps `lean`.
    const DESKTOP_RELEASE_BUILD: &str = "cargo build --release --features lean";

    /// The whole desktop arm end to end through `run_build`: compile output
    /// and the pipeline's own progress reach the session's line sink, each
    /// `BundleNote` is surfaced as a log line (nothing is printed), and the
    /// bundle plus its executable come back as the session's artifacts.
    ///
    /// Skipped when the environment names a `CARGO_TARGET_DIR`: the pipeline
    /// then looks for the compiled binary there rather than in the fixture,
    /// and planting a file inside a developer's shared target directory is not
    /// this test's business.
    #[test]
    fn a_desktop_bundle_build_streams_its_notes_into_the_session_log() {
        use frust_drive::process::{FakeProcessRunner, Output};

        let Some(host) = DesktopBundleTarget::host() else {
            return; // a host with no desktop bundle layout of its own
        };
        if std::env::var_os("CARGO_TARGET_DIR").is_some() {
            return;
        }
        let binary = if host == DesktopBundleTarget::Windows {
            "my_app.exe"
        } else {
            "my_app"
        };
        let dir = desktop_fixture("notes", Some(binary));
        let runner = FakeProcessRunner::new().with(
            DESKTOP_RELEASE_BUILD,
            Output {
                success: true,
                stdout: "    Finished `release` profile [optimized]".to_string(),
                stderr: String::new(),
            },
        );

        let mut lines = Vec::new();
        let paths = run_build(&runner, &desktop_spec(dir.clone(), host), &mut |line| {
            lines.push(line.to_string())
        })
        .unwrap();

        assert!(lines.iter().any(|l| l.starts_with("[cargo] ")), "{lines:?}");
        assert!(lines.iter().any(|l| l.starts_with("bundle: ")), "{lines:?}");
        // The fixture configures no `[desktop] icon`, so the pipeline reports
        // exactly that as a note rather than failing the build.
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("note: ") && l.contains("icon")),
            "{lines:?}"
        );
        assert_eq!(paths.len(), 2, "the bundle root and its executable");
        assert!(paths[1].is_file(), "{paths:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A failed compile comes back as the pipeline's typed error (carrying its
    /// own bounded output tail), which the caller renders as one `error:` log
    /// line — never a raw stderr dump into the raw-mode terminal.
    #[test]
    fn a_failed_desktop_bundle_build_surfaces_the_typed_error() {
        use frust_drive::process::{FakeProcessRunner, Output};

        let Some(host) = DesktopBundleTarget::host() else {
            return;
        };
        let dir = desktop_fixture("failed", None);
        let runner = FakeProcessRunner::new().with(
            DESKTOP_RELEASE_BUILD,
            Output {
                success: false,
                stdout: String::new(),
                stderr: "error[E0425]: cannot find value `nope` in this scope".to_string(),
            },
        );

        let err = run_build(&runner, &desktop_spec(dir.clone(), host), &mut |_| {}).unwrap_err();
        let message = err.to_string();
        assert!(message.contains("cargo build --release"), "{message}");
        assert!(message.contains("E0425"), "{message}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── Clean session ──────────────────────────────────────────────────────────

    /// `run_clean` forwards `project_dir` to `frust_drive::clean::run` (not
    /// the process's own `cwd`) and relays at least one session line onto
    /// the channel — the CLI's own
    /// `runs_cargo_clean_in_the_project_dir_not_the_process_cwd`-shaped
    /// regression test, at this call site.
    #[test]
    fn run_clean_forwards_project_dir_and_lines_to_the_session() {
        use frust_drive::process::{FakeProcessRunner, Output};

        let dir =
            std::env::temp_dir().join(format!("frust-tui-run-clean-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("frust.toml"), "[app]\nname = \"x\"\norg = \"y\"\n").unwrap();
        assert_ne!(dir, std::env::current_dir().unwrap());

        let runner = FakeProcessRunner::new().with(
            "cargo clean",
            Output {
                success: true,
                stdout: String::new(),
                stderr: String::new(),
            },
        );
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        run_clean(&runner, &dir, &tx, SessionId(0)).unwrap();

        assert_eq!(runner.recorded_cwd(), Some(dir.clone()));
        assert!(
            rx.try_recv().is_ok(),
            "at least one session line reaches the channel"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A failed `cargo clean` — [`frust_drive::clean::CleanReport::Cleaned`]
    /// `{ cargo_clean_succeeded: false }` — must come back from `run_clean`
    /// as an `Err`, the documented contract `launch_clean_session` relies on
    /// to land the session at `SessionState::Exited(false)`.
    #[test]
    fn run_clean_errors_when_cargo_clean_fails() {
        use frust_drive::process::{FakeProcessRunner, Output};

        let dir = std::env::temp_dir().join(format!(
            "frust-tui-run-clean-failed-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("frust.toml"), "[app]\nname = \"x\"\norg = \"y\"\n").unwrap();

        let runner = FakeProcessRunner::new().with(
            "cargo clean",
            Output {
                success: false,
                stdout: String::new(),
                stderr: "boom".to_string(),
            },
        );
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        assert!(run_clean(&runner, &dir, &tx, SessionId(0)).is_err());
        // The failure line from `frust_drive::clean::run`'s own `on_line`
        // sink still reached the channel before `run_clean` returned `Err`.
        assert!(
            rx.try_recv().is_ok(),
            "the `cargo clean` failure line still reaches the channel"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── Help overlay ──────────────────────────────────────────────────────────

    #[test]
    fn question_mark_opens_the_help_overlay_from_either_screen() {
        let regions = MouseRegions::new();
        assert_eq!(
            translate_event(key(KeyCode::Char('?')), &AppState::default(), &regions),
            vec![Message::OpenHelpOverlay],
            "welcome screen"
        );
        let workbench = AppState {
            screen: Screen::Workbench,
            ..Default::default()
        };
        assert_eq!(
            translate_event(key(KeyCode::Char('?')), &workbench, &regions),
            vec![Message::OpenHelpOverlay],
            "workbench"
        );
    }

    #[test]
    fn help_overlay_open_routes_esc_and_question_mark_to_close() {
        let state = AppState {
            help_open: true,
            ..Default::default()
        };
        let regions = MouseRegions::new();
        assert_eq!(
            translate_event(key(KeyCode::Esc), &state, &regions),
            vec![Message::CloseHelpOverlay]
        );
        assert_eq!(
            translate_event(key(KeyCode::Char('?')), &state, &regions),
            vec![Message::CloseHelpOverlay]
        );
        // Any other key is swallowed (read-only reference content).
        assert_eq!(
            translate_event(key(KeyCode::Char('z')), &state, &regions),
            Vec::<Message>::new()
        );
    }

    // ── Responsive breakpoints ────────────────────────────────────────────────

    #[test]
    fn s_toggles_the_sidebar_overlay_from_the_workbench_only() {
        let workbench = AppState {
            screen: Screen::Workbench,
            ..Default::default()
        };
        let regions = MouseRegions::new();
        assert_eq!(
            translate_event(key(KeyCode::Char('s')), &workbench, &regions),
            vec![Message::ToggleSidebarOverlay]
        );
        // No project/workbench open (welcome screen) — no-op.
        assert_eq!(
            translate_event(key(KeyCode::Char('s')), &AppState::default(), &regions),
            Vec::<Message>::new()
        );
    }

    #[test]
    fn esc_closes_an_open_sidebar_overlay_ahead_of_the_selection_clear_arm() {
        let state = AppState {
            screen: Screen::Workbench,
            sidebar_overlay_open: true,
            ..Default::default()
        };
        let regions = MouseRegions::new();
        assert_eq!(
            translate_event(key(KeyCode::Esc), &state, &regions),
            vec![Message::ToggleSidebarOverlay]
        );
    }

    // ── Perf sparkline panel ──────────────────────────────────────────────────

    #[test]
    fn t_toggles_the_perf_panel_only_with_an_active_session() {
        use crate::engine::SessionView;
        let regions = MouseRegions::new();
        let with_session = AppState {
            screen: Screen::Workbench,
            sessions: vec![SessionView::new(
                SessionId(0),
                PathBuf::from("/tmp/a"),
                "desktop",
            )],
            active_session: Some(0),
            ..Default::default()
        };
        assert_eq!(
            translate_event(key(KeyCode::Char('t')), &with_session, &regions),
            vec![Message::TogglePerfPanel]
        );
        let workbench = AppState {
            screen: Screen::Workbench,
            ..Default::default()
        };
        assert_eq!(
            translate_event(key(KeyCode::Char('t')), &workbench, &regions),
            Vec::<Message>::new(),
            "no active session — no-op"
        );
    }

    // ── Line-selection mode key routing ───────────────────────────────────────

    /// A workbench with one running desktop session holding `n` seeded lines.
    fn log_state(n: u64) -> AppState {
        use crate::engine::SessionView;
        let mut session = SessionView::new(SessionId(0), PathBuf::from("/tmp/huddle"), "desktop");
        session.state = SessionState::Running;
        for i in 0..n {
            session.push_line_at(format!("line {i}"), "12:00:00");
        }
        AppState {
            screen: Screen::Workbench,
            project_root: Some(PathBuf::from("/tmp/huddle")),
            projects: vec![PathBuf::from("/tmp/huddle")],
            sessions: vec![session],
            active_session: Some(0),
            ..Default::default()
        }
    }

    /// `v` enters the mode through the real translate → `update` path, after
    /// which the cursor keys move the selection instead of scrolling.
    #[test]
    fn v_enters_the_mode_and_the_cursor_keys_then_move_the_selection() {
        use crate::engine::update;
        let regions = MouseRegions::new();
        let mut state = log_state(20);

        let msgs = translate_event(key(KeyCode::Char('v')), &state, &regions);
        assert_eq!(msgs, vec![Message::SelectEnter]);
        update(&mut state, msgs[0].clone());
        assert!(state.active_session().unwrap().select_mode);

        for (code, expected) in [
            (KeyCode::Up, Message::SelectMove(-1)),
            (KeyCode::Char('k'), Message::SelectMove(-1)),
            (KeyCode::Down, Message::SelectMove(1)),
            (KeyCode::Char('j'), Message::SelectMove(1)),
            (KeyCode::PageUp, Message::SelectPage(-1)),
            (KeyCode::PageDown, Message::SelectPage(1)),
            (KeyCode::Home, Message::SelectHome),
            (KeyCode::End, Message::SelectEnd),
            (KeyCode::Char('y'), Message::CopySelection),
            (KeyCode::Esc, Message::SelectExit),
            (KeyCode::Char('v'), Message::SelectExit),
        ] {
            assert_eq!(
                translate_event(key(code), &state, &regions),
                vec![expected],
                "{code:?} in line-selection mode"
            );
        }

        // Shift+Up/Down are aliases of the plain arrows (the pre-mode
        // extend-selection chord keeps working).
        for (code, expected) in [
            (KeyCode::Up, Message::SelectMove(-1)),
            (KeyCode::Down, Message::SelectMove(1)),
        ] {
            let ev = Event::Key(KeyEvent::new(code, KeyModifiers::SHIFT));
            assert_eq!(translate_event(ev, &state, &regions), vec![expected]);
        }
    }

    /// The mode owns the whole namespace: every other key is swallowed rather
    /// than firing a workbench command behind the highlight. Only the global
    /// chords still get through.
    #[test]
    fn the_mode_swallows_every_other_key_but_the_global_chords() {
        use crate::engine::update;
        let regions = MouseRegions::new();
        let mut state = log_state(20);
        update(&mut state, Message::SelectEnter);

        for swallowed in [
            'q', 'r', 'b', 'd', 'x', 'X', 'f', 'w', 'z', 'l', '/', '?', 'i', '1',
        ] {
            assert_eq!(
                translate_event(key(KeyCode::Char(swallowed)), &state, &regions),
                Vec::<Message>::new(),
                "`{swallowed}` belongs to the log view, not the selection mode"
            );
        }
        assert_eq!(
            translate_event(key(KeyCode::Tab), &state, &regions),
            Vec::<Message>::new(),
            "even tab switching waits until the selection is done"
        );

        let ctrl_q = Event::Key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert_eq!(
            translate_event(ctrl_q, &state, &regions),
            vec![Message::Quit],
            "Ctrl+Q keeps its global precedence"
        );
        let alt_m = Event::Key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::ALT));
        assert_eq!(
            translate_event(alt_m, &state, &regions),
            vec![Message::ToggleMouseCapture],
            "⌥m keeps its global precedence"
        );

        // Leaving the mode hands the namespace straight back.
        update(&mut state, Message::SelectExit);
        assert_eq!(
            translate_event(key(KeyCode::Char('f')), &state, &regions),
            vec![Message::ToggleFollow]
        );
    }

    /// `v` itself never reaches `Message::SelectEnter` while DevTools is
    /// open — `translate_key` returns out of the DevTools branch before its
    /// `v` arm — but the palette's "Select lines…" row re-dispatches the same
    /// message through `Ctrl+P`, which stays reachable as a global chord even
    /// with DevTools open. That round trip must not put the session in the
    /// mode either: `update`'s `SelectEnter` arm is the single choke point.
    #[test]
    fn palette_select_lines_is_refused_while_devtools_owns_the_pane() {
        use crate::engine::update;
        let regions = MouseRegions::new();
        let mut state = log_state(5);
        state.active_session_mut().unwrap().devtools.open = true;

        let ctrl_p = Event::Key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
        let msgs = translate_event(ctrl_p, &state, &regions);
        assert_eq!(
            msgs,
            vec![Message::OpenPalette],
            "the palette is a global chord, reachable over DevTools"
        );
        update(&mut state, msgs[0].clone());

        for c in "select lines".chars() {
            update(&mut state, Message::PaletteInput(c));
        }
        update(&mut state, Message::PaletteExecute);

        assert!(
            !state.active_session().unwrap().select_mode,
            "DevTools owns the key namespace; the palette entry must not enter the mode"
        );
    }

    /// Every drawn log row registers a click region carrying the absolute
    /// line it draws — re-registered each frame, so a *scrolled* viewport
    /// maps rows to the lines actually under them rather than to the tail.
    #[test]
    fn a_log_row_click_carries_the_absolute_line_under_a_scrolled_viewport() {
        use crate::engine::{ContextTarget, Scroll};
        use crate::ui::mouse::MouseCtx;
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let mut state = log_state(80);
        // Freeze the view with line 39 on the bottom row.
        state.sessions[0].scroll = Scroll::Anchored(39);

        let mut regions = MouseRegions::new();
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).expect("test terminal");
        let theme = Theme::frust_dark();
        terminal
            .draw(|frame| {
                let mut ctx = MouseCtx::new(&mut regions);
                crate::ui::render(frame, &state, &theme, &mut ctx);
            })
            .expect("draw");

        // Hit-test straight down the log pane and collect what each row says
        // it draws.
        let hits: Vec<u64> = (0..30)
            .filter_map(|y| match regions.click_at(40, y) {
                Some(Message::LogRowClicked(abs)) => Some(abs),
                _ => None,
            })
            .collect();

        assert!(!hits.is_empty(), "the log pane registered row regions");
        assert_eq!(
            *hits.last().unwrap(),
            39,
            "the bottom row is the anchored line, not the tail"
        );
        let expected: Vec<u64> = (40 - hits.len() as u64..=39).collect();
        assert_eq!(hits, expected, "rows map to consecutive absolute lines");

        // And a right-click on the same row targets that line's context menu.
        let row_y = (0..30)
            .find(|y| matches!(regions.click_at(40, *y), Some(Message::LogRowClicked(_))))
            .expect("a log row");
        assert_eq!(
            regions.context_at(40, row_y),
            Some(ContextTarget::LogView { row: Some(hits[0]) })
        );
    }

    // ── DevTools mode key routing (workbook §B12) ─────────────────────────────

    /// A workbench with one running, devtools-capable desktop session that
    /// has already announced its service.
    fn devtools_state() -> AppState {
        use crate::engine::SessionView;
        let mut session = SessionView::with_devtools(
            SessionId(0),
            PathBuf::from("/tmp/huddle"),
            "desktop",
            DevtoolsLaunch::from_launch(frust_drive::build_info::BuildMode::Debug, None),
            Some(SessionTarget::Desktop),
        );
        session.state = SessionState::Running;
        session.push_line_at(
            "frust-devtools listening on 53214 token cafe".to_string(),
            "12:00:00",
        );
        AppState {
            screen: Screen::Workbench,
            project_root: Some(PathBuf::from("/tmp/huddle")),
            projects: vec![PathBuf::from("/tmp/huddle")],
            sessions: vec![session],
            active_session: Some(0),
            ..Default::default()
        }
    }

    /// The §B12 entry/exit round trip driven purely by keys through the real
    /// translate → `update` path: `d` opens DevTools (connecting, because a
    /// discovery line already landed), `2` switches to the System tab once
    /// connected, and `Esc` returns to the log view.
    #[test]
    fn d_opens_devtools_digits_switch_tabs_and_esc_returns_to_the_log() {
        use crate::engine::{ConnEvent, DevtoolsPhase, DevtoolsTab, update};
        let regions = MouseRegions::new();
        let mut state = devtools_state();

        let msgs = translate_event(key(KeyCode::Char('d')), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsToggle]);
        let out = update(&mut state, msgs[0].clone());
        assert!(state.active_session().unwrap().devtools.open);
        assert!(
            matches!(out.effect, Some(Effect::DevtoolsConnect(_))),
            "opening connects against the already-announced service"
        );

        // While connecting, the tab keys have no strip to move through.
        assert_eq!(
            translate_event(key(KeyCode::Char('2')), &state, &regions),
            Vec::<Message>::new()
        );

        update(
            &mut state,
            Message::DevtoolsConn(
                SessionId(0),
                ConnEvent::Connected {
                    app_name: "huddle".to_string(),
                    caps: Vec::new(),
                },
            ),
        );
        assert_eq!(
            state.active_session().unwrap().devtools.phase(),
            DevtoolsPhase::Connected
        );

        let msgs = translate_event(key(KeyCode::Char('2')), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsTab(1)]);
        update(&mut state, msgs[0].clone());
        assert_eq!(
            state.active_session().unwrap().devtools.active_tab,
            DevtoolsTab::System
        );
        let msgs = translate_event(key(KeyCode::Char(']')), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsTabCycle(1)]);

        // The session-view key namespace is swapped while DevTools is open:
        // the log-view keys below it are out of scope, not silently reused.
        for swallowed in ['f', 'w', 'z', 'l', '/'] {
            assert_eq!(
                translate_event(key(KeyCode::Char(swallowed)), &state, &regions),
                Vec::<Message>::new(),
                "`{swallowed}` belongs to the log view, not DevTools"
            );
        }
        // Session-tab switching and the global chords still work.
        assert_eq!(
            translate_event(key(KeyCode::Tab), &state, &regions),
            vec![Message::NextTab]
        );
        assert_eq!(
            translate_event(key(KeyCode::Char('q')), &state, &regions),
            vec![Message::RequestQuit]
        );

        let msgs = translate_event(key(KeyCode::Esc), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsClose]);
        update(&mut state, msgs[0].clone());
        assert!(!state.active_session().unwrap().devtools.open);
        // Back in the log view, `d` is the entry key again and `f` is the
        // log view's own follow toggle once more.
        assert_eq!(
            translate_event(key(KeyCode::Char('f')), &state, &regions),
            vec![Message::ToggleFollow]
        );
    }

    /// The Performance tab's own key table: `Tab` cycles chart↔breakdown
    /// instead of switching session tabs, `←`/`→` scrub, and `Esc` is
    /// two-stage — clears the selection first, only then leaves DevTools.
    #[test]
    fn performance_tab_owns_tab_and_arrows_and_esc_is_two_stage() {
        use crate::engine::{ConnEvent, DevtoolsTab, PerfFocus, update};
        let regions = MouseRegions::new();
        let mut state = devtools_state();
        update(&mut state, Message::DevtoolsToggle);
        update(
            &mut state,
            Message::DevtoolsConn(
                SessionId(0),
                ConnEvent::Connected {
                    app_name: "huddle".to_string(),
                    caps: Vec::new(),
                },
            ),
        );
        assert_eq!(
            state.active_session().unwrap().devtools.active_tab,
            DevtoolsTab::Performance,
            "Performance is the default tab"
        );
        // A non-empty ring, so there is something to scrub.
        let frames = (0..10u64)
            .map(|n| frust_devtools_protocol::FrameStats {
                n,
                total_us: 16_000,
                rebuild_us: 8_000,
                layout_us: 3_000,
                paint_us: 2_000,
                encode_us: 1_400,
                acquire_us: 600,
                submit_us: 1_000,
                skipped: false,
                refused: false,
            })
            .collect();
        update(
            &mut state,
            Message::DevtoolsConn(SessionId(0), ConnEvent::Frames(frames)),
        );

        // `Tab` cycles focus rather than switching session tabs.
        let msgs = translate_event(key(KeyCode::Tab), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsPerfFocusCycle]);
        update(&mut state, msgs[0].clone());
        assert_eq!(
            state.active_session().unwrap().devtools.performance.focus,
            PerfFocus::Breakdown
        );

        // `←`/`→` scrub.
        let msgs = translate_event(key(KeyCode::Left), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsPerfScrub(-1)]);
        let msgs = translate_event(key(KeyCode::Right), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsPerfScrub(1)]);
        update(&mut state, Message::DevtoolsPerfScrub(0));
        assert!(
            state
                .active_session()
                .unwrap()
                .devtools
                .performance
                .has_selection()
        );

        // First `Esc` only clears the selection, staying in DevTools.
        let msgs = translate_event(key(KeyCode::Esc), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsPerfClearSelection]);
        update(&mut state, msgs[0].clone());
        assert!(state.active_session().unwrap().devtools.open);
        assert!(
            !state
                .active_session()
                .unwrap()
                .devtools
                .performance
                .has_selection()
        );

        // Second `Esc`, with nothing selected, leaves DevTools like every
        // other screen.
        let msgs = translate_event(key(KeyCode::Esc), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsClose]);
        update(&mut state, msgs[0].clone());
        assert!(!state.active_session().unwrap().devtools.open);
    }

    /// Off the Performance tab, `Tab` still switches session tabs — the
    /// override above is scoped to the one tab that owns the key.
    #[test]
    fn tab_still_switches_session_tabs_off_the_performance_tab() {
        use crate::engine::{ConnEvent, update};
        let regions = MouseRegions::new();
        let mut state = devtools_state();
        update(&mut state, Message::DevtoolsToggle);
        update(
            &mut state,
            Message::DevtoolsConn(
                SessionId(0),
                ConnEvent::Connected {
                    app_name: "huddle".to_string(),
                    caps: Vec::new(),
                },
            ),
        );
        update(&mut state, Message::DevtoolsTab(1)); // System
        assert_eq!(
            translate_event(key(KeyCode::Tab), &state, &regions),
            vec![Message::NextTab]
        );
    }

    /// §B12's Inspector key row, driven end to end through the real
    /// translate → `update` path: `j`/`k` move the selection, `Enter`
    /// expands, `Tab` flips tree↔props, and `r` re-pulls the tree as an
    /// effect (rather than colliding with the failed screen's retry).
    #[test]
    fn inspector_keys_move_expand_flip_focus_and_refresh() {
        use crate::engine::{ConnEvent, InspectorEvent, InspectorFocus, update};
        use frust_devtools_protocol::{WidgetNode, WidgetTreeDump};

        let regions = MouseRegions::new();
        let mut state = devtools_state();
        update(&mut state, Message::DevtoolsToggle);
        update(
            &mut state,
            Message::DevtoolsConn(
                SessionId(0),
                ConnEvent::Connected {
                    app_name: "huddle".to_string(),
                    caps: Vec::new(),
                },
            ),
        );
        // `3` selects the Inspector, which pulls its first snapshot.
        let msgs = translate_event(key(KeyCode::Char('3')), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsTab(2)]);
        let out = update(&mut state, msgs[0].clone());
        assert_eq!(
            out.effect,
            Some(Effect::DevtoolsFetchTree {
                session: SessionId(0)
            })
        );

        let leaf = |id: u64| WidgetNode {
            id,
            type_name: "frust_widgets::text::TextWidget".to_string(),
            debug_label: None,
            bounds: None,
            children: Vec::new(),
        };
        update(
            &mut state,
            Message::DevtoolsInspector(
                SessionId(0),
                InspectorEvent::TreeArrived(WidgetTreeDump {
                    roots: vec![WidgetNode {
                        id: 1,
                        type_name: "frust_widgets::flex::FlexWidget".to_string(),
                        debug_label: None,
                        bounds: None,
                        children: vec![
                            WidgetNode {
                                id: 2,
                                type_name: "frust_widgets::padding::PaddingWidget".to_string(),
                                debug_label: None,
                                bounds: None,
                                children: vec![leaf(3)],
                            },
                            leaf(4),
                        ],
                    }],
                }),
            ),
        );

        // `j`/`k` move within the flattened rows.
        let msgs = translate_event(key(KeyCode::Char('j')), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsInspectorSelect(1)]);
        update(&mut state, msgs[0].clone());
        assert_eq!(
            state
                .active_session()
                .unwrap()
                .devtools
                .inspector
                .selected_id(),
            Some(2)
        );
        let msgs = translate_event(key(KeyCode::Char('k')), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsInspectorSelect(-1)]);
        update(&mut state, msgs[0].clone());

        // `←` collapses the (selected) root, `Enter` — like `→`/`Space` —
        // re-expands it.
        let msgs = translate_event(key(KeyCode::Left), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsInspectorCollapse]);
        update(&mut state, msgs[0].clone());
        assert_eq!(
            state
                .active_session()
                .unwrap()
                .devtools
                .inspector
                .rows()
                .len(),
            1
        );
        let msgs = translate_event(key(KeyCode::Enter), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsInspectorExpand]);
        update(&mut state, msgs[0].clone());
        assert_eq!(
            state
                .active_session()
                .unwrap()
                .devtools
                .inspector
                .rows()
                .len(),
            4
        );

        // `Tab` is the Inspector's own tree↔props flip here, not a session
        // tab switch.
        let msgs = translate_event(key(KeyCode::Tab), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsInspectorFocusCycle]);
        update(&mut state, msgs[0].clone());
        assert_eq!(
            state.active_session().unwrap().devtools.inspector.focus,
            InspectorFocus::Props
        );

        // `r` on a connected Inspector re-pulls the tree.
        let msgs = translate_event(key(KeyCode::Char('r')), &state, &regions);
        assert_eq!(msgs, vec![Message::DevtoolsInspectorRefresh]);
        let out = update(&mut state, msgs[0].clone());
        assert_eq!(
            out.effect,
            Some(Effect::DevtoolsFetchTree {
                session: SessionId(0)
            })
        );
    }

    #[test]
    fn r_retries_only_on_the_failed_screen_of_a_live_session() {
        use crate::engine::{ConnEvent, update};
        let regions = MouseRegions::new();
        let mut state = devtools_state();
        update(&mut state, Message::DevtoolsToggle);
        update(
            &mut state,
            Message::DevtoolsConn(
                SessionId(0),
                ConnEvent::Failed("connection refused".to_string()),
            ),
        );
        assert_eq!(
            translate_event(key(KeyCode::Char('r')), &state, &regions),
            vec![Message::DevtoolsRetry]
        );

        // A session that has already ended offers no retry — there is no
        // service left to reach (the button is dropped from the screen too).
        state.sessions[0].state = SessionState::Exited(true);
        assert_eq!(
            translate_event(key(KeyCode::Char('r')), &state, &regions),
            Vec::<Message>::new()
        );
    }

    /// Doctor panel is unconditionally opened by `i` from either top-level
    /// screen (the panel's dedicated key, since `d` is DevTools-only).
    #[test]
    fn i_opens_the_doctor_panel_from_either_screen() {
        let regions = MouseRegions::new();
        for screen in [Screen::Welcome, Screen::Workbench] {
            let state = AppState {
                screen,
                ..Default::default()
            };
            assert_eq!(
                translate_event(key(KeyCode::Char('i')), &state, &regions),
                vec![Message::OpenDoctorPanel],
                "{screen:?}"
            );
        }
    }

    /// With no session active, `d` means DevTools or nothing, never Doctor
    /// (Doctor is unconditionally on `i`).
    #[test]
    fn d_does_nothing_with_no_session_open() {
        let regions = MouseRegions::new();
        let workbench = AppState {
            screen: Screen::Workbench,
            ..Default::default()
        };
        assert_eq!(
            translate_event(key(KeyCode::Char('d')), &workbench, &regions),
            Vec::<Message>::new(),
            "`d` is unclaimed with no active session"
        );
    }

    /// `R` restarts only an *app* session (one with a launch target); on an
    /// ad-hoc build/clean tab, or with no session at all, it keeps its other
    /// job, re-running device discovery.
    #[test]
    fn shift_r_restarts_an_app_session_and_refreshes_devices_otherwise() {
        use crate::engine::SessionView;

        let regions = MouseRegions::new();
        let mut app_session = AppState {
            screen: Screen::Workbench,
            ..Default::default()
        };
        app_session.sessions.push(SessionView::with_devtools(
            SessionId(0),
            PathBuf::from("/tmp/huddle"),
            "desktop",
            DevtoolsLaunch::unavailable(),
            Some(SessionTarget::Desktop),
        ));
        app_session.active_session = Some(0);
        assert_eq!(
            translate_event(key(KeyCode::Char('R')), &app_session, &regions),
            vec![Message::RestartSession]
        );

        let mut ad_hoc = AppState {
            screen: Screen::Workbench,
            ..Default::default()
        };
        ad_hoc.sessions.push(SessionView::new(
            SessionId(0),
            PathBuf::from("/tmp/huddle"),
            "build apk",
        ));
        ad_hoc.active_session = Some(0);
        assert_eq!(
            translate_event(key(KeyCode::Char('R')), &ad_hoc, &regions),
            vec![Message::RefreshDevices],
            "an ad-hoc tab has nothing to restart"
        );

        let no_session = AppState {
            screen: Screen::Workbench,
            ..Default::default()
        };
        assert_eq!(
            translate_event(key(KeyCode::Char('R')), &no_session, &regions),
            vec![Message::RefreshDevices]
        );
    }

    /// `r` hot-patches the active app session (the pure core decides hot
    /// patch or restart) and claims nothing without one; `o` — and `Enter`
    /// on the devices panel — opens the run dialog that `r` used to.
    #[test]
    fn r_hot_patches_an_app_session_and_o_opens_the_run_dialog() {
        use crate::engine::SessionView;

        let regions = MouseRegions::new();
        let mut app_session = AppState {
            screen: Screen::Workbench,
            ..Default::default()
        };
        app_session.sessions.push(SessionView::with_devtools(
            SessionId(0),
            PathBuf::from("/tmp/huddle"),
            "desktop",
            DevtoolsLaunch::unavailable(),
            Some(SessionTarget::Desktop),
        ));
        app_session.active_session = Some(0);
        assert_eq!(
            translate_event(key(KeyCode::Char('r')), &app_session, &regions),
            vec![Message::HotPatchNow]
        );
        assert_eq!(
            translate_event(key(KeyCode::Char('o')), &app_session, &regions),
            vec![Message::OpenRunConfig]
        );

        let mut ad_hoc = AppState {
            screen: Screen::Workbench,
            ..Default::default()
        };
        ad_hoc.sessions.push(SessionView::new(
            SessionId(0),
            PathBuf::from("/tmp/huddle"),
            "build apk",
        ));
        ad_hoc.active_session = Some(0);
        assert_eq!(
            translate_event(key(KeyCode::Char('r')), &ad_hoc, &regions),
            Vec::<Message>::new(),
            "an ad-hoc tab has nothing to patch"
        );

        let no_session = AppState {
            screen: Screen::Workbench,
            ..Default::default()
        };
        assert_eq!(
            translate_event(key(KeyCode::Char('r')), &no_session, &regions),
            Vec::<Message>::new(),
            "with no session `r` claims nothing"
        );
        assert_eq!(
            translate_event(key(KeyCode::Char('o')), &no_session, &regions),
            vec![Message::OpenRunConfig]
        );
        assert_eq!(
            translate_event(key(KeyCode::Enter), &no_session, &regions),
            vec![Message::OpenRunConfig],
            "Enter on the devices panel still opens it"
        );
    }

    /// A restart whose launch record is gone (evicted by the MCP path's
    /// bounded retention) must reach the user as a toast, not vanish into
    /// stderr under the raw-mode TUI.
    #[test]
    fn restart_session_effect_on_an_evicted_record_toasts_instead_of_dropping_silently() {
        use frust_drive::process::FakeProcessRunner;
        use tokio::sync::mpsc::unbounded_channel;

        let mut engine = Engine::new(AppState::default());
        let (mut supervisor, _events) = Supervisor::new(Arc::new(FakeProcessRunner::new()));
        let mut devtools = DevtoolsBridge::new(Arc::new(FakeProcessRunner::new()));
        let mut metrics = MetricsBridge::new(Arc::new(FakeProcessRunner::new()));
        let (tx, mut rx) = unbounded_channel();
        let mut next_adhoc_id = MAX_ADHOC_SESSION_ID;
        let mut records = McpSessionRecords::new();
        let backend: SharedBackend = Arc::new(TuiSessionBackend::new(
            tx.clone(),
            Arc::new(FakeProcessRunner::new()),
        ));

        apply_effect(
            Some(Effect::RestartSession(SessionId(7))),
            &mut EffectCtx {
                engine: &mut engine,
                supervisor: &mut supervisor,
                devtools: &mut devtools,
                metrics: &mut metrics,
                tx: &tx,
                next_adhoc_id: &mut next_adhoc_id,
                records: &mut records,
                watchers: &mut SourceWatchers::new(tx.clone()),
                hot: &mut HotSessions::new(Arc::new(FakeProcessRunner::new())),
                backend: &backend,
                clipboard: ClipboardBackend::Disabled { reason: "test" },
            },
        );

        match rx.try_recv() {
            Ok(Message::Notify { level, text }) => {
                assert_eq!(level, ToastKind::Warn);
                assert!(text.contains("relaunch it with o"), "toast text: {text}");
            }
            other => panic!("expected a warn toast, got {other:?}"),
        }
        assert!(rx.try_recv().is_err(), "nothing was relaunched");
    }

    /// A process runner whose every spawn is refused — the shape of a restart
    /// whose relaunch cannot start (binary gone after a failed rebuild, a
    /// spawn error). Everything else delegates to the fake runner.
    struct FailingSpawnRunner(frust_drive::process::FakeProcessRunner);

    impl ProcessRunner for FailingSpawnRunner {
        fn run(&self, cmd: &str, args: &[&str]) -> anyhow::Result<frust_drive::process::Output> {
            self.0.run(cmd, args)
        }

        fn run_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&Path>,
            env: &[(&str, &str)],
            on_line: &mut dyn FnMut(&str),
        ) -> anyhow::Result<frust_drive::process::Output> {
            self.0.run_streaming(cmd, args, cwd, env, on_line)
        }

        fn spawn_streaming(
            &self,
            _cmd: &str,
            _args: &[&str],
            _cwd: Option<&Path>,
            _env: &[(&str, &str)],
        ) -> anyhow::Result<frust_drive::process::StreamHandle> {
            Err(anyhow::anyhow!("spawn refused by the test runner"))
        }
    }

    /// A restart whose relaunch fails to spawn must reach the user as a toast:
    /// the tab being replaced is already gone by then, so a silent skip would
    /// leave nothing on screen and nothing to explain it.
    #[test]
    fn a_restart_whose_relaunch_fails_to_spawn_toasts_instead_of_dropping_silently() {
        use frust_drive::process::FakeProcessRunner;
        use tokio::sync::mpsc::unbounded_channel;

        let mut engine = Engine::new(AppState::default());
        let (mut supervisor, _events) =
            Supervisor::new(Arc::new(FailingSpawnRunner(FakeProcessRunner::new())));
        let mut devtools = DevtoolsBridge::new(Arc::new(FakeProcessRunner::new()));
        let mut metrics = MetricsBridge::new(Arc::new(FakeProcessRunner::new()));
        let (tx, mut rx) = unbounded_channel();
        let mut next_adhoc_id = MAX_ADHOC_SESSION_ID;
        let mut records = McpSessionRecords::new();
        // Release: a Debug/Profile desktop session resolves its dependency
        // graph on its own thread and spawns `cargo run` there, so a spawn
        // failure reaches its tab as a line rather than failing the start.
        let mut spec = watch_desktop_spec(Path::new("/tmp/frust-restart-spawn-failure"));
        spec.build.mode = BuildMode::Release;
        records.insert(SessionId(7), spec);
        let backend: SharedBackend = Arc::new(TuiSessionBackend::new(
            tx.clone(),
            Arc::new(FakeProcessRunner::new()),
        ));

        apply_effect(
            Some(Effect::RestartSession(SessionId(7))),
            &mut EffectCtx {
                engine: &mut engine,
                supervisor: &mut supervisor,
                devtools: &mut devtools,
                metrics: &mut metrics,
                tx: &tx,
                next_adhoc_id: &mut next_adhoc_id,
                records: &mut records,
                watchers: &mut SourceWatchers::new(tx.clone()),
                hot: &mut HotSessions::new(Arc::new(FakeProcessRunner::new())),
                backend: &backend,
                clipboard: ClipboardBackend::Disabled { reason: "test" },
            },
        );

        match rx.try_recv() {
            Ok(Message::Notify { level, text }) => {
                assert_eq!(level, ToastKind::Warn);
                assert!(text.contains("failed to start"), "toast text: {text}");
                assert!(text.contains("relaunch it with o"), "toast text: {text}");
            }
            other => panic!("expected a warn toast, got {other:?}"),
        }
        assert!(
            rx.try_recv().is_err(),
            "no RegisterSession: nothing was launched"
        );
    }

    // ── Watch reconciliation (`Effect::WatchSet`, `Effect::RestartSession`,
    // the post-effect `SourceWatchers::retain` sweep) ───────────────────────

    /// `Effect::WatchSet { on: true }` on a session with a live launch record
    /// starts a real filesystem watcher for it (the runner's enactment of
    /// [`Message::ToggleWatch`] / [`Message::EnableWatch`]).
    #[test]
    fn watch_set_on_starts_a_watcher_for_a_recorded_session() {
        use crate::engine::SessionView;
        use frust_drive::process::FakeProcessRunner;
        use tokio::sync::mpsc::unbounded_channel;

        let root = watch_scratch_dir("starts");
        let mut engine = Engine::new(AppState::default());
        // A tab with `watch` already on — what `toggle_watch`/`enable_watch`
        // set in the model before this effect is ever enacted — so the
        // post-effect reconciliation sweep (which reads the model, not the
        // watcher map) does not immediately tear the fresh watcher back down.
        engine.state.sessions.push(SessionView::with_devtools(
            SessionId(1),
            root.clone(),
            "desktop",
            DevtoolsLaunch::unavailable(),
            Some(SessionTarget::Desktop),
        ));
        engine.state.sessions[0].watch = true;
        let (mut supervisor, _events) = Supervisor::new(Arc::new(FakeProcessRunner::new()));
        let mut devtools = DevtoolsBridge::new(Arc::new(FakeProcessRunner::new()));
        let mut metrics = MetricsBridge::new(Arc::new(FakeProcessRunner::new()));
        let (tx, mut rx) = unbounded_channel();
        let mut next_adhoc_id = MAX_ADHOC_SESSION_ID;
        let mut records = McpSessionRecords::new();
        records.insert(SessionId(1), watch_desktop_spec(&root));
        let mut watchers = SourceWatchers::new(tx.clone());
        let mut hot = HotSessions::new(Arc::new(FakeProcessRunner::new()));
        let backend: SharedBackend = Arc::new(TuiSessionBackend::new(
            tx.clone(),
            Arc::new(FakeProcessRunner::new()),
        ));

        apply_effect(
            Some(Effect::WatchSet {
                id: SessionId(1),
                on: true,
            }),
            &mut EffectCtx {
                engine: &mut engine,
                supervisor: &mut supervisor,
                devtools: &mut devtools,
                metrics: &mut metrics,
                tx: &tx,
                next_adhoc_id: &mut next_adhoc_id,
                records: &mut records,
                watchers: &mut watchers,
                hot: &mut hot,
                backend: &backend,
                clipboard: ClipboardBackend::Disabled { reason: "test" },
            },
        );

        assert!(
            watchers.contains(SessionId(1)),
            "a watcher was started for the recorded session"
        );
        assert!(
            rx.try_recv().is_err(),
            "a resolvable root never reports WatchFailed"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `Effect::WatchSet { on: true }` on a session with no launch record and
    /// no tab (evicted, or racing its own removal) can resolve no root, so it
    /// reports [`Message::WatchFailed`] rather than silently doing nothing —
    /// [`Message::WatchFailed`]'s own handler is what turns the flag back off
    /// and toasts the user.
    #[test]
    fn watch_set_on_an_unknown_session_reports_watch_failed() {
        use frust_drive::process::FakeProcessRunner;
        use tokio::sync::mpsc::unbounded_channel;

        let mut engine = Engine::new(AppState::default());
        let (mut supervisor, _events) = Supervisor::new(Arc::new(FakeProcessRunner::new()));
        let mut devtools = DevtoolsBridge::new(Arc::new(FakeProcessRunner::new()));
        let mut metrics = MetricsBridge::new(Arc::new(FakeProcessRunner::new()));
        let (tx, mut rx) = unbounded_channel();
        let mut next_adhoc_id = MAX_ADHOC_SESSION_ID;
        let mut records = McpSessionRecords::new();
        let mut watchers = SourceWatchers::new(tx.clone());
        let mut hot = HotSessions::new(Arc::new(FakeProcessRunner::new()));
        let backend: SharedBackend = Arc::new(TuiSessionBackend::new(
            tx.clone(),
            Arc::new(FakeProcessRunner::new()),
        ));

        apply_effect(
            Some(Effect::WatchSet {
                id: SessionId(99),
                on: true,
            }),
            &mut EffectCtx {
                engine: &mut engine,
                supervisor: &mut supervisor,
                devtools: &mut devtools,
                metrics: &mut metrics,
                tx: &tx,
                next_adhoc_id: &mut next_adhoc_id,
                records: &mut records,
                watchers: &mut watchers,
                hot: &mut hot,
                backend: &backend,
                clipboard: ClipboardBackend::Disabled { reason: "test" },
            },
        );

        match rx.try_recv() {
            Ok(Message::WatchFailed { session, reason }) => {
                assert_eq!(session, SessionId(99));
                assert_eq!(reason, "the session is gone");
            }
            other => panic!("expected WatchFailed, got {other:?}"),
        }
        assert!(!watchers.contains(SessionId(99)));
    }

    /// [`Effect::RestartSession`] on a watched session carries the flag over
    /// the relaunch: the replaced session's watcher stops, and once the new
    /// session has registered (so the engine always sees the tab before
    /// anything acts on it) [`Message::EnableWatch`] follows for its id —
    /// never the other way around.
    // `#[tokio::test]`: the replaced session's watcher teardown goes through
    // `spawn_teardown` (`tokio::task::spawn_blocking`), which needs a runtime
    // in scope even though this test awaits nothing itself.
    #[tokio::test]
    async fn restarting_a_watched_session_reenables_watch_after_registration() {
        use frust_drive::process::FakeProcessRunner;
        use tokio::sync::mpsc::unbounded_channel;

        let root = watch_scratch_dir("restart-reenable");
        let mut engine = Engine::new(AppState::default());
        // The relaunch resolves the app's dependency graph on its session
        // thread before `cargo run`.
        let runner = Arc::new(
            FakeProcessRunner::new()
                .with(
                    "cargo metadata --format-version 1",
                    frust_drive::process::Output {
                        success: true,
                        stdout: "{}".to_string(),
                        stderr: String::new(),
                    },
                )
                .with_stream(
                    "cargo run --features frust/perf-trace --features frust/devtools",
                    ["   Compiling app", "     Running `app`"],
                    true,
                ),
        );
        let (mut supervisor, _events) = Supervisor::new(runner.clone());
        let mut devtools = DevtoolsBridge::new(Arc::new(FakeProcessRunner::new()));
        let mut metrics = MetricsBridge::new(Arc::new(FakeProcessRunner::new()));
        let (tx, mut rx) = unbounded_channel();
        let mut next_adhoc_id = MAX_ADHOC_SESSION_ID;
        let mut records = McpSessionRecords::new();
        records.insert(SessionId(5), watch_desktop_spec(&root));
        let mut watchers = SourceWatchers::new(tx.clone());
        let mut hot = HotSessions::new(runner.clone());
        let (started, _replaced) = watchers.start(SessionId(5), &root, false);
        started.expect("a real fs watcher starts for the session being restarted");
        let backend: SharedBackend = Arc::new(TuiSessionBackend::new(tx.clone(), runner));

        apply_effect(
            Some(Effect::RestartSession(SessionId(5))),
            &mut EffectCtx {
                engine: &mut engine,
                supervisor: &mut supervisor,
                devtools: &mut devtools,
                metrics: &mut metrics,
                tx: &tx,
                next_adhoc_id: &mut next_adhoc_id,
                records: &mut records,
                watchers: &mut watchers,
                hot: &mut hot,
                backend: &backend,
                clipboard: ClipboardBackend::Disabled { reason: "test" },
            },
        );

        assert!(
            !watchers.contains(SessionId(5)),
            "the replaced session's watcher is stopped"
        );
        let registered = match rx.try_recv() {
            Ok(Message::RegisterSession { id, .. }) => id,
            other => panic!("expected RegisterSession first, got {other:?}"),
        };
        match rx.try_recv() {
            Ok(Message::EnableWatch { session }) => {
                assert_eq!(
                    session, registered,
                    "EnableWatch names the relaunch's own id"
                );
            }
            other => panic!("expected EnableWatch after RegisterSession, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The post-effect reconciliation sweep stops a watcher whose tab left
    /// without an effect naming it (a terminal tab closed on the spot) —
    /// `apply_effect`'s own module doc names this as the "after, not before"
    /// step that keeps a watcher from outliving its session.
    // `#[tokio::test]`: the dropped watcher's teardown goes through
    // `spawn_teardown` (`tokio::task::spawn_blocking`), which needs a runtime
    // in scope even though this test awaits nothing itself.
    #[tokio::test]
    async fn the_sweep_drops_a_watcher_whose_tab_is_gone() {
        use frust_drive::process::FakeProcessRunner;
        use tokio::sync::mpsc::unbounded_channel;

        let root = watch_scratch_dir("sweep");
        let mut engine = Engine::new(AppState::default());
        let (mut supervisor, _events) = Supervisor::new(Arc::new(FakeProcessRunner::new()));
        let mut devtools = DevtoolsBridge::new(Arc::new(FakeProcessRunner::new()));
        let mut metrics = MetricsBridge::new(Arc::new(FakeProcessRunner::new()));
        let (tx, _rx) = unbounded_channel();
        let mut next_adhoc_id = MAX_ADHOC_SESSION_ID;
        let mut records = McpSessionRecords::new();
        let mut watchers = SourceWatchers::new(tx.clone());
        let mut hot = HotSessions::new(Arc::new(FakeProcessRunner::new()));
        let (started, _replaced) = watchers.start(SessionId(3), &root, false);
        started.expect("a real fs watcher starts");
        let backend: SharedBackend = Arc::new(TuiSessionBackend::new(
            tx.clone(),
            Arc::new(FakeProcessRunner::new()),
        ));

        // `engine.state.sessions` has no tab for `SessionId(3)` at all — the
        // exact shape a terminal tab closed on the spot leaves behind.
        apply_effect(
            None,
            &mut EffectCtx {
                engine: &mut engine,
                supervisor: &mut supervisor,
                devtools: &mut devtools,
                metrics: &mut metrics,
                tx: &tx,
                next_adhoc_id: &mut next_adhoc_id,
                records: &mut records,
                watchers: &mut watchers,
                hot: &mut hot,
                backend: &backend,
                clipboard: ClipboardBackend::Disabled { reason: "test" },
            },
        );

        assert!(
            !watchers.contains(SessionId(3)),
            "the sweep drops a watcher whose tab is gone"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    // ── Hot sessions (`Effect::HotPatch`, `launch_hot_sessions`) ─────────────

    /// Everything [`apply_effect`] needs, owned, so one hot test can enact
    /// several effects against the same state.
    struct HotRig {
        engine: Engine,
        supervisor: Supervisor,
        devtools: DevtoolsBridge,
        metrics: MetricsBridge,
        tx: UnboundedSender<Message>,
        rx: tokio::sync::mpsc::UnboundedReceiver<Message>,
        next_adhoc_id: u64,
        records: McpSessionRecords,
        watchers: SourceWatchers,
        hot: HotSessions,
        backend: SharedBackend,
    }

    impl HotRig {
        fn new(runner: Arc<frust_drive::process::FakeProcessRunner>) -> Self {
            use frust_drive::process::FakeProcessRunner;
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            let (supervisor, _events) = Supervisor::new(runner.clone());
            Self {
                engine: Engine::new(AppState::default()),
                supervisor,
                devtools: DevtoolsBridge::new(Arc::new(FakeProcessRunner::new())),
                metrics: MetricsBridge::new(Arc::new(FakeProcessRunner::new())),
                watchers: SourceWatchers::new(tx.clone()),
                hot: HotSessions::new(runner.clone()),
                backend: Arc::new(TuiSessionBackend::new(tx.clone(), runner)),
                tx,
                rx,
                next_adhoc_id: MAX_ADHOC_SESSION_ID,
                records: McpSessionRecords::new(),
            }
        }

        fn apply(&mut self, effect: Effect) {
            apply_effect(
                Some(effect),
                &mut EffectCtx {
                    engine: &mut self.engine,
                    supervisor: &mut self.supervisor,
                    devtools: &mut self.devtools,
                    metrics: &mut self.metrics,
                    tx: &self.tx,
                    next_adhoc_id: &mut self.next_adhoc_id,
                    records: &mut self.records,
                    watchers: &mut self.watchers,
                    hot: &mut self.hot,
                    backend: &self.backend,
                    clipboard: ClipboardBackend::Disabled { reason: "test" },
                },
            );
        }

        /// The next message `pick` accepts, skipping the rest, within 5s.
        fn wait_for<T>(&mut self, mut pick: impl FnMut(Message) -> Option<T>) -> T {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match self.rx.try_recv() {
                    Ok(msg) => {
                        if let Some(found) = pick(msg) {
                            return found;
                        }
                    }
                    Err(_) if Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(e) => panic!("the expected message never arrived: {e:?}"),
                }
            }
        }
    }

    /// A hot session whose `on_change` takes a while — the shape of a thin
    /// build — and records which thread ran it.
    struct SlowPatcher {
        delay: Duration,
        ran_on: Arc<Mutex<Option<thread::ThreadId>>>,
    }

    impl HotPatcher for SlowPatcher {
        fn on_change(&mut self, paths: &[PathBuf]) -> HotOutcome {
            *self.ran_on.lock().unwrap() = Some(thread::current().id());
            thread::sleep(self.delay);
            HotOutcome::Patched {
                ms: 7,
                components: paths.len() as u64,
            }
        }
    }

    /// Acceptance: enacting `Effect::HotPatch` runs the session's
    /// `on_change` off the UI thread — the effect returns at once while the
    /// patch is still building, and the answer arrives later as a message.
    #[test]
    fn hot_patch_runs_on_change_off_the_ui_thread() {
        use frust_drive::process::FakeProcessRunner;

        let mut rig = HotRig::new(Arc::new(FakeProcessRunner::new()));
        let ran_on = Arc::new(Mutex::new(None));
        let patcher = SlowPatcher {
            delay: Duration::from_millis(400),
            ran_on: Arc::clone(&ran_on),
        };
        rig.hot
            .start_with(
                SessionId(9),
                Box::new(move |_, _| HotStart::Running {
                    patcher: Box::new(patcher),
                    child: None,
                    notice: None,
                    teardown: None,
                }),
                &rig.tx.clone(),
            )
            .unwrap();

        let enacted = Instant::now();
        rig.apply(Effect::HotPatch {
            session: SessionId(9),
            paths: vec![PathBuf::from("/tmp/app/src/main.rs")],
        });
        assert!(
            enacted.elapsed() < Duration::from_millis(200),
            "the enactment only queues the burst: took {:?}",
            enacted.elapsed()
        );

        let outcome = rig.wait_for(|msg| match msg {
            Message::HotPatchOutcome { session, outcome } => Some((session, outcome)),
            _ => None,
        });
        assert_eq!(
            outcome,
            (
                SessionId(9),
                HotOutcome::Patched {
                    ms: 7,
                    components: 1
                }
            )
        );
        assert!(
            enacted.elapsed() >= Duration::from_millis(400),
            "the answer waited for the patch, not the other way round"
        );
        let ran_on = ran_on.lock().unwrap().expect("on_change ran");
        assert_ne!(
            ran_on,
            thread::current().id(),
            "on_change ran off the UI thread"
        );
    }

    /// A burst for a session that is not (or no longer) hot is answered at
    /// once with a restart, so the save still relaunches it.
    #[test]
    fn hot_patch_for_a_session_that_is_not_hot_answers_a_restart() {
        use frust_drive::process::FakeProcessRunner;

        let mut rig = HotRig::new(Arc::new(FakeProcessRunner::new()));
        rig.apply(Effect::HotPatch {
            session: SessionId(4),
            paths: vec![],
        });
        match rig.rx.try_recv() {
            Ok(Message::HotPatchOutcome {
                session,
                outcome: HotOutcome::RestartRequired(RestartReason::HotPatchUnavailable { .. }),
            }) => assert_eq!(session, SessionId(4)),
            other => panic!("expected an immediate restart answer, got {other:?}"),
        }
    }

    /// A stopped hot session answers nothing more: a burst queued behind the
    /// one that asked for the restart is dropped, not patched.
    #[test]
    fn a_stopped_hot_session_takes_no_more_bursts() {
        use frust_drive::process::FakeProcessRunner;

        let mut rig = HotRig::new(Arc::new(FakeProcessRunner::new()));
        let patcher = SlowPatcher {
            delay: Duration::ZERO,
            ran_on: Arc::new(Mutex::new(None)),
        };
        rig.hot
            .start_with(
                SessionId(2),
                Box::new(move |_, _| HotStart::Running {
                    patcher: Box::new(patcher),
                    child: None,
                    notice: None,
                    teardown: None,
                }),
                &rig.tx.clone(),
            )
            .unwrap();
        rig.apply(Effect::StopSession(SessionId(2)));
        assert!(!rig.hot.contains(SessionId(2)));
        assert!(!rig.hot.patch(SessionId(2), vec![]));
    }

    /// A hot launch with "Auto-apply on save" (and every watched relaunch) runs a
    /// debug desktop spec hot: registered, recorded and sent `EnableWatch`
    /// before its worker says anything, never through the supervisor. This
    /// project has no `[package]`, so the start refuses before building and
    /// the session falls back to its cold `cargo run`, toasting why — and
    /// every save then answers that restart.
    #[test]
    fn a_watched_debug_desktop_launch_runs_hot_and_falls_back_cold_when_refused() {
        use frust_drive::process::FakeProcessRunner;

        let root = watch_scratch_dir("hot-launch");
        let runner = Arc::new(FakeProcessRunner::new().with_stream(
            "cargo run --features frust/perf-trace --features frust/devtools",
            ["hello from the app"],
            true,
        ));
        let mut rig = HotRig::new(runner);
        rig.apply(Effect::LaunchHotSessions {
            specs: vec![watch_desktop_spec(&root)],
            auto_apply: true,
        });

        let id = match rig.rx.try_recv() {
            Ok(Message::RegisterSession { id, target, .. }) => {
                assert_eq!(target, Some(SessionTarget::Desktop));
                id
            }
            other => panic!("expected RegisterSession first, got {other:?}"),
        };
        assert_eq!(id, SessionId(MAX_ADHOC_SESSION_ID), "a runner-owned id");
        match rig.rx.try_recv() {
            Ok(Message::EnableWatch { session }) => assert_eq!(session, id),
            other => panic!("expected EnableWatch second, got {other:?}"),
        }
        assert!(rig.hot.contains(id));
        assert!(rig.records.get(id).is_some(), "recorded for R and MCP");
        assert_eq!(
            rig.supervisor.session_ids().count(),
            0,
            "a hot session never goes through the supervisor"
        );

        let notice = rig.wait_for(|msg| match msg {
            Message::Notify {
                level: ToastKind::Warn,
                text,
            } => Some(text),
            _ => None,
        });
        assert!(notice.contains("names no [package]"), "{notice}");
        rig.wait_for(|msg| match msg {
            Message::Session(SessionEvent {
                kind: SessionEventKind::Lines(lines),
                ..
            }) if lines.iter().any(|l| l == "hello from the app") => Some(()),
            _ => None,
        });

        rig.apply(Effect::HotPatch {
            session: id,
            paths: vec![root.join("src/main.rs")],
        });
        let outcome = rig.wait_for(|msg| match msg {
            Message::HotPatchOutcome { outcome, .. } => Some(outcome),
            _ => None,
        });
        assert!(
            matches!(
                &outcome,
                HotOutcome::RestartRequired(RestartReason::BuilderUnsupported { detail })
                    if detail.contains("names no [package]")
            ),
            "{outcome:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    // ── Cold fallback staging (a refused desktop hot start) ─────────────────

    /// The facade features a plan setting the native library and asset
    /// directories compiles in.
    const DEV_LIBRARY_FEATURE: &str = "frust/dev-native-library-dir";
    const DEV_ASSET_FEATURE: &str = "frust/dev-asset-dir";

    /// A project directory removed, with everything below it, when dropped
    /// (a panicking test included), plus any artifact it placed in a
    /// redirected `CARGO_TARGET_DIR`.
    struct ColdProject {
        dir: PathBuf,
        lib: String,
        redirected: Vec<PathBuf>,
    }

    impl Drop for ColdProject {
        fn drop(&mut self) {
            for path in &self.redirected {
                let _ = std::fs::remove_file(path);
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// A temp project with a `frust.toml` (`extra` appended to its `[app]`
    /// table) and no `Cargo.toml`, so its hot start is refused before
    /// anything runs (it names no `[package]`). `with_library` declares one
    /// package library with a unique name and places its built debug
    /// artifact (every host's spelling) where staging looks for it.
    fn cold_project(tag: &str, extra: &str, with_library: bool) -> ColdProject {
        use std::sync::atomic::AtomicU32;
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let lib = format!("coldprobe{}x{n}", std::process::id());
        let dir = watch_scratch_dir(&format!("cold-{tag}"));
        let mut project = ColdProject {
            dir,
            lib,
            redirected: Vec::new(),
        };
        let libs = if with_library {
            format!(
                "[[native-library]]\nname = \"{0}\"\npackage = \"{0}\"\n",
                project.lib
            )
        } else {
            String::new()
        };
        std::fs::write(
            project.dir.join("frust.toml"),
            format!("[app]\nname = \"app\"\norg = \"dev.f0x\"\n{extra}{libs}"),
        )
        .unwrap();
        if with_library {
            // Staging looks in `CARGO_TARGET_DIR` when it is set, else in the
            // project's own `target`. Only the debug directory is written to,
            // and only files are created in a redirected one, so nothing is
            // left behind there once the fixture drops.
            let env = std::env::var_os("CARGO_TARGET_DIR").filter(|v| !v.is_empty());
            let built = env
                .as_ref()
                .map(PathBuf::from)
                .unwrap_or_else(|| project.dir.join("target"))
                .join("debug");
            std::fs::create_dir_all(&built).unwrap();
            for name in [
                format!("lib{}.so", project.lib),
                format!("lib{}.dylib", project.lib),
                format!("{}.dll", project.lib),
            ] {
                let artifact = built.join(name);
                std::fs::write(&artifact, b"cdylib").unwrap();
                if env.is_some() {
                    project.redirected.push(artifact);
                }
            }
        }
        project
    }

    /// Records every invocation, each tagged by how it ran (`run`, `stream`,
    /// `spawn`), and the environment of every spawn; answered by the inner
    /// fake.
    struct ColdRecorder {
        inner: frust_drive::process::FakeProcessRunner,
        calls: Mutex<Vec<String>>,
        spawn_env: Mutex<Vec<Vec<(String, String)>>>,
    }

    impl ColdRecorder {
        fn new(inner: frust_drive::process::FakeProcessRunner) -> Arc<Self> {
            Arc::new(Self {
                inner,
                calls: Mutex::new(Vec::new()),
                spawn_env: Mutex::new(Vec::new()),
            })
        }

        fn calls(&self) -> Vec<String> {
            lock_unpoisoned(&self.calls).clone()
        }

        fn record(&self, how: &str, cmd: &str, args: &[&str]) {
            let key = std::iter::once(cmd)
                .chain(args.iter().copied())
                .collect::<Vec<_>>()
                .join(" ");
            lock_unpoisoned(&self.calls).push(format!("{how} {key}"));
        }
    }

    impl ProcessRunner for ColdRecorder {
        fn run(&self, cmd: &str, args: &[&str]) -> Result<frust_drive::process::Output> {
            self.record("run", cmd, args);
            self.inner.run(cmd, args)
        }

        fn run_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&Path>,
            env: &[(&str, &str)],
            on_line: &mut dyn FnMut(&str),
        ) -> Result<frust_drive::process::Output> {
            self.record("stream", cmd, args);
            self.inner.run_streaming(cmd, args, cwd, env, on_line)
        }

        fn spawn_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&Path>,
            env: &[(&str, &str)],
        ) -> Result<StreamHandle> {
            self.record("spawn", cmd, args);
            lock_unpoisoned(&self.spawn_env).push(
                env.iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            );
            self.inner.spawn_streaming(cmd, args, cwd, env)
        }
    }

    /// `spec`'s cold `cargo run`, spelled as a runner sees it.
    fn cold_run_of(spec: &SessionSpec) -> String {
        let plan = spec.launch_plan().unwrap();
        std::iter::once(plan.program)
            .chain(plan.args)
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Run `spec`'s production hot starter to its end through `runner`,
    /// returning how it ended and every line it logged.
    fn run_hot_starter(
        spec: SessionSpec,
        runner: Arc<ColdRecorder>,
    ) -> (Result<Vec<String>, String>, Vec<String>) {
        let mut lines = Vec::new();
        let started = real_hot_start(spec, runner)(
            &mut |line: &str| lines.push(line.to_string()),
            &AtomicBool::new(false),
        );
        let outcome = match started {
            HotStart::Failed(detail) => Err(detail),
            HotStart::Running { child, .. } => {
                let mut child = child.expect("a cold fallback carries its child");
                let output: Vec<String> = child.lines.iter().collect();
                child.wait();
                Ok(output)
            }
        };
        (outcome, lines)
    }

    /// A refused desktop hot start whose `frust.toml` cannot be parsed fails
    /// with the parser's error, naming the file, and never spawns `cargo
    /// run` — the app never runs as if nothing were declared.
    #[test]
    fn a_refused_desktop_hot_start_with_a_malformed_frust_toml_fails_without_a_spawn() {
        let project = cold_project("malformed", "", false);
        std::fs::write(project.dir.join("frust.toml"), "[app\nname = ").unwrap();
        let spec = watch_desktop_spec(&project.dir);
        let runner = ColdRecorder::new(frust_drive::process::FakeProcessRunner::new().with_stream(
            cold_run_of(&spec),
            ["hello"],
            true,
        ));

        let (outcome, lines) = run_hot_starter(spec, Arc::clone(&runner));

        let detail = outcome.expect_err("a manifest that does not parse ends the start");
        assert!(detail.contains("frust.toml"), "{detail}");
        assert!(
            lines
                .iter()
                .any(|l| l.contains("running `cargo run` instead")),
            "{lines:?}"
        );
        assert!(
            runner
                .calls()
                .iter()
                .all(|call| !call.starts_with("spawn ")),
            "{:?}",
            runner.calls()
        );
    }

    /// A refused desktop hot start of a project declaring a native library
    /// and assets builds the library and stages both before spawning `cargo
    /// run`, and that spawn carries both staging directories and the dev
    /// features that read them.
    #[test]
    fn a_refused_desktop_hot_start_stages_libraries_and_assets_before_the_cold_spawn() {
        let project = cold_project("staged", "\n[assets]\ninclude = [\"notes.txt\"]\n", true);
        std::fs::write(project.dir.join("notes.txt"), b"hello").unwrap();
        let spec = watch_desktop_spec(&project.dir);
        let run = cold_run_of(&spec);
        assert!(
            run.contains(&format!("--features {DEV_LIBRARY_FEATURE}")),
            "{run}"
        );
        assert!(
            run.contains(&format!("--features {DEV_ASSET_FEATURE}")),
            "{run}"
        );
        let lib_build = format!("cargo build -p {} --lib", project.lib);
        let runner = ColdRecorder::new(
            frust_drive::process::FakeProcessRunner::new()
                .with(
                    lib_build.as_str(),
                    frust_drive::process::Output {
                        success: true,
                        stdout: "Finished".to_string(),
                        stderr: String::new(),
                    },
                )
                .with_stream(run.as_str(), ["hello from the app"], true),
        );

        let (outcome, lines) = run_hot_starter(spec, Arc::clone(&runner));

        assert_eq!(
            outcome.as_deref(),
            Ok(&["hello from the app".to_string()][..]),
            "{lines:?}"
        );
        let calls = runner.calls();
        let build = calls
            .iter()
            .position(|call| call.contains(&lib_build))
            .unwrap_or_else(|| panic!("no library build in {calls:?}"));
        let spawn = calls
            .iter()
            .position(|call| call.starts_with("spawn "))
            .unwrap_or_else(|| panic!("no spawn in {calls:?}"));
        assert!(build < spawn, "{calls:?}");
        assert_eq!(calls[spawn], format!("spawn {run}"));
        assert_eq!(
            calls.iter().filter(|c| c.starts_with("spawn ")).count(),
            1,
            "{calls:?}"
        );
        // Staging finished before the spawn: its lines precede the app's.
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("native libraries: staged 1")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("assets: staged 1 file(s)")),
            "{lines:?}"
        );
        let staged = project.dir.join("build/desktop/run");
        assert!(staged.join("frust_assets/manifest.txt").is_file());
        assert_eq!(
            std::fs::read(staged.join("frust_assets/files/notes.txt")).unwrap(),
            b"hello"
        );
        let env = lock_unpoisoned(&runner.spawn_env)[0].clone();
        let value_of = |name: &str| {
            env.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| PathBuf::from(value))
                .unwrap_or_else(|| panic!("{name} missing from {env:?}"))
        };
        assert!(
            value_of(desktop_run::NATIVE_LIBRARY_DIR_ENV).ends_with("build/desktop/run"),
            "{env:?}"
        );
        assert!(
            value_of(desktop_run::ASSET_DIR_ENV).ends_with("build/desktop/run/frust_assets"),
            "{env:?}"
        );
    }

    /// A refused desktop hot start of a project declaring nothing issues
    /// exactly the one `cargo run` spawn it always did: no staging command,
    /// no staging directory, no staging variable.
    #[test]
    fn a_refused_desktop_hot_start_declaring_nothing_spawns_exactly_as_before() {
        let project = cold_project("nothing", "", false);
        let spec = watch_desktop_spec(&project.dir);
        let run = cold_run_of(&spec);
        assert_eq!(
            run,
            "cargo run --features frust/perf-trace --features frust/devtools"
        );
        let runner = ColdRecorder::new(frust_drive::process::FakeProcessRunner::new().with_stream(
            run.as_str(),
            ["hello from the app"],
            true,
        ));

        let (outcome, lines) = run_hot_starter(spec, Arc::clone(&runner));

        assert!(outcome.is_ok(), "{outcome:?} {lines:?}");
        assert_eq!(runner.calls(), vec![format!("spawn {run}")]);
        assert!(
            lock_unpoisoned(&runner.spawn_env)[0]
                .iter()
                .all(|(key, _)| {
                    key != desktop_run::NATIVE_LIBRARY_DIR_ENV && key != desktop_run::ASSET_DIR_ENV
                }),
            "{:?}",
            runner.spawn_env
        );
        assert!(!project.dir.join("build").exists());
    }

    /// A debug Android device spec whose serial is a fake.
    fn watch_android_spec(root: &Path) -> SessionSpec {
        SessionSpec {
            target: DeviceTarget::Device(frust_drive::devices::Device {
                id: "FAKE-SERIAL".to_string(),
                name: "Fake Phone".to_string(),
                platform: Platform::Android,
                kind: frust_drive::devices::Kind::PhysicalDevice,
                os_version: None,
                connection_state: None,
            }),
            ..watch_desktop_spec(root)
        }
    }

    /// A hot start whose app is `runner`'s scripted `app` stream and whose
    /// teardown counts into `teardowns`.
    fn device_starter(
        runner: &frust_drive::process::FakeProcessRunner,
        teardowns: &Arc<std::sync::atomic::AtomicUsize>,
    ) -> HotStarter {
        let child = runner.spawn_streaming("app", &[], None, &[]).unwrap();
        let teardowns = Arc::clone(teardowns);
        Box::new(move |_, _| HotStart::Running {
            patcher: Box::new(SlowPatcher {
                delay: Duration::ZERO,
                ran_on: Arc::new(Mutex::new(None)),
            }),
            child: Some(child),
            notice: None,
            teardown: Some(Box::new(move || {
                teardowns.fetch_add(1, Ordering::SeqCst);
            })),
        })
    }

    /// Stopping a hot device session tears its app down once — the
    /// forward removal and force-stop run off the UI thread after the
    /// stream is killed — and the session lands `Killed`.
    #[test]
    fn stopping_a_hot_device_session_tears_its_app_down() {
        use frust_drive::process::FakeProcessRunner;
        use std::sync::atomic::AtomicUsize;

        let mut rig = HotRig::new(Arc::new(FakeProcessRunner::new()));
        let apps = FakeProcessRunner::new().with_hanging_stream("app", ["up"]);
        let teardowns = Arc::new(AtomicUsize::new(0));
        rig.hot
            .start_with(
                SessionId(3),
                device_starter(&apps, &teardowns),
                &rig.tx.clone(),
            )
            .unwrap();
        rig.wait_for(|msg| match msg {
            Message::Session(SessionEvent {
                kind: SessionEventKind::State(SessionState::Running),
                ..
            }) => Some(()),
            _ => None,
        });
        assert_eq!(teardowns.load(Ordering::SeqCst), 0, "not while running");

        rig.apply(Effect::StopSession(SessionId(3)));
        rig.wait_for(|msg| match msg {
            Message::Session(SessionEvent {
                kind: SessionEventKind::State(SessionState::Killed),
                ..
            }) => Some(()),
            _ => None,
        });
        assert_eq!(teardowns.load(Ordering::SeqCst), 1);
        // Quit joins the worker; the teardown never runs twice.
        drop(rig);
        assert_eq!(teardowns.load(Ordering::SeqCst), 1);
    }

    /// A device app whose stream ends on its own (the device went away) is
    /// torn down too, and the session reports its own exit.
    #[test]
    fn a_hot_device_app_that_ends_on_its_own_is_torn_down() {
        use frust_drive::process::FakeProcessRunner;
        use std::sync::atomic::AtomicUsize;

        let mut rig = HotRig::new(Arc::new(FakeProcessRunner::new()));
        let apps = FakeProcessRunner::new().with_stream("app", ["bye"], true);
        let teardowns = Arc::new(AtomicUsize::new(0));
        rig.hot
            .start_with(
                SessionId(5),
                device_starter(&apps, &teardowns),
                &rig.tx.clone(),
            )
            .unwrap();
        rig.wait_for(|msg| match msg {
            Message::Session(SessionEvent {
                kind: SessionEventKind::State(SessionState::Exited(true)),
                ..
            }) => Some(()),
            _ => None,
        });
        assert_eq!(teardowns.load(Ordering::SeqCst), 1);
    }

    /// Records every `run` invocation (answered by the inner fake).
    struct RecordingRunner {
        inner: frust_drive::process::FakeProcessRunner,
        runs: Mutex<Vec<String>>,
    }

    impl ProcessRunner for RecordingRunner {
        fn run(&self, cmd: &str, args: &[&str]) -> Result<frust_drive::process::Output> {
            let key = std::iter::once(cmd)
                .chain(args.iter().copied())
                .collect::<Vec<_>>()
                .join(" ");
            lock_unpoisoned(&self.runs).push(key);
            self.inner.run(cmd, args)
        }

        fn run_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&Path>,
            env: &[(&str, &str)],
            on_line: &mut dyn FnMut(&str),
        ) -> Result<frust_drive::process::Output> {
            self.inner.run_streaming(cmd, args, cwd, env, on_line)
        }

        fn spawn_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&Path>,
            env: &[(&str, &str)],
        ) -> Result<StreamHandle> {
            self.inner.spawn_streaming(cmd, args, cwd, env)
        }
    }

    /// A device app's teardown removes the hot session's `adb forward`
    /// (when one was allocated) and force-stops the launched package on the
    /// resolved device; a cold fallback (no forward) only force-stops.
    #[test]
    fn a_device_teardown_removes_the_forward_and_force_stops_the_package() {
        for (port, expected) in [
            (
                Some(41234),
                vec![
                    "adb -s FAKE-SERIAL forward --remove tcp:41234",
                    "adb -s FAKE-SERIAL shell am force-stop it.example.fake",
                ],
            ),
            (
                None,
                vec!["adb -s FAKE-SERIAL shell am force-stop it.example.fake"],
            ),
        ] {
            let runner = Arc::new(RecordingRunner {
                inner: frust_drive::process::FakeProcessRunner::new(),
                runs: Mutex::new(Vec::new()),
            });
            device_teardown(
                runner.clone(),
                "FAKE-SERIAL".to_string(),
                "it.example.fake".to_string(),
                port,
            )();
            assert_eq!(*lock_unpoisoned(&runner.runs), expected);
        }
    }

    /// A simulator app's teardown terminates the launched bundle on the
    /// simulator — no `adb` at all.
    #[test]
    fn a_simulator_teardown_terminates_the_bundle() {
        let runner = Arc::new(RecordingRunner {
            inner: frust_drive::process::FakeProcessRunner::new(),
            runs: Mutex::new(Vec::new()),
        });
        simulator_teardown(
            runner.clone(),
            "FAKE-UDID".to_string(),
            "it.example.fake".to_string(),
        )();
        assert_eq!(
            *lock_unpoisoned(&runner.runs),
            vec!["xcrun simctl terminate FAKE-UDID it.example.fake"]
        );
    }

    /// A booted iOS simulator spec whose udid is a fake.
    fn watch_simulator_spec(root: &Path) -> SessionSpec {
        SessionSpec {
            target: DeviceTarget::Device(frust_drive::devices::Device {
                id: "FAKE-UDID".to_string(),
                name: "iPhone 15".to_string(),
                platform: Platform::Ios,
                kind: frust_drive::devices::Kind::Simulator,
                os_version: None,
                connection_state: None,
            }),
            ..watch_desktop_spec(root)
        }
    }

    /// A watched debug iOS simulator launch runs hot, never through the
    /// supervisor, and registers a simulator target; a start refused before
    /// building (no `[package]`) falls back to the non-hot simulator
    /// pipeline rather than `cargo run` or the Android one (here the
    /// pipeline fails — the fixture is no Frust project — and the session
    /// ends `Exited(false)`).
    #[test]
    fn a_watched_debug_simulator_launch_runs_hot_and_falls_back_to_the_simulator_pipeline() {
        use frust_drive::process::FakeProcessRunner;

        let root = watch_scratch_dir("simulator-hot-launch");
        let mut rig = HotRig::new(Arc::new(FakeProcessRunner::new()));
        rig.apply(Effect::LaunchHotSessions {
            specs: vec![watch_simulator_spec(&root)],
            auto_apply: true,
        });

        let id = match rig.rx.try_recv() {
            Ok(Message::RegisterSession { id, target, .. }) => {
                assert!(
                    matches!(target, Some(SessionTarget::Simulator { ref id, .. }) if id == "FAKE-UDID"),
                    "{target:?}"
                );
                id
            }
            other => panic!("expected RegisterSession first, got {other:?}"),
        };
        assert!(matches!(
            rig.rx.try_recv(),
            Ok(Message::EnableWatch { session }) if session == id
        ));
        assert!(rig.hot.contains(id));
        assert_eq!(rig.supervisor.session_ids().count(), 0);

        let fallback = rig.wait_for(|msg| match msg {
            Message::Session(SessionEvent {
                kind: SessionEventKind::Lines(lines),
                ..
            }) => lines
                .into_iter()
                .find(|l| l.contains("running the simulator pipeline instead")),
            _ => None,
        });
        assert!(fallback.contains("names no [package]"), "{fallback}");
        rig.wait_for(|msg| match msg {
            Message::Session(SessionEvent {
                id: ended,
                kind: SessionEventKind::State(SessionState::Exited(false)),
            }) if ended == id => Some(()),
            _ => None,
        });
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A watched debug Android launch runs hot, never through the
    /// supervisor; a start refused before building (no `[package]`) falls
    /// back to the non-hot device pipeline rather than `cargo run` (here
    /// the pipeline fails — the fixture is no Frust project — and the
    /// session ends `Exited(false)`). `R` on it relaunches through the hot
    /// start again — a fresh fat start, the full restart it always was.
    // `#[tokio::test]`: the restart's watcher teardown goes through
    // `spawn_teardown`'s `spawn_blocking`.
    #[tokio::test]
    async fn a_watched_debug_android_launch_runs_hot_and_r_restarts_it_hot() {
        use frust_drive::process::FakeProcessRunner;

        let root = watch_scratch_dir("android-hot-launch");
        let mut rig = HotRig::new(Arc::new(FakeProcessRunner::new()));
        rig.apply(Effect::LaunchHotSessions {
            specs: vec![watch_android_spec(&root)],
            auto_apply: true,
        });

        let id = match rig.rx.try_recv() {
            Ok(Message::RegisterSession { id, target, .. }) => {
                assert!(
                    matches!(target, Some(SessionTarget::Device { ref id, .. }) if id == "FAKE-SERIAL"),
                    "{target:?}"
                );
                id
            }
            other => panic!("expected RegisterSession first, got {other:?}"),
        };
        assert!(matches!(
            rig.rx.try_recv(),
            Ok(Message::EnableWatch { session }) if session == id
        ));
        assert!(rig.hot.contains(id));
        assert_eq!(rig.supervisor.session_ids().count(), 0);

        let fallback = rig.wait_for(|msg| match msg {
            Message::Session(SessionEvent {
                kind: SessionEventKind::Lines(lines),
                ..
            }) => lines
                .into_iter()
                .find(|l| l.contains("running the device pipeline instead")),
            _ => None,
        });
        assert!(fallback.contains("names no [package]"), "{fallback}");
        rig.wait_for(|msg| match msg {
            Message::Session(SessionEvent {
                id: ended,
                kind: SessionEventKind::State(SessionState::Exited(false)),
            }) if ended == id => Some(()),
            _ => None,
        });

        // `R` on the watched session: relaunched through the hot start.
        let (started, _replaced) = rig.watchers.start(id, &root, rig.hot.contains(id));
        started.expect("a real fs watcher starts for the session being restarted");
        rig.apply(Effect::RestartSession(id));
        assert!(!rig.hot.contains(id));
        let relaunched = rig.wait_for(|msg| match msg {
            Message::RegisterSession { id, .. } => Some(id),
            _ => None,
        });
        assert_ne!(relaunched, id);
        assert!(rig.hot.contains(relaunched), "R re-runs the fat hot start");
        assert_eq!(rig.supervisor.session_ids().count(), 0);
        rig.apply(Effect::StopSession(relaunched));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A watched spec that cannot run hot (a release build) launches cold
    /// through the supervisor, as before, with a toast naming why.
    #[test]
    fn a_watched_release_launch_stays_cold_and_says_why() {
        use frust_drive::process::FakeProcessRunner;

        let root = watch_scratch_dir("cold-launch");
        let runner = Arc::new(FakeProcessRunner::new().with_stream(
            "cargo run --release --features lean",
            ["release app"],
            true,
        ));
        let mut rig = HotRig::new(runner);
        let mut spec = watch_desktop_spec(&root);
        spec.build.mode = BuildMode::Release;
        rig.apply(Effect::LaunchHotSessions {
            specs: vec![spec],
            auto_apply: true,
        });

        match rig.rx.try_recv() {
            Ok(Message::Notify {
                level: ToastKind::Info,
                text,
            }) => assert!(text.contains("needs a debug build"), "{text}"),
            other => panic!("expected the precondition toast, got {other:?}"),
        }
        let id = match rig.rx.try_recv() {
            Ok(Message::RegisterSession { id, .. }) => id,
            other => panic!("expected RegisterSession, got {other:?}"),
        };
        assert!(matches!(
            rig.rx.try_recv(),
            Ok(Message::EnableWatch { session }) if session == id
        ));
        assert!(!rig.hot.contains(id));
        assert_eq!(rig.supervisor.session_ids().count(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// "Auto-apply on save" off: the spec still launches hot — registered,
    /// marked hot, never through the supervisor — but no `EnableWatch`
    /// follows its registration, so no watcher is ever armed for it.
    #[test]
    fn an_auto_apply_off_launch_runs_hot_without_enabling_watch() {
        use frust_drive::process::FakeProcessRunner;

        let root = watch_scratch_dir("auto-apply-off");
        let runner = Arc::new(FakeProcessRunner::new().with_stream(
            "cargo run --features frust/perf-trace --features frust/devtools",
            ["hello from the app"],
            true,
        ));
        let mut rig = HotRig::new(runner);
        rig.apply(Effect::LaunchHotSessions {
            specs: vec![watch_desktop_spec(&root)],
            auto_apply: false,
        });

        let id = match rig.rx.try_recv() {
            Ok(Message::RegisterSession { id, .. }) => id,
            other => panic!("expected RegisterSession first, got {other:?}"),
        };
        match rig.rx.try_recv() {
            Ok(Message::HotSessionStarted { session }) => assert_eq!(session, id),
            other => panic!("expected HotSessionStarted, with no EnableWatch, got {other:?}"),
        }
        assert!(rig.hot.contains(id));
        assert!(!rig.watchers.contains(id));
        assert_eq!(rig.supervisor.session_ids().count(), 0);
        rig.apply(Effect::StopSession(id));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `r` on a session that is not (or no longer) hot is answered at once
    /// with a restart, exactly like a burst.
    #[test]
    fn hot_patch_now_for_a_session_that_is_not_hot_answers_a_restart() {
        use frust_drive::process::FakeProcessRunner;

        let mut rig = HotRig::new(Arc::new(FakeProcessRunner::new()));
        rig.apply(Effect::HotPatchNow {
            session: SessionId(4),
        });
        match rig.rx.try_recv() {
            Ok(Message::HotPatchOutcome {
                session,
                outcome: HotOutcome::RestartRequired(RestartReason::HotPatchUnavailable { .. }),
            }) => assert_eq!(session, SessionId(4)),
            other => panic!("expected an immediate restart answer, got {other:?}"),
        }
    }

    /// A patcher that records every path list it is handed and answers from
    /// a script (then `Patched`).
    struct ScriptedPatcher {
        calls: Arc<Mutex<Vec<Vec<PathBuf>>>>,
        answers: std::collections::VecDeque<HotOutcome>,
    }

    impl HotPatcher for ScriptedPatcher {
        fn on_change(&mut self, paths: &[PathBuf]) -> HotOutcome {
            self.calls.lock().unwrap().push(paths.to_vec());
            self.answers.pop_front().unwrap_or(HotOutcome::Patched {
                ms: 5,
                components: 1,
            })
        }
    }

    /// Write `path` (creating its parents) stamped `at`.
    fn stamp(path: &Path, at: SystemTime) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create(path).unwrap();
        file.set_modified(at).unwrap();
    }

    /// The next `HotPatchOutcome` the rig receives.
    fn next_outcome(rig: &mut HotRig) -> HotOutcome {
        rig.wait_for(|msg| match msg {
            Message::HotPatchOutcome { outcome, .. } => Some(outcome),
            _ => None,
        })
    }

    /// Acceptance: `r` replays what changed since the watermark. The
    /// watermark is read before the fat build, so an edit saved *during*
    /// the build is replayed and an older one is not; a compile failure
    /// leaves it in place (the same edit is offered again), a `Patched`
    /// advances it (nothing is left to patch: `NoChange`, without a thin
    /// build), and a later edit is picked up on its own.
    #[test]
    fn hot_patch_now_replays_what_changed_since_the_fat_build_started() {
        use frust_drive::process::FakeProcessRunner;

        let root = watch_scratch_dir("patch-now");
        let src = root.join("src");
        stamp(
            &src.join("old.rs"),
            SystemTime::now() - Duration::from_secs(3600),
        );
        let set = WatchSet {
            replayable: vec![src.clone()],
            local_non_member: Vec::new(),
            build_inputs: vec![root.join("Cargo.toml")],
            roots: vec![root.clone()],
        };
        let calls = Arc::new(Mutex::new(Vec::new()));
        let patcher = ScriptedPatcher {
            calls: Arc::clone(&calls),
            answers: [HotOutcome::CompileFailed {
                diagnostics: vec!["error: expected `;`".to_string()],
            }]
            .into(),
        };
        let during = src.join("during.rs");
        let mut rig = HotRig::new(Arc::new(FakeProcessRunner::new()));
        rig.hot
            .start_with_watch_set(
                SessionId(3),
                Box::new({
                    let during = during.clone();
                    move |_, _| {
                        // An edit saved while the fat build runs.
                        stamp(&during, SystemTime::now());
                        thread::sleep(Duration::from_millis(20));
                        HotStart::Running {
                            patcher: Box::new(patcher),
                            child: None,
                            notice: None,
                            teardown: None,
                        }
                    }
                }),
                Box::new(move || (set, None)),
                &rig.tx.clone(),
            )
            .unwrap();

        rig.apply(Effect::HotPatchNow {
            session: SessionId(3),
        });
        assert!(matches!(
            next_outcome(&mut rig),
            HotOutcome::CompileFailed { .. }
        ));
        rig.apply(Effect::HotPatchNow {
            session: SessionId(3),
        });
        assert!(matches!(next_outcome(&mut rig), HotOutcome::Patched { .. }));
        assert_eq!(
            *calls.lock().unwrap(),
            vec![vec![during.clone()], vec![during.clone()]],
            "the build-time edit, twice: a compile failure keeps the watermark"
        );

        rig.apply(Effect::HotPatchNow {
            session: SessionId(3),
        });
        assert!(
            matches!(next_outcome(&mut rig), HotOutcome::NoChange),
            "an empty scan answers through the outcome, clearing the request mark"
        );
        assert_eq!(calls.lock().unwrap().len(), 2, "no thin build for nothing");

        thread::sleep(Duration::from_millis(20));
        let later = src.join("ui/later.rs");
        stamp(&later, SystemTime::now());
        rig.apply(Effect::HotPatchNow {
            session: SessionId(3),
        });
        assert!(matches!(next_outcome(&mut rig), HotOutcome::Patched { .. }));
        assert_eq!(calls.lock().unwrap().last(), Some(&vec![later]));

        rig.apply(Effect::StopSession(SessionId(3)));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A hot session whose `on_change` saves one more file, as an editor
    /// does between the scan and the patch.
    struct EditingPatcher {
        edit: PathBuf,
    }

    impl HotPatcher for EditingPatcher {
        fn on_change(&mut self, _paths: &[PathBuf]) -> HotOutcome {
            thread::sleep(Duration::from_millis(20));
            stamp(&self.edit, SystemTime::now());
            HotOutcome::Patched {
                ms: 1,
                components: 1,
            }
        }
    }

    /// The watermark is read before the scan: an edit saved after the scan
    /// started and before the patch answered is offered by the next `r`.
    #[test]
    fn an_edit_saved_between_the_scan_and_the_patch_is_offered_by_the_next_r() {
        use frust_drive::process::FakeProcessRunner;

        let root = watch_scratch_dir("patch-race");
        let src = root.join("src");
        let first = src.join("first.rs");
        let during = src.join("during.rs");
        let set = WatchSet {
            replayable: vec![src.clone()],
            local_non_member: Vec::new(),
            build_inputs: Vec::new(),
            roots: vec![root.clone()],
        };
        let mut rig = HotRig::new(Arc::new(FakeProcessRunner::new()));
        let edit = during.clone();
        let first_edit = first.clone();
        rig.hot
            .start_with_watch_set(
                SessionId(4),
                Box::new(move |_, _| {
                    // Saved while the fat build runs: the first `r` patches it.
                    stamp(&first_edit, SystemTime::now());
                    thread::sleep(Duration::from_millis(20));
                    HotStart::Running {
                        patcher: Box::new(EditingPatcher { edit }),
                        child: None,
                        notice: None,
                        teardown: None,
                    }
                }),
                Box::new(move || (set, None)),
                &rig.tx.clone(),
            )
            .unwrap();

        rig.apply(Effect::HotPatchNow {
            session: SessionId(4),
        });
        assert!(matches!(next_outcome(&mut rig), HotOutcome::Patched { .. }));
        // The edit made during the patch is newer than the watermark, which
        // was read before the scan, so the scan offers it (and the first
        // file is behind the watermark now).
        rig.apply(Effect::HotPatchNow {
            session: SessionId(4),
        });
        assert!(matches!(next_outcome(&mut rig), HotOutcome::Patched { .. }));
        assert!(during.exists());

        rig.apply(Effect::StopSession(SessionId(4)));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A watch set that fell back to the base scope says why, once, in the
    /// session's log.
    #[test]
    fn a_fallback_watch_set_logs_its_reason_once_in_the_session_log() {
        use frust_drive::process::FakeProcessRunner;

        let root = watch_scratch_dir("fallback-log");
        let mut rig = HotRig::new(Arc::new(FakeProcessRunner::new()));
        let patcher = ScriptedPatcher {
            calls: Arc::new(Mutex::new(Vec::new())),
            answers: Default::default(),
        };
        rig.hot
            .start_with_watch_set(
                SessionId(5),
                Box::new(move |_, _| HotStart::Running {
                    patcher: Box::new(patcher),
                    child: None,
                    notice: None,
                    teardown: None,
                }),
                Box::new(|| (WatchSet::default(), Some("cargo said no".to_string()))),
                &rig.tx.clone(),
            )
            .unwrap();

        for _ in 0..2 {
            rig.apply(Effect::HotPatchNow {
                session: SessionId(5),
            });
        }
        let mut warnings = 0;
        let mut notices = 0;
        let deadline = Instant::now() + Duration::from_secs(5);
        while notices < 2 && Instant::now() < deadline {
            while let Ok(msg) = rig.rx.try_recv() {
                match msg {
                    Message::Session(SessionEvent {
                        kind: SessionEventKind::Lines(lines),
                        ..
                    }) => warnings += lines.iter().filter(|l| l.contains("cargo said no")).count(),
                    Message::HotPatchOutcome {
                        outcome: HotOutcome::NoChange,
                        ..
                    } => notices += 1,
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(notices, 2, "both `r` answered");
        assert_eq!(warnings, 1, "the fallback reason is logged once");

        rig.apply(Effect::StopSession(SessionId(5)));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The doctor panel's `t` key (mouse parity: its "Toolchain setup"
    /// button) closes the panel and opens the bootstrap wizard.
    #[test]
    fn t_in_the_doctor_panel_opens_the_toolchain_wizard() {
        let regions = MouseRegions::new();
        let state = AppState {
            screen: Screen::Workbench,
            doctor_panel_open: true,
            ..Default::default()
        };
        assert_eq!(
            translate_event(key(KeyCode::Char('t')), &state, &regions),
            vec![Message::OpenToolchainFromDoctor]
        );
    }

    // ── Embedded MCP server (workbook §B13) ──────────────────────────────

    #[test]
    fn m_opens_the_mcp_panel_and_shift_m_toggles_the_server() {
        let regions = MouseRegions::new();
        for state in [
            AppState::default(), // welcome
            AppState {
                screen: Screen::Workbench,
                ..Default::default()
            },
        ] {
            assert_eq!(
                translate_event(key(KeyCode::Char('m')), &state, &regions),
                vec![Message::OpenMcpPanel]
            );
            assert_eq!(
                translate_event(key(KeyCode::Char('M')), &state, &regions),
                vec![Message::ToggleMcpServer]
            );
        }
    }

    /// `Alt+m` is matched before any plain letter, so the capture toggle and
    /// the MCP keys cannot collide (§B13's no-overload claim).
    #[test]
    fn alt_m_still_toggles_mouse_capture() {
        let regions = MouseRegions::new();
        let state = AppState::default();
        let ev = Event::Key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::ALT));
        assert_eq!(
            translate_event(ev, &state, &regions),
            vec![Message::ToggleMouseCapture]
        );
    }

    #[test]
    fn the_open_mcp_panel_owns_s_and_closes_on_esc_or_m() {
        let regions = MouseRegions::new();
        let state = AppState {
            screen: Screen::Workbench,
            mcp_panel_open: true,
            ..Default::default()
        };
        assert_eq!(
            translate_event(key(KeyCode::Char('s')), &state, &regions),
            vec![Message::ToggleMcpServer],
            "`s` starts/stops without leaving the panel"
        );
        for code in [KeyCode::Esc, KeyCode::Char('m')] {
            assert_eq!(
                translate_event(key(code), &state, &regions),
                vec![Message::CloseMcpPanel]
            );
        }
        // The workbench's own `s` (sidebar overlay) is out of scope while the
        // panel is up — the modal captures the namespace.
        assert_eq!(
            translate_event(key(KeyCode::Char('b')), &state, &regions),
            Vec::<Message>::new()
        );
    }

    /// `D` is the DAP settings dialog's key from either top-level screen —
    /// the shifted key, because `d` is already DevTools (with a session) and
    /// the doctor panel (without one).
    #[test]
    fn shift_d_opens_the_dap_settings_dialog_from_either_screen() {
        let regions = MouseRegions::new();
        for screen in [Screen::Welcome, Screen::Workbench] {
            let state = AppState {
                screen,
                ..Default::default()
            };
            assert_eq!(
                translate_event(key(KeyCode::Char('D')), &state, &regions),
                vec![Message::OpenDapSettings],
                "{screen:?}"
            );
        }
    }

    /// The dialog's own key map, including the one context-sensitive rule:
    /// a character reaches the port field only while that field has focus, so
    /// `s`/`g`/`D` stay shortcuts everywhere else.
    #[test]
    fn the_dap_dialog_key_map_routes_shortcuts_and_typing_by_focus() {
        use crate::engine::DapFocus;
        let state = AppState {
            dap_settings_open: true,
            ..Default::default()
        };
        let regions = MouseRegions::new();
        for (code, expected) in [
            (KeyCode::Esc, Message::CloseDapSettings),
            (KeyCode::Char('D'), Message::CloseDapSettings),
            (KeyCode::Tab, Message::DapSettingsFocusNext),
            (KeyCode::BackTab, Message::DapSettingsFocusPrev),
            (KeyCode::Right, Message::DapSettingsCycleIde(1)),
            (KeyCode::Left, Message::DapSettingsCycleIde(-1)),
            (KeyCode::Enter, Message::DapSettingsActivate),
            (KeyCode::Char(' '), Message::DapSettingsActivate),
            (KeyCode::Char('s'), Message::ToggleDapServer),
            (KeyCode::Char('g'), Message::DapSettingsGenerate),
        ] {
            assert_eq!(
                translate_event(key(code), &state, &regions),
                vec![expected],
                "{code:?} with the server action focused"
            );
        }

        let mut state = state;
        state.dap_settings.focus = DapFocus::Port;
        for c in ['s', 'g', 'D', '4'] {
            assert_eq!(
                translate_event(key(KeyCode::Char(c)), &state, &regions),
                vec![Message::DapSettingsInput(c)],
                "`{c}` must type into a focused port field, not fire a shortcut"
            );
        }
        // …and the navigation keys still navigate out of it.
        assert_eq!(
            translate_event(key(KeyCode::Esc), &state, &regions),
            vec![Message::CloseDapSettings]
        );
    }

    // ── Palette-vs-runner hint drift tripwire ─────────────────────────────────

    /// One fixture per palette gate shape (`has_project`, `has_devices`,
    /// `has_session`, `running`, `has_projects`, `inspector_live` —
    /// `crate::engine::palette::commands`'s own local predicate names): builds
    /// the minimal `AppState` satisfying exactly the requested combination.
    /// Always `Screen::Workbench`, so a workbench-scoped unconditional command
    /// (`n`, `R`, `m`, …) still routes the way the real workbench would.
    fn gate_state(
        has_project: bool,
        has_devices: bool,
        has_session: bool,
        running: bool,
        has_projects: bool,
        inspector_live: bool,
    ) -> AppState {
        use crate::engine::{ConnState, DeviceRow, DevtoolsTab, SessionView};

        let root = PathBuf::from("/tmp/huddle");
        let mut state = AppState {
            screen: Screen::Workbench,
            ..Default::default()
        };
        if has_project {
            state.project_root = Some(root.clone());
        }
        if has_projects {
            state.projects.push(root.clone());
        }
        if has_devices {
            state.devices.push(DeviceRow {
                device: frust_drive::devices::Device {
                    id: "d".into(),
                    name: "Pixel".into(),
                    platform: Platform::Android,
                    kind: frust_drive::devices::Kind::Emulator,
                    os_version: None,
                    connection_state: None,
                },
                selected: false,
            });
        }
        if has_session || running || inspector_live {
            let mut session = if inspector_live {
                SessionView::with_devtools(
                    SessionId(0),
                    root.clone(),
                    "desktop",
                    DevtoolsLaunch::from_launch(frust_drive::build_info::BuildMode::Debug, None),
                    Some(SessionTarget::Desktop),
                )
            } else {
                SessionView::new(SessionId(0), root.clone(), "desktop")
            };
            session.state = if running {
                SessionState::Running
            } else {
                SessionState::Configuring
            };
            if inspector_live {
                session.devtools.open = true;
                session.devtools.active_tab = DevtoolsTab::Inspector;
                session.devtools.conn = ConnState::Connected {
                    app_name: "huddle".to_string(),
                    caps: Vec::new(),
                };
            }
            state.sessions.push(session);
            state.active_session = Some(0);
        }
        state
    }

    /// Every single-key palette hint really produces the message the registry
    /// claims: for each `commands(&state)` entry whose hint is exactly one
    /// printable character (letter, digit, `/`, `:`), build a state
    /// satisfying that entry's own gate via [`gate_state`], translate the
    /// matching key event (uppercase hints get `SHIFT`) and assert the result
    /// is exactly `vec![entry.message]`. A mismatch means the registry's hint
    /// drifted from the binding it advertises — fix the hint, never the key.
    ///
    /// Deliberately excluded (not every single-char hint enters this sweep):
    /// - multi-key hints (`^O`, `⌥m`) — filtered out by the one-char check
    ///   itself, not a hand-picked skip.
    /// - `d` ("DevTools") — gated on `has_active_session`, exactly one of
    ///   this sweep's six shapes, but `d` claims nothing without a session
    ///   (Doctor is unconditionally on `i`), so a naive assertion here can't
    ///   cover that case; asserted instead in
    ///   `d_opens_devtools_digits_switch_tabs_and_esc_returns_to_the_log`
    ///   and `d_does_nothing_with_no_session_open`.
    /// - `y` ("Copy selection") — gated on `has_selection`, not one of the
    ///   six shapes above; asserted inside the selection mode's own key table
    ///   in `v_enters_the_mode_and_the_cursor_keys_then_move_the_selection`.
    #[test]
    fn every_single_key_palette_hint_matches_its_runner_binding() {
        use crate::engine::palette;

        let regions = MouseRegions::new();
        let excluded_hints = ["d", "y"];

        for cmd in palette::commands(&AppState::default()) {
            let mut chars = cmd.hint.chars();
            let Some(c) = chars.next() else { continue };
            if chars.next().is_some() || !c.is_ascii_graphic() {
                continue; // multi-char hint (e.g. `^O`, `⌥m`) — not a candidate.
            }
            if excluded_hints.contains(&cmd.hint) {
                continue;
            }

            let state = match cmd.title {
                "Run on device(s)…" | "Build…" | "Clean…" | "Add plugin…" => {
                    gate_state(true, false, false, false, false, false)
                }
                "Stop session" => gate_state(false, false, false, true, false, false),
                // Needs an *app* session (`target = Some`), which none of
                // `gate_state`'s existing shapes give without also opening
                // DevTools (`inspector_live`, which would hijack `R` into
                // `translate_devtools_key` instead) — built directly instead.
                // "Watch: hot patch on save" and "Hot patch now" need the same
                // desktop app session.
                "Restart session" | "Watch: hot patch on save" | "Hot patch now" => {
                    use crate::engine::SessionView;
                    let mut state = AppState {
                        screen: Screen::Workbench,
                        ..Default::default()
                    };
                    let mut session = SessionView::with_devtools(
                        SessionId(0),
                        PathBuf::from("/tmp/huddle"),
                        "desktop",
                        DevtoolsLaunch::unavailable(),
                        Some(SessionTarget::Desktop),
                    );
                    session.state = SessionState::Running;
                    state.sessions.push(session);
                    state.active_session = Some(0);
                    state
                }
                "Close tab"
                | "Toggle follow-tail"
                | "Toggle line wrap"
                | "Search logs…"
                | "Select lines…"
                | "Cycle log level filter"
                | "Toggle nearest backtrace fold" => {
                    gate_state(false, false, true, false, false, false)
                }
                "Refresh widget tree" => gate_state(false, false, false, false, false, true),
                // "always enabled" commands: no gate flag needed, just the
                // workbench screen `gate_state`'s all-false shape provides.
                // "Toolchain setup…" is deliberately absent here (its old `i`
                // binding now opens the Doctor panel, so it has no top-level
                // keyhint), so its empty hint already exits this sweep at the
                // `chars.next()` check above.
                "Doctor"
                | "New project…"
                | "Refresh devices"
                | "MCP server…"
                | "Start/stop MCP server"
                | "DAP server…"
                | "Quit" => gate_state(false, false, false, false, false, false),
                other => panic!(
                    "single-char hint `{}` on {other:?} has no fixture wired in this tripwire — \
                     add one rather than skipping it",
                    cmd.hint
                ),
            };

            let mods = if c.is_ascii_uppercase() {
                KeyModifiers::SHIFT
            } else {
                KeyModifiers::NONE
            };
            let ev = Event::Key(KeyEvent::new(KeyCode::Char(c), mods));
            assert_eq!(
                translate_event(ev, &state, &regions),
                vec![cmd.message.clone()],
                "palette hint `{}` (\"{}\") does not match its runner binding",
                cmd.hint,
                cmd.title
            );
        }
    }

    /// Whether `source` — `run_loop`'s own text, or a mutated copy for the
    /// negative control below — still keeps the ordering guarantee its
    /// `tokio::select!` depends on: `biased;` present, with the `rx` branch
    /// (where a launch's `RegisterSession` lands) written before the
    /// `session_rx` branch (where that same session's drain-thread events
    /// land). Losing either one reopens the race the long comment atop
    /// `run_loop`'s `select!` exists to prevent: an event for a session not
    /// yet registered is silently dropped by `update`, leaving the tab stuck
    /// in `Configuring` forever. Factored out of the test so both the real
    /// source and a deliberately broken copy can be checked against it.
    fn run_loop_registers_sessions_before_their_events(source: &str) -> bool {
        let Some(fn_start) = source.find("async fn run_loop(") else {
            return false;
        };
        let Some(select_kw) = source[fn_start..].find("tokio::select!") else {
            return false;
        };
        let select_kw = fn_start + select_kw;
        let Some(open_rel) = source[select_kw..].find('{') else {
            return false;
        };
        let open = select_kw + open_rel;

        // Bound the search to the macro's own `{ … }`, tracked by a plain
        // brace count from the opening brace. This file is `include_str!`-ed
        // whole (see the test below), so an *unbounded* search from `open`
        // to end-of-file would happily match text far past `run_loop` —
        // including this very test module's own `"biased;"` / `"rx.recv()"`
        // / `"session_rx.recv()"` string literals a few hundred lines down,
        // which would mask a real mutation instead of catching it. Every
        // brace inside `run_loop`'s select arms is either structural or (as
        // in a `format!("... {e}")` interpolation) already balanced within
        // its own literal, so a naive count still lands on the true close.
        let bytes = source.as_bytes();
        let mut depth: i32 = 0;
        let mut close = None;
        for (i, &b) in bytes[open..].iter().enumerate() {
            match b {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close) = close else {
            return false;
        };
        let select_body = &source[open..=close];

        if !select_body.contains("biased;") {
            return false;
        }

        // `"rx.recv()"` is itself a substring of `"session_rx.recv()"`, so a
        // plain `find` for it still resolves correctly either way: when the
        // bare `rx` branch truly comes first, that occurrence is the
        // earliest match; when the branches are swapped, the earliest match
        // is the one embedded inside `session_rx.recv()` — at an offset
        // *after* `session_rx.recv()`'s own start — so the comparison below
        // still comes out false, as it should.
        let (Some(rx_idx), Some(session_rx_idx)) = (
            select_body.find("rx.recv()"),
            select_body.find("session_rx.recv()"),
        ) else {
            return false;
        };
        rx_idx < session_rx_idx
    }

    /// The regression this guards: a future edit to `run_loop` that drops
    /// `biased` or reorders its branches would compile fine and pass every
    /// other test, yet reopen the exact silent-drop race
    /// `a_launchs_registration_is_applied_before_its_already_queued_events`
    /// (`tests/mcp_embedded.rs`) exercises only for the *test harness's* copy
    /// of this loop. This tripwire reads `run_loop`'s real source instead, so
    /// the production loop is covered too.
    #[test]
    fn run_loop_select_polls_registration_before_session_events() {
        assert!(
            run_loop_registers_sessions_before_their_events(include_str!("runner.rs")),
            "run_loop's `tokio::select!` must be `biased` with its `rx` branch \
             (RegisterSession) written before its `session_rx` branch (session events), \
             or a launch's own events can be dropped before it is registered"
        );
    }

    /// Negative control for the tripwire above: it must actually be able to
    /// fail. Mutated copies of a minimal `run_loop` shape are checked instead
    /// of the real file so this test is not sensitive to unrelated edits
    /// elsewhere in `run_loop`.
    #[test]
    fn run_loop_select_check_fails_on_a_broken_copy() {
        let biased_rx_first = "async fn run_loop() { tokio::select! { \
             biased; \
             Some(msg) = rx.recv() => {} \
             Some(ev) = session_rx.recv() => {} \
         } }";
        assert!(run_loop_registers_sessions_before_their_events(
            biased_rx_first
        ));

        let missing_biased = "async fn run_loop() { tokio::select! { \
             Some(msg) = rx.recv() => {} \
             Some(ev) = session_rx.recv() => {} \
         } }";
        assert!(!run_loop_registers_sessions_before_their_events(
            missing_biased
        ));

        let swapped_branches = "async fn run_loop() { tokio::select! { \
             biased; \
             Some(ev) = session_rx.recv() => {} \
             Some(msg) = rx.recv() => {} \
         } }";
        assert!(!run_loop_registers_sessions_before_their_events(
            swapped_branches
        ));

        // The shape that actually bit an earlier, unbounded version of the
        // checker: `run_loop.rs` is read whole via `include_str!`, so a
        // mutated-but-missing-`biased;` select block followed by *other*
        // code that happens to mention `biased;`/`rx.recv()`/
        // `session_rx.recv()` (exactly what this very test module's string
        // literals do) must not let the checker wander past the select
        // block's closing `}` and pass on those unrelated matches instead.
        let biased_missing_but_words_appear_later = "async fn run_loop() { tokio::select! { \
             Some(msg) = rx.recv() => {} \
             Some(ev) = session_rx.recv() => {} \
         } } \
         fn unrelated() { /* biased; rx.recv() session_rx.recv() */ }";
        assert!(!run_loop_registers_sessions_before_their_events(
            biased_missing_but_words_appear_later
        ));
    }

    /// The TUI's scaffold flow wires the generated project after generating
    /// it, and a wiring failure still yields the scaffold's success — followed
    /// by a warn toast — rather than a failed scaffold.
    #[test]
    fn scaffold_wires_the_project_and_a_wiring_failure_is_a_toast() {
        let scratch = watch_scratch_dir("scaffold-wiring");
        let dest = scratch.join("wired_app");
        let wired = std::cell::RefCell::new(Vec::new());
        let failing = |root: &Path| {
            wired.borrow_mut().push(root.to_path_buf());
            Err(frust_drive::platform_wiring::SyncError::Locate(
                frust_drive::packages::PackagesError::MetadataFailed {
                    project_dir: root.to_path_buf(),
                    stderr: "network is unreachable".to_string(),
                },
            ))
        };

        let (root, wiring) =
            do_scaffold(dest.to_str().unwrap(), "wired_app", None, &failing).unwrap();
        assert!(root.join("android/gradle.properties").is_file());
        assert_eq!(
            *wired.borrow(),
            vec![root.clone()],
            "wired exactly once, at the root"
        );

        let messages = scaffold_messages(root.clone(), wiring);
        assert_eq!(messages.len(), 2);
        assert!(
            matches!(&messages[0], Message::ScaffoldSucceeded { project_root } if *project_root == root)
        );
        match &messages[1] {
            Message::Notify { level, text } => {
                assert_eq!(*level, ToastKind::Warn);
                assert!(text.contains("network is unreachable"), "{text}");
                assert!(text.contains("frust run"), "{text}");
            }
            _ => panic!("expected a warn toast after the success"),
        }

        assert!(
            matches!(
                scaffold_messages(root.clone(), Ok(())).as_slice(),
                [Message::ScaffoldSucceeded { .. }]
            ),
            "a wired scaffold reports only its success"
        );
        let _ = std::fs::remove_dir_all(&scratch);
    }
}
