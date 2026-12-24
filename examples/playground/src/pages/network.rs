//! Network section: the lifecycle and connectivity gate harness. Gates drive
//! the device (background/foreground, minimize, close, switch networks) and
//! read this page, or grep the log for `frust-gate network:`.
//!
//! The page shows (a) the live [`AppLifecycleState`] via a tracked
//! [`app_lifecycle`] read, (b) [`Connectivity::current`], refreshed on every
//! event, (c) a newest-first log (capped at [`LOG_CAP`] rows, timestamped in
//! ms since the page mounted) of every [`AppLifecycleListener`] callback and
//! every [`ConnectivityEvent`], and (d) a "Block exit" checkbox: while on,
//! `on_exit_requested` returns [`AppExitResponse::Cancel`].
//!
//! # Threading
//!
//! Connectivity callbacks run on the plugin's own events thread; lifecycle
//! callbacks run on the UI thread. Both only format a row, write it once via
//! `log::info!` (prefix `frust-gate network:`) and send it over an mpsc
//! channel. A UI-thread [`spawn_local`] loop awaits the channel through
//! [`spawn_blocking`] and is the only writer of the log signal, so `build`
//! stays read-only. The loop ends when the listeners (the senders) drop with
//! the page state.
//!
//! # Timers
//!
//! A Timers block arms [`Timer`]s and a scoped sleep; every firing emits one
//! row (with the elapsed time since arming) through the same sink, so timer
//! firings interleave with lifecycle rows. The flagged timers fire inside the
//! foreground-exit callback; the marker variant writes a file synchronously
//! there, and the page reports the marker found at launch.
//!
//! # Long task
//!
//! A Long task block runs a counting job under a [`LongTask`]: a worker takes
//! about a step a second up to [`LONG_STEPS`], reports progress and watches for
//! a stop. The worker sends its state over a second channel to a scoped
//! UI-thread loop, and posts a local notification saying how the job ended. The
//! page holds the sender of the job's stop channel, so leaving the page ends the
//! job.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use frust::paths::{atomic_write, data_dir};
use frust::time::{Duration, Timer, sleep};
use frust::{
    AppExitResponse, AppLifecycleListener, BackgroundTask, ButtonStyle, Component, EdgeInsets, Get,
    LongTask, LongTaskGrant, LongTaskRequest, LongTaskStop, Padding, RwSignal, Set, SizedBox,
    Theme, Update, View, app_lifecycle, button, checkbox, column, component, radio, spawn_blocking,
    spawn_local, spawn_local_scoped, text, use_context,
};
use frust_connectivity::{Connectivity, ConnectivityEvent, ListenerHandle, NetworkPath};
use frust_database::{Database, DatabaseError, Value};
use frust_notifications::{Notification, NotificationId};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// Most rows the log keeps; the oldest fall off the end.
const LOG_CAP: usize = 50;

/// File name of the marker the flagged-write timer leaves in the data dir.
const MARKER_NAME: &str = "timer-marker.txt";

/// Creates the table the flush-write buttons log into.
const FLUSH_LOG_DDL: &str = "CREATE TABLE IF NOT EXISTS flush_log \
     (id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, at INTEGER NOT NULL)";

/// The `flush_log.kind` values, in the order their evidence rows are emitted.
const FLUSH_KINDS: [&str; 3] = ["guarded", "plain", "save-shaped"];

/// Serializes the page's write legs: each holds a transaction for its whole length on its
/// own connection, and a second writer would fail with SQLITE_BUSY after the busy timeout.
static WRITE_LEGS: Mutex<()> = Mutex::new(());

/// The write-length choices (ms) of the guarded and unguarded legs: a save-sized write,
/// the default, an iOS-expiry-sized hold and an Android-watchdog-sized hold.
const WRITE_LENGTHS_MS: [u64; 4] = [25, 200, 40_000, 200_000];

/// The default entry of [`WRITE_LENGTHS_MS`].
const DEFAULT_WRITE_MS: u64 = 200;

/// Length of the save-shaped leg's transaction.
const SAVE_SHAPED_MS: u64 = 25;

/// Steps of the long job, one per [`LONG_STEP`].
const LONG_STEPS: u64 = 300;

/// The pause between two steps of the long job.
const LONG_STEP: Duration = Duration::from_secs(1);

/// The long job replaces its subtitle every this many steps.
const LONG_SUBTITLE_EVERY: u64 = 30;

/// The long job's title, on the system's surface and in its end notification.
const LONG_TITLE: &str = "Playground long job";

/// The end notification's id; the Notifications page uses 1 and 2.
const LONG_NOTIFICATION_ID: NotificationId = NotificationId::new(3);

/// The grep prefix every row carries in the platform log.
const LOG_PREFIX: &str = "frust-gate network:";

/// See the page-fn contract in [`crate::pages`].
pub fn page(_state: &crate::PlaygroundState) -> impl View<crate::PlaygroundState> {
    component(NetworkPage)
}

/// Timestamps and emits rows from any thread.
#[derive(Clone)]
struct RowSink {
    tx: Sender<String>,
    start: Instant,
}

impl RowSink {
    fn emit(&self, message: &str) {
        let ms = self.start.elapsed().as_millis();
        let row = format!("[{ms:>7} ms] {message}");
        log::info!("{LOG_PREFIX} {row}");
        let _ = self.tx.send(row);
    }
}

/// How the long job ended.
#[derive(Clone, Copy, Debug, PartialEq)]
enum LongEnd {
    Finished,
    /// The platform asked for a stop.
    Stopped(LongTaskStop),
    /// The page's Stop button.
    ByApp,
    /// The page, and with it the stop channel's sender, is gone.
    PageClosed,
}

/// The long job as the page shows it.
#[derive(Clone, Debug)]
struct LongJob {
    grant: LongTaskGrant,
    step: u64,
    /// `None` while the job runs.
    end: Option<LongEnd>,
    /// What became of the end notification.
    notification: Option<String>,
}

#[derive(Default)]
struct NetworkPage;

struct NetworkPageState {
    log: RwSignal<Vec<String>>,
    current: RwSignal<Option<NetworkPath>>,
    block_exit: Arc<AtomicBool>,
    block_exit_sig: RwSignal<bool>,
    sink: RowSink,
    timers: Vec<Timer>,
    write_ms: RwSignal<u64>,
    long_job: RwSignal<Option<LongJob>>,
    /// The answer to the latest long-task button that did not start the job.
    long_note: RwSignal<String>,
    long_reports: UnboundedSender<LongJob>,
    long_stop: Option<Sender<()>>,
    _lifecycle: AppLifecycleListener,
    _connectivity: ListenerHandle,
}

impl Component for NetworkPage {
    type State = NetworkPageState;

    fn init(&self) -> NetworkPageState {
        let (tx, rx) = channel();
        let sink = RowSink {
            tx,
            start: Instant::now(),
        };
        let block_exit = Arc::new(AtomicBool::new(false));
        let log = RwSignal::new(Vec::new());

        sink.emit(&Self::marker_row());
        Self::report_flush_rows(&sink);
        let lifecycle = Self::lifecycle(&sink, &block_exit);
        // Registered before the first `Connectivity::current()` read, so the
        // monitor's `initial: true` report reaches this listener.
        let connectivity = Self::connectivity(&sink);
        let current = RwSignal::new(Connectivity::current());
        Self::drain(rx, log, current);
        let (long_reports, long_rx) = unbounded_channel();
        let long_job = RwSignal::new(None);
        Self::receive_long(long_rx, long_job);

        NetworkPageState {
            log,
            current,
            block_exit,
            block_exit_sig: RwSignal::new(false),
            sink,
            timers: Vec::new(),
            write_ms: RwSignal::new(DEFAULT_WRITE_MS),
            long_job,
            long_note: RwSignal::new(String::new()),
            long_reports,
            long_stop: None,
            _lifecycle: lifecycle,
            _connectivity: connectivity,
        }
    }

    fn build(&self, state: &mut NetworkPageState) -> impl View<NetworkPageState> {
        let theme = use_context::<Theme>().unwrap_or_else(frust_material::baseline);
        let accent = theme.scheme().primary;
        let muted = theme.scheme().on_surface_variant;

        let lifecycle_line = format!("Lifecycle: {:?}", app_lifecycle().state());
        let network_line = Self::network_line(state.current.get());
        let blocked = state.block_exit_sig.get();

        let mut rows = column();
        for row in state.log.get() {
            rows = rows.child(text(row).size(11.0));
        }

        Padding(
            EdgeInsets::all(16.0),
            column()
                .child(text("Network").size(13.0).color(accent))
                .child(
                    text(
                        "Lifecycle and connectivity gate harness. Every callback and event \
                         is logged below, newest first, and in the platform log under \
                         \"frust-gate network:\".",
                    )
                    .size(11.0)
                    .color(muted),
                )
                .child(SizedBox(None, Some(12.0)))
                .child(text(lifecycle_line).size(13.0))
                .child(text(network_line).size(13.0))
                .child(SizedBox(None, Some(8.0)))
                .child(Self::block_exit_toggle(state, blocked))
                .child(Self::clear_button(state))
                .child(SizedBox(None, Some(8.0)))
                .child(text("Timers").size(13.0).color(accent))
                .child(text("Write length (guarded and unguarded legs)").size(11.0))
                .child(Self::write_length_selector(state))
                .child(Self::timer_buttons(state))
                .child(SizedBox(None, Some(12.0)))
                .child(text("Long task").size(13.0).color(accent))
                .child(
                    text(
                        "A 300-step job under a long task. Request the notification \
                         permission on the Notifications page first. Leaving this page \
                         stops the job.",
                    )
                    .size(11.0)
                    .color(muted),
                )
                .child(text(format!("Available: {:?}", LongTask::available())).size(13.0))
                .child(text(Self::long_line(state.long_job.get().as_ref())).size(13.0))
                .child(text(state.long_note.get()).size(11.0))
                .child(Self::long_buttons())
                .child(SizedBox(None, Some(8.0)))
                .child(rows),
        )
    }
}

impl NetworkPage {
    /// Registers every lifecycle callback; each logs its own name.
    fn lifecycle(sink: &RowSink, block_exit: &Arc<AtomicBool>) -> AppLifecycleListener {
        let named = |name: &'static str| {
            let sink = sink.clone();
            move || sink.emit(name)
        };
        let state_sink = sink.clone();
        let exit_sink = sink.clone();
        let block = Arc::clone(block_exit);
        AppLifecycleListener::new()
            .on_show(named("on_show"))
            .on_resume(named("on_resume"))
            .on_hide(named("on_hide"))
            .on_inactive(named("on_inactive"))
            .on_pause(named("on_pause"))
            .on_restart(named("on_restart"))
            .on_detach(named("on_detach"))
            .on_state_change(move |new_state| {
                state_sink.emit(&format!("on_state_change -> {new_state:?}"));
            })
            .on_exit_requested(move || {
                if block.load(Ordering::SeqCst) {
                    exit_sink.emit("on_exit_requested: exit request cancelled");
                    AppExitResponse::Cancel
                } else {
                    exit_sink.emit("on_exit_requested: Exit");
                    AppExitResponse::Exit
                }
            })
    }

    /// Registers the connectivity listener (runs on the plugin events thread).
    fn connectivity(sink: &RowSink) -> ListenerHandle {
        let sink = sink.clone();
        Connectivity::set_listener(Box::new(move |event| {
            sink.emit(&Self::describe(event));
        }))
    }

    fn describe(event: ConnectivityEvent) -> String {
        match event {
            ConnectivityEvent::Available { path, initial } => format!(
                "connectivity Available {{ transport: {:?}, network: {}, initial: {initial} }}",
                path.transport,
                path.id.as_u64()
            ),
            ConnectivityEvent::Lost => "connectivity Lost".to_string(),
            other => format!("connectivity {other:?}"),
        }
    }

    fn network_line(current: Option<NetworkPath>) -> String {
        match current {
            Some(path) => format!(
                "Connectivity: {:?} network {} (expensive: {}, constrained: {})",
                path.transport,
                path.id.as_u64(),
                path.expensive,
                path.constrained
            ),
            None => "Connectivity: none".to_string(),
        }
    }

    /// The UI-thread loop that moves rows from the channel into the signals.
    fn drain(
        rx: Receiver<String>,
        log: RwSignal<Vec<String>>,
        current: RwSignal<Option<NetworkPath>>,
    ) {
        let rx = Arc::new(Mutex::new(rx));
        spawn_local(async move {
            loop {
                let rx = Arc::clone(&rx);
                let received = spawn_blocking(move || rx.lock().ok()?.recv().ok()).await;
                let Ok(Some(row)) = received else { break };
                log.update(|rows| {
                    rows.insert(0, row);
                    rows.truncate(LOG_CAP);
                });
                current.set(Connectivity::current());
            }
        });
    }

    fn block_exit_toggle(state: &NetworkPageState, blocked: bool) -> impl View<NetworkPageState> {
        let flag = Arc::clone(&state.block_exit);
        let sig = state.block_exit_sig;
        checkbox(
            blocked,
            "Block exit",
            move |_state: &mut NetworkPageState, requested: bool| {
                flag.store(requested, Ordering::SeqCst);
                sig.set(requested);
            },
        )
    }

    fn marker_path() -> Option<PathBuf> {
        data_dir().map(|dir| dir.join(MARKER_NAME))
    }

    /// The launch row describing the marker a previous run may have left.
    fn marker_row() -> String {
        match Self::marker_path().and_then(|path| std::fs::read_to_string(path).ok()) {
            Some(stamp) => format!("marker present: {}", stamp.trim()),
            None => "marker absent".to_string(),
        }
    }

    /// Emit the newest `flush_log` row of each kind, read off the UI thread. These
    /// rows are the evidence a gate reads after a relaunch.
    fn report_flush_rows(sink: &RowSink) {
        let sink = sink.clone();
        drop(spawn_blocking(move || {
            let rows = Self::newest_flush_rows().unwrap_or_else(|e| {
                sink.emit(&format!("flush_log read failed: {e}"));
                Vec::new()
            });
            for (kind, at) in rows {
                match at {
                    Some(at) => sink.emit(&format!("last flush row ({kind}): {at}")),
                    None => sink.emit(&format!("last flush row ({kind}): none")),
                }
            }
        }));
    }

    /// Blocking: ensure the table exists and read the newest `at` per kind.
    fn newest_flush_rows() -> Result<Vec<(&'static str, Option<i64>)>, DatabaseError> {
        let db = Database::open("playground")?;
        db.execute(FLUSH_LOG_DDL, ())?;
        let mut out = Vec::new();
        for kind in FLUSH_KINDS {
            let rows = db.query(
                "SELECT at FROM flush_log WHERE kind = ?1 ORDER BY id DESC LIMIT 1",
                [kind],
            )?;
            let at = rows
                .first()
                .and_then(|row| row.get(0))
                .and_then(|value| match value {
                    Value::Integer(n) => Some(*n),
                    _ => None,
                });
            out.push((kind, at));
        }
        Ok(out)
    }

    /// Blocking: insert one `flush_log` row of `kind` stamped with epoch-ms, then hold
    /// the transaction open for `hold` so a kill during the hold lands mid-transaction.
    fn write_flush_row(kind: &str, hold: Duration) -> Result<(), DatabaseError> {
        // Held across open and transaction; a poisoned lock only means an earlier leg panicked.
        let _turn = match WRITE_LEGS.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                log::info!("{LOG_PREFIX} write leg ({kind}) waiting for an earlier write leg");
                WRITE_LEGS
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
            }
        };
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        let db = Database::open("playground")?;
        db.execute(FLUSH_LOG_DDL, ())?;
        db.transaction(|txn| {
            txn.execute(
                "INSERT INTO flush_log (kind, at) VALUES (?1, ?2)",
                [Value::Text(kind.to_string()), Value::Integer(at)],
            )?;
            std::thread::sleep(hold);
            Ok(())
        })
    }

    /// Blocking: `PRAGMA integrity_check` verdict and the row count per kind.
    fn verify_db() -> Result<String, DatabaseError> {
        let db = Database::open("playground")?;
        db.execute(FLUSH_LOG_DDL, ())?;
        let verdict = db
            .query("PRAGMA integrity_check", ())?
            .iter()
            .filter_map(|row| match row.get(0) {
                Some(Value::Text(text)) => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("; ");
        let mut counts = Vec::new();
        for kind in FLUSH_KINDS {
            let rows = db.query("SELECT COUNT(*) FROM flush_log WHERE kind = ?1", [kind])?;
            let n = match rows.first().and_then(|row| row.get(0)) {
                Some(Value::Integer(n)) => *n,
                _ => 0,
            };
            counts.push(format!("{kind}={n}"));
        }
        Ok(format!(
            "verify db: integrity_check {verdict}; rows {}",
            counts.join(", ")
        ))
    }

    /// The timer of one guarded or unguarded write leg: armed for 10 s, flushed on
    /// background, then a blocking transaction held open for `write_len`.
    fn arm_write_leg(sink: &RowSink, guarded: bool, write_len: Duration) -> Timer {
        let sink = sink.clone();
        Timer::new(Duration::from_secs(10), move || {
            // Begun on the UI thread; the write below never needs the UI queue.
            let task = guarded.then(|| {
                let begun = Instant::now();
                let task = BackgroundTask::begin("playground-save");
                sink.emit(&format!(
                    "write leg (guarded) begin: granted {}, begin {} us, write {} ms",
                    task.is_granted(),
                    begun.elapsed().as_micros(),
                    write_len.as_millis()
                ));
                task
            });
            let sink = sink.clone();
            drop(spawn_blocking(move || {
                let kind = if guarded { "guarded" } else { "plain" };
                let result = Self::write_flush_row(kind, write_len);
                let lost = task.as_ref().is_some_and(BackgroundTask::expired);
                drop(task);
                match (guarded, result, lost) {
                    (true, Ok(()), false) => sink.emit("flush write done (guarded)"),
                    (true, Ok(()), true) => sink.emit("flush write done (guarded, task expired)"),
                    (true, Err(e), _) => sink.emit(&format!("flush write failed (guarded): {e}")),
                    (false, Ok(()), _) => sink.emit("flush write done (plain)"),
                    (false, Err(e), _) => sink.emit(&format!("flush write failed (plain): {e}")),
                }
            }));
        })
        .flush_on_background()
    }

    /// A flagged timer whose callback arms a second flagged timer that begins a
    /// background task: consumed at the hidden edge, the expected-refused path.
    fn arm_refusal_leg(sink: &RowSink) -> Timer {
        let sink = sink.clone();
        Timer::new(Duration::from_secs(10), move || {
            let inner_sink = sink.clone();
            sink.emit("refusal leg: outer fired, arming inner");
            Timer::new(Duration::from_millis(1), move || {
                let begun = Instant::now();
                let task = BackgroundTask::begin("playground-refusal");
                inner_sink.emit(&format!(
                    "refusal leg: granted {}, begin {} us",
                    task.is_granted(),
                    begun.elapsed().as_micros()
                ));
            })
            .flush_on_background()
            .detach();
        })
        .flush_on_background()
    }

    /// A ~300 ms flagged debounce whose callback begins a task and runs a short
    /// transaction off the UI thread, like a save on leaving an editor.
    fn arm_save_shaped_leg(sink: &RowSink) -> Timer {
        let sink = sink.clone();
        Timer::new(Duration::from_millis(300), move || {
            let begun = Instant::now();
            let task = BackgroundTask::begin("playground-save");
            sink.emit(&format!(
                "save-shaped leg: granted {}, begin {} us",
                task.is_granted(),
                begun.elapsed().as_micros()
            ));
            let sink = sink.clone();
            drop(spawn_blocking(move || {
                let result =
                    Self::write_flush_row("save-shaped", Duration::from_millis(SAVE_SHAPED_MS));
                let lost = task.expired();
                drop(task);
                match (result, lost) {
                    (Ok(()), false) => sink.emit("save-shaped write done"),
                    (Ok(()), true) => sink.emit("save-shaped write done (task expired)"),
                    (Err(e), _) => sink.emit(&format!("save-shaped write failed: {e}")),
                }
            }));
        })
        .flush_on_background()
    }

    /// Keeps `timer` on the page, first dropping handles that fired or were cancelled.
    fn keep_timer(state: &mut NetworkPageState, timer: Timer) {
        state.timers.retain(Timer::is_active);
        state.timers.push(timer);
    }

    /// Radios choosing the write length the guarded and unguarded legs hold.
    fn write_length_selector(state: &NetworkPageState) -> impl View<NetworkPageState> {
        let selected = state.write_ms.get();
        let sig = state.write_ms;
        let mut col = column();
        for ms in WRITE_LENGTHS_MS {
            let label = if ms >= 1000 {
                format!("{} s", ms / 1000)
            } else {
                format!("{ms} ms")
            };
            col = col.child(
                radio(selected == ms, label)
                    .on_select(move |_state: &mut NetworkPageState| sig.set(ms)),
            );
        }
        col
    }

    /// A button that arms a timer and stores its handle on the page state.
    fn arm_button(
        label: &'static str,
        make: impl Fn(&RowSink, Instant) -> Timer + 'static,
    ) -> impl View<NetworkPageState> {
        button(label, move |state: &mut NetworkPageState| {
            let timer = make(&state.sink, Instant::now());
            Self::keep_timer(state, timer);
        })
        .small()
    }

    /// A button arming one write leg with the page's selected write length.
    fn arm_write_button(label: &'static str, guarded: bool) -> impl View<NetworkPageState> {
        button(label, move |state: &mut NetworkPageState| {
            let write_len = Duration::from_millis(state.write_ms.get());
            let timer = Self::arm_write_leg(&state.sink, guarded, write_len);
            Self::keep_timer(state, timer);
        })
        .small()
    }

    fn timer_buttons(_state: &NetworkPageState) -> impl View<NetworkPageState> {
        let fired = |sink: &RowSink, label: &'static str, armed: Instant| {
            let sink = sink.clone();
            move || sink.emit(&format!("{label} after {} ms", armed.elapsed().as_millis()))
        };
        let plain_2 = Self::arm_button("Arm 2 s", move |sink, armed| {
            Timer::new(
                Duration::from_secs(2),
                fired(sink, "timer 2 s fired", armed),
            )
        });
        let flagged_10 = Self::arm_button("Arm 10 s (flush on background)", move |sink, armed| {
            Timer::new(
                Duration::from_secs(10),
                fired(sink, "timer 10 s flagged fired", armed),
            )
            .flush_on_background()
        });
        let plain_10 = Self::arm_button("Arm 10 s (plain)", move |sink, armed| {
            Timer::new(
                Duration::from_secs(10),
                fired(sink, "timer 10 s plain fired", armed),
            )
        });
        let marker_10 = Self::arm_button("Arm 10 s (flush + marker write)", |sink, armed| {
            let sink = sink.clone();
            Timer::new(Duration::from_secs(10), move || {
                let ms = armed.elapsed().as_millis();
                let stamp = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis());
                let written = match Self::marker_path() {
                    Some(path) => atomic_write(&path, stamp.to_string().as_bytes()).is_ok(),
                    None => false,
                };
                sink.emit(&format!(
                    "timer 10 s marker fired after {ms} ms (stamp {stamp}, written: {written})"
                ));
            })
            .flush_on_background()
        });
        let guarded_10 = Self::arm_write_button("Arm 10 s (flush + task + DB write)", true);
        let unguarded_10 = Self::arm_write_button("Arm 10 s (flush + DB write, no guard)", false);
        let refusal = button("Refusal leg", |state: &mut NetworkPageState| {
            let timer = Self::arm_refusal_leg(&state.sink);
            Self::keep_timer(state, timer);
        })
        .small();
        let save_shaped = button("Save-shaped leg", |state: &mut NetworkPageState| {
            let timer = Self::arm_save_shaped_leg(&state.sink);
            Self::keep_timer(state, timer);
        })
        .small();
        let verify = button("Verify DB", |state: &mut NetworkPageState| {
            let sink = state.sink.clone();
            drop(spawn_blocking(move || match Self::verify_db() {
                Ok(report) => sink.emit(&report),
                Err(e) => sink.emit(&format!("verify db failed: {e}")),
            }));
        })
        .small();
        let sleeper = button(
            "Sleep 2 s (spawn_local_scoped)",
            |state: &mut NetworkPageState| {
                let armed = Instant::now();
                let sink = state.sink.clone();
                spawn_local_scoped(async move {
                    sleep(Duration::from_secs(2)).await;
                    sink.emit(&format!(
                        "sleep 2 s done after {} ms",
                        armed.elapsed().as_millis()
                    ));
                });
            },
        )
        .small();
        let cancel = button("Cancel all", |state: &mut NetworkPageState| {
            state.timers.clear();
            state.sink.emit("timers cancelled");
        })
        .style(ButtonStyle::Secondary)
        .small();
        column()
            .child(plain_2)
            .child(flagged_10)
            .child(plain_10)
            .child(marker_10)
            .child(guarded_10)
            .child(unguarded_10)
            .child(refusal)
            .child(save_shaped)
            .child(verify)
            .child(sleeper)
            .child(cancel)
    }

    /// The UI-thread loop that moves the long job's state into its signal. It
    /// ends with the page: cleaning up the component aborts a scoped future.
    fn receive_long(mut rx: UnboundedReceiver<LongJob>, job: RwSignal<Option<LongJob>>) {
        spawn_local_scoped(async move {
            while let Some(report) = rx.recv().await {
                job.set(Some(report));
            }
        });
    }

    fn long_request() -> LongTaskRequest {
        LongTaskRequest::new("playground-count", LONG_TITLE).subtitle(Self::long_subtitle(0))
    }

    fn long_subtitle(step: u64) -> String {
        format!("{step} of {LONG_STEPS} steps")
    }

    fn long_running(job: Option<&LongJob>) -> bool {
        job.is_some_and(|job| job.end.is_none())
    }

    fn long_end_text(end: LongEnd) -> String {
        match end {
            LongEnd::Finished => "finished".to_string(),
            LongEnd::Stopped(reason) => format!("{reason:?}"),
            LongEnd::ByApp => "stopped from the app".to_string(),
            LongEnd::PageClosed => "page closed".to_string(),
        }
    }

    /// The status line: the grant, the current step and how the job ended.
    fn long_line(job: Option<&LongJob>) -> String {
        let Some(job) = job else {
            return "Job: none started".to_string();
        };
        let end = job
            .end
            .map_or_else(|| "running".to_string(), Self::long_end_text);
        let mut line = format!(
            "Job: grant {:?}, step {} of {LONG_STEPS}, {end}",
            job.grant, job.step
        );
        if let Some(notification) = &job.notification {
            line.push_str(&format!(", notification {notification}"));
        }
        line
    }

    fn long_buttons() -> impl View<NetworkPageState> {
        let start = button("Start long job", |state: &mut NetworkPageState| {
            Self::start_long_job(state);
        })
        .small();
        let stop = button("Stop", |state: &mut NetworkPageState| {
            if let Some(stop) = &state.long_stop {
                // Fails once the job has ended, with nothing left to stop.
                let _ = stop.send(());
            }
        })
        .style(ButtonStyle::Secondary)
        .small();
        let second = button("Start second job", |state: &mut NetworkPageState| {
            Self::start_second_job(state);
        })
        .small();
        column().child(start).child(stop).child(second)
    }

    /// Begins the long task on the UI thread and moves it to a worker.
    fn start_long_job(state: &mut NetworkPageState) {
        if Self::long_running(state.long_job.get().as_ref()) {
            state.long_note.set("A job is already running".to_string());
            return;
        }
        state.long_note.set(String::new());
        let task = LongTask::begin(&Self::long_request());
        let (stop, stopped) = channel();
        state.long_stop = Some(stop);
        state.long_job.set(Some(LongJob {
            grant: task.grant(),
            step: 0,
            end: None,
            notification: None,
        }));
        state
            .sink
            .emit(&format!("long job begin: grant {:?}", task.grant()));
        let reports = state.long_reports.clone();
        let sink = state.sink.clone();
        drop(spawn_blocking(move || {
            Self::run_long_job(task, &stopped, &reports, &sink);
        }));
    }

    /// Begins a second task while the job holds the process's one live slot, to
    /// show the grant it gets. Ending that task leaves the job's alone.
    fn start_second_job(state: &mut NetworkPageState) {
        let note = if Self::long_running(state.long_job.get().as_ref()) {
            let second = LongTask::begin(&Self::long_request());
            let grant = second.grant();
            second.finish(false);
            format!("Second job: grant {grant:?}")
        } else {
            "Second job: start the long job first".to_string()
        };
        state.sink.emit(&note);
        state.long_note.set(note);
    }

    /// Blocking: count to [`LONG_STEPS`] under `task`, then end it and post the
    /// notification. A message on `stopped` is the Stop button.
    fn run_long_job(
        task: LongTask,
        stopped: &Receiver<()>,
        reports: &UnboundedSender<LongJob>,
        sink: &RowSink,
    ) {
        let mut step = 0;
        let end = loop {
            if let Some(reason) = task.stop_requested() {
                break LongEnd::Stopped(reason);
            }
            task.set_progress(step, LONG_STEPS);
            if step > 0 && step % LONG_SUBTITLE_EVERY == 0 {
                task.set_text(LONG_TITLE, Some(&Self::long_subtitle(step)));
                sink.emit(&format!("long job step {step}: grant {:?}", task.grant()));
            }
            // Fails only once the page is gone, as for every report below.
            let _ = reports.send(LongJob {
                grant: task.grant(),
                step,
                end: None,
                notification: None,
            });
            if step == LONG_STEPS {
                break LongEnd::Finished;
            }
            match stopped.recv_timeout(LONG_STEP) {
                Err(RecvTimeoutError::Timeout) => step += 1,
                Ok(()) => break LongEnd::ByApp,
                Err(RecvTimeoutError::Disconnected) => break LongEnd::PageClosed,
            }
        };
        let grant = task.grant();
        task.finish(end == LongEnd::Finished);
        let how = Self::long_end_text(end);
        let body = format!("{how} at step {step} of {LONG_STEPS}");
        // `PermissionDenied` is an expected answer: the line shows it.
        let notification = match frust_notifications::show(
            Notification::new(LONG_TITLE, body).id(LONG_NOTIFICATION_ID),
        ) {
            Ok(_) => "posted".to_string(),
            Err(error) => format!("not posted ({error})"),
        };
        sink.emit(&format!(
            "long job end: {how} at step {step}, notification {notification}"
        ));
        let _ = reports.send(LongJob {
            grant,
            step,
            end: Some(end),
            notification: Some(notification),
        });
    }

    fn clear_button(state: &NetworkPageState) -> impl View<NetworkPageState> {
        let log = state.log;
        button("Clear log", move |_state: &mut NetworkPageState| {
            log.set(Vec::new());
        })
        .style(ButtonStyle::Secondary)
        .small()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_network_reads_none() {
        assert_eq!(NetworkPage::network_line(None), "Connectivity: none");
    }

    #[test]
    fn the_long_job_line_names_the_grant_the_step_and_the_end() {
        assert_eq!(NetworkPage::long_line(None), "Job: none started");
        let mut job = LongJob {
            grant: LongTaskGrant::Long,
            step: 12,
            end: None,
            notification: None,
        };
        assert!(NetworkPage::long_running(Some(&job)));
        assert_eq!(
            NetworkPage::long_line(Some(&job)),
            "Job: grant Long, step 12 of 300, running"
        );
        job.end = Some(LongEnd::Stopped(LongTaskStop::UserCancelled));
        job.notification = Some("posted".to_string());
        assert!(!NetworkPage::long_running(Some(&job)));
        assert_eq!(
            NetworkPage::long_line(Some(&job)),
            "Job: grant Long, step 12 of 300, UserCancelled, notification posted"
        );
    }

    #[test]
    fn lost_event_is_described() {
        assert_eq!(
            NetworkPage::describe(ConnectivityEvent::Lost),
            "connectivity Lost"
        );
    }

    #[test]
    fn rows_are_timestamped_and_sent() {
        let (tx, rx) = channel();
        let sink = RowSink {
            tx,
            start: Instant::now(),
        };
        sink.emit("on_resume");
        let row = rx.recv().expect("row sent");
        assert!(
            row.starts_with('[') && row.ends_with("ms] on_resume"),
            "{row}"
        );
    }
}
