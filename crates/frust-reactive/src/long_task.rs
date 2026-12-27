//! A platform-neutral handle for one long, user-started piece of work.
//!
//! [`LongTask`] runs nothing: it asks the platform to keep the process running, reports
//! progress to whatever the platform shows the user, and relays a request to stop. A
//! [`LongTaskBackend`] supplies the platform half; [`LongTaskGrant`] says how much
//! protection a task got, which differs per platform and may be none at all. One task is
//! live per process at a time. For short flushes use
//! [`BackgroundTask`](crate::BackgroundTask) instead.
//!
//! [`LongTask::available`], [`LongTask::begin`] and the two backend installers run on the
//! UI thread (they panic off it once [`ReactiveRuntime::init`](crate::ReactiveRuntime::init)
//! has run). The other methods, and dropping the task, work on any thread.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::ReactiveRuntime;
use crate::executor::is_ui_thread;

/// How far the platform keeps the app running for a long task.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LongTaskGrant {
    /// This platform does not suspend the app.
    Unrestricted,
    /// The system keeps the app running for a long, system-managed time and shows the
    /// task to the user.
    Long,
    /// Only a short, unspecified grace after backgrounding.
    ShortGrace,
    /// No protection: the work pauses when the app is suspended.
    None,
}

impl LongTaskGrant {
    const fn code(self) -> u8 {
        match self {
            Self::Unrestricted => 0,
            Self::Long => 1,
            Self::ShortGrace => 2,
            Self::None => 3,
        }
    }

    const fn from_code(code: u8) -> Self {
        match code {
            0 => Self::Unrestricted,
            1 => Self::Long,
            2 => Self::ShortGrace,
            _ => Self::None,
        }
    }
}

/// Why the app was asked to stop. Stop the work and call
/// [`finish(false)`](LongTask::finish) for every value.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LongTaskStop {
    /// The user cancelled the task.
    UserCancelled,
    /// The platform's time for the task ran out.
    Expired,
    /// One of the two, on a platform that does not say which.
    CancelledOrExpired,
}

impl LongTaskStop {
    /// Zero is reserved for "no stop requested".
    const fn code(self) -> u8 {
        match self {
            Self::UserCancelled => 1,
            Self::Expired => 2,
            Self::CancelledOrExpired => 3,
        }
    }

    const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::UserCancelled),
            2 => Some(Self::Expired),
            3 => Some(Self::CancelledOrExpired),
            _ => Option::None,
        }
    }
}

/// What changed on a live [`LongTask`], as told to [`LongTask::on_change`].
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LongTaskChange {
    /// The task now has this protection.
    Grant(LongTaskGrant),
    /// The app was asked to stop: tell the work to end. The worker then finishes the task
    /// as failed, once it has stopped.
    Stop(LongTaskStop),
}

type ChangeFn = dyn Fn(LongTaskChange) + Send + Sync;

/// Run app code whose caller may be a platform frame that must not be unwound, and return the
/// message of a panic in it. The payload is app code too: it is dropped under a second guard,
/// and what that catches is leaked, since dropping it could panic again.
fn catch_panic(app_code: impl FnOnce()) -> Option<String> {
    let payload = catch_unwind(AssertUnwindSafe(app_code)).err()?;
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("non-string payload")
        .to_owned();
    if let Err(nested) = catch_unwind(AssertUnwindSafe(move || drop(payload))) {
        std::mem::forget(nested);
    }
    Some(message)
}

/// Run the app's callback, then drop this reference to it. Guarded separately, because a
/// panic in the drop while the run unwinds would abort: the run, the drop (the last one, if
/// the task ended or the callback was replaced meanwhile) and the drop of a panic's payload.
fn report(callback: Arc<ChangeFn>, change: LongTaskChange) {
    if let Some(message) = catch_panic(|| callback(change)) {
        log::error!(
            "frust-reactive: a LongTask::on_change callback panicked on {change:?} \
             ({message}); the panic was caught and later changes are still reported"
        );
    }
    drop_callback(callback);
}

/// Drop a reference to the app's callback. The last one also drops what the callback
/// captured, so a panic there is logged and ends here. Call it with the slot lock released.
fn drop_callback(callback: Arc<ChangeFn>) {
    if let Some(message) = catch_panic(move || drop(callback)) {
        log::error!(
            "frust-reactive: dropping a LongTask::on_change callback panicked ({message}); \
             the panic was caught"
        );
    }
}

/// What a [`LongTask`] is, as told to the platform.
#[derive(Debug, Clone)]
pub struct LongTaskRequest {
    name: String,
    title: String,
    subtitle: Option<String>,
}

impl LongTaskRequest {
    /// `name` is a stable short identifier for logs; `title` is shown to the user.
    pub fn new(name: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            title: title.into(),
            subtitle: Option::None,
        }
    }

    /// Add a second user-visible line.
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// The log identifier.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The user-visible title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The user-visible second line, if one was set.
    pub fn subtitle_text(&self) -> Option<&str> {
        self.subtitle.as_deref()
    }
}

/// State shared between a [`LongTask`] and its backend.
pub struct LongTaskState {
    grant: AtomicU8,
    stop: AtomicU8,
    ended: AtomicBool,
    /// The [`LongTask::on_change`] callback, gone once the task ended. Changes are made
    /// under this lock, so each one meets the callback or its registration, never neither
    /// or both. The callback is called and dropped only after the lock is released.
    ///
    /// Every drop that can be the last goes through [`drop_callback`]. Dropping the state
    /// needs no guard on any thread: a [`LongTask`] ends its state before letting go of it,
    /// which empties this slot for good.
    on_change: Mutex<Option<Arc<ChangeFn>>>,
}

impl LongTaskState {
    pub(crate) fn new(grant: LongTaskGrant) -> Self {
        Self {
            grant: AtomicU8::new(grant.code()),
            stop: AtomicU8::new(0),
            ended: AtomicBool::new(false),
            on_change: Mutex::new(Option::None),
        }
    }

    fn on_change_slot(&self) -> MutexGuard<'_, Option<Arc<ChangeFn>>> {
        self.on_change.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Record the protection this task really has. A new value runs the app's
    /// [`on_change`](LongTask::on_change) callback on this thread before returning, so call
    /// this with no lock held that a [`LongTaskBackend`] method takes.
    pub fn set_grant(&self, grant: LongTaskGrant) {
        let callback = {
            let slot = self.on_change_slot();
            let changed = self.grant.swap(grant.code(), Ordering::SeqCst) != grant.code();
            slot.clone().filter(|_| changed)
        };
        if let Some(callback) = callback {
            report(callback, LongTaskChange::Grant(grant));
        }
    }

    /// Ask the app to stop. The first value wins, and runs the app's
    /// [`on_change`](LongTask::on_change) callback on this thread before returning, so call
    /// this with no lock held that a [`LongTaskBackend`] method takes.
    pub fn request_stop(&self, stop: LongTaskStop) {
        let callback = {
            let slot = self.on_change_slot();
            let won = self
                .stop
                .compare_exchange(0, stop.code(), Ordering::SeqCst, Ordering::SeqCst)
                .is_ok();
            slot.clone().filter(|_| won)
        };
        if let Some(callback) = callback {
            report(callback, LongTaskChange::Stop(stop));
        }
    }

    /// Claim the single right to end the platform task. Returns `true` for the first
    /// caller only; whoever gets `true` must perform the platform end. Later changes are
    /// recorded but no longer reported, so request a stop before claiming the end.
    ///
    /// This drops the app's [`on_change`](LongTask::on_change) callback on this thread, so
    /// call it with no lock held that a [`LongTaskBackend`] method takes. A panic from that
    /// drop is caught and logged.
    pub fn mark_ended(&self) -> bool {
        let (first, callback) = {
            let mut slot = self.on_change_slot();
            (!self.ended.swap(true, Ordering::SeqCst), slot.take())
        };
        if let Some(callback) = callback {
            drop_callback(callback);
        }
        first
    }

    fn set_on_change(&self, callback: Arc<ChangeFn>) {
        let (stop, replaced) = {
            let mut slot = self.on_change_slot();
            let replaced = if self.ended() {
                Option::None
            } else {
                slot.replace(callback.clone())
            };
            (self.stop(), replaced)
        };
        // `callback` is the last reference if the task ended, before this call or during it.
        match stop {
            Some(stop) => report(callback, LongTaskChange::Stop(stop)),
            Option::None => drop_callback(callback),
        }
        if let Some(replaced) = replaced {
            drop_callback(replaced);
        }
    }

    fn grant(&self) -> LongTaskGrant {
        LongTaskGrant::from_code(self.grant.load(Ordering::SeqCst))
    }

    fn stop(&self) -> Option<LongTaskStop> {
        LongTaskStop::from_code(self.stop.load(Ordering::SeqCst))
    }

    fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }
}

/// The platform half of [`LongTask`].
///
/// A backend that ends a platform task on its own (an expiry handler, say) first claims
/// [`LongTaskState::mark_ended`]; the task then sends it nothing further.
///
/// [`LongTaskState::set_grant`] and [`LongTaskState::request_stop`] run app code, the
/// [`LongTask::on_change`] callback, before they return. Call them with no backend lock
/// held: that code may call [`available`](Self::available),
/// [`set_progress`](Self::set_progress), [`set_text`](Self::set_text) and
/// [`finish`](Self::finish). A panic in it does not reach the backend.
pub trait LongTaskBackend: Send + Sync + 'static {
    /// The grant a task begun now can expect. Runs on the UI thread.
    fn available(&self) -> LongTaskGrant;

    /// Start the platform task and return an opaque id. `state` starts with the grant
    /// [`available`](Self::available) reports; a backend that cannot protect the task
    /// sets the real one with [`LongTaskState::set_grant`] and may return 0. Runs on the
    /// UI thread.
    fn begin(&self, request: &LongTaskRequest, state: &Arc<LongTaskState>) -> u64;

    /// Report that `done` of `total` units are complete. May run on any thread.
    fn set_progress(&self, id: u64, done: u64, total: u64);

    /// Replace the user-visible text; `subtitle` of `None` means no second line. May run
    /// on any thread.
    fn set_text(&self, id: u64, title: &str, subtitle: Option<&str>);

    /// End the platform task. Called at most once per id, from any thread.
    fn finish(&self, id: u64, success: bool, state: &Arc<LongTaskState>);
}

static BACKEND: Mutex<Option<Arc<dyn LongTaskBackend>>> = Mutex::new(Option::None);

fn backend() -> Option<Arc<dyn LongTaskBackend>> {
    BACKEND.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn assert_ui_thread(entry: &str) {
    if ReactiveRuntime::get().is_some() && !is_ui_thread() {
        panic!(
            "frust-reactive: {entry} was called off the UI thread. Long-task wiring runs \
             on the UI thread (the one `ReactiveRuntime::init` ran on) — this is a wiring \
             bug: begin the task and install the backend there, then move the task to \
             the thread doing the work."
        );
    }
}

/// Install `b` only if no backend is installed yet. Returns whether it was installed.
/// UI-thread-only once the runtime exists.
pub fn install_long_task_backend(b: Arc<dyn LongTaskBackend>) -> bool {
    assert_ui_thread("install_long_task_backend");
    let mut slot = BACKEND.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_some() {
        return false;
    }
    *slot = Some(b);
    true
}

/// Replace the installed backend, for an app that supplies its own. A live task keeps the
/// backend it began with. UI-thread-only once the runtime exists.
pub fn set_long_task_backend(b: Arc<dyn LongTaskBackend>) {
    assert_ui_thread("set_long_task_backend");
    *BACKEND.lock().unwrap_or_else(|e| e.into_inner()) = Some(b);
}

/// The grant with no backend: desktop hosts do not suspend apps; phones and the web do.
fn grant_without_backend() -> LongTaskGrant {
    if cfg!(any(
        target_os = "android",
        target_os = "ios",
        target_arch = "wasm32"
    )) {
        LongTaskGrant::None
    } else {
        LongTaskGrant::Unrestricted
    }
}

static WARNED_NO_BACKEND: AtomicBool = AtomicBool::new(false);

/// Log once per process that a mobile build has no backend installed.
fn warn_no_backend() {
    if cfg!(any(target_os = "android", target_os = "ios"))
        && !WARNED_NO_BACKEND.swap(true, Ordering::Relaxed)
    {
        log::warn!(
            "frust: LongTask::begin ran with no backend installed, so the work is \
             unprotected. Add the plugin with its `long-task` feature (`frust plugin add \
             background-task --feature long-task`) and call \
             `frust_background_task::install()`; the plugin without that feature is the \
             likely cause on Android"
        );
    }
}

/// Whether a task holds the process's one live slot.
static LIVE: AtomicBool = AtomicBool::new(false);

/// Ownership of [`LIVE`], released on drop (also when a backend's `begin` unwinds).
struct LiveSlot;

impl LiveSlot {
    fn claim() -> Option<LiveSlot> {
        LIVE.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| LiveSlot)
    }
}

impl Drop for LiveSlot {
    fn drop(&mut self) {
        LIVE.store(false, Ordering::SeqCst);
    }
}

/// One long, user-started piece of work. See the module docs.
///
/// End it with [`finish`](Self::finish); dropping it unfinished reports failure.
#[must_use = "dropping a LongTask ends it as failed"]
pub struct LongTask {
    id: u64,
    state: Arc<LongTaskState>,
    backend: Option<Arc<dyn LongTaskBackend>>,
    _live: Option<LiveSlot>,
}

impl LongTask {
    /// The grant a task begun now can expect. UI-thread-only once the runtime exists.
    ///
    /// This does not count a task that is already live: while one is, [`begin`](Self::begin)
    /// returns a task with [`LongTaskGrant::None`] whatever this answers.
    pub fn available() -> LongTaskGrant {
        assert_ui_thread("LongTask::available");
        match backend() {
            Some(b) => b.available(),
            Option::None => grant_without_backend(),
        }
    }

    /// Begin a task. Call it from a user action while the app is in the foreground.
    /// UI-thread-only once the runtime exists.
    ///
    /// While another task is live this returns one with [`LongTaskGrant::None`] that
    /// never reaches the backend. With no backend installed, Android and iOS log one
    /// warning per process.
    pub fn begin(request: &LongTaskRequest) -> LongTask {
        assert_ui_thread("LongTask::begin");
        let Some(live) = LiveSlot::claim() else {
            log::debug!(
                "frust: LongTask {:?} refused, another task is live",
                request.name()
            );
            return LongTask {
                id: 0,
                state: Arc::new(LongTaskState::new(LongTaskGrant::None)),
                backend: Option::None,
                _live: Option::None,
            };
        };
        let backend = backend();
        let (id, state) = match &backend {
            Some(b) => {
                let state = Arc::new(LongTaskState::new(b.available()));
                (b.begin(request, &state), state)
            }
            Option::None => {
                warn_no_backend();
                let state = Arc::new(LongTaskState::new(grant_without_backend()));
                (0, state)
            }
        };
        LongTask {
            id,
            state,
            backend,
            _live: Some(live),
        }
    }

    /// The protection this task has.
    pub fn grant(&self) -> LongTaskGrant {
        self.state.grant()
    }

    /// Report that `done` of `total` units are complete. Ignored once the task ended.
    pub fn set_progress(&self, done: u64, total: u64) {
        if let Some(b) = self.open_backend() {
            b.set_progress(self.id, done, total);
        }
    }

    /// Replace the user-visible text. Ignored once the task ended.
    pub fn set_text(&self, title: &str, subtitle: Option<&str>) {
        if let Some(b) = self.open_backend() {
            b.set_text(self.id, title, subtitle);
        }
    }

    /// Whether the work has been asked to stop, and why.
    pub fn stop_requested(&self) -> Option<LongTaskStop> {
        self.state.stop()
    }

    /// Call `f` once when the task is asked to stop, and each time its grant changes, until
    /// it ends. A second call replaces `f`. If a stop was already requested, `f` runs with
    /// it before this returns; for an earlier grant change, read [`grant`](Self::grant).
    ///
    /// `f` runs on the thread that made the change: any thread, possibly while the app is
    /// in the background. Never write a signal in it: send through a
    /// [`ui_queue`](crate::ui_queue()) made earlier on the UI thread.
    ///
    /// Signal the work and return quickly, without waiting for another thread: platform code
    /// is waiting. Where panics unwind, one in `f`, or in dropping `f`, is caught and logged,
    /// and later changes are still reported.
    ///
    /// `f` may read the task, report progress or text, and finish or drop it: no lock those
    /// need is held. [`available`](Self::available) keeps its own rule: it panics off the UI
    /// thread, where `f` may well run. On a stop, prefer to let the worker finish the task
    /// once it has stopped, because finishing ends the protection the worker still needs.
    ///
    /// Let `f` capture only what it signals, such as a cancel token, or a
    /// [`Weak`](std::sync::Weak) to the task. The task owns `f`, so an `Arc` of the task in
    /// `f` keeps both alive: dropping your own `Arc` then no longer ends the task.
    ///
    /// A change made on another thread just as the task ends may still be reported.
    pub fn on_change(&self, f: impl Fn(LongTaskChange) + Send + Sync + 'static) {
        self.state.set_on_change(Arc::new(f));
    }

    /// End the task, telling the platform whether the work succeeded.
    pub fn finish(self, success: bool) {
        self.end(success);
    }

    fn open_backend(&self) -> Option<&Arc<dyn LongTaskBackend>> {
        self.backend.as_ref().filter(|_| !self.state.ended())
    }

    fn end(&self, success: bool) {
        if self.state.mark_ended()
            && let Some(b) = &self.backend
        {
            b.finish(self.id, success, &self.state);
        }
    }
}

impl Drop for LongTask {
    fn drop(&mut self) {
        self.end(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> MutexGuard<'static, ()> {
        let g = crate::WAKER_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ReactiveRuntime::init(Arc::new(|| {}));
        *BACKEND.lock().unwrap_or_else(|e| e.into_inner()) = Option::None;
        LIVE.store(false, Ordering::SeqCst);
        g
    }

    #[derive(Debug, PartialEq)]
    enum Call {
        Begin(String, String, Option<String>),
        Progress(u64, u64, u64),
        Text(u64, String, Option<String>),
        Finish(u64, bool),
    }

    struct Fake {
        offers: LongTaskGrant,
        refuses: bool,
        calls: Mutex<Vec<Call>>,
        states: Mutex<Vec<Arc<LongTaskState>>>,
    }

    impl Fake {
        fn with(offers: LongTaskGrant, refuses: bool) -> Arc<Fake> {
            Arc::new(Fake {
                offers,
                refuses,
                calls: Mutex::default(),
                states: Mutex::default(),
            })
        }

        fn arc() -> Arc<Fake> {
            Fake::with(LongTaskGrant::Long, false)
        }

        fn take(&self) -> Vec<Call> {
            std::mem::take(&mut self.calls.lock().unwrap())
        }

        fn state(&self) -> Arc<LongTaskState> {
            self.states.lock().unwrap().last().unwrap().clone()
        }

        fn record(&self, call: Call) {
            self.calls.lock().unwrap().push(call);
        }
    }

    impl LongTaskBackend for Fake {
        fn available(&self) -> LongTaskGrant {
            self.offers
        }

        fn begin(&self, r: &LongTaskRequest, state: &Arc<LongTaskState>) -> u64 {
            self.record(Call::Begin(
                r.name().to_owned(),
                r.title().to_owned(),
                r.subtitle_text().map(str::to_owned),
            ));
            if self.refuses {
                state.set_grant(LongTaskGrant::None);
            }
            let mut states = self.states.lock().unwrap();
            states.push(state.clone());
            6 + states.len() as u64
        }

        fn set_progress(&self, id: u64, done: u64, total: u64) {
            self.record(Call::Progress(id, done, total));
        }

        fn set_text(&self, id: u64, title: &str, subtitle: Option<&str>) {
            let subtitle = subtitle.map(str::to_owned);
            self.record(Call::Text(id, title.to_owned(), subtitle));
        }

        fn finish(&self, id: u64, success: bool, _state: &Arc<LongTaskState>) {
            self.record(Call::Finish(id, success));
        }
    }

    fn request() -> LongTaskRequest {
        LongTaskRequest::new("export", "Exporting")
    }

    #[test]
    fn no_backend_is_unrestricted_and_every_call_is_a_no_op() {
        let _g = setup();
        assert_eq!(LongTask::available(), LongTaskGrant::Unrestricted);
        let t = LongTask::begin(&request());
        assert_eq!(t.grant(), LongTaskGrant::Unrestricted);
        t.set_progress(1, 2);
        t.set_text("Still exporting", Option::None);
        assert_eq!(t.stop_requested(), Option::None);
        t.finish(true);
        assert_eq!(
            LongTask::begin(&request()).grant(),
            LongTaskGrant::Unrestricted
        );
    }

    #[test]
    fn calls_reach_the_backend_with_the_id() {
        let _g = setup();
        let f = Fake::arc();
        assert!(install_long_task_backend(f.clone()));
        assert_eq!(LongTask::available(), LongTaskGrant::Long);
        let t = LongTask::begin(&request().subtitle("3 files"));
        assert_eq!(t.grant(), LongTaskGrant::Long);
        t.set_progress(1, 3);
        t.set_text("Exporting", Some("2 files left"));
        t.finish(true);
        assert_eq!(
            f.take(),
            vec![
                Call::Begin("export".into(), "Exporting".into(), Some("3 files".into())),
                Call::Progress(7, 1, 3),
                Call::Text(7, "Exporting".into(), Some("2 files left".into())),
                Call::Finish(7, true),
            ]
        );
    }

    #[test]
    fn finish_and_drop_each_end_exactly_once() {
        let _g = setup();
        let f = Fake::arc();
        install_long_task_backend(f.clone());
        LongTask::begin(&request()).finish(false);
        drop(LongTask::begin(&request()));
        let finishes: Vec<Call> = f
            .take()
            .into_iter()
            .filter(|c| matches!(c, Call::Finish(..)))
            .collect();
        assert_eq!(
            finishes,
            vec![Call::Finish(7, false), Call::Finish(8, false)]
        );
    }

    #[test]
    fn a_task_the_backend_ended_ignores_later_calls() {
        let _g = setup();
        let f = Fake::arc();
        install_long_task_backend(f.clone());
        let t = LongTask::begin(&request());
        f.take();
        assert!(f.state().mark_ended());
        assert!(!f.state().mark_ended());
        t.set_progress(1, 2);
        t.set_text("late", Option::None);
        t.finish(true);
        assert!(f.take().is_empty());
        LongTask::begin(&request()).finish(true);
        assert_eq!(f.take().len(), 2);
    }

    #[test]
    fn the_backend_stop_is_read_back_and_the_first_wins() {
        let _g = setup();
        let f = Fake::arc();
        install_long_task_backend(f.clone());
        for first in [
            LongTaskStop::UserCancelled,
            LongTaskStop::Expired,
            LongTaskStop::CancelledOrExpired,
        ] {
            let t = LongTask::begin(&request());
            assert_eq!(t.stop_requested(), Option::None);
            f.state().request_stop(first);
            f.state().request_stop(LongTaskStop::Expired);
            f.state().request_stop(LongTaskStop::UserCancelled);
            assert_eq!(t.stop_requested(), Some(first));
        }
    }

    #[test]
    fn the_backend_sets_the_grant() {
        let _g = setup();
        let f = Fake::with(LongTaskGrant::ShortGrace, true);
        install_long_task_backend(f.clone());
        let t = LongTask::begin(&request());
        assert_eq!(t.grant(), LongTaskGrant::None);
        f.state().set_grant(LongTaskGrant::ShortGrace);
        assert_eq!(t.grant(), LongTaskGrant::ShortGrace);
    }

    /// Registers a callback on `t` that records what it is told.
    fn record_changes(t: &LongTask) -> Arc<Mutex<Vec<LongTaskChange>>> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let write = seen.clone();
        t.on_change(move |change| write.lock().unwrap().push(change));
        seen
    }

    fn begin_with_fake() -> (LongTask, Arc<LongTaskState>) {
        let f = Fake::arc();
        set_long_task_backend(f.clone());
        let t = LongTask::begin(&request());
        (t, f.state())
    }

    #[test]
    fn on_change_reports_the_first_stop_once_on_the_requesting_thread() {
        let _g = setup();
        let (t, state) = begin_with_fake();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let write = seen.clone();
        t.on_change(move |change| {
            let on = std::thread::current().id();
            write.lock().unwrap().push((change, on));
        });
        let requester = std::thread::spawn(move || {
            state.request_stop(LongTaskStop::UserCancelled);
            state.request_stop(LongTaskStop::Expired);
        });
        let on = requester.thread().id();
        requester.join().unwrap();
        assert_eq!(
            *seen.lock().unwrap(),
            [(LongTaskChange::Stop(LongTaskStop::UserCancelled), on)]
        );
    }

    #[test]
    fn on_change_reports_a_grant_only_when_it_differs() {
        let _g = setup();
        let (t, state) = begin_with_fake();
        let seen = record_changes(&t);
        state.set_grant(LongTaskGrant::Long);
        assert!(seen.lock().unwrap().is_empty());
        state.set_grant(LongTaskGrant::ShortGrace);
        state.set_grant(LongTaskGrant::ShortGrace);
        state.set_grant(LongTaskGrant::Long);
        assert_eq!(
            *seen.lock().unwrap(),
            [
                LongTaskChange::Grant(LongTaskGrant::ShortGrace),
                LongTaskChange::Grant(LongTaskGrant::Long),
            ]
        );
    }

    #[test]
    fn on_change_registered_after_a_stop_is_called_at_once() {
        let _g = setup();
        // The second task was also ended by the platform, as an expiry does.
        for platform_ended in [false, true] {
            let (t, state) = begin_with_fake();
            state.request_stop(LongTaskStop::Expired);
            if platform_ended {
                state.mark_ended();
            }
            let seen = record_changes(&t);
            let expired = [LongTaskChange::Stop(LongTaskStop::Expired)];
            assert_eq!(*seen.lock().unwrap(), expired);
            state.request_stop(LongTaskStop::UserCancelled);
            assert_eq!(*seen.lock().unwrap(), expired);
        }
    }

    #[test]
    fn a_stop_that_races_the_registration_is_reported_exactly_once() {
        let _g = setup();
        for _ in 0..200 {
            let (t, state) = begin_with_fake();
            let start = Arc::new(std::sync::Barrier::new(2));
            let ready = start.clone();
            let requester = std::thread::spawn(move || {
                ready.wait();
                state.request_stop(LongTaskStop::Expired);
            });
            start.wait();
            let seen = record_changes(&t);
            requester.join().unwrap();
            assert_eq!(seen.lock().unwrap().len(), 1);
        }
    }

    #[test]
    fn a_second_on_change_replaces_and_drops_the_first() {
        let _g = setup();
        let (t, state) = begin_with_fake();
        let old = record_changes(&t);
        let new = record_changes(&t);
        assert_eq!(Arc::strong_count(&old), 1);
        state.set_grant(LongTaskGrant::None);
        state.request_stop(LongTaskStop::Expired);
        assert!(old.lock().unwrap().is_empty());
        assert_eq!(new.lock().unwrap().len(), 2);
    }

    #[test]
    fn an_on_change_callback_may_call_back_into_the_task() {
        let _g = setup();
        let (t, state) = begin_with_fake();
        let t = Arc::new(t);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (task, write) = (Arc::downgrade(&t), seen.clone());
        t.on_change(move |_| {
            let task = task.upgrade().expect("the test holds the task");
            let now = (task.stop_requested(), task.grant());
            write.lock().unwrap().push(now);
            if now.0.is_some() {
                // Takes the callback lock, so this hangs if the caller still holds it.
                task.on_change(|_| {});
            }
        });
        state.set_grant(LongTaskGrant::ShortGrace);
        state.request_stop(LongTaskStop::Expired);
        assert_eq!(
            *seen.lock().unwrap(),
            [
                (Option::None, LongTaskGrant::ShortGrace),
                (Some(LongTaskStop::Expired), LongTaskGrant::ShortGrace),
            ]
        );
    }

    /// Registers a callback on `t` that records each change, then panics on a stop.
    fn panic_on_stop(t: &LongTask) -> Arc<Mutex<Vec<LongTaskChange>>> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let write = seen.clone();
        t.on_change(move |change| {
            write.lock().unwrap().push(change);
            if let LongTaskChange::Stop(stop) = change {
                panic!("a test panic on {stop:?}");
            }
        });
        seen
    }

    #[test]
    fn a_callback_that_panics_on_a_stop_does_not_unwind_the_backend_or_lose_the_state() {
        let _g = setup();
        // Registered before the stop, or after it, when registering replays the stop.
        for replayed in [false, true] {
            let f = Fake::arc();
            set_long_task_backend(f.clone());
            let t = LongTask::begin(&request());
            let seen = if replayed {
                f.state().request_stop(LongTaskStop::Expired);
                panic_on_stop(&t)
            } else {
                let seen = panic_on_stop(&t);
                f.state().request_stop(LongTaskStop::Expired);
                seen
            };
            assert_eq!(t.stop_requested(), Some(LongTaskStop::Expired));
            f.state().set_grant(LongTaskGrant::ShortGrace);
            assert_eq!(t.grant(), LongTaskGrant::ShortGrace);
            assert_eq!(
                *seen.lock().unwrap(),
                [
                    LongTaskChange::Stop(LongTaskStop::Expired),
                    LongTaskChange::Grant(LongTaskGrant::ShortGrace),
                ]
            );
            t.finish(false);
            assert_eq!(f.take().last(), Some(&Call::Finish(7, false)));
        }
    }

    #[test]
    fn a_callback_that_panics_on_a_grant_does_not_unwind_the_backend_or_lose_the_state() {
        let _g = setup();
        let (t, state) = begin_with_fake();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let write = seen.clone();
        t.on_change(move |change| {
            write.lock().unwrap().push(change);
            assert!(!matches!(change, LongTaskChange::Grant(_)), "a test panic");
        });
        state.set_grant(LongTaskGrant::ShortGrace);
        assert_eq!(t.grant(), LongTaskGrant::ShortGrace);
        state.request_stop(LongTaskStop::Expired);
        assert_eq!(
            *seen.lock().unwrap(),
            [
                LongTaskChange::Grant(LongTaskGrant::ShortGrace),
                LongTaskChange::Stop(LongTaskStop::Expired),
            ]
        );
    }

    /// A captured value whose drop is counted and panics. The payload panics when dropped too.
    struct PanicOnDrop(Arc<AtomicU8>);

    struct PanickingPayload;

    impl Drop for PanickingPayload {
        fn drop(&mut self) {
            panic!("a test panic from dropping a payload");
        }
    }

    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
            std::panic::panic_any(PanickingPayload);
        }
    }

    impl PanicOnDrop {
        fn new() -> (PanicOnDrop, Arc<AtomicU8>) {
            let drops = Arc::new(AtomicU8::new(0));
            (PanicOnDrop(drops.clone()), drops)
        }
    }

    /// Runs `f`, which must not unwind. The payload is leaked: the test harness would drop it
    /// and hang.
    fn contained<R>(f: impl FnOnce() -> R) -> R {
        catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|payload| {
            std::mem::forget(payload);
            panic!("a panic left the call");
        })
    }

    #[test]
    fn a_callback_that_panics_when_dropped_does_not_unwind_the_call_that_ends_the_task() {
        let _g = setup();
        let (t, state) = begin_with_fake();
        let (value, drops) = PanicOnDrop::new();
        t.on_change(move |_| assert_eq!(value.0.load(Ordering::SeqCst), 0));
        assert!(contained(|| state.mark_ended()));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert!(!state.mark_ended());
        t.finish(true);

        // Ended by the app instead, the backend is still told.
        let f = Fake::arc();
        set_long_task_backend(f.clone());
        let t = LongTask::begin(&request());
        let (value, drops) = PanicOnDrop::new();
        t.on_change(move |_| assert_eq!(value.0.load(Ordering::SeqCst), 0));
        contained(|| t.finish(true));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(f.take().last(), Some(&Call::Finish(7, true)));
    }

    #[test]
    fn a_callback_that_panics_when_dropped_can_be_replaced() {
        let _g = setup();
        let (t, state) = begin_with_fake();
        let (value, drops) = PanicOnDrop::new();
        t.on_change(move |_| assert_eq!(value.0.load(Ordering::SeqCst), 0));
        let seen = contained(|| record_changes(&t));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        state.request_stop(LongTaskStop::Expired);
        assert_eq!(
            *seen.lock().unwrap(),
            [LongTaskChange::Stop(LongTaskStop::Expired)]
        );
    }

    #[test]
    fn a_callback_that_panics_when_run_and_again_when_dropped_is_contained() {
        let _g = setup();
        let (t, state) = begin_with_fake();
        let (value, drops) = PanicOnDrop::new();
        let ending = state.clone();
        t.on_change(move |_| {
            // Leaves the running call with the last reference to this callback.
            ending.mark_ended();
            std::panic::panic_any(PanicOnDrop(value.0.clone()));
        });
        contained(|| state.request_stop(LongTaskStop::Expired));
        assert_eq!(drops.load(Ordering::SeqCst), 2);
        assert_eq!(t.stop_requested(), Some(LongTaskStop::Expired));
    }

    #[test]
    fn on_change_is_not_called_after_finish_and_is_dropped() {
        let _g = setup();
        let (t, state) = begin_with_fake();
        let seen = record_changes(&t);
        t.finish(true);
        assert_eq!(Arc::strong_count(&seen), 1);
        state.set_grant(LongTaskGrant::None);
        state.request_stop(LongTaskStop::Expired);
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn a_second_task_is_refused_until_the_first_ends() {
        let _g = setup();
        let f = Fake::arc();
        install_long_task_backend(f.clone());
        let first = LongTask::begin(&request());
        f.take();

        let second = LongTask::begin(&request());
        assert_eq!(second.grant(), LongTaskGrant::None);
        second.set_progress(1, 2);
        second.set_text("x", Option::None);
        assert_eq!(second.stop_requested(), Option::None);
        second.finish(true);
        assert!(f.take().is_empty());
        // Ending the refused task must not free the live task's slot.
        assert_eq!(LongTask::begin(&request()).grant(), LongTaskGrant::None);
        assert!(f.take().is_empty());

        first.finish(true);
        let next = LongTask::begin(&request());
        assert_eq!(next.grant(), LongTaskGrant::Long);
        assert_eq!(f.take().len(), 2);
    }

    #[test]
    fn install_keeps_first_set_replaces() {
        let _g = setup();
        let a = Fake::arc();
        let b = Fake::arc();
        assert!(install_long_task_backend(a.clone()));
        assert!(!install_long_task_backend(b.clone()));
        LongTask::begin(&request()).finish(true);
        assert_eq!(a.take().len(), 2);
        assert!(b.take().is_empty());
        set_long_task_backend(b.clone());
        LongTask::begin(&request()).finish(true);
        assert_eq!(b.take().len(), 2);
        assert!(a.take().is_empty());
    }

    #[test]
    fn task_is_send_and_sync_and_finishes_on_another_thread() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<LongTask>();
        let _g = setup();
        let f = Fake::arc();
        install_long_task_backend(f.clone());
        let t = LongTask::begin(&request());
        std::thread::spawn(move || t.finish(true)).join().unwrap();
        assert_eq!(f.take().last(), Some(&Call::Finish(7, true)));
    }

    #[test]
    #[should_panic(expected = "LongTask::begin was called off the UI thread")]
    fn begin_off_ui_thread_panics() {
        let _g = setup();
        let r = std::thread::spawn(|| {
            let _task = LongTask::begin(&request());
        })
        .join();
        if let Err(e) = r {
            std::panic::resume_unwind(e);
        }
    }
}
