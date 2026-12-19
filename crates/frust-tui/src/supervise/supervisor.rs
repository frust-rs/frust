//! The async session supervisor.
//!
//! [`Supervisor`] owns one supervised session per spawned process. Each
//! session's blocking [`StreamHandle`] (from `frust-drive`'s cancellable
//! `spawn_streaming` seam) is drained on a dedicated std thread that bridges
//! every stdout line — and every inferred [`SessionState`] change — into a
//! single tokio mpsc the engine will `select!` on. The supervisor
//! owns the kill path: [`Supervisor::stop`] routes to
//! [`StreamHandle::kill`]'s group-kill.
//!
//! # Why a std thread, not a tokio task
//!
//! [`StreamHandle::lines`] is a blocking [`LineReceiver`]; draining
//! it is a blocking loop that must not sit on a tokio worker. A plain std
//! thread per session keeps the blocking recv off the async runtime while
//! still feeding the async channel through `try_send` — a non-blocking,
//! runtime-free call: the standard "spawn_blocking / std thread" split for a
//! blocking source feeding an async channel.
//!
//! # Bounded channel + overflow policy (drop-newest, counted)
//!
//! The engine channel is **bounded** ([`SESSION_CHANNEL_CAP`]) rather than
//! unbounded, so a runaway session can never grow it without limit. The drain
//! threads send with [`Sender::try_send`] **only** — never a blocking send —
//! so a full channel (a stalled/behind engine) can never wedge a drain
//! thread, and [`Supervisor`]'s `Drop` join stays prompt. On a full channel a
//! line batch is **dropped (newest first)** and its lines are added to a
//! per-session cumulative counter, surfaced to the engine as
//! [`SessionEventKind::Dropped`] the moment the channel has room again — the
//! same drop-oldest-vs-drop-newest tradeoff `frust-drive`'s
//! [`LineReceiver`] ring makes one layer down, mirrored here for the second
//! hop. Coalescing (a burst becomes one [`SessionEventKind::Lines`] batch)
//! keeps the channel near-empty in practice, so an overflow only happens under
//! a pathological flood against a wedged consumer.
//!
//! # Terminal-state delivery guarantee
//!
//! A **terminal** [`SessionState`] ([`Killed`](SessionState::Killed)/
//! [`Exited`](SessionState::Exited)) is the one event that must never be lost
//! to overflow: a dropped terminal leaves the engine showing a dead session as
//! "Running" forever. It is therefore **exempt from the drop-newest policy**.
//! Every non-terminal event (a `Lines` batch, an intermediate phase change, a
//! `Dropped` count) is best-effort `try_send` — dropping one is transient and
//! self-corrects (a later batch/phase, or the terminal state itself, brings the
//! engine back in sync). The single terminal state each session emits at the
//! end of its drain loop instead goes through [`SessionSender::send_terminal_state`],
//! a **bounded blocking send**: it retries a momentarily-full channel with a
//! short backoff until the channel accepts it or [`TERMINAL_SEND_TIMEOUT`]
//! elapses. This delivers the terminal state as long as the engine drains it
//! within that bound (which it always does — the runner's `select!` loop is
//! never idle while the receiver lives), yet **cannot reintroduce the
//! never-block wedge**: the retry is bounded, happens exactly once per session
//! lifetime, and returns immediately the moment the receiver is dropped
//! (`TrySendError::Closed`), so [`Supervisor`]'s `Drop` join stays prompt even
//! against a genuinely wedged-but-alive consumer.
//!
//! # Shared-channel noisy-neighbor tradeoff
//!
//! **All** sessions feed one shared [`SESSION_CHANNEL_CAP`]-slot channel, not a
//! channel per session. The upside is a single `select!` seam in the runner and
//! a single bounded memory budget across every concurrent session; the
//! **downside is cross-session interference** — a single flooding session (a
//! runaway `logcat`) can fill the shared slots and cause an *unrelated*
//! session's `Lines` batch to be dropped-newest, even though that quiet session
//! produced almost nothing. In practice this is rare: burst coalescing keeps
//! the channel near-empty, and the drop-newest-per-sender policy already has a
//! mild self-fairness property — the loudest sender calls `try_send` far more
//! often, so it hits the full channel (and drops its *own* batches) far more
//! often than a quiet neighbor does.
//!
//! A stronger per-session fairness policy — a hard cap on the slots any one
//! session may occupy in flight — is **deliberately not implemented in this
//! batch**. A correct in-flight cap needs the engine to *return* a permit (or
//! decrement a per-session counter) as it consumes each batch, so the drain
//! thread knows how many of its batches are still queued; carrying that permit
//! on the event would break [`SessionEvent`]'s `Clone`/`PartialEq`/`Eq` derives
//! (an `OwnedSemaphorePermit`/`Arc<AtomicU64>` is neither `Eq` nor cheaply
//! `Clone`) and ripple into the engine's event handling and every event-
//! comparing test — too invasive to justify against a rare, self-limiting
//! interference. The cheap sender-only variants (a per-session token bucket)
//! don't actually help: throttling by time drops a session's lines even when
//! the shared channel has room, trading one unfairness for another. The
//! **terminal-state guarantee above is independent of this decision** — a
//! terminal state is exempt from the drop-newest policy and from any future
//! per-session cap, so it is delivered regardless of which session is flooding.
//!
//! # Kill boundary (a known limitation)
//!
//! `stop` is prompt for anything spawned through `spawn_streaming` (the
//! desktop `cargo run` preview, or a device session's logcat/console streaming
//! phase): killing the child closes its stdout pipe, which unblocks the drain
//! loop immediately. Once a session is streaming, the stop→kill→EOF path is
//! **unconditional** — there is no window in which a `stop` can be observed
//! yet the just-installed stream keeps running: the device stream is installed
//! and rechecked against the cancel flag under a single continuous lock hold
//! (see [`DeviceControl::install_logcat`]), and `stop`'s kill takes that same
//! lock. A device session's multi-phase drive pipeline (build →
//! install → launch → logcat) is only *promptly* killable once it reaches its
//! streaming phase — a kill requested mid-Gradle sets the pipeline's cancel
//! flag, which the drive checks at each phase boundary, so it takes effect at
//! the next boundary (a blocking Gradle/xcodebuild phase can't be interrupted
//! mid-flight), not instantly. The device path is driven by
//! [`Supervisor::start_device`] over `frust-drive`'s `android_run`/`ios_run`
//! cancellable `spawn_session` seams, after the one-time project hooks
//! ([`add_project_hooks`]); the desktop path is fully killable.
//! A Debug/Profile desktop session first resolves the app's dependency graph
//! on its supervision thread ([`PendingStream`]); that `cargo metadata` cannot
//! be interrupted either, so a stop during it is observed once it returns,
//! and `cargo run` is then never spawned.
//!
//! # Stopping the app, not just our view of it
//!
//! Killing a device session's stream ends the workbench's *view* of the app —
//! `adb logcat` and the `simctl launch --console-pty` bridge are separate
//! processes from the app itself, which keeps running on the device. So a
//! device `stop` additionally asks the OS to terminate the app:
//! `adb -s <serial> shell am force-stop <package>` on Android,
//! `xcrun simctl terminate <udid> <bundle_id>` on an iOS Simulator (see
//! [`TerminationTarget`]). Both are **best-effort** — a device that has gone
//! away, or an app already gone, must not fail or delay a stop — and both run
//! on a detached thread, never inline on the event-loop thread that calls
//! [`Supervisor::stop`]. Those threads are *registered*, not dropped:
//! [`Supervisor::stop_all`] (and therefore `Drop`) bounded-joins them
//! ([`TERMINATION_JOIN_DEADLINE`]), so process exit cannot strand an
//! un-issued force-stop.
//!
//! The termination target is only known once the drive pipeline has actually
//! launched something, so it is **installed late**, under the same
//! single-lock install-then-recheck shape [`DeviceControl::install_logcat`]
//! uses: a `stop` that already ran when the target lands fires the
//! termination at install time instead of losing it. A session whose target is
//! never known (a physical iOS device, which has no `devicectl` termination
//! call here) simply skips this step — the package/bundle id is never guessed.
//!
//! # Detecting the app dying (Android liveness prober)
//!
//! The mirror-image problem: the *user* stops the app on the phone (force-stop
//! from the app switcher, a crash, an OOM kill) while the workbench keeps
//! showing the session `Running`. An Android device session streams
//! `adb -s <serial> logcat --pid <pid>`, and **`logcat` does not exit when that
//! pid dies** — it is the host's `adb` client filtering a device-wide log
//! buffer, not a child of the app — so the drain never sees EOF and no
//! terminal state is ever emitted. There is nothing to wait on; the only way
//! to learn is to ask.
//!
//! So an Android session gets a **liveness prober**: a tracked std thread,
//! spawned right after [`DeviceControl::install_logcat`] (streaming has begun)
//! and only when the installed [`TerminationTarget`] is
//! [`Android`](TerminationTarget::Android), which every
//! [`LIVENESS_PROBE_INTERVAL`] asks `android_run::adb::process_alive` whether
//! the package still reports a pid. [`LIVENESS_STRIKES`] **consecutive**
//! not-alive answers declare the app gone — one is not enough, since a single
//! `adb` hiccup (a momentarily busy daemon, a USB blip) would otherwise close
//! a live session. A probe that *errors* counts as not-alive too: an `adb` we
//! can no longer run tells us nothing about the app, and the workbench's view
//! of it is dead either way.
//!
//! On the strike that declares it, the prober sets `app_gone` and kills the
//! logcat [`StreamHandle`] — **under the same `logcat` mutex `stop` uses, and
//! never while holding the `termination` mutex**, so it takes no lock in an
//! order `stop` does not and cannot deadlock against a concurrent stop.
//! Killing the stream is what unblocks the drain: from there the session
//! terminates through exactly the path a `stop` takes.
//! [`run_device_session`] then maps the outcome — `cancel` set still reports
//! [`Killed`](SessionState::Killed) (a user stop that raced the prober is
//! still a stop), while `app_gone` without `cancel` emits [`APP_GONE_NOTE`]
//! **before** the terminal [`Exited(false)`](SessionState::Exited), so the
//! transcript says why a session the user never stopped just ended. A plain
//! EOF (the `adb` client itself dying) is unchanged. The prober also stops on
//! its own when the drain ends for any *other* reason: the drain path sets
//! `stream_done` before the terminal send, and the thread observes it at its
//! next tick. Its handle is registered in the same vector the termination
//! threads use, so [`Supervisor::stop_all`]/`Drop` bounded-join it
//! ([`TERMINATION_JOIN_DEADLINE`]) rather than leaking a probing thread.
//!
//! The engine — and with it the MCP/DAP feeds — learns nothing new here: the
//! session reaches a terminal state through the ordinary
//! [`SessionEventKind::State`] replay every other ending uses, so no consumer
//! needs a code path of its own for this.
//!
//! **iOS gets no prober, on purpose.** A simulator session's
//! `simctl launch --console-pty` bridge *does* exit when the app exits — the
//! console pipe is bound to the app process, so the drain already sees EOF and
//! a second mechanism could only add a way to be wrong. A physical iOS device
//! streams through `devicectl`, whose behavior on app death is unverified here
//! (it has no termination call either, see [`TerminationTarget`]), so nothing
//! is claimed about it until it can be measured on real hardware.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use frust_drive::build_info::BuildInfo;
use frust_drive::devices::{Kind, Platform};
use frust_drive::lock_refresh;
use frust_drive::packages::CargoLocator;
use frust_drive::process::{LineReceiver, ProcessRunner, StreamHandle};
use frust_drive::{android_run, desktop_run, ios_run, project_wiring};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::mpsc::{self, Receiver, Sender};

use super::progress::{PhaseLabel, phase_from_output_line};
use super::session::{
    DevicePlan, DeviceTarget, LaunchPlan, SessionEvent, SessionEventKind, SessionId, SessionSpec,
    SessionState, infer_state,
};

/// Bounded capacity of the single engine event channel every session feeds.
///
/// Low-hundreds by design: each slot carries a whole coalesced
/// [`SessionEventKind::Lines`] batch (a burst of output), not a single line,
/// so this bounds the number of *bursts* in flight rather than lines — deep
/// enough to absorb many concurrent sessions' bursts against a momentarily
/// behind engine, small enough that a wedged consumer can't let memory grow
/// without limit. Overflow is drop-newest + counted, never a blocking send
/// (see the module docs' overflow policy) — except a **terminal** state, which
/// is exempt and delivered under a bounded blocking send (see
/// [`TERMINAL_SEND_TIMEOUT`] and the module docs' terminal-state guarantee).
const SESSION_CHANNEL_CAP: usize = 256;

/// Upper bound on how long a session's drain thread will retry delivering its
/// one terminal [`SessionState`] into a momentarily-full channel before giving
/// up (see the module docs' terminal-state guarantee).
///
/// Generous relative to how fast the runner's `select!` loop actually drains
/// (microseconds while the receiver lives), so a real, briefly-behind engine
/// always receives the terminal state; bounded well under the supervisor's
/// prompt-shutdown expectation so a genuinely wedged-but-alive consumer can
/// never stall [`Supervisor`]'s `Drop` join past this. Overridable per
/// [`SessionSender`] for tests (which use a short bound to exercise the wedged
/// path quickly).
const TERMINAL_SEND_TIMEOUT: Duration = Duration::from_secs(2);

/// Backoff between retries of a blocked terminal-state send — short enough that
/// delivery is prompt once the channel drains, long enough not to spin the CPU
/// while waiting.
const TERMINAL_SEND_RETRY: Duration = Duration::from_millis(2);

/// Upper bound on how long [`Supervisor::stop_all`] waits for the best-effort
/// OS-level app-termination threads a stop spawned (module docs' "Stopping the
/// app" section) before detaching them.
///
/// Bounded so quitting the workbench is never held behind an `adb`/`xcrun`
/// call against a wedged device, generous enough that a healthy device call
/// (tens to a few hundred ms) always completes first — the same tradeoff, and
/// the same 5s figure, `frust-mcp`'s own teardown join makes.
const TERMINATION_JOIN_DEADLINE: Duration = Duration::from_secs(5);

/// How long an Android session's liveness prober waits between `pidof`
/// probes (module docs' "Detecting the app dying").
///
/// Two seconds is the whole tradeoff: short enough that a force-stop on the
/// phone shows up in the workbench while the user still associates the two,
/// long enough that a half-hour session costs the device a negligible number
/// of `adb shell` round-trips. Overridable per [`DeviceControl`] for tests,
/// which run the loop at a few milliseconds so the suite never waits on a real
/// clock.
const LIVENESS_PROBE_INTERVAL: Duration = Duration::from_secs(2);

/// How many **consecutive** not-alive probes declare the app gone.
///
/// Two, not one: a single `adb` round-trip can fail or come back empty for
/// reasons that have nothing to do with the app (a busy `adb` daemon, a USB
/// blip, a device briefly reasserting itself), and closing a live session over
/// one bad answer is worse than noticing a real death one interval later.
const LIVENESS_STRIKES: u32 = 2;

/// The longest a prober sleeps in one go while waiting out
/// [`LIVENESS_PROBE_INTERVAL`].
///
/// The wait is sliced rather than slept in one call purely so the thread
/// notices a `cancel`/`stream_done` promptly: an unsliced sleep would hold
/// [`Supervisor::stop_all`]'s bounded join for up to a whole probe interval on
/// every quit, and the slice costs nothing but a few flag reads.
const PROBE_POLL_SLICE: Duration = Duration::from_millis(50);

/// The line a device session emits when its app died on the device rather than
/// being stopped from the workbench (module docs' "Detecting the app dying").
///
/// Sent as ordinary session output immediately before the terminal state, so
/// the transcript explains an ending the user did not ask for.
const APP_GONE_NOTE: &str = "app process ended on the device (pid gone) — session closed";

/// One live (or terminated) session's supervisor-side bookkeeping.
struct SessionEntry {
    /// How `stop` terminates this session — a single streaming child (desktop
    /// `cargo run`) or a multi-phase device pipeline.
    killer: Killer,
    /// The supervision thread; joined on `Drop` so a torn-down supervisor
    /// never leaks a running supervision thread.
    worker: Option<JoinHandle<()>>,
}

/// The kill path for a session, differing by launch shape.
enum Killer {
    /// A single streaming child (the desktop `cargo run` preview, or any
    /// `LaunchPlan`): killing closes its stdout pipe and unblocks the drain.
    Stream {
        /// The drive's kill handle, shared with the drain thread (which reaps
        /// the child at EOF). `stop` locks it briefly to send the kill signal.
        handle: Arc<Mutex<StreamHandle>>,
        /// Set by `stop` before killing, so the drain thread reports
        /// [`Killed`](SessionState::Killed) rather than
        /// [`Exited`](SessionState::Exited) at EOF.
        killed: Arc<AtomicBool>,
    },
    /// A multi-phase device pipeline (build → install → launch → logcat).
    /// `stop` sets its cancel flag (abandoning the pipeline at the next phase
    /// boundary) and kills the logcat stream if it has begun.
    Device(Arc<DeviceControl>),
    /// A Debug/Profile desktop `cargo run` whose dependency-graph resolve
    /// runs on the session's own thread first, so the child does not exist
    /// yet when `start` returns (see [`PendingStream`]).
    Preflighted(Arc<PendingStream>),
}

/// The kill path for a desktop session whose `cargo run` is spawned late, by
/// its supervision thread, once the app's dependency graph resolves.
///
/// The resolve itself (`cargo metadata`, run to completion through
/// `ProcessRunner::run_streaming`) cannot be interrupted, so a `stop` during
/// it only sets `killed`; what matters is that `cargo run` is never spawned
/// afterwards. That is the stop/spawn race, closed the way
/// [`DeviceControl::install_logcat`] closes the device one — under **one
/// continuous hold** of the `handle` mutex `stop` also takes:
///
/// - `stop` stores `killed` first, then takes the lock and kills whatever
///   handle is there.
/// - [`spawn`](Self::spawn) takes the lock, re-checks `killed`, and only then
///   spawns and stores the handle before releasing it.
///
/// So either the spawn sees `killed` and never starts the child (a stop
/// before or during the resolve), or the child is already stored when
/// `stop`'s lock is granted and is killed there (a stop after the spawn,
/// exactly as [`Killer::Stream`] behaves). No ordering leaves a running child
/// nothing will kill. The lock is held across the spawn call only — a
/// process start, the same cost `start` paid inline before — never across
/// the resolve.
struct PendingStream {
    /// Set by `stop` before it takes the lock; the drain then reports
    /// [`Killed`](SessionState::Killed), and an unspawned child stays unspawned.
    killed: AtomicBool,
    /// The `cargo run` child once spawned; `None` while the resolve runs (and
    /// forever, for a session stopped or failed before it).
    handle: Mutex<Option<StreamHandle>>,
}

impl PendingStream {
    fn new() -> Self {
        Self {
            killed: AtomicBool::new(false),
            handle: Mutex::new(None),
        }
    }

    /// Mark the session killed, then kill the child if it has been spawned.
    /// Idempotent, and never blocks on the resolve.
    fn stop(&self) {
        self.killed.store(true, Ordering::SeqCst);
        if let Some(handle) = lock_pending(&self.handle).as_mut() {
            handle.kill();
        }
    }

    fn is_killed(&self) -> bool {
        self.killed.load(Ordering::SeqCst)
    }

    /// Spawn `plan` and store its handle, unless a stop already landed —
    /// the install-and-recheck half of the race the type docs describe.
    /// `Ok(None)` means the session was stopped and nothing was spawned.
    fn spawn(&self, runner: &dyn ProcessRunner, plan: &LaunchPlan) -> Result<Option<LineReceiver>> {
        let mut slot = lock_pending(&self.handle);
        if self.is_killed() {
            return Ok(None);
        }
        let handle = spawn_plan(runner, plan)?;
        let lines = handle.lines.clone();
        *slot = Some(handle);
        Ok(Some(lines))
    }

    /// Reap the spawned child (idempotent with `stop`'s kill), yielding its
    /// exit success.
    fn wait(&self) -> bool {
        lock_pending(&self.handle)
            .as_mut()
            .map(StreamHandle::wait)
            .unwrap_or(false)
    }
}

/// Where a stopped device session's app actually lives, so the OS can be asked
/// to terminate it once the workbench's stream is dead (module docs' "Stopping
/// the app" section).
///
/// Only ever built from what the drive pipeline reports having launched
/// (`android_run`'s installed package, `ios_run`'s bundle id) — never derived
/// from a project file or guessed, so a flavor's `applicationIdSuffix` can't
/// send a force-stop at the wrong app. A physical iOS device has no variant
/// here: `devicectl` app termination is not implemented.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TerminationTarget {
    Android { serial: String, package: String },
    IosSimulator { udid: String, bundle_id: String },
}

impl TerminationTarget {
    /// Ask the platform to terminate the app. Best-effort throughout: a
    /// device that has gone away, an app that already exited, or a shut-down
    /// simulator are all normal outcomes of a stop, not failures to report.
    fn terminate(&self, runner: &dyn ProcessRunner) {
        match self {
            Self::Android { serial, package } => {
                let _ = runner.run("adb", &["-s", serial, "shell", "am", "force-stop", package]);
            }
            Self::IosSimulator { udid, bundle_id } => {
                ios_run::simctl::terminate(runner, udid, bundle_id);
            }
        }
    }
}

/// The late-installed termination target plus its fired-once flag, both under
/// one mutex so an install racing a `stop` issues the termination exactly once
/// (see [`DeviceControl::install_termination`]).
#[derive(Default)]
struct TerminationSlot {
    target: Option<TerminationTarget>,
    fired: bool,
}

/// Every device session's detached helper threads — the OS-level
/// app-terminations a stop spawns and the Android liveness probers a stream
/// spawns — shared between the [`Supervisor`] that bounded-joins them and each
/// [`DeviceControl`] that spawns them.
///
/// One registry for both because they want the identical discipline: spawned
/// off the event-loop thread, tracked rather than detached, and bounded-joined
/// from [`Supervisor::stop_all`]/`Drop` so process exit strands neither an
/// un-issued force-stop nor a still-probing thread.
type TerminationThreads = Arc<Mutex<Vec<JoinHandle<()>>>>;

/// The cancel primitive for a supervised device session. `stop` sets `cancel`
/// (checked between the drive pipeline's phases — a stop mid-build takes
/// effect at the next boundary, matching the module doc's kill boundary),
/// kills the logcat [`StreamHandle`] once the pipeline has reached its
/// streaming phase (prompt from there on), and dispatches the best-effort
/// OS-level app termination on a detached thread.
struct DeviceControl {
    cancel: AtomicBool,
    /// The logcat/console stream, installed by the device worker once the
    /// build/install/launch core completes; `None` until then.
    logcat: Mutex<Option<StreamHandle>>,
    /// What to terminate on the device, installed by the device worker the
    /// moment the drive pipeline reports what it launched; empty until then
    /// (and forever, for a target with no termination call).
    termination: Mutex<TerminationSlot>,
    /// The runner the termination invocation goes through — the supervisor's
    /// own, so a test's `FakeProcessRunner` records it like any other spawn.
    runner: Arc<dyn ProcessRunner + Send + Sync>,
    /// Where a spawned termination or liveness-prober thread registers itself
    /// for the supervisor's bounded join.
    terminations: TerminationThreads,
    /// Set by the liveness prober once [`LIVENESS_STRIKES`] consecutive probes
    /// found no process on the device: the app died on the phone rather than
    /// being stopped from here (module docs' "Detecting the app dying"). Read
    /// by [`run_device_session`] to map the ending, and by the prober's own
    /// loop as its exit condition.
    app_gone: AtomicBool,
    /// Set by the drain path the moment its stream ends, for any reason, so
    /// the prober exits at its next tick instead of probing a session that is
    /// already terminating.
    stream_done: AtomicBool,
    /// How long the prober waits between probes. [`LIVENESS_PROBE_INTERVAL`]
    /// in production; tests build a control with a few milliseconds so the
    /// suite never waits on a real clock.
    probe_interval: Duration,
}

impl DeviceControl {
    fn new(runner: Arc<dyn ProcessRunner + Send + Sync>, terminations: TerminationThreads) -> Self {
        Self {
            cancel: AtomicBool::new(false),
            logcat: Mutex::new(None),
            termination: Mutex::new(TerminationSlot::default()),
            runner,
            terminations,
            app_gone: AtomicBool::new(false),
            stream_done: AtomicBool::new(false),
            probe_interval: LIVENESS_PROBE_INTERVAL,
        }
    }

    /// Request cancellation: flag the pipeline, group-kill the logcat stream
    /// if streaming has begun (prompt), then dispatch the OS-level app
    /// termination if the target is already known. Idempotent — the
    /// termination fires at most once per session, whichever of `stop` and
    /// [`install_termination`](Self::install_termination) gets there first.
    fn stop(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(handle) = lock_logcat(&self.logcat).as_mut() {
            handle.kill();
        }
        // Held only after the logcat guard above is dropped: the two locks are
        // never nested, in either direction.
        let mut slot = lock_termination(&self.termination);
        self.fire_termination(&mut slot);
    }

    /// Install the session's OS-level termination target once the drive
    /// pipeline reports what it launched — the same single-lock-hold
    /// install+recheck [`install_logcat`](Self::install_logcat) uses, for the
    /// same race.
    ///
    /// Under **one continuous hold** of the `termination` mutex `stop` takes:
    /// store the target, then re-check `cancel`; if a `stop` already ran (its
    /// own dispatch found an empty slot), fire the termination now. Either
    /// ordering issues it exactly once — the `fired` flag lives under this
    /// same lock — so a stop can never be observed while the app keeps
    /// running on the device.
    fn install_termination(&self, target: TerminationTarget) {
        let mut slot = lock_termination(&self.termination);
        slot.target = Some(target);
        if self.cancel.load(Ordering::SeqCst) {
            self.fire_termination(&mut slot);
        }
    }

    /// Dispatch the installed termination target on a detached thread, at most
    /// once. Caller holds the `termination` lock, which is what makes
    /// "at most once" true across the stop/install race.
    ///
    /// Off-thread because the call is an unbounded `adb`/`xcrun` invocation
    /// and every caller reaches this from the runner's event loop; a thread
    /// that cannot be spawned is skipped rather than run inline, since
    /// blocking the event loop is the one outcome worse than a missed
    /// best-effort force-stop. Such a session stays unfired, so a later stop
    /// (or a target installed after one) tries again.
    fn fire_termination(&self, slot: &mut TerminationSlot) {
        if slot.fired {
            return;
        }
        let Some(target) = slot.target.clone() else {
            return;
        };
        let runner = Arc::clone(&self.runner);
        let spawned = thread::Builder::new()
            .name("frust-tui-terminate".to_string())
            .spawn(move || target.terminate(runner.as_ref()));
        if let Ok(handle) = spawned {
            slot.fired = true;
            lock_terminations(&self.terminations).push(handle);
        }
    }

    /// Install the just-started logcat/console stream and hand back its line
    /// receiver — the single-lock-hold install+recheck that closes the
    /// device-stop race.
    ///
    /// Under **one continuous hold** of the same `logcat` mutex `stop`'s kill
    /// takes: store the handle, then re-check `cancel`; if a `stop` already set
    /// it (its kill found an empty slot because the stream didn't exist yet),
    /// kill the just-stored handle now. This leaves no window in which a
    /// `stop` is observed yet the stream keeps running — the two orderings are
    /// (a) `stop` first: it sets `cancel`, finds no handle, returns; this
    /// install then sees `cancel` under the lock and kills; (b) install first:
    /// it stores the handle and sees `cancel` clear; `stop` then takes the
    /// lock and kills the present handle. Either way the stream is killed
    /// exactly once and the drain sees EOF promptly.
    fn install_logcat(&self, handle: StreamHandle) -> LineReceiver {
        let mut slot = lock_logcat(&self.logcat);
        let lines = handle.lines.clone();
        *slot = Some(handle);
        if self.cancel.load(Ordering::SeqCst)
            && let Some(installed) = slot.as_mut()
        {
            installed.kill();
        }
        lines
    }

    /// Has the prober any reason left to keep probing? A stop (`cancel`), a
    /// drain that has already ended (`stream_done`), or its own verdict
    /// (`app_gone`) each mean the session's ending is settled and another
    /// `adb` round-trip can only be noise.
    fn probing_done(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
            || self.stream_done.load(Ordering::SeqCst)
            || self.app_gone.load(Ordering::SeqCst)
    }
}

/// Start an Android session's liveness prober, if the session is one: a
/// tracked thread that watches for the app dying on the device (module docs'
/// "Detecting the app dying"). Called once, right after
/// [`DeviceControl::install_logcat`], so the thread only ever exists while
/// there is a stream for it to kill.
///
/// Dispatch is on the **installed termination target**, the same
/// pipeline-reported identity a force-stop uses — never a guessed package —
/// so a session with no target (a physical iOS device) and an iOS simulator
/// session both get no prober at all, and no `pidof` is ever run for them.
/// A thread that cannot be spawned is simply skipped: a session without a
/// prober behaves exactly as every device session did before it existed.
fn spawn_liveness_prober(control: &Arc<DeviceControl>) {
    let target = lock_termination(&control.termination).target.clone();
    let Some(TerminationTarget::Android { serial, package }) = target else {
        return;
    };
    let threads = Arc::clone(&control.terminations);
    let control = Arc::clone(control);
    let spawned = thread::Builder::new()
        .name("frust-tui-liveness".to_string())
        .spawn(move || probe_liveness(&control, &serial, &package));
    if let Ok(handle) = spawned {
        lock_terminations(&threads).push(handle);
    }
}

/// The prober loop: every [`DeviceControl::probe_interval`], ask the device
/// whether `package` still has a process, and on [`LIVENESS_STRIKES`]
/// consecutive no's declare the app gone and kill the stream so the drain
/// unblocks.
///
/// An `Err` from the probe counts as a no (module docs): an `adb` that can no
/// longer be run says nothing about the app, and the session's view of it is
/// dead either way. A single no never counts — the strike counter resets on
/// the first alive answer, so only a genuinely sustained absence ends a
/// session.
fn probe_liveness(control: &DeviceControl, serial: &str, package: &str) {
    let mut strikes = 0u32;
    while sleep_until_next_probe(control) {
        let alive = android_run::adb::process_alive(control.runner.as_ref(), serial, package)
            .unwrap_or(false);
        if alive {
            strikes = 0;
            continue;
        }
        strikes += 1;
        if strikes < LIVENESS_STRIKES {
            continue;
        }
        control.app_gone.store(true, Ordering::SeqCst);
        // Under the same `logcat` mutex `stop`'s kill takes — and with no
        // other lock held — so this can neither race a stop into a
        // double-kill nor nest the two device locks in a new order.
        if let Some(handle) = lock_logcat(&control.logcat).as_mut() {
            handle.kill();
        }
        return;
    }
}

/// Wait out one probe interval in [`PROBE_POLL_SLICE`] slices, returning
/// `true` when it is time to probe again and `false` the moment the session's
/// ending is settled ([`DeviceControl::probing_done`]) — which is how
/// [`Supervisor::stop_all`]'s join stays prompt instead of waiting out a full
/// interval.
fn sleep_until_next_probe(control: &DeviceControl) -> bool {
    let deadline = Instant::now() + control.probe_interval;
    loop {
        if control.probing_done() {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        thread::sleep((deadline - now).min(PROBE_POLL_SLICE));
    }
}

/// Owns every supervised session and the single event channel they feed.
///
/// Construct with [`Supervisor::new`], which hands back the bounded
/// [`Receiver`] the engine drains. Start sessions with
/// [`Supervisor::start`] (a [`SessionSpec`]) or [`Supervisor::start_with_plan`]
/// (a purpose-built [`LaunchPlan`]); stop them with [`Supervisor::stop`] /
/// [`Supervisor::stop_all`].
pub struct Supervisor {
    runner: Arc<dyn ProcessRunner + Send + Sync>,
    events_tx: Sender<SessionEvent>,
    next_id: u64,
    sessions: HashMap<SessionId, SessionEntry>,
    /// The detached OS-level app-termination threads every device `stop`
    /// spawns, bounded-joined by [`Supervisor::stop_all`] (module docs).
    terminations: TerminationThreads,
}

impl Supervisor {
    /// Build a supervisor over `runner`, returning it paired with the event
    /// receiver the engine `select!`s on. The channel is bounded
    /// ([`SESSION_CHANNEL_CAP`]) with a drop-newest overflow policy (module
    /// docs). Production passes
    /// `Arc::new(frust_drive::process::RealProcessRunner)`; tests pass an
    /// `Arc<FakeProcessRunner>` scripted with `with_stream`/
    /// `with_hanging_stream`.
    pub fn new(runner: Arc<dyn ProcessRunner + Send + Sync>) -> (Self, Receiver<SessionEvent>) {
        let (events_tx, events_rx) = mpsc::channel(SESSION_CHANNEL_CAP);
        let supervisor = Self {
            runner,
            events_tx,
            next_id: 0,
            sessions: HashMap::new(),
            terminations: Arc::new(Mutex::new(Vec::new())),
        };
        (supervisor, events_rx)
    }

    /// Start a session from a [`SessionSpec`], dispatching on its target: a
    /// [`DeviceTarget::Desktop`] resolves to a [`LaunchPlan`] and spawns a
    /// single streaming `cargo run` child; a [`DeviceTarget::Device`] drives
    /// the multi-phase device pipeline (build → install → launch → logcat) on
    /// its own supervision thread (see [`Supervisor::start_device`]). Errors
    /// if the plan cannot be resolved or the process/thread fails to spawn.
    ///
    /// A Debug/Profile desktop session first resolves the app's dependency
    /// graph under the plan's features ([`SessionSpec::preflight_features`]).
    /// That resolve is a blocking `cargo metadata`, and this is called from
    /// the workbench's event loop, so it runs on the session's own
    /// supervision thread: `start` returns as soon as that thread exists, and
    /// the thread spawns `cargo run` itself once the graph resolves (see
    /// [`PendingStream`]). A spawn failure there surfaces as a session line
    /// and [`Exited(false)`](SessionState::Exited), not as an `Err` here.
    ///
    /// A session whose plan environment names the native library or asset
    /// staging directory (its argv then also compiles the read of it in)
    /// stages those libraries and assets on that thread, after the resolve and
    /// before the spawn. A Release session resolves nothing; it spawns
    /// immediately unless it has something to stage.
    pub fn start(&mut self, spec: &SessionSpec) -> Result<SessionId> {
        match &spec.target {
            DeviceTarget::Desktop => {
                let plan = spec.launch_plan()?;
                // Staging builds native libraries (a blocking cargo build) and
                // copies assets, so a launch that stages any runs on the
                // preflight thread, even a Release one. A project with neither
                // keeps the exact launch it always had.
                let features = spec.preflight_features(&plan);
                // A `frust.toml` that cannot be read also takes the staging
                // path: the plan's environment then declares nothing, and
                // staging is what reports the parse error as the launch
                // failure instead of running the app as if nothing were
                // declared.
                let staging = (stages_run_files(&plan)
                    || frust_drive::manifest::load_optional(&spec.project_root).is_err())
                .then(|| (spec.project_root.clone(), spec.build.clone()));
                if features.is_none() && staging.is_none() {
                    self.start_with_plan(plan)
                } else {
                    self.start_preflighted(plan, features, staging)
                }
            }
            DeviceTarget::Device(device) => self.start_device(DevicePlan {
                project_root: spec.project_root.clone(),
                device: device.clone(),
                build: spec.build.clone(),
            }),
        }
    }

    /// Start a session from an already-resolved [`LaunchPlan`] — the general
    /// seam device-plan dispatch builds on and hands plans to. Spawns the
    /// process through the cancellable `spawn_streaming` seam and begins
    /// supervising it; the returned [`SessionId`] tags every [`SessionEvent`]
    /// the session emits.
    pub fn start_with_plan(&mut self, plan: LaunchPlan) -> Result<SessionId> {
        let id = SessionId(self.next_id);
        let handle = spawn_plan(self.runner.as_ref(), &plan)?;

        // Clone the line receiver for the drain thread (`LineReceiver` is an
        // `Arc` over the shared ring; clones compete for lines and only the
        // drain thread ever receives). `kill`/`wait` never touch `lines`, so
        // the handle stays fully functional for the kill path while the
        // drain thread owns the receive side.
        let lines = handle.lines.clone();
        let handle = Arc::new(Mutex::new(handle));
        let killed = Arc::new(AtomicBool::new(false));

        let worker = {
            let handle = Arc::clone(&handle);
            let killed = Arc::clone(&killed);
            let events = self.events_tx.clone();
            thread::Builder::new()
                .name(format!("frust-tui-session-{}", id.0))
                .spawn(move || drain_session(id, lines, handle, killed, events))
                .context("spawning session supervision thread")?
        };

        self.sessions.insert(
            id,
            SessionEntry {
                killer: Killer::Stream { handle, killed },
                worker: Some(worker),
            },
        );
        self.next_id += 1;
        Ok(id)
    }

    /// Start a desktop session whose dependency graph must resolve under
    /// `features` before `plan` (its `cargo run`) is spawned. The resolve, the
    /// spawn and the drain all run on one `frust-tui-session-<id>` thread, so
    /// this returns without running cargo on the calling thread. The session
    /// starts [`Configuring`](SessionState::Configuring); a refresh line
    /// arrives as a [`Lines`](SessionEventKind::Lines) batch, a resolve
    /// failure as its text followed by [`Exited(false)`](SessionState::Exited)
    /// with no `cargo run` ever spawned, and a `stop` before the spawn ends it
    /// [`Killed`](SessionState::Killed) with no child at all.
    ///
    /// `features` is `None` when nothing needs resolving (Release). `staging`
    /// is the project root and build to stage declared native libraries and
    /// assets for after the resolve and before the spawn (`None` stages
    /// nothing; a project declaring none runs no command either way).
    fn start_preflighted(
        &mut self,
        plan: LaunchPlan,
        features: Option<Vec<String>>,
        staging: Option<(PathBuf, BuildInfo)>,
    ) -> Result<SessionId> {
        let id = SessionId(self.next_id);
        let pending = Arc::new(PendingStream::new());
        let runner = Arc::clone(&self.runner);
        let events = self.events_tx.clone();

        let worker = {
            let pending = Arc::clone(&pending);
            thread::Builder::new()
                .name(format!("frust-tui-session-{}", id.0))
                .spawn(move || {
                    run_preflighted_session(id, plan, features, staging, runner, pending, events)
                })
                .context("spawning session supervision thread")?
        };

        self.sessions.insert(
            id,
            SessionEntry {
                killer: Killer::Preflighted(pending),
                worker: Some(worker),
            },
        );
        self.next_id += 1;
        Ok(id)
    }

    /// Start a supervised **device** session from a resolved [`DevicePlan`]:
    /// the multi-phase drive pipeline (build → install → launch → logcat, per
    /// the plan's `device` platform/kind) runs on a dedicated std thread,
    /// bridging every phase line — and the inferred [`SessionState`] changes —
    /// into the same engine channel a desktop session feeds. The returned
    /// [`SessionId`] tags every event; [`Supervisor::stop`] cancels the
    /// pipeline (prompt once streaming, at the next phase boundary before it —
    /// see [`DeviceControl`] and the module doc's kill boundary).
    pub fn start_device(&mut self, plan: DevicePlan) -> Result<SessionId> {
        let id = SessionId(self.next_id);
        let control = Arc::new(DeviceControl::new(
            Arc::clone(&self.runner),
            Arc::clone(&self.terminations),
        ));
        let runner = Arc::clone(&self.runner);
        let events = self.events_tx.clone();

        let worker = {
            let control = Arc::clone(&control);
            thread::Builder::new()
                .name(format!("frust-tui-device-{}", id.0))
                .spawn(move || run_device_session(id, plan, runner, control, events))
                .context("spawning device session supervision thread")?
        };

        self.sessions.insert(
            id,
            SessionEntry {
                killer: Killer::Device(control),
                worker: Some(worker),
            },
        );
        self.next_id += 1;
        Ok(id)
    }

    /// Stop a session. For a streaming (desktop) session: mark it killed, then
    /// group-kill its process — the drain thread observes the closed stdout
    /// pipe, reaps the child, and emits a final [`SessionState::Killed`]. For
    /// a device session: cancel the pipeline, kill its logcat stream if
    /// streaming, and dispatch the best-effort OS-level app termination on a
    /// detached thread (module docs). Idempotent and safe on an already-exited
    /// session; an unknown id is ignored.
    ///
    /// Returns as soon as the kill/termination is *issued* — it does not wait
    /// for the session's terminal state, nor for the device to confirm the app
    /// is gone. This is the shared path behind both the user's keypress stop
    /// and the embedded MCP server's `stop_app`/`restart_app`.
    pub fn stop(&mut self, id: SessionId) {
        if let Some(entry) = self.sessions.get(&id) {
            match &entry.killer {
                Killer::Stream { handle, killed } => {
                    killed.store(true, Ordering::SeqCst);
                    lock(handle).kill();
                }
                Killer::Device(control) => control.stop(),
                Killer::Preflighted(pending) => pending.stop(),
            }
        }
    }

    /// Stop every session (the supervisor's job on quit), then bounded-join
    /// the OS-level termination threads those stops spawned.
    ///
    /// The join is what makes the termination more than a hope on the quit
    /// path: a detached `am force-stop` thread that never runs before the
    /// process exits leaves the app alive on the device. It is bounded by
    /// [`TERMINATION_JOIN_DEADLINE`], so a wedged device delays the quit by at
    /// most that and then loses the thread rather than the whole workbench.
    pub fn stop_all(&mut self) {
        let ids: Vec<SessionId> = self.sessions.keys().copied().collect();
        for id in ids {
            self.stop(id);
        }
        self.join_terminations();
    }

    /// Take and bounded-join every registered termination thread. Taking
    /// first (rather than joining under the lock) keeps a still-running
    /// termination free to register nothing more and a concurrent `stop` free
    /// to push a new one.
    fn join_terminations(&self) {
        let handles = std::mem::take(&mut *lock_terminations(&self.terminations));
        join_bounded(handles);
    }

    /// The ids of every session the supervisor is tracking (running or
    /// already terminated), for the engine's session bookkeeping.
    pub fn session_ids(&self) -> impl Iterator<Item = SessionId> + '_ {
        self.sessions.keys().copied()
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        // Kill every still-running session (`stop_all` also bounded-joins the
        // termination threads its stops spawned), then join the drain threads
        // so a dropped supervisor leaves no orphaned process or thread behind.
        // A desktop session still resolving its dependency graph is joined
        // like a device session mid-build: its uninterruptible `cargo metadata`
        // finishes, the thread sees the stop and returns without spawning.
        self.stop_all();
        for (_, mut entry) in self.sessions.drain() {
            if let Some(worker) = entry.worker.take() {
                let _ = worker.join();
            }
        }
        // A drain thread can install a termination target as it unwinds (a
        // stop that raced its pipeline's launch), so sweep once more.
        self.join_terminations();
    }
}

/// Join `threads`, giving up on — and detaching — whatever is left after
/// [`TERMINATION_JOIN_DEADLINE`].
///
/// The joining itself happens on a throwaway thread because a `JoinHandle` has
/// no timed join; that is what bounds the *caller's* wait. Past the deadline
/// the joiner and whatever it is still waiting on are detached rather than
/// holding a quit behind an unresponsive device, leaving a thread that
/// outlives the supervisor and then exits on its own — the same shape (and
/// residual) `frust-mcp`'s teardown join carries.
fn join_bounded(threads: Vec<JoinHandle<()>>) {
    if threads.is_empty() {
        return;
    }
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    thread::spawn(move || {
        for thread in threads {
            let _ = thread.join();
        }
        let _ = done_tx.send(());
    });
    let _ = done_rx.recv_timeout(TERMINATION_JOIN_DEADLINE);
}

/// Spawn `plan` through `runner`'s cancellable `spawn_streaming` seam — the
/// one spawn site both desktop paths share.
fn spawn_plan(runner: &dyn ProcessRunner, plan: &LaunchPlan) -> Result<StreamHandle> {
    let arg_refs: Vec<&str> = plan.args.iter().map(String::as_str).collect();
    let env_refs: Vec<(&str, &str)> = plan
        .env
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    runner
        .spawn_streaming(
            &plan.program,
            &arg_refs,
            Some(plan.cwd.as_path()),
            &env_refs,
        )
        .with_context(|| format!("failed to start session `{}`", plan.program))
}

/// Lock a late-spawned desktop session's handle slot, poison-recovering like
/// [`lock`].
fn lock_pending(
    slot: &Mutex<Option<StreamHandle>>,
) -> std::sync::MutexGuard<'_, Option<StreamHandle>> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Lock a session's kill handle, recovering from a poisoned mutex (a panicked
/// prior holder) rather than propagating — the supervisor must still be able
/// to kill and reap a child even if some other path panicked mid-lock.
fn lock(handle: &Mutex<StreamHandle>) -> std::sync::MutexGuard<'_, StreamHandle> {
    handle
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A drain thread's non-blocking sender into the bounded engine channel,
/// enforcing the drop-newest overflow policy (module docs) and the per-session
/// dropped-line accounting.
///
/// Every send goes through [`Sender::try_send`] — never a blocking send — so a
/// full channel can never wedge a drain thread and [`Supervisor`]'s `Drop`
/// join stays prompt. A failed `Ok`-path send returns `Err(())`, the "engine
/// dropped the receiver, stop" signal every caller bails on.
struct SessionSender {
    tx: Sender<SessionEvent>,
    id: SessionId,
    /// Cumulative output lines dropped so far because the channel was full.
    dropped: u64,
    /// The last `dropped` value actually delivered as a
    /// [`SessionEventKind::Dropped`], so we only re-report an increase.
    reported: u64,
    /// How long [`send_terminal_state`](Self::send_terminal_state) will retry a
    /// full channel before giving up. Defaults to [`TERMINAL_SEND_TIMEOUT`];
    /// tests override it to a short bound to exercise the wedged path quickly.
    terminal_timeout: Duration,
}

impl SessionSender {
    fn new(tx: Sender<SessionEvent>, id: SessionId) -> Self {
        Self {
            tx,
            id,
            dropped: 0,
            reported: 0,
            terminal_timeout: TERMINAL_SEND_TIMEOUT,
        }
    }

    /// Send one coalesced batch. On a full channel, drop it (newest first) and
    /// add its lines to the cumulative dropped counter; on success, flush any
    /// pending dropped count. An empty batch only flushes. `Err(())` once the
    /// receiver is gone.
    fn send_lines(&mut self, lines: Vec<String>) -> Result<(), ()> {
        if lines.is_empty() {
            return self.flush_dropped();
        }
        let n = lines.len() as u64;
        match self.tx.try_send(SessionEvent {
            id: self.id,
            kind: SessionEventKind::Lines(lines),
        }) {
            Ok(()) => self.flush_dropped(),
            Err(TrySendError::Full(_)) => {
                self.dropped += n;
                Ok(())
            }
            Err(TrySendError::Closed(_)) => Err(()),
        }
    }

    /// Send a **non-terminal** lifecycle state change (an intermediate build
    /// phase). Like every non-terminal send it is best-effort and non-blocking
    /// (`try_send`); a phase change lost to a full channel is transient and
    /// self-corrects (a later phase, or the terminal state, resyncs the engine),
    /// and dropping it is preferred over ever blocking the drain thread — which
    /// would stall `Drop`'s join. `Err(())` once the receiver is gone.
    ///
    /// **Terminal** states ([`Killed`](SessionState::Killed)/
    /// [`Exited`](SessionState::Exited)) must not be dropped — route those
    /// through [`send_terminal_state`](Self::send_terminal_state) instead
    /// (debug-asserted below).
    fn send_state(&mut self, state: SessionState) -> Result<(), ()> {
        debug_assert!(
            !state.is_terminal(),
            "terminal states must go through send_terminal_state (D1)"
        );
        match self.tx.try_send(SessionEvent {
            id: self.id,
            kind: SessionEventKind::State(state),
        }) {
            Ok(()) => self.flush_dropped(),
            Err(TrySendError::Full(_)) => Ok(()),
            Err(TrySendError::Closed(_)) => Err(()),
        }
    }

    /// Deliver a session's single **terminal** state ([`Killed`](SessionState::Killed)/
    /// [`Exited`](SessionState::Exited)) with a delivery guarantee, exempt from
    /// the drop-newest overflow policy every other send obeys (see the
    /// module docs' terminal-state guarantee).
    ///
    /// A full channel is retried with a short [`TERMINAL_SEND_RETRY`] backoff
    /// until it is accepted or [`terminal_timeout`](Self::terminal_timeout)
    /// elapses — so a briefly-behind but live engine always receives it, while a
    /// genuinely wedged-but-alive consumer bounds the wait rather than wedging
    /// [`Supervisor`]'s `Drop` join forever. A dropped receiver
    /// (`TrySendError::Closed`) returns immediately: there is nothing left to
    /// deliver to. Called exactly once per session lifetime, as the last act of
    /// the drain loop, so the bounded block can never sit on a tokio worker or
    /// delay any further work.
    fn send_terminal_state(&mut self, state: SessionState) {
        debug_assert!(
            state.is_terminal(),
            "send_terminal_state is for terminal states only (D1)"
        );
        // Best-effort flush of any pending dropped count first (non-blocking);
        // never let it hold up the guaranteed terminal delivery below.
        let _ = self.flush_dropped();

        let mut event = SessionEvent {
            id: self.id,
            kind: SessionEventKind::State(state),
        };
        let deadline = Instant::now() + self.terminal_timeout;
        loop {
            match self.tx.try_send(event) {
                // Delivered — the guarantee is met.
                Ok(()) => return,
                // The engine dropped the receiver; nothing left to deliver to.
                Err(TrySendError::Closed(_)) => return,
                // Full: retry with the batch handed back, until the bound.
                Err(TrySendError::Full(returned)) => {
                    if Instant::now() >= deadline {
                        // Bounded: give up rather than wedge Drop's join against
                        // a consumer that never drains.
                        return;
                    }
                    event = returned;
                    thread::sleep(TERMINAL_SEND_RETRY);
                }
            }
        }
    }

    /// Send a newly parsed phase label — best-effort and non-blocking
    /// (`try_send`), like every non-terminal event: a label lost to a full
    /// channel is transient and self-corrects (the next matching line, or the
    /// state transition that clears it, resyncs the engine). `Err(())` once
    /// the receiver is gone.
    fn send_phase(&mut self, phase: PhaseLabel) -> Result<(), ()> {
        match self.tx.try_send(SessionEvent {
            id: self.id,
            kind: SessionEventKind::Phase(phase),
        }) {
            Ok(()) => self.flush_dropped(),
            Err(TrySendError::Full(_)) => Ok(()),
            Err(TrySendError::Closed(_)) => Err(()),
        }
    }

    /// If more lines have been dropped than last reported, try (non-blocking)
    /// to deliver the new cumulative count. A full channel leaves it pending
    /// for the next successful send; `Err(())` once the receiver is gone.
    fn flush_dropped(&mut self) -> Result<(), ()> {
        if self.dropped > self.reported {
            match self.tx.try_send(SessionEvent {
                id: self.id,
                kind: SessionEventKind::Dropped(self.dropped),
            }) {
                Ok(()) => self.reported = self.dropped,
                Err(TrySendError::Full(_)) => {}
                Err(TrySendError::Closed(_)) => return Err(()),
            }
        }
        Ok(())
    }
}

/// Send one coalesced batch of lines and, for every phase transition the batch
/// announces (forward-only, across the batch in order), the new state —
/// keeping the desktop drain and the device pipeline/logcat feeds identical.
/// Also runs [`phase_from_output_line`] over every line still seen while the
/// (possibly mid-batch-advancing) state is `Building`/`Installing`, sending
/// the latest match (workbook §B10's transient status line) — "latest wins"
/// across the batch, and extraction stops the moment a line's own transition
/// carries the state past `Installing` (never labels a line that's actually
/// past the transient window, e.g. streamed app output that happens to
/// resemble a build marker). Lines go out first, then the phase (if any),
/// then any state transitions, matching the engine's "line then glyph"
/// ordering — the engine clears a stale label off the state transition
/// regardless of arrival order (`crate::engine::update::on_session_event`),
/// so this ordering is a convenience, not a correctness dependency. Returns
/// `Err(())` once the engine has dropped the receiver.
fn feed_lines(
    sender: &mut SessionSender,
    state: &mut SessionState,
    batch: Vec<String>,
) -> Result<(), ()> {
    let mut transitions = Vec::new();
    let mut latest_phase: Option<PhaseLabel> = None;
    for line in &batch {
        if matches!(state, SessionState::Building | SessionState::Installing)
            && let Some(p) = phase_from_output_line(line)
        {
            latest_phase = Some(p);
        }
        if let Some(next) = infer_state(state, line) {
            *state = next.clone();
            transitions.push(next);
        }
    }
    sender.send_lines(batch)?;
    if let Some(p) = latest_phase {
        sender.send_phase(p)?;
    }
    for t in transitions {
        sender.send_state(t)?;
    }
    Ok(())
}

/// Drain a [`LineReceiver`] to EOF, coalescing each burst into one batch: block
/// on `recv` for the next line, then drain everything already buffered via
/// `try_recv` into the same batch before sending. `try_recv`'s natural
/// emptying is also the cancel-observation point — a killed stream closes,
/// unblocking the `recv`. Returns `Ok(())` at EOF (the stream closed) or
/// `Err(())` if the engine dropped the receiver mid-drain (the caller then
/// bails without emitting a terminal state).
fn drain_receiver(
    sender: &mut SessionSender,
    state: &mut SessionState,
    lines: &LineReceiver,
) -> Result<(), ()> {
    while let Ok(first) = lines.recv() {
        let mut batch = vec![first];
        while let Ok(line) = lines.try_recv() {
            batch.push(line);
        }
        feed_lines(sender, state, batch)?;
    }
    Ok(())
}

/// The per-session drain loop, run on its own std thread: forward every line
/// (coalesced into batches) and inferred state change into the engine channel,
/// then reap the child and emit the terminal state.
fn drain_session(
    id: SessionId,
    lines: LineReceiver,
    handle: Arc<Mutex<StreamHandle>>,
    killed: Arc<AtomicBool>,
    events: Sender<SessionEvent>,
) {
    let mut sender = SessionSender::new(events, id);
    let mut state = SessionState::Configuring;
    // The engine dropping the receiver (shutdown) makes every send fail; bail
    // out immediately when that happens — there is nothing left to report to,
    // and the child is reaped via the handle's own drop-detach path.
    if sender.send_state(state.clone()).is_err() {
        return;
    }

    if drain_receiver(&mut sender, &mut state, &lines).is_err() {
        return;
    }

    // stdout hit EOF: the process exited on its own or a `stop` killed it.
    // `wait` reaps it (idempotent with the kill path) and yields exit success.
    let success = lock(&handle).wait();
    let terminal = if killed.load(Ordering::SeqCst) {
        SessionState::Killed
    } else {
        SessionState::Exited(success)
    };
    sender.send_terminal_state(terminal);
}

/// Whether a launch stages native libraries and assets before it spawns:
/// exactly when the plan's environment points the child at a staging
/// directory ([`desktop_run::NATIVE_LIBRARY_DIR_ENV`] or
/// [`desktop_run::ASSET_DIR_ENV`]). That environment is built from the full
/// resolved library set (the app's own entries and those of its plugins) and
/// the declared assets, so deciding from it keeps staging and the variables in
/// agreement.
fn stages_run_files(plan: &LaunchPlan) -> bool {
    plan.env.iter().any(|(key, _)| {
        key == desktop_run::NATIVE_LIBRARY_DIR_ENV || key == desktop_run::ASSET_DIR_ENV
    })
}

/// The supervision loop of a Debug/Profile desktop session, run on its own std
/// thread: resolve the app's dependency graph under `features`, then spawn
/// `plan` (unless a stop landed first — see [`PendingStream`]) and drain it
/// exactly as [`drain_session`] drains a desktop child spawned up front.
///
/// A resolve that fails ends the session with cargo's text as a
/// [`Lines`](SessionEventKind::Lines) batch and
/// [`Exited(false)`](SessionState::Exited), never spawning `cargo run`; a stop
/// observed at any point before the spawn ends it [`Killed`](SessionState::Killed)
/// instead, the resolve's own outcome notwithstanding.
fn run_preflighted_session(
    id: SessionId,
    plan: LaunchPlan,
    features: Option<Vec<String>>,
    staging: Option<(PathBuf, BuildInfo)>,
    runner: Arc<dyn ProcessRunner + Send + Sync>,
    pending: Arc<PendingStream>,
    events: Sender<SessionEvent>,
) {
    let mut sender = SessionSender::new(events, id);
    let mut state = SessionState::Configuring;
    if sender.send_state(state.clone()).is_err() {
        return;
    }

    // A stop that landed before this thread got going skips the resolve and
    // the staging.
    if !pending.is_killed() {
        let outcome = {
            let sender = &mut sender;
            let mut on_line = |line: &str| {
                let _ = sender.send_lines(vec![line.to_string()]);
            };
            let resolved = match &features {
                Some(features) => lock_refresh::ensure_resolves(
                    runner.as_ref(),
                    &plan.cwd,
                    features,
                    &mut on_line,
                )
                .map(|_| ())
                .map_err(|err| err.to_string()),
                None => Ok(()),
            };
            match (resolved, &staging) {
                (Ok(()), Some((root, build))) if !pending.is_killed() => {
                    desktop_run::stage_desktop_run(runner.as_ref(), root, build, &mut on_line)
                        .map(|_| ())
                        .map_err(|err| format!("{err:#}"))
                }
                (resolved, _) => resolved,
            }
        };
        if let Err(err) = outcome
            && !pending.is_killed()
        {
            let text = err;
            let _ = sender.send_lines(text.lines().map(str::to_string).collect());
            sender.send_terminal_state(SessionState::Exited(false));
            return;
        }
    }

    let lines = match pending.spawn(runner.as_ref(), &plan) {
        Ok(Some(lines)) => lines,
        Ok(None) => {
            sender.send_terminal_state(SessionState::Killed);
            return;
        }
        Err(err) => {
            let _ = sender.send_lines(vec![format!("error: {err:#}")]);
            sender.send_terminal_state(SessionState::Exited(false));
            return;
        }
    };

    if drain_receiver(&mut sender, &mut state, &lines).is_err() {
        return;
    }
    let success = pending.wait();
    let terminal = if pending.is_killed() {
        SessionState::Killed
    } else {
        SessionState::Exited(success)
    };
    sender.send_terminal_state(terminal);
}

/// Lock a device session's logcat slot, recovering from a poisoned mutex the
/// same way [`lock`] does for the streaming kill handle.
fn lock_logcat(
    slot: &Mutex<Option<StreamHandle>>,
) -> std::sync::MutexGuard<'_, Option<StreamHandle>> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Lock a device session's termination slot, poison-recovering like [`lock`].
fn lock_termination(slot: &Mutex<TerminationSlot>) -> std::sync::MutexGuard<'_, TerminationSlot> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Lock the shared termination-thread registry, poison-recovering like
/// [`lock`] — a panicked prior holder must not stop a stop from registering
/// (or the supervisor from joining) a termination thread.
fn lock_terminations(
    threads: &Mutex<Vec<JoinHandle<()>>>,
) -> std::sync::MutexGuard<'_, Vec<JoinHandle<()>>> {
    threads
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The per-device-session pipeline loop, run on its own std thread: drive the
/// drive's multi-phase device pipeline (feeding phase lines through
/// [`feed_lines`]), then — once it hands back the logcat/console stream —
/// install it under the stop-race-closing lock hold
/// ([`DeviceControl::install_logcat`]) and drain it the same way
/// [`drain_session`] drains a desktop child, and emit the terminal state. A
/// cancellation observed before streaming (or a killed stream) reports
/// [`SessionState::Killed`]; a pipeline error reports the error as a line then
/// [`SessionState::Exited(false)`].
fn run_device_session(
    id: SessionId,
    plan: DevicePlan,
    runner: Arc<dyn ProcessRunner + Send + Sync>,
    control: Arc<DeviceControl>,
    events: Sender<SessionEvent>,
) {
    let mut sender = SessionSender::new(events, id);
    let mut state = SessionState::Configuring;
    if sender.send_state(state.clone()).is_err() {
        return;
    }

    // Run build → install → launch, streaming phase lines; the closure borrows
    // `sender`/`state` only for the pipeline's duration (it returns the logcat
    // handle, after which both are used again for the drain below).
    let pipeline = {
        let sender = &mut sender;
        let state = &mut state;
        let mut on_line = |line: &str| {
            let _ = feed_lines(sender, state, vec![line.to_string()]);
        };
        launch_device_stream(&plan, runner.as_ref(), &control.cancel, &mut on_line)
    };

    let terminal = match pipeline {
        Ok(Some(launched)) => {
            match stream_device_session(&mut sender, &mut state, &control, launched) {
                Some(terminal) => terminal,
                // The engine dropped the receiver mid-drain; nothing left to
                // report a terminal state to.
                None => return,
            }
        }
        // Cancelled before the streaming phase began.
        Ok(None) => SessionState::Killed,
        Err(err) => {
            let _ = sender.send_lines(vec![format!("error: {err:#}")]);
            SessionState::Exited(false)
        }
    };
    sender.send_terminal_state(terminal);
}

/// Supervise a device session's streaming phase: install what the pipeline
/// launched, start the Android liveness prober, drain the logcat/console
/// stream to EOF, and decide the terminal state. `None` means the engine
/// dropped the receiver mid-drain (the caller bails without a terminal state);
/// otherwise the terminal state to send, with any explanatory line already
/// sent ahead of it.
///
/// Split out of [`run_device_session`] so the streaming half — the part the
/// prober, the stop race and the ending mapping all live in — is drivable from
/// a test with a scripted stream, without standing up a whole fake Gradle
/// build first.
fn stream_device_session(
    sender: &mut SessionSender,
    state: &mut SessionState,
    control: &Arc<DeviceControl>,
    launched: LaunchedDevice,
) -> Option<SessionState> {
    // What the pipeline actually launched, so a stop can ask the OS to
    // terminate it — installed before the stream, so the window in which a
    // session is stoppable but not terminable is empty (see
    // `install_termination`). `None` for a target with no termination call;
    // never guessed.
    if let Some(target) = launched.target {
        control.install_termination(target);
    }
    // Install the stream under one continuous lock hold, closing the stop
    // race: a `stop` observed just before or after this point kills the stream
    // exactly once, so the drain always sees EOF rather than blocking forever
    // (see `install_logcat`).
    let lines = control.install_logcat(launched.stream);
    // Only now — with a stream to kill and the target installed — is the
    // prober meaningful; it no-ops for anything but an Android session.
    spawn_liveness_prober(control);

    let drained = drain_receiver(sender, state, &lines);
    // The stream is over however it ended: retire the prober before anything
    // else, so it can never probe (or kill) past the session's own life.
    control.stream_done.store(true, Ordering::SeqCst);
    drained.ok()?;

    // Reap the logcat child (idempotent with `stop`'s kill).
    let success = lock_logcat(&control.logcat)
        .as_mut()
        .map(StreamHandle::wait)
        .unwrap_or(false);

    // A stop wins over the prober: a user who asked for this ending gets
    // `Killed`, even if the prober's kill is what actually closed the stream.
    if control.cancel.load(Ordering::SeqCst) {
        return Some(SessionState::Killed);
    }
    if control.app_gone.load(Ordering::SeqCst) {
        // Say why, in the transcript, before the state the UI acts on — the
        // session ended without the user asking, and `logcat`'s own exit
        // status explains nothing about the app.
        let _ = sender.send_lines(vec![APP_GONE_NOTE.to_string()]);
        return Some(SessionState::Exited(false));
    }
    Some(SessionState::Exited(success))
}

/// What a device pipeline hands back once it is streaming: the logcat/console
/// stream to drain and kill, plus the [`TerminationTarget`] a `stop` should
/// ask the OS to terminate — `None` when the platform has no termination call
/// here (a physical iOS device), which downgrades that session's stop to the
/// stream-only behavior every device session had before.
struct LaunchedDevice {
    stream: StreamHandle,
    target: Option<TerminationTarget>,
}

/// The one-time project hooks a device run needs before its build
/// ([`project_wiring::ensure_project_hooks`]): the Gradle assets lines on
/// Android, the Xcode `Embed Frust bundle` phase on iOS, each only when the
/// app declares what it packages. The same step the CLI's device lanes take
/// before theirs; it runs here, once per workbench device session, rather
/// than inside the drive's `spawn_session` seams, which the CLI's device
/// relaunch loop also calls after its own hook step.
///
/// A failure never stops the session: the error (which, for a project file
/// the edit cannot parse, names [`project_wiring::MIGRATION_DOC`]) becomes a
/// `warning:` line in the transcript and the pipeline goes on, so a project
/// wired by hand, or one the build itself will report on, still runs.
///
/// A hot device session ([`super::SessionSpec::start_hot`]) takes the same step
/// once, at its start, before its fat device build.
pub(super) fn add_project_hooks(
    project_root: &Path,
    platform: Platform,
    runner: &dyn ProcessRunner,
    on_line: &mut dyn FnMut(&str),
) {
    let cargo = CargoLocator::new(runner);
    if let Err(err) = project_wiring::ensure_project_hooks(project_root, platform, &cargo, on_line)
    {
        on_line(&format!(
            "warning: the one-time project hooks were not added: {err:#}"
        ));
    }
}

/// Dispatch the drive's cancellable device pipeline by the plan's device
/// platform/kind, returning the streaming session (`Ok(Some)`), a
/// cancellation before streaming (`Ok(None)`), or a pipeline error (`Err`).
///
/// The termination target comes straight from what the drive reports having
/// launched — `android_run`'s installed (badging-resolved) package,
/// `ios_run`'s bundle id — rather than a re-parse of the pipeline's own
/// `Launching …` log line.
fn launch_device_stream(
    plan: &DevicePlan,
    runner: &dyn ProcessRunner,
    cancel: &AtomicBool,
    on_line: &mut dyn FnMut(&str),
) -> Result<Option<LaunchedDevice>> {
    add_project_hooks(&plan.project_root, plan.device.platform, runner, on_line);
    let serial = plan.device.id.clone();
    match (plan.device.platform, plan.device.kind) {
        (Platform::Android, _) => android_run::spawn_session(
            runner,
            &plan.project_root,
            &plan.device,
            &plan.build,
            on_line,
            cancel,
        )
        .map(|launch| {
            launch.map(|l| LaunchedDevice {
                stream: l.stream,
                target: Some(TerminationTarget::Android {
                    serial,
                    package: l.package,
                }),
            })
        }),
        // A physical iOS device: no `devicectl` app-termination call is
        // implemented, so its stop stays stream-only.
        (Platform::Ios, Kind::PhysicalDevice) => ios_run::spawn_physical_session(
            runner,
            &plan.project_root,
            &plan.device,
            &plan.build,
            on_line,
            cancel,
        )
        .map(|launch| {
            launch.map(|l| LaunchedDevice {
                stream: l.stream,
                target: None,
            })
        }),
        (Platform::Ios, _) => ios_run::spawn_session(
            runner,
            &plan.project_root,
            &plan.device,
            &plan.build,
            on_line,
            cancel,
        )
        .map(|launch| {
            launch.map(|l| LaunchedDevice {
                stream: l.stream,
                target: Some(TerminationTarget::IosSimulator {
                    udid: serial,
                    bundle_id: l.bundle_id,
                }),
            })
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust_drive::process::FakeProcessRunner;
    use std::collections::HashMap;
    use std::path::Path;
    use std::time::Duration;
    use tokio::time::timeout;

    /// A generous ceiling so a genuinely wedged test still fails (rather than
    /// hanging the suite forever) while never flaking on thread-scheduling
    /// latency under a loaded `cargo test --workspace` run — a success returns
    /// the moment the event arrives, so this only bounds the failure path.
    const RECV_TIMEOUT: Duration = Duration::from_secs(30);

    /// A tighter bound for the "kill is *prompt*" assertion: even under load a
    /// killed fake stream (no real sleep) unblocks in well under this, proving
    /// `stop` didn't block on the process's own lifetime.
    const PROMPT_STOP: Duration = Duration::from_secs(10);

    fn plan(program: &str, args: &[&str]) -> LaunchPlan {
        LaunchPlan {
            program: program.to_string(),
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: PathBuf::from("."),
            env: Vec::new(),
        }
    }

    /// Receive the next event for `want_id`, ignoring events for other
    /// sessions, within [`RECV_TIMEOUT`].
    async fn next_for(rx: &mut Receiver<SessionEvent>, want_id: SessionId) -> SessionEvent {
        loop {
            let ev = timeout(RECV_TIMEOUT, rx.recv())
                .await
                .expect("timed out waiting for a session event")
                .expect("event channel closed unexpectedly");
            if ev.id == want_id {
                return ev;
            }
        }
    }

    /// Drain events for `want_id` until a terminal state, collecting every
    /// line seen and returning `(lines, terminal_state)`. Only sound when
    /// `want_id` is the *only* session on the channel — [`next_for`] discards
    /// other ids, so multi-session tests must use [`drain_all_to_terminal`]
    /// instead (which never throws another session's events away).
    async fn drain_to_terminal(
        rx: &mut Receiver<SessionEvent>,
        want_id: SessionId,
    ) -> (Vec<String>, SessionState) {
        let mut lines = Vec::new();
        loop {
            let ev = next_for(rx, want_id).await;
            match ev.kind {
                SessionEventKind::Lines(mut ls) => lines.append(&mut ls),
                SessionEventKind::Dropped(_) => {}
                SessionEventKind::Phase(_) => {}
                SessionEventKind::State(s) if s.is_terminal() => return (lines, s),
                SessionEventKind::State(_) => {}
            }
        }
    }

    /// Drain the single shared channel once, routing each event to its session
    /// by id, until *every* id in `ids` has reached a terminal state. Returns
    /// each session's collected lines + terminal state.
    ///
    /// The right tool when several sessions share one channel: a per-id drain
    /// ([`drain_to_terminal`]) would discard — and thereby lose — another
    /// session's terminal event while scanning for the first, wedging the
    /// second drain forever.
    async fn drain_all_to_terminal(
        rx: &mut Receiver<SessionEvent>,
        ids: &[SessionId],
    ) -> HashMap<SessionId, (Vec<String>, SessionState)> {
        let mut lines: HashMap<SessionId, Vec<String>> =
            ids.iter().map(|id| (*id, Vec::new())).collect();
        let mut terminals: HashMap<SessionId, SessionState> = HashMap::new();
        while terminals.len() < ids.len() {
            let ev = timeout(RECV_TIMEOUT, rx.recv())
                .await
                .expect("timed out waiting for a session event")
                .expect("event channel closed unexpectedly");
            match ev.kind {
                SessionEventKind::Lines(mut ls) => {
                    if let Some(v) = lines.get_mut(&ev.id) {
                        v.append(&mut ls);
                    }
                }
                SessionEventKind::Dropped(_) => {}
                SessionEventKind::Phase(_) => {}
                SessionEventKind::State(s) if s.is_terminal() => {
                    terminals.insert(ev.id, s);
                }
                SessionEventKind::State(_) => {}
            }
        }
        ids.iter()
            .map(|id| {
                (
                    *id,
                    (lines.remove(id).unwrap(), terminals.remove(id).unwrap()),
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn session_reaches_running_and_lines_arrive_in_order() {
        let runner = FakeProcessRunner::new().with_stream(
            "cargo run",
            [
                "   Compiling app v0.1.0",
                "    Finished dev",
                "     Running `target/debug/app`",
                "hello from the app",
            ],
            true,
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::new(runner));
        let id = sup.start_with_plan(plan("cargo", &["run"])).unwrap();

        // First event is always the initial Configuring state.
        assert_eq!(
            next_for(&mut rx, id).await.kind,
            SessionEventKind::State(SessionState::Configuring)
        );

        let (lines, terminal) = drain_to_terminal(&mut rx, id).await;
        assert_eq!(
            lines,
            vec![
                "   Compiling app v0.1.0".to_string(),
                "    Finished dev".to_string(),
                "     Running `target/debug/app`".to_string(),
                "hello from the app".to_string(),
            ]
        );
        assert_eq!(terminal, SessionState::Exited(true));
    }

    #[tokio::test]
    async fn state_machine_walks_the_build_phases() {
        let runner = FakeProcessRunner::new().with_stream(
            "gradlew run",
            [
                "Building `it.f0x.app`…",
                "Installing on Pixel 7…",
                "Launching it.f0x.app…",
            ],
            true,
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::new(runner));
        let id = sup.start_with_plan(plan("gradlew", &["run"])).unwrap();

        let mut states = Vec::new();
        loop {
            let ev = next_for(&mut rx, id).await;
            if let SessionEventKind::State(s) = ev.kind {
                let terminal = s.is_terminal();
                states.push(s);
                if terminal {
                    break;
                }
            }
        }
        assert_eq!(
            states,
            vec![
                SessionState::Configuring,
                SessionState::Building,
                SessionState::Installing,
                SessionState::Running,
                SessionState::Exited(true),
            ]
        );
    }

    /// [`feed_lines`] runs every line through [`phase_from_output_line`]
    /// while the (possibly mid-batch-advancing) state is
    /// `Building`/`Installing`, sending only the **latest** match found in
    /// the whole batch — two `Compiling` lines followed by a Gradle task
    /// line in one coalesced batch yields exactly one `Phase` event, the
    /// Gradle one. Uses the same deterministic full-buffer-then-drain shape
    /// as `a_buffered_burst_coalesces_into_one_lines_batch` (`wait()` before
    /// draining) rather than `Supervisor`/a fake stream's own timing, so the
    /// batch boundary is exact rather than a race.
    #[test]
    fn feed_lines_sends_only_the_latest_phase_match_per_batch() {
        let runner = FakeProcessRunner::new().with_stream(
            "cargo run",
            [
                "   Compiling frust-core v0.3.1",
                "   Compiling frust-widgets v0.3.1",
                "[gradle] > Task :app:assembleDebug",
            ],
            true,
        );
        let mut handle = runner
            .spawn_streaming("cargo", &["run"], None, &[])
            .expect("fake stream spawns");
        let lines = handle.lines.clone();
        handle.wait(); // fully buffer + close → one deterministic batch

        let (tx, mut rx) = mpsc::channel(SESSION_CHANNEL_CAP);
        let mut sender = SessionSender::new(tx, SessionId(0));
        let mut state = SessionState::Building;
        drain_receiver(&mut sender, &mut state, &lines).expect("receiver stays connected");
        drop(sender);

        let phases: Vec<PhaseLabel> = std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|ev| match ev.kind {
                SessionEventKind::Phase(p) => Some(p),
                _ => None,
            })
            .collect();
        assert_eq!(
            phases,
            vec![PhaseLabel::GradleTask(":app:assembleDebug".to_string())],
            "latest-wins: only the last matching line in the batch is reported"
        );
    }

    /// Once a batch's own lines carry the state past `Installing` (to
    /// `Running`), a later line in the *same* batch that happens to resemble
    /// a phase marker is never labeled — extraction stops exactly where the
    /// transient window ends, not at the batch boundary.
    #[test]
    fn feed_lines_stops_labeling_once_the_batch_advances_past_installing() {
        let runner = FakeProcessRunner::new().with_stream(
            "cargo run",
            [
                "     Running `target/debug/app`",
                // Deliberately shaped exactly like a real cargo `Compiling`
                // line — proving the *state* gate (not `phase_from_output_line`'s
                // own text matching) is what suppresses it here.
                "   Compiling late_dep v0.1.0",
            ],
            true,
        );
        let mut handle = runner
            .spawn_streaming("cargo", &["run"], None, &[])
            .expect("fake stream spawns");
        let lines = handle.lines.clone();
        handle.wait();

        let (tx, mut rx) = mpsc::channel(SESSION_CHANNEL_CAP);
        let mut sender = SessionSender::new(tx, SessionId(0));
        let mut state = SessionState::Building;
        drain_receiver(&mut sender, &mut state, &lines).expect("receiver stays connected");
        drop(sender);

        let phases: Vec<PhaseLabel> = std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|ev| match ev.kind {
                SessionEventKind::Phase(p) => Some(p),
                _ => None,
            })
            .collect();
        assert!(
            phases.is_empty(),
            "a post-Running line must never be mistaken for a build phase, got {phases:?}"
        );
    }

    #[tokio::test]
    async fn stop_kills_a_hung_session_promptly() {
        let runner =
            FakeProcessRunner::new().with_hanging_stream("cargo run", ["     Running `app`"]);
        let (mut sup, mut rx) = Supervisor::new(Arc::new(runner));
        let id = sup.start_with_plan(plan("cargo", &["run"])).unwrap();

        // Wait until the session is actually Running before stopping it.
        loop {
            let ev = next_for(&mut rx, id).await;
            if ev.kind == SessionEventKind::State(SessionState::Running) {
                break;
            }
        }

        let started = std::time::Instant::now();
        sup.stop(id);

        // The terminal state must be Killed, delivered well within the bound.
        let (_lines, terminal) = drain_to_terminal(&mut rx, id).await;
        assert_eq!(terminal, SessionState::Killed);
        assert!(
            started.elapsed() < PROMPT_STOP,
            "stop() should terminate a hung session promptly, took {:?}",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn concurrent_sessions_do_not_cross_streams() {
        let runner = FakeProcessRunner::new()
            .with_stream("cargo run", ["desktop-a", "     Running `a`"], true)
            .with_stream("adb logcat", ["device-b", "Launching b…"], true);
        let (mut sup, mut rx) = Supervisor::new(Arc::new(runner));

        let a = sup.start_with_plan(plan("cargo", &["run"])).unwrap();
        let b = sup.start_with_plan(plan("adb", &["logcat"])).unwrap();
        assert_ne!(a, b);

        let results = drain_all_to_terminal(&mut rx, &[a, b]).await;
        let (a_lines, a_term) = &results[&a];
        let (b_lines, b_term) = &results[&b];

        // Each session's lines belong only to it — no cross-contamination.
        assert_eq!(
            *a_lines,
            vec!["desktop-a".to_string(), "     Running `a`".to_string()]
        );
        assert_eq!(
            *b_lines,
            vec!["device-b".to_string(), "Launching b…".to_string()]
        );
        assert_eq!(*a_term, SessionState::Exited(true));
        assert_eq!(*b_term, SessionState::Exited(true));
    }

    #[tokio::test]
    async fn failed_exit_surfaces_as_unsuccessful() {
        let runner = FakeProcessRunner::new().with_stream("cargo run", ["boom"], false);
        let (mut sup, mut rx) = Supervisor::new(Arc::new(runner));
        let id = sup.start_with_plan(plan("cargo", &["run"])).unwrap();
        let (_lines, terminal) = drain_to_terminal(&mut rx, id).await;
        assert_eq!(terminal, SessionState::Exited(false));
    }

    #[tokio::test]
    async fn double_stop_is_a_noop() {
        let runner = FakeProcessRunner::new().with_hanging_stream("cargo run", Vec::<&str>::new());
        let (mut sup, mut rx) = Supervisor::new(Arc::new(runner));
        let id = sup.start_with_plan(plan("cargo", &["run"])).unwrap();

        sup.stop(id);
        let (_lines, terminal) = drain_to_terminal(&mut rx, id).await;
        assert_eq!(terminal, SessionState::Killed);
        // A second stop after the session already terminated must not panic.
        sup.stop(id);
    }

    #[tokio::test]
    async fn start_errors_on_unregistered_invocation() {
        let runner = FakeProcessRunner::new();
        let (mut sup, _rx) = Supervisor::new(Arc::new(runner));
        assert!(sup.start_with_plan(plan("cargo", &["run"])).is_err());
    }

    // ── Target dispatch ──────────────────────────────────────────────────────

    use frust_drive::build_info::{BuildInfo, BuildMode};
    use frust_drive::devices::{Device, Kind, Platform};

    fn desktop_spec(root: &str) -> SessionSpec {
        SessionSpec {
            project_root: PathBuf::from(root),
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

    /// `start` dispatches a desktop spec to the single-stream path; N specs →
    /// N concurrent sessions, each terminating independently.
    #[tokio::test]
    async fn start_launches_a_desktop_session_per_spec() {
        let runner = FakeProcessRunner::new()
            .with(RESOLVE_KEY, resolved())
            .with_stream(
                DEBUG_DESKTOP_RUN,
                ["   Compiling app", "     Running `app`", "hello"],
                true,
            );
        let (mut sup, mut rx) = Supervisor::new(Arc::new(runner));
        let a = sup.start(&desktop_spec("/tmp/a")).unwrap();
        let b = sup.start(&desktop_spec("/tmp/b")).unwrap();
        assert_ne!(a, b);

        let results = drain_all_to_terminal(&mut rx, &[a, b]).await;
        assert_eq!(results[&a].1, SessionState::Exited(true));
        assert_eq!(results[&b].1, SessionState::Exited(true));
        // Each session saw the run's lines (its own copy of the stream).
        assert!(results[&a].0.iter().any(|l| l == "hello"));
    }

    /// `start` dispatches a device spec to the multi-phase pipeline. With a
    /// project root that has no `frust.toml`, the drive pipeline errors at
    /// project detection — the device worker surfaces the error as a line and
    /// terminates `Exited(false)` (no real `adb`/env needed; the plumbing is
    /// what's under test).
    #[tokio::test]
    async fn start_device_surfaces_a_pipeline_error_as_a_line() {
        let device = Device {
            id: "emulator-5554".into(),
            name: "Pixel 7".into(),
            platform: Platform::Android,
            kind: Kind::Emulator,
            os_version: None,
            connection_state: None,
        };
        let spec = SessionSpec {
            project_root: PathBuf::from("/frust-tui-nonexistent-project-xyz"),
            target: DeviceTarget::Device(device),
            build: BuildInfo {
                mode: BuildMode::Debug,
                flavor: None,
                defines: HashMap::new(),
                build_name: None,
                build_number: None,
            },
        };
        let (mut sup, mut rx) = Supervisor::new(Arc::new(FakeProcessRunner::new()));
        let id = sup.start(&spec).unwrap();

        let (lines, terminal) = drain_to_terminal(&mut rx, id).await;
        assert_eq!(terminal, SessionState::Exited(false));
        assert!(
            lines.iter().any(|l| l.starts_with("error:")),
            "expected a surfaced pipeline error line, got {lines:?}"
        );
    }

    #[tokio::test]
    async fn stop_all_kills_every_session() {
        let runner = FakeProcessRunner::new()
            .with_hanging_stream("cargo run", Vec::<&str>::new())
            .with_hanging_stream("adb logcat", Vec::<&str>::new());
        let (mut sup, mut rx) = Supervisor::new(Arc::new(runner));
        let a = sup.start_with_plan(plan("cargo", &["run"])).unwrap();
        let b = sup.start_with_plan(plan("adb", &["logcat"])).unwrap();

        sup.stop_all();

        let results = drain_all_to_terminal(&mut rx, &[a, b]).await;
        assert_eq!(results[&a].1, SessionState::Killed);
        assert_eq!(results[&b].1, SessionState::Killed);
    }

    // ── Device-stop race (install+recheck under one lock) ───────────────────

    /// Spawn a hanging fake stream directly and hand back its [`StreamHandle`],
    /// the raw material for the install-race tests below.
    fn hanging_handle(key_cmd: &str, key_args: &[&str]) -> StreamHandle {
        let runner = FakeProcessRunner::new()
            .with_hanging_stream(invocation(key_cmd, key_args), ["streaming…"]);
        runner
            .spawn_streaming(key_cmd, key_args, None, &[])
            .expect("fake hanging stream spawns")
    }

    fn invocation(cmd: &str, args: &[&str]) -> String {
        std::iter::once(cmd)
            .chain(args.iter().copied())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// A [`DeviceControl`] over a throwaway fake runner and its own thread
    /// registry — for the tests below that only care about the stream half.
    fn stream_only_control() -> DeviceControl {
        DeviceControl::new(
            Arc::new(FakeProcessRunner::new()),
            Arc::new(Mutex::new(Vec::new())),
        )
    }

    /// The classic device-stop-race gap: a `stop` arrives *before* the logcat handle exists,
    /// so its kill finds an empty slot and sets only `cancel`. `install_logcat`
    /// must — under the same lock — observe `cancel` and kill the
    /// just-installed stream, so its drain sees EOF promptly instead of
    /// blocking forever. No second `stop` is needed.
    #[test]
    fn install_logcat_closes_the_stop_race_when_stop_arrives_first() {
        let handle = hanging_handle("adb", &["logcat"]);
        let control = stream_only_control();

        // stop races ahead of the stream: cancel set, empty slot, nothing killed.
        control.stop();
        assert!(control.cancel.load(Ordering::SeqCst));

        // Install under one continuous lock hold — it must kill on seeing cancel.
        let lines = control.install_logcat(handle);

        let (tx, _rx) = mpsc::channel(SESSION_CHANNEL_CAP);
        let mut sender = SessionSender::new(tx, SessionId(0));
        let mut state = SessionState::Running;
        let started = std::time::Instant::now();
        drain_receiver(&mut sender, &mut state, &lines).expect("receiver stays connected");
        assert!(
            started.elapsed() < PROMPT_STOP,
            "a stream killed by install_logcat must drain to EOF promptly, took {:?}",
            started.elapsed()
        );
    }

    /// The reverse ordering: install first (cancel still clear, stream left
    /// running), then `stop` kills the now-installed stream. Draining is prompt
    /// and the double path (install's recheck + stop's kill) never
    /// double-kills into a panic.
    #[test]
    fn stop_kills_a_stream_installed_before_it() {
        let handle = hanging_handle("adb", &["logcat"]);
        let control = Arc::new(stream_only_control());

        let lines = control.install_logcat(handle);
        assert!(!control.cancel.load(Ordering::SeqCst), "not cancelled yet");

        control.stop(); // now kills the installed stream

        let (tx, _rx) = mpsc::channel(SESSION_CHANNEL_CAP);
        let mut sender = SessionSender::new(tx, SessionId(0));
        let mut state = SessionState::Running;
        let started = std::time::Instant::now();
        drain_receiver(&mut sender, &mut state, &lines).expect("receiver stays connected");
        assert!(
            started.elapsed() < PROMPT_STOP,
            "a stopped stream must drain to EOF promptly, took {:?}",
            started.elapsed()
        );
    }

    // ── OS-level app termination on stop ────────────────────────────────────

    /// A [`FakeProcessRunner`] that additionally records every one-shot
    /// [`ProcessRunner::run`] invocation — how these tests observe the
    /// termination a stop dispatches, with no device anywhere.
    struct RecordingRunner {
        inner: FakeProcessRunner,
        runs: Mutex<Vec<String>>,
    }

    impl RecordingRunner {
        fn new() -> Self {
            Self::over(FakeProcessRunner::new())
        }

        /// Record on top of an already-scripted fake — how the liveness tests
        /// below both script `pidof` and count the probes it answered.
        fn over(inner: FakeProcessRunner) -> Self {
            Self {
                inner,
                runs: Mutex::new(Vec::new()),
            }
        }

        /// Every one-shot invocation made so far, in order.
        fn runs(&self) -> Vec<String> {
            self.runs.lock().unwrap_or_else(|p| p.into_inner()).clone()
        }
    }

    impl ProcessRunner for RecordingRunner {
        fn run(&self, cmd: &str, args: &[&str]) -> Result<frust_drive::process::Output> {
            self.runs
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(invocation(cmd, args));
            self.inner.run(cmd, args)
        }

        fn run_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&std::path::Path>,
            env: &[(&str, &str)],
            on_line: &mut dyn FnMut(&str),
        ) -> Result<frust_drive::process::Output> {
            self.inner.run_streaming(cmd, args, cwd, env, on_line)
        }

        fn spawn_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&std::path::Path>,
            env: &[(&str, &str)],
        ) -> Result<StreamHandle> {
            self.inner.spawn_streaming(cmd, args, cwd, env)
        }
    }

    /// A control over a recording runner, paired with the thread registry the
    /// termination it spawns registers on.
    fn recording_control(runner: &Arc<RecordingRunner>) -> (DeviceControl, TerminationThreads) {
        let threads: TerminationThreads = Arc::new(Mutex::new(Vec::new()));
        let control = DeviceControl::new(Arc::clone(runner) as _, Arc::clone(&threads));
        (control, threads)
    }

    /// Join every registered termination thread — the test-side counterpart of
    /// [`Supervisor::stop_all`]'s bounded join, deliberately *unbounded* so an
    /// assertion can never race a deadline (and never a sleep).
    fn join_all_terminations(threads: &TerminationThreads) {
        for handle in std::mem::take(&mut *lock_terminations(threads)) {
            handle.join().expect("termination thread joins");
        }
    }

    fn android_target() -> TerminationTarget {
        TerminationTarget::Android {
            serial: "emulator-5554".to_string(),
            package: "com.example.app".to_string(),
        }
    }

    fn ios_target() -> TerminationTarget {
        TerminationTarget::IosSimulator {
            udid: "AAAA-BBBB".to_string(),
            bundle_id: "dev.f0x.myapp".to_string(),
        }
    }

    /// Stopping an Android device session asks the OS to stop the app, not
    /// just the `logcat` view of it — the defect this whole path exists for.
    #[test]
    fn stopping_an_android_session_force_stops_the_app() {
        let runner = Arc::new(RecordingRunner::new());
        let (control, threads) = recording_control(&runner);

        control.install_termination(android_target());
        control.stop();
        join_all_terminations(&threads);

        assert_eq!(
            runner.runs(),
            vec!["adb -s emulator-5554 shell am force-stop com.example.app".to_string()]
        );
    }

    /// The same gap one platform over: killing the `simctl launch` console
    /// bridge leaves the app running inside the simulator, so a stop issues
    /// `simctl terminate`.
    #[test]
    fn stopping_an_ios_simulator_session_terminates_the_app() {
        let runner = Arc::new(RecordingRunner::new());
        let (control, threads) = recording_control(&runner);

        control.install_termination(ios_target());
        control.stop();
        join_all_terminations(&threads);

        assert_eq!(
            runner.runs(),
            vec!["xcrun simctl terminate AAAA-BBBB dev.f0x.myapp".to_string()]
        );
    }

    /// A session whose app was never named (a pipeline that never reached its
    /// launch, or a physical iOS device) stops exactly as before: no
    /// invention, no invocation, no error.
    #[test]
    fn a_session_with_no_known_app_terminates_nothing() {
        let runner = Arc::new(RecordingRunner::new());
        let (control, threads) = recording_control(&runner);

        control.stop();

        assert!(
            lock_terminations(&threads).is_empty(),
            "no termination thread is spawned without a target"
        );
        assert!(
            runner.runs().is_empty(),
            "an unknown app is never guessed at, got {:?}",
            runner.runs()
        );
    }

    /// The install-after-stop race: the target lands only *after* a stop
    /// already ran (its dispatch found an empty slot), so the install's own
    /// recheck under the same lock is what issues the termination.
    #[test]
    fn a_target_installed_after_a_stop_still_terminates_the_app() {
        let runner = Arc::new(RecordingRunner::new());
        let (control, threads) = recording_control(&runner);

        control.stop(); // races ahead of the launch: nothing to terminate yet
        assert!(runner.runs().is_empty(), "nothing known to terminate yet");

        control.install_termination(android_target());
        join_all_terminations(&threads);

        assert_eq!(
            runner.runs(),
            vec!["adb -s emulator-5554 shell am force-stop com.example.app".to_string()],
            "the install's recheck fires the termination a stop couldn't"
        );
    }

    /// `stop` stays idempotent with the termination in it: a double stop (and
    /// the install's own recheck path) issues exactly one force-stop.
    #[test]
    fn repeated_stops_terminate_the_app_once() {
        let runner = Arc::new(RecordingRunner::new());
        let (control, threads) = recording_control(&runner);

        control.install_termination(android_target());
        control.stop();
        control.stop();
        control.install_termination(android_target());
        join_all_terminations(&threads);

        assert_eq!(
            runner.runs().len(),
            1,
            "fired exactly once, {:?}",
            runner.runs()
        );
    }

    /// The tracked-join guarantee: [`Supervisor::stop_all`] (and therefore
    /// `Drop`) returns only once the termination threads its stops spawned
    /// have been joined — a detached force-stop can't be stranded by process
    /// exit. Asserted by observing the invocation *and* an emptied registry
    /// straight after `stop_all`, with no sleep anywhere.
    #[test]
    fn stop_all_joins_the_termination_threads_it_spawned() {
        let runner = Arc::new(RecordingRunner::new());
        let (mut sup, _rx) = Supervisor::new(Arc::clone(&runner) as _);
        // A device session's control, built exactly as `start_device` builds
        // it — over the supervisor's own runner and thread registry.
        let control = DeviceControl::new(Arc::clone(&sup.runner), Arc::clone(&sup.terminations));
        control.install_termination(android_target());
        control.stop();

        sup.stop_all();

        assert_eq!(
            runner.runs(),
            vec!["adb -s emulator-5554 shell am force-stop com.example.app".to_string()]
        );
        assert!(
            lock_terminations(&sup.terminations).is_empty(),
            "stop_all drains the registry it joined"
        );
    }

    // ── Android liveness probing ────────────────────────────────────────────

    /// A successful `pidof` answer: `pid` for a live app, `""` for a gone one.
    fn pidof(pid: &str) -> frust_drive::process::Output {
        frust_drive::process::Output {
            success: true,
            stdout: pid.to_string(),
            stderr: String::new(),
        }
    }

    const PIDOF_PROBE: &str = "adb -s emulator-5554 shell pidof com.example.app";

    /// A [`DeviceControl`] over `runner` whose prober ticks in milliseconds
    /// rather than [`LIVENESS_PROBE_INTERVAL`]'s seconds, so these tests
    /// exercise the real loop without waiting on a real clock.
    fn probing_control(
        runner: Arc<dyn ProcessRunner + Send + Sync>,
        interval: Duration,
    ) -> (Arc<DeviceControl>, TerminationThreads) {
        let threads: TerminationThreads = Arc::new(Mutex::new(Vec::new()));
        let mut control = DeviceControl::new(runner, Arc::clone(&threads));
        control.probe_interval = interval;
        (Arc::new(control), threads)
    }

    /// Spawn a fake stream that ends on its own (an iOS console bridge, which
    /// *does* exit with its app) and hand back its [`StreamHandle`].
    fn exiting_handle(key_cmd: &str, key_args: &[&str]) -> StreamHandle {
        let runner = FakeProcessRunner::new().with_stream(
            invocation(key_cmd, key_args),
            ["streaming…"],
            true,
        );
        runner
            .spawn_streaming(key_cmd, key_args, None, &[])
            .expect("fake stream spawns")
    }

    /// Every line a paused channel is holding.
    fn collected_lines(rx: &mut Receiver<SessionEvent>) -> Vec<String> {
        let mut lines = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            if let SessionEventKind::Lines(mut ls) = ev.kind {
                lines.append(&mut ls);
            }
        }
        lines
    }

    /// (a) The defect this whole path exists for: the app is force-stopped on
    /// the phone, `logcat` keeps running (a hanging stream — it never sees its
    /// pid die), and the workbench would otherwise show `Running` forever. Two
    /// empty `pidof` probes must end the session with the explanatory note and
    /// `Exited(false)`.
    #[test]
    fn an_app_that_dies_on_the_device_ends_the_session_with_a_note() {
        let runner = Arc::new(RecordingRunner::over(
            FakeProcessRunner::new().with(PIDOF_PROBE, pidof("")),
        ));
        let (control, threads) =
            probing_control(Arc::clone(&runner) as _, Duration::from_millis(5));

        let (tx, mut rx) = mpsc::channel(SESSION_CHANNEL_CAP);
        let mut sender = SessionSender::new(tx, SessionId(0));
        let mut state = SessionState::Running;
        let launched = LaunchedDevice {
            stream: hanging_handle("adb", &["logcat"]),
            target: Some(android_target()),
        };

        let started = Instant::now();
        let terminal = stream_device_session(&mut sender, &mut state, &control, launched)
            .expect("the receiver stays connected");
        assert_eq!(terminal, SessionState::Exited(false));
        assert!(
            started.elapsed() < PROMPT_STOP,
            "the prober must unblock a hanging logcat drain promptly, took {:?}",
            started.elapsed()
        );

        drop(sender);
        assert!(
            collected_lines(&mut rx).contains(&APP_GONE_NOTE.to_string()),
            "the note must reach the transcript before the terminal state"
        );
        join_all_terminations(&threads);

        let runs = runner.runs();
        assert!(
            runs.len() >= LIVENESS_STRIKES as usize,
            "it takes {LIVENESS_STRIKES} consecutive probes to declare the app gone, got {runs:?}"
        );
        assert!(
            runs.iter().all(|r| r == PIDOF_PROBE),
            "a prober only ever probes — no force-stop, no guessing, got {runs:?}"
        );
    }

    /// A runner whose `pidof` answers come from a script: entry *n* answers
    /// probe *n*, the last entry repeating forever. Anything that isn't a
    /// `pidof` (a stop's own force-stop) succeeds silently.
    struct ScriptedPidofRunner {
        answers: Vec<&'static str>,
        probes: Mutex<usize>,
    }

    impl ScriptedPidofRunner {
        fn new(answers: Vec<&'static str>) -> Self {
            Self {
                answers,
                probes: Mutex::new(0),
            }
        }

        fn probes(&self) -> usize {
            *self.probes.lock().unwrap_or_else(|p| p.into_inner())
        }
    }

    impl ProcessRunner for ScriptedPidofRunner {
        fn run(&self, _cmd: &str, args: &[&str]) -> Result<frust_drive::process::Output> {
            if !args.contains(&"pidof") {
                return Ok(pidof(""));
            }
            let mut probes = self.probes.lock().unwrap_or_else(|p| p.into_inner());
            let answer = self.answers[(*probes).min(self.answers.len() - 1)];
            *probes += 1;
            Ok(pidof(answer))
        }

        fn run_streaming(
            &self,
            _cmd: &str,
            _args: &[&str],
            _cwd: Option<&std::path::Path>,
            _env: &[(&str, &str)],
            _on_line: &mut dyn FnMut(&str),
        ) -> Result<frust_drive::process::Output> {
            unreachable!("the prober never streams")
        }

        fn spawn_streaming(
            &self,
            _cmd: &str,
            _args: &[&str],
            _cwd: Option<&std::path::Path>,
            _env: &[(&str, &str)],
        ) -> Result<StreamHandle> {
            unreachable!("the prober never streams")
        }
    }

    /// Poll `ready` until it holds, failing (rather than hanging the suite) at
    /// [`PROMPT_STOP`] — lets a test wait on a prober's own progress instead
    /// of a fixed sleep.
    fn wait_until(what: &str, ready: impl Fn() -> bool) {
        let deadline = Instant::now() + PROMPT_STOP;
        while !ready() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// (b) One empty probe is a hiccup, not a death: with the very next probe
    /// reporting a pid again, the strike counter resets and the session is
    /// never declared gone — the reason [`LIVENESS_STRIKES`] is 2.
    #[test]
    fn a_single_empty_probe_does_not_end_the_session() {
        let runner = Arc::new(ScriptedPidofRunner::new(vec!["", "4242"]));
        let (control, threads) =
            probing_control(Arc::clone(&runner) as _, Duration::from_millis(2));

        control.install_termination(android_target());
        let _lines = control.install_logcat(hanging_handle("adb", &["logcat"]));
        spawn_liveness_prober(&control);

        // Well past the strike window: the first answer was empty, every
        // later one is a live pid.
        wait_until("the prober to answer several probes", || {
            runner.probes() >= 4
        });
        assert!(
            !control.app_gone.load(Ordering::SeqCst),
            "a lone empty probe must never declare the app gone"
        );

        control.stop();
        join_all_terminations(&threads);
        assert!(!control.app_gone.load(Ordering::SeqCst));
    }

    /// A runner whose `pidof` parks until the test releases it — the way to
    /// land a `stop` *while* a probe is in flight, with no sleep-based guess
    /// at the timing. Non-`pidof` calls (the stop's own force-stop) pass
    /// straight through.
    struct GatedPidofRunner {
        entered: std::sync::mpsc::Sender<()>,
        release: Mutex<std::sync::mpsc::Receiver<()>>,
    }

    impl ProcessRunner for GatedPidofRunner {
        fn run(&self, _cmd: &str, args: &[&str]) -> Result<frust_drive::process::Output> {
            if !args.contains(&"pidof") {
                return Ok(pidof(""));
            }
            let _ = self.entered.send(());
            let _ = self
                .release
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .recv();
            Ok(pidof(""))
        }

        fn run_streaming(
            &self,
            _cmd: &str,
            _args: &[&str],
            _cwd: Option<&std::path::Path>,
            _env: &[(&str, &str)],
            _on_line: &mut dyn FnMut(&str),
        ) -> Result<frust_drive::process::Output> {
            unreachable!("the prober never streams")
        }

        fn spawn_streaming(
            &self,
            _cmd: &str,
            _args: &[&str],
            _cwd: Option<&std::path::Path>,
            _env: &[(&str, &str)],
        ) -> Result<StreamHandle> {
            unreachable!("the prober never streams")
        }
    }

    /// (c) A user stop landing while a probe is in flight: both paths race for
    /// the same [`StreamHandle`] and the same ending, and the session must
    /// still produce exactly one terminal state — `Killed`, because the user
    /// asked — with no double-kill panic and no "the app died" note.
    #[test]
    fn a_stop_racing_the_prober_yields_one_killed_terminal() {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let runner = Arc::new(GatedPidofRunner {
            entered: entered_tx,
            release: Mutex::new(release_rx),
        });
        // A zero interval: the prober probes at once, so it is parked inside
        // `pidof` when the stop lands.
        let (control, threads) = probing_control(Arc::clone(&runner) as _, Duration::ZERO);

        let (tx, mut rx) = mpsc::channel(SESSION_CHANNEL_CAP);
        let mut sender = SessionSender::new(tx, SessionId(3));
        let launched = LaunchedDevice {
            stream: hanging_handle("adb", &["logcat"]),
            target: Some(android_target()),
        };

        let worker = {
            let control = Arc::clone(&control);
            thread::spawn(move || {
                let mut state = SessionState::Running;
                let terminal = stream_device_session(&mut sender, &mut state, &control, launched);
                // Dropped here so the test can drain the channel afterwards.
                drop(sender);
                terminal
            })
        };

        entered_rx
            .recv_timeout(PROMPT_STOP)
            .expect("the prober reaches its first probe");
        control.stop(); // kills the stream out from under the parked prober
        let _ = release_tx.send(()); // … which now finds no process either

        let terminal = worker.join().expect("no panic in the streaming half");
        assert_eq!(terminal, Some(SessionState::Killed));
        assert!(
            !collected_lines(&mut rx).contains(&APP_GONE_NOTE.to_string()),
            "a stopped session was not abandoned by its app"
        );
        join_all_terminations(&threads);
    }

    /// (d) The prober is tracked, not detached: [`Supervisor::stop_all`] (and
    /// therefore `Drop`) joins it, so quitting the workbench can't leave a
    /// thread probing a device.
    #[test]
    fn stop_all_joins_the_liveness_prober() {
        let runner = Arc::new(RecordingRunner::over(
            FakeProcessRunner::new().with(PIDOF_PROBE, pidof("4242\n")),
        ));
        let (mut sup, _rx) = Supervisor::new(Arc::clone(&runner) as _);
        // Built exactly as `start_device` builds it — over the supervisor's own
        // runner and thread registry — but ticking in milliseconds.
        let mut control =
            DeviceControl::new(Arc::clone(&sup.runner), Arc::clone(&sup.terminations));
        control.probe_interval = Duration::from_millis(5);
        let control = Arc::new(control);
        control.install_termination(android_target());
        let _lines = control.install_logcat(hanging_handle("adb", &["logcat"]));
        spawn_liveness_prober(&control);
        assert_eq!(
            lock_terminations(&sup.terminations).len(),
            1,
            "the prober registers itself for the supervisor's join"
        );

        control.stop(); // cancel: the prober exits at its next tick
        let started = Instant::now();
        sup.stop_all();

        assert!(
            lock_terminations(&sup.terminations).is_empty(),
            "stop_all drains the registry it joined"
        );
        assert!(
            started.elapsed() < TERMINATION_JOIN_DEADLINE,
            "the prober was joined, not detached at the deadline (took {:?})",
            started.elapsed()
        );
    }

    /// (e) Only Android gets a prober. An iOS simulator session's console
    /// bridge exits with its app (so its drain already sees EOF) and a
    /// physical iOS device has no verified probe at all — neither may run a
    /// single `pidof`, and neither spawns a thread.
    #[test]
    fn a_non_android_session_never_probes() {
        for target in [Some(ios_target()), None] {
            let runner = Arc::new(RecordingRunner::new());
            let (control, threads) =
                probing_control(Arc::clone(&runner) as _, Duration::from_millis(1));

            let (tx, mut rx) = mpsc::channel(SESSION_CHANNEL_CAP);
            let mut sender = SessionSender::new(tx, SessionId(4));
            let mut state = SessionState::Running;
            let launched = LaunchedDevice {
                stream: exiting_handle("xcrun", &["simctl", "launch"]),
                target: target.clone(),
            };

            let terminal = stream_device_session(&mut sender, &mut state, &control, launched)
                .expect("the receiver stays connected");
            assert_eq!(terminal, SessionState::Exited(true), "target {target:?}");

            drop(sender);
            assert!(!collected_lines(&mut rx).contains(&APP_GONE_NOTE.to_string()));
            assert!(
                runner.runs().is_empty(),
                "no `pidof` for a non-Android session, got {:?}",
                runner.runs()
            );
            assert!(
                lock_terminations(&threads).is_empty(),
                "no prober thread is spawned for a non-Android session"
            );
        }
    }

    // ── Batch coalescing + bounded-channel overflow ──────────────────────────

    /// A burst of buffered lines drains into exactly ONE coalesced
    /// [`SessionEventKind::Lines`] batch — the whole point of the recv-then-
    /// try_recv coalescing loop. Deterministic: `wait` joins the fake
    /// producer, so every line is buffered (and the stream closed) before the
    /// drain begins.
    #[test]
    fn a_buffered_burst_coalesces_into_one_lines_batch() {
        let runner = FakeProcessRunner::new().with_stream(
            "cargo run",
            ["   Compiling app", "     Running `app`", "hello", "world"],
            true,
        );
        let mut handle = runner
            .spawn_streaming("cargo", &["run"], None, &[])
            .expect("fake stream spawns");
        let lines = handle.lines.clone();
        handle.wait(); // all lines pushed + buffer closed → a fully-buffered burst

        let (tx, mut rx) = mpsc::channel(SESSION_CHANNEL_CAP);
        let mut sender = SessionSender::new(tx, SessionId(0));
        let mut state = SessionState::Configuring;
        drain_receiver(&mut sender, &mut state, &lines).expect("receiver stays connected");
        drop(sender);

        let mut batches: Vec<Vec<String>> = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            if let SessionEventKind::Lines(ls) = ev.kind {
                batches.push(ls);
            }
        }
        assert_eq!(
            batches.len(),
            1,
            "a fully-buffered burst coalesces into one batch, got {batches:?}"
        );
        assert_eq!(
            batches[0],
            vec![
                "   Compiling app".to_string(),
                "     Running `app`".to_string(),
                "hello".to_string(),
                "world".to_string(),
            ]
        );
    }

    /// Overflow policy: with the consumer paused, a full bounded channel drops
    /// the newest batches (never blocking the sender) and counts their lines;
    /// the cumulative count surfaces as a [`SessionEventKind::Dropped`] the
    /// moment there is room again. This is the drain thread's non-blocking
    /// guarantee (Drop's join stays prompt) exercised at the send primitive.
    #[test]
    fn a_full_channel_drops_newest_batches_and_counts_them() {
        // A tiny channel so we can fill it deterministically; consumer paused.
        let (tx, mut rx) = mpsc::channel(2);
        let mut sender = SessionSender::new(tx, SessionId(7));

        // Fill both slots with the two oldest batches.
        sender.send_lines(vec!["a".into()]).expect("connected");
        sender.send_lines(vec!["b".into()]).expect("connected");

        // Full now: the newest batches are dropped, their lines counted — and
        // crucially each call RETURNS (never blocks).
        sender
            .send_lines(vec!["c1".into(), "c2".into()])
            .expect("connected");
        sender.send_lines(vec!["d".into()]).expect("connected");
        assert_eq!(sender.dropped, 3, "c1, c2, d were dropped while full");

        // Drop-newest, not drop-oldest: the two oldest batches survived.
        let first = rx.try_recv().expect("a batch is queued");
        assert_eq!(first.kind, SessionEventKind::Lines(vec!["a".into()]));

        // With room again, the next send flushes the cumulative dropped count.
        sender.send_lines(Vec::new()).expect("connected");
        let mut dropped_seen = None;
        while let Ok(ev) = rx.try_recv() {
            if let SessionEventKind::Dropped(n) = ev.kind {
                dropped_seen = Some(n);
            }
        }
        assert_eq!(
            dropped_seen,
            Some(3),
            "the cumulative dropped count surfaces once the channel has room"
        );
    }

    /// A closed receiver (engine gone) turns every send into the `Err(())`
    /// "stop draining" signal — the drain loops bail rather than spin.
    #[test]
    fn sends_report_the_receiver_going_away() {
        let (tx, rx) = mpsc::channel(SESSION_CHANNEL_CAP);
        let mut sender = SessionSender::new(tx, SessionId(1));
        drop(rx);
        assert_eq!(sender.send_lines(vec!["x".into()]), Err(()));
        assert_eq!(sender.send_state(SessionState::Running), Err(()));
    }

    // ── Terminal-state delivery guarantee ────────────────────────────────────

    /// The core delivery guarantee: a terminal state emitted into a **full** channel
    /// is *not* dropped (unlike a `Lines` batch) — the drain thread's bounded
    /// blocking send retries until the consumer drains a slot, and the terminal
    /// state then reaches the engine. This is what stops a dead session from
    /// displaying "Running" forever after a full-channel overflow.
    #[test]
    fn a_terminal_state_is_delivered_once_a_full_channel_drains() {
        let (tx, mut rx) = mpsc::channel(2);
        let mut sender = SessionSender::new(tx, SessionId(9));
        // Fill both slots so the terminal send below finds the channel full.
        sender.send_lines(vec!["a".into()]).expect("connected");
        sender.send_lines(vec!["b".into()]).expect("connected");

        // The terminal send blocks (bounded) while full; run it on its own
        // thread so this thread can make room, mirroring the real drain thread
        // vs. engine split.
        let worker = thread::spawn(move || sender.send_terminal_state(SessionState::Killed));

        // Let the sender hit the full channel and begin retrying.
        thread::sleep(Duration::from_millis(20));

        // Drain the two buffered batches — now there is room.
        assert!(matches!(
            rx.try_recv().expect("first batch queued").kind,
            SessionEventKind::Lines(_)
        ));
        assert!(matches!(
            rx.try_recv().expect("second batch queued").kind,
            SessionEventKind::Lines(_)
        ));

        // The terminal state slips in and reaches us — never lost to overflow.
        let ev = rx.blocking_recv().expect("terminal delivered");
        assert_eq!(ev.kind, SessionEventKind::State(SessionState::Killed));
        worker.join().expect("terminal-send thread joins");
    }

    /// The other half of the guarantee: a terminal send against a receiver that stays
    /// alive but never drains must still **return** (within a small multiple of
    /// its timeout), proving it can't wedge [`Supervisor`]'s `Drop` join. Uses
    /// a short per-sender timeout so the wedged path is exercised quickly.
    #[test]
    fn a_terminal_state_send_is_bounded_against_a_wedged_consumer() {
        // `_rx` stays alive (so `try_send` sees Full, not Closed) but is never
        // drained — the wedged-but-alive consumer.
        let (tx, _rx) = mpsc::channel(2);
        let mut sender = SessionSender::new(tx, SessionId(9));
        sender.terminal_timeout = Duration::from_millis(150);
        sender.send_lines(vec!["a".into()]).expect("connected");
        sender.send_lines(vec!["b".into()]).expect("connected"); // full, stays full

        let started = Instant::now();
        sender.send_terminal_state(SessionState::Exited(false));
        let elapsed = started.elapsed();

        // It retried up to (roughly) the timeout, then gave up …
        assert!(
            elapsed >= Duration::from_millis(150),
            "a wedged terminal send should retry up to its timeout, took {elapsed:?}"
        );
        // … and crucially it RETURNED — a wedged consumer never blocks the
        // drain thread (and thus Drop's join) past the bound.
        assert!(
            elapsed < PROMPT_STOP,
            "a wedged consumer must not block the terminal send past the bound, took {elapsed:?}"
        );
    }

    /// A dropped receiver short-circuits the bounded retry immediately: a
    /// terminal send never spends its timeout budget when there is nothing to
    /// deliver to (engine gone), keeping Drop's join prompt in the common
    /// shutdown case.
    #[test]
    fn a_terminal_state_send_returns_at_once_when_the_receiver_is_gone() {
        let (tx, rx) = mpsc::channel(2);
        let mut sender = SessionSender::new(tx, SessionId(9));
        // A generous timeout that we must NOT spend, since the receiver is gone.
        sender.terminal_timeout = Duration::from_secs(30);
        drop(rx);

        let started = Instant::now();
        sender.send_terminal_state(SessionState::Killed);
        assert!(
            started.elapsed() < PROMPT_STOP,
            "a closed receiver must short-circuit the terminal send, took {:?}",
            started.elapsed()
        );
    }

    // ── Desktop dependency-graph resolve, off the calling thread ────────────

    /// The prefix every Debug/Profile desktop resolve's argv starts with; the
    /// fake runner matches it as a prefix, whatever the feature list.
    const RESOLVE_KEY: &str = "cargo metadata --format-version 1";

    /// The `cargo run` a Debug desktop spec rooted anywhere without a
    /// manifest resolves to.
    const DEBUG_DESKTOP_RUN: &str =
        "cargo run --features frust/perf-trace --features frust/devtools";

    /// A successful `cargo metadata` reply.
    fn resolved() -> frust_drive::process::Output {
        frust_drive::process::Output {
            success: true,
            stdout: "{}".to_string(),
            stderr: String::new(),
        }
    }

    /// A [`FakeProcessRunner`] whose `cargo metadata` resolve can be held
    /// until the test releases it, and which records every invocation in
    /// order (`stream <key>` for a blocking streamed call, `spawn <key>` for a
    /// supervised child) plus the name of the thread each resolve ran on.
    struct GatedRunner {
        inner: FakeProcessRunner,
        calls: Mutex<Vec<String>>,
        resolve_threads: Mutex<Vec<String>>,
        /// Replies to successive resolves, in order; once empty, `inner`
        /// answers.
        resolve_replies: Mutex<std::collections::VecDeque<frust_drive::process::Output>>,
        /// Signalled as each resolve begins.
        entered: Mutex<std::sync::mpsc::Sender<()>>,
        /// When present, each resolve blocks on it until the test sends.
        release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    }

    /// The test's side of a [`GatedRunner`]'s gate.
    struct Gate {
        entered: std::sync::mpsc::Receiver<()>,
        release: std::sync::mpsc::Sender<()>,
    }

    impl Gate {
        /// Block until the resolve has begun on the session's thread.
        fn await_resolve(&self) {
            self.entered
                .recv_timeout(RECV_TIMEOUT)
                .expect("the resolve never began");
        }

        fn open(&self) {
            let _ = self.release.send(());
        }
    }

    impl GatedRunner {
        /// A runner whose resolves block until [`Gate::open`].
        fn gated(inner: FakeProcessRunner) -> (Arc<Self>, Gate) {
            let (entered_tx, entered) = std::sync::mpsc::channel();
            let (release, release_rx) = std::sync::mpsc::channel();
            let runner = Self {
                inner,
                calls: Mutex::new(Vec::new()),
                resolve_threads: Mutex::new(Vec::new()),
                resolve_replies: Mutex::new(std::collections::VecDeque::new()),
                entered: Mutex::new(entered_tx),
                release: Mutex::new(Some(release_rx)),
            };
            (Arc::new(runner), Gate { entered, release })
        }

        /// A runner whose resolves answer at once.
        fn open(inner: FakeProcessRunner) -> Arc<Self> {
            let (runner, _gate) = Self::gated(inner);
            *runner.release.lock().unwrap() = None;
            runner
        }

        fn with_resolve_replies(
            self: Arc<Self>,
            replies: Vec<frust_drive::process::Output>,
        ) -> Arc<Self> {
            self.resolve_replies.lock().unwrap().extend(replies);
            self
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }

        fn resolve_threads(&self) -> Vec<String> {
            self.resolve_threads.lock().unwrap().clone()
        }
    }

    impl ProcessRunner for GatedRunner {
        fn run(&self, cmd: &str, args: &[&str]) -> Result<frust_drive::process::Output> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("run {}", invocation(cmd, args)));
            self.inner.run(cmd, args)
        }

        fn run_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&std::path::Path>,
            env: &[(&str, &str)],
            on_line: &mut dyn FnMut(&str),
        ) -> Result<frust_drive::process::Output> {
            let key = invocation(cmd, args);
            self.calls.lock().unwrap().push(format!("stream {key}"));
            if key.starts_with(RESOLVE_KEY) {
                self.resolve_threads
                    .lock()
                    .unwrap()
                    .push(thread::current().name().unwrap_or_default().to_string());
                let _ = self.entered.lock().unwrap().send(());
                if let Some(release) = self.release.lock().unwrap().as_ref() {
                    // Bounded, so a regression that resolves on the calling
                    // thread fails the test instead of hanging the suite.
                    release
                        .recv_timeout(RECV_TIMEOUT)
                        .map_err(|_| anyhow::anyhow!("the gate was never opened"))?;
                }
                if let Some(reply) = self.resolve_replies.lock().unwrap().pop_front() {
                    return Ok(reply);
                }
            }
            self.inner.run_streaming(cmd, args, cwd, env, on_line)
        }

        fn spawn_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&std::path::Path>,
            env: &[(&str, &str)],
        ) -> Result<StreamHandle> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("spawn {}", invocation(cmd, args)));
            self.inner.spawn_streaming(cmd, args, cwd, env)
        }
    }

    fn desktop_spec_in(mode: BuildMode) -> SessionSpec {
        let mut spec = desktop_spec("/tmp/frust-tui-preflight-app");
        spec.build.mode = mode;
        spec
    }

    /// Every event for `id`, in order, through its terminal state.
    async fn events_to_terminal(
        rx: &mut Receiver<SessionEvent>,
        id: SessionId,
    ) -> Vec<SessionEventKind> {
        let mut events = Vec::new();
        loop {
            let kind = next_for(rx, id).await.kind;
            let done = matches!(&kind, SessionEventKind::State(s) if s.is_terminal());
            events.push(kind);
            if done {
                return events;
            }
        }
    }

    fn lines_of(events: &[SessionEventKind]) -> Vec<String> {
        events
            .iter()
            .filter_map(|kind| match kind {
                SessionEventKind::Lines(lines) => Some(lines.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }

    /// A Debug desktop `start` returns while the resolve is still blocked —
    /// it runs on the session's own thread, never the caller's — and the
    /// resolve runs once, under the plan's features, before `cargo run`.
    #[tokio::test]
    async fn a_debug_desktop_start_returns_before_the_resolve_and_resolves_once_first() {
        let (runner, gate) = GatedRunner::gated(
            FakeProcessRunner::new()
                .with(RESOLVE_KEY, resolved())
                .with_stream(DEBUG_DESKTOP_RUN, ["hello"], true),
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&desktop_spec_in(BuildMode::Debug)).unwrap();

        // `start` has returned and the resolve is underway but held: nothing
        // has been spawned yet.
        gate.await_resolve();
        assert!(
            runner
                .calls()
                .iter()
                .all(|call| !call.starts_with("spawn ")),
            "{:?}",
            runner.calls()
        );
        gate.open();

        let events = events_to_terminal(&mut rx, id).await;
        assert_eq!(
            events.first(),
            Some(&SessionEventKind::State(SessionState::Configuring))
        );
        assert_eq!(
            events.last(),
            Some(&SessionEventKind::State(SessionState::Exited(true)))
        );
        assert!(lines_of(&events).contains(&"hello".to_string()));
        assert_eq!(
            runner.calls(),
            vec![
                format!(
                    "stream {RESOLVE_KEY} --manifest-path {} \
                     --features frust/perf-trace --features frust/devtools",
                    std::path::Path::new("/tmp/frust-tui-preflight-app")
                        .join("Cargo.toml")
                        .display()
                ),
                format!("spawn {DEBUG_DESKTOP_RUN}"),
            ]
        );
        assert_eq!(
            runner.resolve_threads(),
            vec![format!("frust-tui-session-{}", id.0)]
        );
    }

    /// A Profile desktop session resolves under its own feature list, too.
    #[tokio::test]
    async fn a_profile_desktop_session_resolves_before_cargo_run() {
        let run =
            "cargo run --profile profile --features frust/perf-trace --features frust/devtools";
        let runner = GatedRunner::open(
            FakeProcessRunner::new()
                .with(RESOLVE_KEY, resolved())
                .with_stream(run, Vec::<&str>::new(), true),
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&desktop_spec_in(BuildMode::Profile)).unwrap();

        let (_lines, terminal) = drain_to_terminal(&mut rx, id).await;
        assert_eq!(terminal, SessionState::Exited(true));
        let calls = runner.calls();
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert!(
            calls[0].starts_with(&format!("stream {RESOLVE_KEY} ")),
            "{calls:?}"
        );
        assert!(
            calls[0].ends_with("--features frust/perf-trace --features frust/devtools"),
            "{calls:?}"
        );
        assert_eq!(calls[1], format!("spawn {run}"));
    }

    /// A refresh of stale index entries is announced in the session tab as an
    /// ordinary line batch, and the build then runs.
    #[tokio::test]
    async fn a_refreshed_resolve_announces_itself_as_a_session_line() {
        let stale = frust_drive::process::Output {
            success: false,
            stdout: String::new(),
            stderr: "error: failed to select a version for the requirement \
                     `frust-devtools = \"^0.6.4\"`"
                .to_string(),
        };
        let runner = GatedRunner::open(
            FakeProcessRunner::new()
                .with("cargo add", resolved())
                .with_stream(DEBUG_DESKTOP_RUN, ["hello"], true),
        )
        .with_resolve_replies(vec![stale, resolved()]);
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&desktop_spec_in(BuildMode::Debug)).unwrap();

        let events = events_to_terminal(&mut rx, id).await;
        let first_batch = events.iter().find_map(|kind| match kind {
            SessionEventKind::Lines(lines) => Some(lines.clone()),
            _ => None,
        });
        let first_batch = first_batch.expect("a refresh line batch");
        assert_eq!(first_batch.len(), 1, "{first_batch:?}");
        assert!(
            first_batch[0].starts_with("refreshed stale crates.io index entries for "),
            "{first_batch:?}"
        );
        assert_eq!(
            events.last(),
            Some(&SessionEventKind::State(SessionState::Exited(true)))
        );
        assert_eq!(
            runner
                .calls()
                .iter()
                .filter(|call| call.starts_with("spawn "))
                .count(),
            1
        );
    }

    /// A graph that does not resolve ends the session with cargo's text as
    /// session lines and `Exited(false)`; `cargo run` is never spawned.
    #[tokio::test]
    async fn a_failed_resolve_surfaces_its_text_and_never_spawns_cargo_run() {
        let runner = GatedRunner::open(
            FakeProcessRunner::new()
                .with(
                    RESOLVE_KEY,
                    frust_drive::process::Output {
                        success: false,
                        stdout: String::new(),
                        stderr: "error: the graph does not resolve\n  caused by: nothing"
                            .to_string(),
                    },
                )
                .with_stream(DEBUG_DESKTOP_RUN, ["hello"], true),
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&desktop_spec_in(BuildMode::Debug)).unwrap();

        let (lines, terminal) = drain_to_terminal(&mut rx, id).await;
        assert_eq!(terminal, SessionState::Exited(false));
        assert_eq!(
            lines,
            vec!["error: the graph does not resolve", "  caused by: nothing"]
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

    /// A `cargo run` that cannot be spawned once the graph resolves reaches
    /// the session tab as an error line and `Exited(false)` — `start` itself
    /// already returned.
    #[tokio::test]
    async fn a_spawn_failure_after_the_resolve_surfaces_as_a_session_line() {
        let runner = GatedRunner::open(FakeProcessRunner::new().with(RESOLVE_KEY, resolved()));
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&desktop_spec_in(BuildMode::Debug)).unwrap();

        let (lines, terminal) = drain_to_terminal(&mut rx, id).await;
        assert_eq!(terminal, SessionState::Exited(false));
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("error: failed to start session `cargo`")),
            "{lines:?}"
        );
    }

    /// A stop during the resolve ends the session `Killed`, and `cargo run`
    /// is never spawned once the resolve returns — no orphaned child.
    #[tokio::test]
    async fn a_stop_during_the_resolve_ends_killed_and_never_spawns_cargo_run() {
        let (runner, gate) = GatedRunner::gated(
            FakeProcessRunner::new()
                .with(RESOLVE_KEY, resolved())
                .with_hanging_stream(DEBUG_DESKTOP_RUN, Vec::<&str>::new()),
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&desktop_spec_in(BuildMode::Debug)).unwrap();

        gate.await_resolve();
        sup.stop(id);
        gate.open();

        let (_lines, terminal) = drain_to_terminal(&mut rx, id).await;
        assert_eq!(terminal, SessionState::Killed);
        assert!(
            runner
                .calls()
                .iter()
                .all(|call| !call.starts_with("spawn ")),
            "{:?}",
            runner.calls()
        );
    }

    /// A stop during a resolve that then fails still reports the stop.
    #[tokio::test]
    async fn a_stop_during_a_failing_resolve_still_ends_killed() {
        let (runner, gate) = GatedRunner::gated(FakeProcessRunner::new().with(
            RESOLVE_KEY,
            frust_drive::process::Output {
                success: false,
                stdout: String::new(),
                stderr: "error: the graph does not resolve".to_string(),
            },
        ));
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&desktop_spec_in(BuildMode::Debug)).unwrap();

        gate.await_resolve();
        sup.stop(id);
        gate.open();

        let (lines, terminal) = drain_to_terminal(&mut rx, id).await;
        assert_eq!(terminal, SessionState::Killed);
        assert!(lines.is_empty(), "{lines:?}");
    }

    /// A stop after the spawn kills the running child exactly as a desktop
    /// session spawned up front is killed.
    #[tokio::test]
    async fn a_stop_after_the_spawn_kills_the_child() {
        let runner = GatedRunner::open(
            FakeProcessRunner::new()
                .with(RESOLVE_KEY, resolved())
                .with_hanging_stream(DEBUG_DESKTOP_RUN, ["running"]),
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&desktop_spec_in(BuildMode::Debug)).unwrap();

        // The child's first line proves it was spawned and is being drained.
        loop {
            if let SessionEventKind::Lines(lines) = next_for(&mut rx, id).await.kind
                && lines.iter().any(|l| l == "running")
            {
                break;
            }
        }
        let started = Instant::now();
        sup.stop(id);
        let (_lines, terminal) = drain_to_terminal(&mut rx, id).await;
        assert_eq!(terminal, SessionState::Killed);
        assert!(started.elapsed() < PROMPT_STOP);
    }

    /// Quitting during a resolve (`stop_all`, then the supervisor's drop)
    /// joins the session thread like any other: the drop waits for the
    /// uninterruptible resolve, which then spawns nothing.
    #[tokio::test]
    async fn quitting_during_the_resolve_joins_without_spawning() {
        let (runner, gate) = GatedRunner::gated(
            FakeProcessRunner::new()
                .with(RESOLVE_KEY, resolved())
                .with_hanging_stream(DEBUG_DESKTOP_RUN, Vec::<&str>::new()),
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&desktop_spec_in(BuildMode::Debug)).unwrap();
        gate.await_resolve();

        // Stopped before the gate opens, so the resolve returns into a
        // stopped session; the drop then joins the thread.
        sup.stop_all();
        let dropper = thread::spawn(move || drop(sup));
        gate.open();
        let (_lines, terminal) = drain_to_terminal(&mut rx, id).await;
        assert_eq!(terminal, SessionState::Killed);
        dropper.join().expect("the drop joins the session thread");
        assert!(
            runner
                .calls()
                .iter()
                .all(|call| !call.starts_with("spawn ")),
            "{:?}",
            runner.calls()
        );
    }

    /// A Release desktop session resolves nothing and spawns at once.
    #[tokio::test]
    async fn a_release_desktop_session_never_resolves() {
        let run = "cargo run --release --features lean";
        let runner =
            GatedRunner::open(FakeProcessRunner::new().with_stream(run, Vec::<&str>::new(), true));
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&desktop_spec_in(BuildMode::Release)).unwrap();
        // Spawned synchronously, before `start` returned.
        assert_eq!(runner.calls(), vec![format!("spawn {run}")]);

        let (_lines, terminal) = drain_to_terminal(&mut rx, id).await;
        assert_eq!(terminal, SessionState::Exited(true));
        assert_eq!(runner.calls(), vec![format!("spawn {run}")]);
    }

    /// A plan that cannot be resolved still fails `start` synchronously,
    /// before any thread or resolve.
    #[tokio::test]
    async fn an_unresolvable_desktop_plan_still_fails_start() {
        let root = Scratch::new(std::env::temp_dir().join(format!(
            "frust-tui-supervisor-ambiguous-{}",
            std::process::id()
        )));
        std::fs::create_dir_all(&*root).unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
             frust = { package = \"frust-ui\", version = \"0.6.0\" }\n\
             ui = { package = \"frust-ui\", version = \"0.6.0\" }\n",
        )
        .unwrap();
        let runner = GatedRunner::open(FakeProcessRunner::new());
        let (mut sup, _rx) = Supervisor::new(Arc::clone(&runner) as _);
        let mut spec = desktop_spec_in(BuildMode::Debug);
        spec.project_root = root.to_path_buf();

        assert!(sup.start(&spec).is_err());
        assert!(runner.calls().is_empty(), "{:?}", runner.calls());
        assert_eq!(sup.session_ids().count(), 0);
    }

    // ── Native library staging ──────────────────────────────────────────────

    /// The facade feature a plan setting the library directory compiles in.
    const DEV_FEATURE: &str = "frust/dev-native-library-dir";

    /// A directory removed, with everything below it, when dropped, a
    /// panicking test included. It derefs to the path a test works in, which
    /// can sit below the directory that is removed.
    struct Scratch {
        path: PathBuf,
        remove: PathBuf,
    }

    impl Scratch {
        fn new(path: PathBuf) -> Self {
            Self {
                remove: path.clone(),
                path,
            }
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = PathBuf;
        fn deref(&self) -> &PathBuf {
            &self.path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.remove);
        }
    }

    /// A temp project declaring one package library (and a built artifact for
    /// staging to copy), or none when `declared` is false. The library's name
    /// is unique to the fixture, so the artifact it places in a redirected
    /// `CARGO_TARGET_DIR` collides with nothing and is removed when the
    /// fixture is dropped.
    struct LibraryProject {
        dir: Scratch,
        lib: String,
        redirected: Vec<PathBuf>,
    }

    impl std::ops::Deref for LibraryProject {
        type Target = PathBuf;
        fn deref(&self) -> &PathBuf {
            &self.dir
        }
    }

    impl Drop for LibraryProject {
        fn drop(&mut self) {
            for path in &self.redirected {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// `cargo build` of the fixture's library, as the runner sees it.
    fn lib_build(project: &LibraryProject) -> String {
        format!("cargo build -p {} --lib", project.lib)
    }

    fn project_declaring(tag: &str, declared: bool) -> LibraryProject {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let lib = format!("probe{}x{n}", std::process::id());
        let dir =
            std::env::temp_dir().join(format!("frust-tui-staging-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dir = Scratch::new(dir);
        std::fs::create_dir_all(&*dir).unwrap();
        let libs = if declared {
            format!("[[native-library]]\nname = \"{lib}\"\npackage = \"{lib}\"\n")
        } else {
            String::new()
        };
        std::fs::write(
            dir.join("frust.toml"),
            format!("[app]\nname = \"app\"\norg = \"dev.f0x\"\n{libs}"),
        )
        .unwrap();
        let mut redirected = Vec::new();
        if declared {
            // Staging looks in `CARGO_TARGET_DIR` when it is set, else in the
            // project's own `target`; the artifact goes where it will look.
            let env = std::env::var_os("CARGO_TARGET_DIR").filter(|v| !v.is_empty());
            let base = env
                .as_ref()
                .map(PathBuf::from)
                .unwrap_or_else(|| dir.join("target"));
            for profile in ["debug", "release"] {
                let built = base.join(profile);
                std::fs::create_dir_all(&built).unwrap();
                for name in [
                    format!("lib{lib}.so"),
                    format!("lib{lib}.dylib"),
                    format!("{lib}.dll"),
                ] {
                    let artifact = built.join(name);
                    std::fs::write(&artifact, b"cdylib").unwrap();
                    if env.is_some() {
                        redirected.push(artifact);
                    }
                }
            }
        }
        LibraryProject {
            dir,
            lib,
            redirected,
        }
    }

    fn staging_spec(root: &Path, mode: BuildMode) -> SessionSpec {
        let mut spec = desktop_spec_in(mode);
        spec.project_root = root.to_path_buf();
        spec
    }

    fn built_ok() -> frust_drive::process::Output {
        frust_drive::process::Output {
            success: true,
            stdout: "Finished".to_string(),
            stderr: String::new(),
        }
    }

    /// A declared library is built after the resolve and before the spawn.
    #[tokio::test]
    async fn a_declared_library_is_built_between_the_resolve_and_the_spawn() {
        let root = project_declaring("order", true);
        let run = format!("{DEBUG_DESKTOP_RUN} --features {DEV_FEATURE}");
        let runner = GatedRunner::open(
            FakeProcessRunner::new()
                .with(RESOLVE_KEY, resolved())
                .with(lib_build(&root), built_ok())
                .with_stream(&run, ["hello"], true),
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&staging_spec(&root, BuildMode::Debug)).unwrap();
        let events = events_to_terminal(&mut rx, id).await;

        let calls = runner.calls();
        let position = |needle: &str| calls.iter().position(|call| call.contains(needle));
        let resolve = position(RESOLVE_KEY).expect("resolve issued");
        let build = position(&lib_build(&root)).expect("library build issued");
        assert!(resolve < build, "{calls:?}");
        // The plan sets the library directory, so it compiles the read of it
        // in, and the resolve runs under that same list.
        assert!(
            calls[resolve].ends_with(&format!(
                "--features frust/devtools --features {DEV_FEATURE}"
            )),
            "{calls:?}"
        );
        let spawn = position("spawn cargo run").expect("app spawned");
        assert!(build < spawn, "{calls:?}");
        assert_eq!(calls[spawn], format!("spawn {run}"));
        assert_eq!(
            events.last(),
            Some(&SessionEventKind::State(SessionState::Exited(true)))
        );
    }

    /// A Release launch that declares a library stages it too, with no
    /// resolve in front of it.
    #[tokio::test]
    async fn a_release_launch_declaring_a_library_still_stages_it() {
        let root = project_declaring("release", true);
        let run = format!("cargo run --release --features lean --features {DEV_FEATURE}");
        let runner = GatedRunner::open(
            FakeProcessRunner::new()
                .with(format!("{} --release", lib_build(&root)), built_ok())
                .with_stream(&run, Vec::<&str>::new(), true),
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&staging_spec(&root, BuildMode::Release)).unwrap();
        let events = events_to_terminal(&mut rx, id).await;
        let calls = runner.calls();
        let build = calls
            .iter()
            .position(|call| call.contains(&format!("{} --release", lib_build(&root))))
            .unwrap_or_else(|| panic!("no library build in {calls:?}"));
        assert!(
            calls.iter().all(|call| !call.contains(RESOLVE_KEY)),
            "{calls:?}"
        );
        assert_eq!(
            events.last(),
            Some(&SessionEventKind::State(SessionState::Exited(true))),
            "{events:?}"
        );
        // Locating the built artifact may ask cargo for its target directory first.
        assert!(
            calls[build + 1..]
                .iter()
                .any(|call| *call == format!("spawn {run}")),
            "{calls:?}"
        );
    }

    /// A failed library build ends the session `Exited(false)`, names the
    /// library, and never spawns the app.
    #[tokio::test]
    async fn a_failed_library_build_ends_the_session_without_a_spawn() {
        let root = project_declaring("fail", true);
        let failed = frust_drive::process::Output {
            success: false,
            stdout: String::new(),
            stderr: "error: boom".to_string(),
        };
        let runner = GatedRunner::open(
            FakeProcessRunner::new()
                .with(RESOLVE_KEY, resolved())
                .with(lib_build(&root), failed)
                .with_stream(DEBUG_DESKTOP_RUN, ["hello"], true),
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&staging_spec(&root, BuildMode::Debug)).unwrap();
        let events = events_to_terminal(&mut rx, id).await;

        assert_eq!(
            events.last(),
            Some(&SessionEventKind::State(SessionState::Exited(false)))
        );
        assert!(
            lines_of(&events)
                .iter()
                .any(|line| line.contains(root.lib.as_str())),
            "{events:?}"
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

    /// A `frust.toml` that cannot be parsed fails the launch with the
    /// parser's text as session lines, never spawns the app, and leaves the
    /// supervisor usable.
    #[tokio::test]
    async fn a_malformed_frust_toml_fails_the_launch_and_the_workbench_stays_up() {
        let root = project_declaring("broken", false);
        std::fs::write(root.join("frust.toml"), "[app\nname = ").unwrap();
        let runner = GatedRunner::open(
            FakeProcessRunner::new()
                .with(RESOLVE_KEY, resolved())
                .with_stream(DEBUG_DESKTOP_RUN, ["hello"], true),
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&staging_spec(&root, BuildMode::Debug)).unwrap();
        let events = events_to_terminal(&mut rx, id).await;

        assert_eq!(
            events.last(),
            Some(&SessionEventKind::State(SessionState::Exited(false)))
        );
        let text = lines_of(&events).join("\n");
        assert!(text.contains("frust.toml"), "{text}");
        assert!(text.contains("invalid frust.toml"), "{text}");
        assert!(
            runner
                .calls()
                .iter()
                .all(|call| !call.starts_with("spawn ")),
            "{:?}",
            runner.calls()
        );
        // The supervisor is still usable: a fixed manifest launches.
        std::fs::write(
            root.join("frust.toml"),
            "[app]\nname = \"app\"\norg = \"dev.f0x\"\n",
        )
        .unwrap();
        let id = sup.start(&staging_spec(&root, BuildMode::Debug)).unwrap();
        let events = events_to_terminal(&mut rx, id).await;
        assert!(
            lines_of(&events).iter().any(|line| line == "hello"),
            "{events:?}"
        );
    }

    /// Declaring nothing issues exactly the commands a launch always did.
    #[tokio::test]
    async fn declaring_nothing_issues_only_the_resolve_and_the_spawn() {
        let root = project_declaring("none", false);
        let runner = GatedRunner::open(
            FakeProcessRunner::new()
                .with(RESOLVE_KEY, resolved())
                .with_stream(DEBUG_DESKTOP_RUN, ["hello"], true),
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&staging_spec(&root, BuildMode::Debug)).unwrap();
        let _ = events_to_terminal(&mut rx, id).await;
        let calls = runner.calls();
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert!(calls[0].contains(RESOLVE_KEY), "{calls:?}");
        assert_eq!(calls[1], format!("spawn {DEBUG_DESKTOP_RUN}"));
        assert!(!root.join("build").exists());
    }

    /// The facade feature a plan setting the asset directory compiles in.
    const DEV_ASSET_FEATURE: &str = "frust/dev-asset-dir";

    /// A temp project declaring `include` as its only asset (and no library),
    /// with `notes.txt` on disk.
    fn project_declaring_assets(tag: &str, include: &str) -> Scratch {
        let dir =
            std::env::temp_dir().join(format!("frust-tui-assets-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dir = Scratch::new(dir);
        std::fs::create_dir_all(&*dir).unwrap();
        std::fs::write(
            dir.join("frust.toml"),
            format!(
                "[app]\nname = \"app\"\norg = \"dev.f0x\"\n\n[assets]\ninclude = [\"{include}\"]\n"
            ),
        )
        .unwrap();
        std::fs::write(dir.join("notes.txt"), b"hello").unwrap();
        dir
    }

    /// A project declaring assets and no library stages them after the
    /// resolve and before the spawn, and the app runs with the feature that
    /// reads them.
    #[tokio::test]
    async fn declared_assets_without_a_library_are_staged_before_the_spawn() {
        let root = project_declaring_assets("order", "notes.txt");
        let run = format!("{DEBUG_DESKTOP_RUN} --features {DEV_ASSET_FEATURE}");
        let runner = GatedRunner::open(
            FakeProcessRunner::new()
                .with(RESOLVE_KEY, resolved())
                .with_stream(&run, ["hello"], true),
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&staging_spec(&root, BuildMode::Debug)).unwrap();
        let events = events_to_terminal(&mut rx, id).await;
        assert_eq!(
            events.last(),
            Some(&SessionEventKind::State(SessionState::Exited(true))),
            "{events:?}"
        );
        let calls = runner.calls();
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert!(
            calls[0].contains(RESOLVE_KEY) && calls[0].ends_with(DEV_ASSET_FEATURE),
            "{calls:?}"
        );
        assert_eq!(calls[1], format!("spawn {run}"));
        let staged = root.join("build/desktop/run/frust_assets");
        assert_eq!(
            std::fs::read(staged.join("files/notes.txt")).unwrap(),
            b"hello"
        );
        assert!(staged.join("manifest.txt").is_file());
        assert!(
            lines_of(&events)
                .iter()
                .any(|line| line.starts_with("assets: staged 1 file(s)")),
            "{events:?}"
        );
    }

    /// Staging gates the spawn: assets that fail to stage end the session
    /// `Exited(false)` naming the asset, and the app never starts.
    #[tokio::test]
    async fn assets_that_fail_to_stage_end_the_session_without_a_spawn() {
        let root = project_declaring_assets("fail", "missing.txt");
        let run = format!("{DEBUG_DESKTOP_RUN} --features {DEV_ASSET_FEATURE}");
        let runner = GatedRunner::open(
            FakeProcessRunner::new()
                .with(RESOLVE_KEY, resolved())
                .with_stream(&run, ["hello"], true),
        );
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&staging_spec(&root, BuildMode::Debug)).unwrap();
        let events = events_to_terminal(&mut rx, id).await;
        assert_eq!(
            events.last(),
            Some(&SessionEventKind::State(SessionState::Exited(false)))
        );
        assert!(
            lines_of(&events)
                .iter()
                .any(|line| line.contains("missing.txt")),
            "{events:?}"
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

    /// A Release launch declaring assets stages them too, with no resolve.
    #[tokio::test]
    async fn a_release_launch_declaring_assets_still_stages_them() {
        let root = project_declaring_assets("release", "notes.txt");
        let run = format!("cargo run --release --features lean --features {DEV_ASSET_FEATURE}");
        let runner =
            GatedRunner::open(FakeProcessRunner::new().with_stream(&run, Vec::<&str>::new(), true));
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&staging_spec(&root, BuildMode::Release)).unwrap();
        let events = events_to_terminal(&mut rx, id).await;
        assert_eq!(
            events.last(),
            Some(&SessionEventKind::State(SessionState::Exited(true))),
            "{events:?}"
        );
        assert_eq!(runner.calls(), vec![format!("spawn {run}")]);
        assert!(
            root.join("build/desktop/run/frust_assets/manifest.txt")
                .is_file()
        );
    }

    /// The asset variable alone also decides staging, and for real projects
    /// declaring assets the decision, the variable and the feature agree.
    #[test]
    fn the_asset_variable_also_decides_staging() {
        let mut with = plan("cargo", &["run"]);
        with.env.push((
            desktop_run::ASSET_DIR_ENV.to_string(),
            "/staging/frust_assets".to_string(),
        ));
        assert!(stages_run_files(&with));
        for mode in [BuildMode::Debug, BuildMode::Profile, BuildMode::Release] {
            let root = project_declaring_assets(&format!("agree-{mode:?}"), "notes.txt");
            let plan = staging_spec(&root, mode).launch_plan().unwrap();
            assert!(stages_run_files(&plan), "{mode:?}");
            assert!(
                plan.env
                    .iter()
                    .all(|(key, _)| key != desktop_run::NATIVE_LIBRARY_DIR_ENV),
                "{mode:?}"
            );
            let features: Vec<&str> = plan
                .args
                .windows(2)
                .filter(|pair| pair[0] == "--features")
                .map(|pair| pair[1].as_str())
                .collect();
            assert!(
                features.contains(&DEV_ASSET_FEATURE),
                "{mode:?} {features:?}"
            );
            assert!(!features.contains(&DEV_FEATURE), "{mode:?} {features:?}");
        }
    }

    /// The staging decision follows the plan's environment, so a library that
    /// reaches the environment through a plugin is staged like the app's own
    /// (plugin discovery cannot be faked here, so the helper is driven with a
    /// plan whose environment carries the variable).
    #[test]
    fn staging_is_decided_by_the_variable_in_the_plan_environment() {
        let mut with = plan("cargo", &["run"]);
        assert!(!stages_run_files(&with));
        with.env.push((
            desktop_run::NATIVE_LIBRARY_DIR_ENV.to_string(),
            "/staging".to_string(),
        ));
        assert!(stages_run_files(&with));
    }

    /// For real projects, the decision and the variable always agree.
    #[test]
    fn staging_decision_agrees_with_the_launch_environment() {
        for declared in [false, true] {
            for mode in [BuildMode::Debug, BuildMode::Profile, BuildMode::Release] {
                let root = project_declaring(&format!("agree-{declared}-{mode:?}"), declared);
                let plan = staging_spec(&root, mode).launch_plan().unwrap();
                let has_var = plan
                    .env
                    .iter()
                    .any(|(key, _)| key == desktop_run::NATIVE_LIBRARY_DIR_ENV);
                assert_eq!(stages_run_files(&plan), has_var);
                assert_eq!(has_var, declared);
                let has_feature = plan
                    .args
                    .windows(2)
                    .any(|pair| pair[0] == "--features" && pair[1] == DEV_FEATURE);
                assert_eq!(has_feature, has_var, "{mode:?} {:?}", plan.args);
            }
        }
    }

    /// A device launch never reaches the desktop staging: `start` hands it to
    /// the device pipeline before any preflight is considered.
    #[tokio::test]
    async fn a_device_launch_builds_no_desktop_library() {
        let root = project_declaring("device", true);
        let device = Device {
            id: "emulator-5554".into(),
            name: "Pixel 7".into(),
            platform: Platform::Android,
            kind: Kind::Emulator,
            os_version: None,
            connection_state: None,
        };
        let mut spec = staging_spec(&root, BuildMode::Debug);
        spec.target = DeviceTarget::Device(device);
        let runner = GatedRunner::open(FakeProcessRunner::new());
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&spec).unwrap();
        let _ = events_to_terminal(&mut rx, id).await;
        assert!(
            runner
                .calls()
                .iter()
                .all(|call| !call.contains(&format!("cargo build -p {}", root.lib))),
            "{:?}",
            runner.calls()
        );
        assert!(!root.join("build").join("desktop").exists());
    }

    // ── One-time project hooks on the device path ───────────────────────────

    const GRADLE: &str = project_wiring::APP_BUILD_GRADLE_REL;
    const PBXPROJ: &str = "ios/Runner.xcodeproj/project.pbxproj";

    /// An app scaffolded before the Gradle assets lines existed, declaring
    /// one asset in its `frust.toml`.
    fn pre_assets_app(tag: &str) -> Scratch {
        let root =
            std::env::temp_dir().join(format!("frust-tui-hooks-{tag}-{}", std::process::id()));
        let dir = root.join("app");
        let scratch = Scratch {
            path: dir.clone(),
            remove: root,
        };
        let ctx = frust_drive::scaffold::TemplateContext {
            project_name: "my_app".into(),
            title_case_name: "My App".into(),
            org: "dev.f0x".into(),
            description: "A new Frust application.".into(),
            frust_version: "0.1.0".into(),
            frust: frust_drive::scaffold::FrustDependency::Path("/nonexistent/frust".into()),
            deeplink_scheme: None,
            deeplink_host: None,
        };
        frust_drive::scaffold::generate(&dir, &ctx, None, false, None).unwrap();
        let gradle = dir.join(GRADLE);
        let mut script = std::fs::read_to_string(&gradle).unwrap();
        for statement in [
            project_wiring::ANDROID_ASSETS_STATEMENT,
            project_wiring::ANDROID_ASSETS_PATTERN_STATEMENT,
        ] {
            let lines = project_wiring::android_gradle_lines(statement);
            assert!(script.contains(&lines), "{statement}");
            script = script.replacen(&lines, "", 1);
        }
        std::fs::write(&gradle, script).unwrap();
        let toml = dir.join("frust.toml");
        let text =
            std::fs::read_to_string(&toml).unwrap() + "\n[assets]\ninclude = [\"notes.txt\"]\n";
        std::fs::write(&toml, text).unwrap();
        std::fs::write(dir.join("notes.txt"), b"hello").unwrap();
        scratch
    }

    fn has_assets_lines(dir: &Path) -> bool {
        std::fs::read_to_string(dir.join(GRADLE))
            .unwrap_or_default()
            .lines()
            .any(|line| line.trim() == project_wiring::ANDROID_ASSETS_STATEMENT)
    }

    /// A [`FakeProcessRunner`] that records, for every process the device
    /// pipeline asks for, whether the app's Gradle script already carried the
    /// assets lines at that moment.
    struct GradleWatchingRunner {
        inner: FakeProcessRunner,
        project: PathBuf,
        calls: Mutex<Vec<(String, bool)>>,
    }

    impl GradleWatchingRunner {
        fn new(project: &Path) -> Self {
            Self {
                inner: FakeProcessRunner::new(),
                project: project.to_path_buf(),
                calls: Mutex::new(Vec::new()),
            }
        }

        fn record(&self, cmd: &str, args: &[&str]) {
            let wired = has_assets_lines(&self.project);
            self.calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push((invocation(cmd, args), wired));
        }

        fn calls(&self) -> Vec<(String, bool)> {
            self.calls.lock().unwrap_or_else(|p| p.into_inner()).clone()
        }
    }

    impl ProcessRunner for GradleWatchingRunner {
        fn run(&self, cmd: &str, args: &[&str]) -> Result<frust_drive::process::Output> {
            self.record(cmd, args);
            self.inner.run(cmd, args)
        }

        fn run_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&std::path::Path>,
            env: &[(&str, &str)],
            on_line: &mut dyn FnMut(&str),
        ) -> Result<frust_drive::process::Output> {
            self.record(cmd, args);
            self.inner.run_streaming(cmd, args, cwd, env, on_line)
        }

        fn spawn_streaming(
            &self,
            cmd: &str,
            args: &[&str],
            cwd: Option<&std::path::Path>,
            env: &[(&str, &str)],
        ) -> Result<StreamHandle> {
            self.record(cmd, args);
            self.inner.spawn_streaming(cmd, args, cwd, env)
        }
    }

    fn android_spec(root: &Path) -> SessionSpec {
        let mut spec = staging_spec(root, BuildMode::Debug);
        spec.target = DeviceTarget::Device(Device {
            id: "emulator-5554".into(),
            name: "Pixel 7".into(),
            platform: Platform::Android,
            kind: Kind::Emulator,
            os_version: None,
            connection_state: None,
        });
        spec
    }

    /// A workbench Android device session for an app that declares assets
    /// adds the Gradle assets lines before the device build: the hook's line
    /// is the session's first, every process the pipeline runs sees the
    /// edited script, and the Xcode project is left byte-identical.
    #[tokio::test]
    async fn an_android_device_session_adds_the_assets_hook_before_the_build() {
        let dir = pre_assets_app("android");
        assert!(!has_assets_lines(&dir));
        let pbxproj = std::fs::read(dir.join(PBXPROJ)).unwrap();
        let runner = Arc::new(GradleWatchingRunner::new(&dir));
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&android_spec(&dir)).unwrap();
        let lines = lines_of(&events_to_terminal(&mut rx, id).await);

        let added = format!("Added the assets source directory to {GRADLE}");
        assert_eq!(lines.first(), Some(&added), "{lines:?}");
        assert_eq!(
            lines.iter().filter(|l| **l == added).count(),
            1,
            "{lines:?}"
        );
        assert!(has_assets_lines(&dir));
        let calls = runner.calls();
        // The pipeline's preflight is its first process; the fake answers it
        // with an error, which ends the run before Gradle.
        assert!(
            calls
                .first()
                .is_some_and(|(call, _)| call.starts_with("rustup ")),
            "{calls:?}"
        );
        assert!(
            calls.iter().all(|(_, wired)| *wired),
            "a process ran before the hook: {calls:?}"
        );
        assert_eq!(std::fs::read(dir.join(PBXPROJ)).unwrap(), pbxproj);
    }

    /// A Gradle script the edit cannot parse does not end the session: the
    /// error becomes a `warning:` line naming the migration recipe, the
    /// script is unchanged, and the device pipeline still runs after it.
    #[tokio::test]
    async fn an_unparsable_project_file_is_a_warning_and_the_run_goes_on() {
        let dir = pre_assets_app("unparsable");
        let mut script = std::fs::read_to_string(dir.join(GRADLE)).unwrap();
        script = script.replace("sourceSets.getByName(\"main\").jniLibs", "// moved");
        std::fs::write(dir.join(GRADLE), &script).unwrap();
        let runner = Arc::new(GradleWatchingRunner::new(&dir));
        let (mut sup, mut rx) = Supervisor::new(Arc::clone(&runner) as _);
        let id = sup.start(&android_spec(&dir)).unwrap();
        let lines = lines_of(&events_to_terminal(&mut rx, id).await);

        let warning = lines
            .iter()
            .position(|l| l.starts_with("warning:") && l.contains(project_wiring::MIGRATION_DOC))
            .unwrap_or_else(|| panic!("no warning naming the recipe in {lines:?}"));
        assert_eq!(warning, 0, "{lines:?}");
        // The session went on past the hook step: the pipeline's own lines
        // follow, and none of them is the hook's error ending the run.
        assert!(lines.len() > warning + 1, "{lines:?}");
        assert!(
            lines
                .iter()
                .filter(|l| l.starts_with("error:"))
                .all(|l| !l.contains(project_wiring::MIGRATION_DOC)),
            "{lines:?}"
        );
        assert_eq!(std::fs::read_to_string(dir.join(GRADLE)).unwrap(), script);
    }

    /// A workbench HOT Android device session adds the Gradle assets lines
    /// before its first build process, and once: the hook's line comes
    /// first and no process ran against the unedited script.
    #[test]
    fn a_hot_android_session_adds_the_assets_hook_before_the_build() {
        let dir = pre_assets_app("hot-android");
        assert!(!has_assets_lines(&dir));
        let runner = Arc::new(GradleWatchingRunner::new(&dir));
        let mut lines = Vec::new();
        // The fake runner answers the build with an error; only the order
        // of the steps matters here.
        let _ = android_spec(&dir).start_hot(
            Arc::clone(&runner) as _,
            &mut |l| lines.push(l.to_string()),
            &AtomicBool::new(false),
        );

        let added = format!("Added the assets source directory to {GRADLE}");
        assert_eq!(lines.first(), Some(&added), "{lines:?}");
        assert_eq!(
            lines.iter().filter(|l| **l == added).count(),
            1,
            "{lines:?}"
        );
        assert!(has_assets_lines(&dir));
        let calls = runner.calls();
        assert!(!calls.is_empty(), "the hot start ran nothing");
        assert!(
            calls.iter().all(|(_, wired)| *wired),
            "a process ran before the hook: {calls:?}"
        );
    }

    /// A Gradle script the edit cannot parse is a warning line in a hot
    /// session too, and the start goes on to its build.
    #[test]
    fn a_hot_session_with_an_unparsable_project_file_warns_and_goes_on() {
        let dir = pre_assets_app("hot-unparsable");
        let mut script = std::fs::read_to_string(dir.join(GRADLE)).unwrap();
        script = script.replace("sourceSets.getByName(\"main\").jniLibs", "// moved");
        std::fs::write(dir.join(GRADLE), &script).unwrap();
        let runner = Arc::new(GradleWatchingRunner::new(&dir));
        let mut lines = Vec::new();
        let _ = android_spec(&dir).start_hot(
            Arc::clone(&runner) as _,
            &mut |l| lines.push(l.to_string()),
            &AtomicBool::new(false),
        );

        assert!(
            lines[0].starts_with("warning:") && lines[0].contains(project_wiring::MIGRATION_DOC),
            "{lines:?}"
        );
        assert!(!runner.calls().is_empty(), "the start stopped at the hook");
        assert_eq!(std::fs::read_to_string(dir.join(GRADLE)).unwrap(), script);
    }

    /// A desktop hot session takes no hook step and edits no project file.
    #[test]
    fn a_desktop_hot_session_adds_no_hooks() {
        let dir = pre_assets_app("hot-desktop");
        let gradle = std::fs::read(dir.join(GRADLE)).unwrap();
        let pbxproj = std::fs::read(dir.join(PBXPROJ)).unwrap();
        let runner = Arc::new(GradleWatchingRunner::new(&dir));
        let mut lines = Vec::new();
        let mut spec = android_spec(&dir);
        spec.target = DeviceTarget::Desktop;
        let _ = spec.start_hot(
            Arc::clone(&runner) as _,
            &mut |l| lines.push(l.to_string()),
            &AtomicBool::new(false),
        );

        assert!(
            lines
                .iter()
                .all(|l| !l.starts_with("Added ") && !l.contains("hooks")),
            "{lines:?}"
        );
        assert_eq!(std::fs::read(dir.join(GRADLE)).unwrap(), gradle);
        assert_eq!(std::fs::read(dir.join(PBXPROJ)).unwrap(), pbxproj);
    }
}
