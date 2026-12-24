//! The iOS `frust::LongTask` backend: a `BGContinuedProcessingTask` on iOS 26 and later,
//! and a UIKit background assertion everywhere else.
//!
//! [`LongTasks`] orders the calls and holds no Objective-C, so host tests drive it with a
//! fake [`Platform`]; the `ios` module supplies the real one.
//!
//! BackgroundTasks aborts the process, rather than returning an error, when a request is
//! submitted with no launch handler registered or when an identifier is registered twice.
//! It also silently drops a request submitted while a task is live. So the handler is
//! registered at most once per process, before the first submit, and a request goes in
//! only while the [`System`] slot is idle.
//!
//! The launch handler runs off the main thread; the task it delivers is configured there,
//! handed over once, and from then on messaged only on the main thread. The lock is never
//! held across a [`Platform`] call.

use std::sync::{Arc, Mutex, MutexGuard};

use frust_reactive::{
    LongTaskBackend, LongTaskGrant, LongTaskRequest, LongTaskState, LongTaskStop,
};

/// The request identifier of the app with `bundle_id`: the system requires the bundle
/// identifier as its prefix, and the app's `Info.plist` lists the same value.
fn request_identifier(bundle_id: &str) -> String {
    format!("{bundle_id}.frust-long-task")
}

/// What the app last asked the system to show.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    title: String,
    subtitle: Option<String>,
    /// Completed and total units, once reported.
    progress: Option<(u64, u64)>,
}

/// Work that must run on the main thread, through [`LongTasks::run`].
#[derive(Clone, Copy, Debug, PartialEq)]
enum Job {
    /// Send changed text and progress to the running task.
    Apply,
    /// Complete the task the app finished.
    Complete,
    /// The launch handler had its time to run for this id.
    LaunchTimeout(u64),
}

/// The system calls [`LongTasks`] orders.
trait Platform: Send + Sync + 'static {
    /// A delivered system task.
    type Task: Clone + Send + 'static;

    /// Whether the OS and the app's `Info.plist` allow continued processing. Without this
    /// neither `register` nor `submit` may be called.
    fn supported(&self) -> bool;
    /// Register the launch handler. A second call aborts the process.
    fn register(&self) -> bool;
    /// Submit a request. Aborts the process when no handler is registered.
    fn submit(&self, shown: &Shown) -> Result<(), String>;
    /// Ask `state` to stop when the system expires `task`.
    fn watch_expiry(&self, task: &Self::Task, state: Arc<LongTaskState>);
    fn apply_text(&self, task: &Self::Task, title: &str, subtitle: Option<&str>);
    fn apply_progress(&self, task: &Self::Task, done: u64, total: u64);
    fn complete(&self, task: &Self::Task, success: bool);
    /// Take a background assertion that reports its expiry to
    /// [`LongTasks::assertion_expired`] with `id`. Main thread.
    fn begin_assertion(&self, id: u64) -> Option<usize>;
    fn end_assertion(&self, assertion: usize);
    /// Run `job` on the main thread: now if this is the main thread, else queued.
    fn on_main(&self, job: Job);
    /// Run [`Job::LaunchTimeout`] for `id` on the main thread after a few seconds.
    fn arm_launch_timeout(&self, id: u64);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Registration {
    Untried,
    Registered,
    Failed,
}

/// The one system task this process may have.
enum System<T> {
    /// Nothing submitted, so a submit is allowed.
    Idle,
    /// Submitted; the launch handler has not run. `finished` holds an early finish.
    Waiting {
        id: u64,
        finished: Option<bool>,
    },
    /// The launch handler is configuring the task.
    Launching {
        id: u64,
        finished: Option<bool>,
    },
    Running {
        id: u64,
        task: T,
    },
    /// Finished by the app; [`Job::Complete`] has yet to tell the system.
    Ending {
        task: T,
        success: bool,
    },
}

/// The task the app holds.
struct Live {
    id: u64,
    name: String,
    state: Arc<LongTaskState>,
    shown: Shown,
    text_changed: bool,
    progress_changed: bool,
    /// Held instead of a system task on the fallback path.
    assertion: Option<usize>,
}

struct Inner<T> {
    registration: Registration,
    last_id: u64,
    system: System<T>,
    live: Option<Live>,
}

struct LongTasks<P: Platform> {
    platform: P,
    inner: Mutex<Inner<P::Task>>,
}

impl<P: Platform> LongTasks<P> {
    fn new(platform: P) -> Self {
        Self {
            platform,
            inner: Mutex::new(Inner {
                registration: Registration::Untried,
                last_id: 0,
                system: System::Idle,
                live: None,
            }),
        }
    }

    fn inner(&self) -> MutexGuard<'_, Inner<P::Task>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Register the launch handler on first use and answer whether it is registered.
    fn registered(&self) -> bool {
        {
            let mut inner = self.inner();
            if inner.registration != Registration::Untried {
                return inner.registration == Registration::Registered;
            }
            // Recorded before the call: no path may reach `register` a second time.
            inner.registration = Registration::Failed;
        }
        let registered = self.platform.register();
        if registered {
            self.inner().registration = Registration::Registered;
        } else {
            log::warn!(
                "frust-background-task: the system refused the long-task launch handler; \
                 long tasks get only a short grace in this process"
            );
        }
        registered
    }

    /// Submit a request for the live task `id`. On `false` nothing was submitted.
    fn submit(&self, id: u64, shown: &Shown, state: &LongTaskState) -> bool {
        if !self.platform.supported() || !self.registered() {
            return false;
        }
        {
            let mut inner = self.inner();
            if !matches!(inner.system, System::Idle) {
                return false;
            }
            // Before the call: the launch handler may run before `submit` returns.
            inner.system = System::Waiting { id, finished: None };
        }
        state.set_grant(LongTaskGrant::Long);
        match self.platform.submit(shown) {
            Ok(()) => {
                self.platform.arm_launch_timeout(id);
                true
            }
            Err(reason) => {
                log::warn!("frust-background-task: long task not started: {reason}");
                self.inner().system = System::Idle;
                false
            }
        }
    }

    /// Protect the live task `id` with a background assertion. Main thread.
    fn fall_back(&self, id: u64) {
        let Some((state, name)) = self
            .inner()
            .live
            .as_ref()
            .filter(|live| live.id == id)
            .map(|live| (live.state.clone(), live.name.clone()))
        else {
            return;
        };
        let Some(assertion) = self.platform.begin_assertion(id) else {
            state.set_grant(LongTaskGrant::None);
            log::warn!("frust-background-task: long task {name:?} runs unprotected");
            return;
        };
        state.set_grant(LongTaskGrant::ShortGrace);
        let kept = match self.inner().live.as_mut().filter(|live| live.id == id) {
            Some(live) => {
                live.assertion = Some(assertion);
                true
            }
            None => false,
        };
        // Finished on another thread meanwhile.
        if !kept {
            self.platform.end_assertion(assertion);
        }
    }

    /// The assertion of task `id` ran out. UIKit calls this on the main thread and kills
    /// an app that still holds the assertion when it returns.
    fn assertion_expired(&self, id: u64) {
        let expired = self
            .inner()
            .live
            .take_if(|live| live.id == id && live.assertion.is_some());
        if let Some(live) = expired {
            live.state.request_stop(LongTaskStop::Expired);
            live.state.mark_ended();
            if let Some(assertion) = live.assertion {
                self.platform.end_assertion(assertion);
            }
        }
    }

    /// The launch handler delivered `task`. Runs on the system's background queue.
    fn deliver(&self, task: P::Task) {
        let claimed = {
            let mut inner = self.inner();
            let waiting = match inner.system {
                System::Waiting { id, finished } => Some((id, finished)),
                _ => None,
            };
            waiting.map(|(id, finished)| {
                inner.system = System::Launching { id, finished };
                let state = inner.live.as_ref().filter(|live| live.id == id);
                (id, state.map(|live| live.state.clone()))
            })
        };
        let Some((id, state)) = claimed else {
            // Its launch timeout has passed, so no one waits for it.
            log::debug!("frust-background-task: late long-task launch ended");
            self.platform.complete(&task, false);
            return;
        };
        if let Some(state) = state {
            self.platform.watch_expiry(&task, state);
        }
        let job = {
            let mut inner = self.inner();
            let finished = match inner.system {
                System::Launching { finished, .. } => finished,
                _ => None,
            };
            if let Some(success) = finished {
                inner.system = System::Ending { task, success };
                Job::Complete
            } else {
                inner.system = System::Running { id, task };
                if let Some(live) = inner.live.as_mut() {
                    live.text_changed = true;
                    live.progress_changed = live.shown.progress.is_some();
                }
                Job::Apply
            }
        };
        self.platform.on_main(job);
    }

    /// Run a [`Job`]. Main thread.
    fn run(&self, job: Job) {
        match job {
            Job::Apply => self.apply(),
            Job::Complete => self.complete(),
            Job::LaunchTimeout(id) => self.launch_timeout(id),
        }
    }

    fn apply(&self) {
        let (task, shown, text, progress) = {
            let mut inner = self.inner();
            let Inner { system, live, .. } = &mut *inner;
            let (System::Running { task, .. }, Some(live)) = (system, live) else {
                return;
            };
            let text = std::mem::take(&mut live.text_changed);
            let progress = std::mem::take(&mut live.progress_changed);
            (task.clone(), live.shown.clone(), text, progress)
        };
        if text {
            self.platform
                .apply_text(&task, &shown.title, shown.subtitle.as_deref());
        }
        if progress && let Some((done, total)) = shown.progress {
            self.platform.apply_progress(&task, done, total);
        }
    }

    fn complete(&self) {
        let ending = {
            let mut inner = self.inner();
            match std::mem::replace(&mut inner.system, System::Idle) {
                System::Ending { task, success } => Some((task, success)),
                other => {
                    inner.system = other;
                    None
                }
            }
        };
        if let Some((task, success)) = ending {
            self.platform.complete(&task, success);
        }
    }

    fn launch_timeout(&self, id: u64) {
        {
            let mut inner = self.inner();
            match inner.system {
                System::Waiting { id: waiting, .. } if waiting == id => {
                    inner.system = System::Idle;
                }
                _ => return,
            }
        }
        log::warn!("frust-background-task: the system accepted a long task but never ran it");
        self.fall_back(id);
    }

    /// Change what the live task `id` shows, and queue one [`Job::Apply`] for any number
    /// of changes made before it runs.
    fn update(&self, id: u64, change: impl FnOnce(&mut Live)) {
        let queue = {
            let mut inner = self.inner();
            let Inner { system, live, .. } = &mut *inner;
            let Some(live) = live.as_mut().filter(|live| live.id == id) else {
                return;
            };
            let queued = live.text_changed || live.progress_changed;
            change(live);
            !queued && matches!(system, System::Running { .. })
        };
        if queue {
            self.platform.on_main(Job::Apply);
        }
    }
}

impl<P: Platform> LongTaskBackend for LongTasks<P> {
    fn available(&self) -> LongTaskGrant {
        if self.platform.supported() && self.inner().registration != Registration::Failed {
            LongTaskGrant::Long
        } else {
            LongTaskGrant::ShortGrace
        }
    }

    fn begin(&self, request: &LongTaskRequest, state: &Arc<LongTaskState>) -> u64 {
        // A task finished on another thread may still have its completion queued.
        self.complete();
        let shown = Shown {
            title: request.title().to_owned(),
            subtitle: request.subtitle_text().map(str::to_owned),
            progress: None,
        };
        let id = {
            let mut inner = self.inner();
            if inner.live.is_some() {
                state.set_grant(LongTaskGrant::None);
                return 0;
            }
            inner.last_id += 1;
            inner.live = Some(Live {
                id: inner.last_id,
                name: request.name().to_owned(),
                state: state.clone(),
                shown: shown.clone(),
                text_changed: false,
                progress_changed: false,
                assertion: None,
            });
            inner.last_id
        };
        if !self.submit(id, &shown, state) {
            self.fall_back(id);
        }
        id
    }

    fn set_progress(&self, id: u64, done: u64, total: u64) {
        self.update(id, |live| {
            live.shown.progress = Some((done, total));
            live.progress_changed = true;
        });
    }

    fn set_text(&self, id: u64, title: &str, subtitle: Option<&str>) {
        self.update(id, |live| {
            live.shown.title = title.to_owned();
            live.shown.subtitle = subtitle.map(str::to_owned);
            live.text_changed = true;
        });
    }

    fn finish(&self, id: u64, success: bool, _state: &Arc<LongTaskState>) {
        let (assertion, ending) = {
            let mut inner = self.inner();
            let Some(live) = inner.live.take_if(|live| live.id == id) else {
                return;
            };
            let mut ending = false;
            inner.system = match std::mem::replace(&mut inner.system, System::Idle) {
                System::Waiting { id: own, .. } if own == id => System::Waiting {
                    id,
                    finished: Some(success),
                },
                System::Launching { id: own, .. } if own == id => System::Launching {
                    id,
                    finished: Some(success),
                },
                System::Running { id: own, task } if own == id => {
                    ending = true;
                    System::Ending { task, success }
                }
                other => other,
            };
            (live.assertion, ending)
        };
        if let Some(assertion) = assertion {
            self.platform.end_assertion(assertion);
        }
        if ending {
            self.platform.on_main(Job::Complete);
        }
    }
}

#[cfg(target_os = "ios")]
pub(crate) use ios::install;

#[cfg(target_os = "ios")]
mod ios {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::ptr::NonNull;
    use std::sync::{Arc, LazyLock, OnceLock};
    use std::time::Duration;

    use block2::RcBlock;
    use dispatch2::{DispatchQueue, DispatchTime};
    use frust_reactive::{LongTaskState, LongTaskStop, install_long_task_backend};
    use objc2::rc::Retained;
    use objc2::runtime::AnyClass;
    use objc2::{AnyThread, MainThreadMarker, available};
    use objc2_background_tasks::{
        BGContinuedProcessingTask, BGContinuedProcessingTaskRequest,
        BGContinuedProcessingTaskRequestSubmissionStrategy, BGTask, BGTaskScheduler,
    };
    use objc2_foundation::{NSArray, NSBundle, NSProgressReporting, NSString};
    use objc2_ui_kit::{UIApplication, UIBackgroundTaskInvalid};

    use super::{Job, LongTasks, Platform, Shown, request_identifier};
    use crate::apple::end_on_main;

    /// How long a submitted request may wait for its launch handler, which normally runs
    /// within milliseconds. An estimate, short enough to pass before the system suspends
    /// an app that has just left the foreground.
    const LAUNCH_TIMEOUT: Duration = Duration::from_secs(3);

    /// One per process, as the launch handler registration is.
    static TASKS: LazyLock<Arc<LongTasks<Ios>>> =
        LazyLock::new(|| Arc::new(LongTasks::new(Ios::default())));

    /// Install the long-task backend if none is installed yet.
    pub(crate) fn install() {
        install_long_task_backend(TASKS.clone());
    }

    #[derive(Default)]
    struct Ios {
        /// The permitted request identifier; `None` rules continued processing out.
        identifier: OnceLock<Option<String>>,
    }

    impl Ios {
        fn identifier(&self) -> Option<&str> {
            self.identifier.get_or_init(permitted_identifier).as_deref()
        }
    }

    /// The request identifier, if this OS has continued processing and the app's
    /// `Info.plist` permits the identifier. Logs why not, once.
    fn permitted_identifier() -> Option<String> {
        if !available!(ios = 26.0) {
            return None;
        }
        let bundle = NSBundle::mainBundle();
        let identifier = request_identifier(&bundle.bundleIdentifier()?.to_string());
        let permitted = bundle
            .objectForInfoDictionaryKey(&NSString::from_str("BGTaskSchedulerPermittedIdentifiers"))
            .and_then(|value| value.downcast::<NSArray>().ok())
            .is_some_and(|values| values.containsObject(&NSString::from_str(&identifier)));
        if !permitted {
            log::warn!(
                "frust-background-task: long tasks get only a short grace: the plugin's \
                 `long-task` feature is not enabled ({identifier} is not in the app's \
                 BGTaskSchedulerPermittedIdentifiers)"
            );
            return None;
        }
        // The class is missing at run time when the app does not link the framework.
        if AnyClass::get(c"BGContinuedProcessingTaskRequest").is_none() {
            log::warn!(
                "frust-background-task: long tasks get only a short grace: the app does \
                 not link BackgroundTasks.framework"
            );
            return None;
        }
        Some(identifier)
    }

    /// A delivered task, handed from the launch handler's thread to the main thread.
    #[derive(Clone)]
    struct TaskHandle(Retained<BGContinuedProcessingTask>);

    // SAFETY: the launch handler's thread configures the task before it stores the handle
    // and does not touch it again; every later message is sent on the main thread. What
    // remains for other threads is retain and release, which are atomic.
    unsafe impl Send for TaskHandle {}

    /// The body of the launch handler.
    fn launched(task: NonNull<BGTask>) {
        // SAFETY: the system passes a valid task that lives at least as long as this call.
        let Some(task) = (unsafe { Retained::retain(task.as_ptr()) }) else {
            return;
        };
        match task.downcast::<BGContinuedProcessingTask>() {
            Ok(task) => TASKS.deliver(TaskHandle(task)),
            // SAFETY: a live task no one else holds, completed once.
            Err(task) => unsafe { task.setTaskCompletedWithSuccess(false) },
        }
    }

    impl Platform for Ios {
        type Task = TaskHandle;

        fn supported(&self) -> bool {
            self.identifier().is_some()
        }

        fn register(&self) -> bool {
            let Some(identifier) = self.identifier() else {
                return false;
            };
            let handler = RcBlock::new(|task: NonNull<BGTask>| {
                if catch_unwind(AssertUnwindSafe(|| launched(task))).is_err() {
                    log::error!("frust-background-task: the long-task launch handler panicked");
                }
            });
            // SAFETY: the identifier is permitted, `LongTasks::registered` makes this the
            // process's only registration, and with no queue the handler runs on a system
            // queue: it captures nothing, so any thread may run it.
            unsafe {
                BGTaskScheduler::sharedScheduler()
                    .registerForTaskWithIdentifier_usingQueue_launchHandler(
                        &NSString::from_str(identifier),
                        None,
                        &handler,
                    )
            }
        }

        fn submit(&self, shown: &Shown) -> Result<(), String> {
            let identifier = self.identifier().ok_or("not supported")?;
            // SAFETY: the class exists (`permitted_identifier` looked it up) and the
            // arguments are live strings, which the request copies. `LongTasks::submit`
            // registered the launch handler first, without which submitting aborts.
            unsafe {
                let request = BGContinuedProcessingTaskRequest::initWithIdentifier_title_subtitle(
                    BGContinuedProcessingTaskRequest::alloc(),
                    &NSString::from_str(identifier),
                    &NSString::from_str(&shown.title),
                    &NSString::from_str(shown.subtitle.as_deref().unwrap_or_default()),
                );
                request.setStrategy(BGContinuedProcessingTaskRequestSubmissionStrategy::Fail);
                BGTaskScheduler::sharedScheduler().submitTaskRequest_error(&request)
            }
            .map_err(|e| format!("{} (code {})", e.localizedDescription(), e.code()))
        }

        fn watch_expiry(&self, task: &TaskHandle, state: Arc<LongTaskState>) {
            // The system does not say whether the user stopped the task or it ran out.
            let handler =
                RcBlock::new(move || state.request_stop(LongTaskStop::CancelledOrExpired));
            // SAFETY: the launch handler's thread is still the task's only user. The task
            // copies the block, whose one capture is `Send + Sync`, so any thread may run it.
            unsafe { task.0.setExpirationHandler(Some(&handler)) };
        }

        fn apply_text(&self, task: &TaskHandle, title: &str, subtitle: Option<&str>) {
            let title = NSString::from_str(title);
            let subtitle = NSString::from_str(subtitle.unwrap_or_default());
            // SAFETY: a live, uncompleted task on the main thread, and live strings.
            unsafe { task.0.updateTitle_subtitle(&title, &subtitle) };
        }

        fn apply_progress(&self, task: &TaskHandle, done: u64, total: u64) {
            // A new task's progress is indeterminate until it has a total.
            if total == 0 {
                return;
            }
            let units = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
            let progress = task.0.progress();
            progress.setTotalUnitCount(units(total));
            progress.setCompletedUnitCount(units(done.min(total)));
        }

        fn complete(&self, task: &TaskHandle, success: bool) {
            // SAFETY: a live task; `LongTasks` gives each one up as it completes it, so
            // this runs once per task, on the only thread using it.
            unsafe { task.0.setTaskCompletedWithSuccess(success) };
        }

        fn begin_assertion(&self, id: u64) -> Option<usize> {
            let mtm = MainThreadMarker::new()?;
            // UIKit runs this on the main thread, which is busy here until the caller has
            // stored the assertion.
            let expired = RcBlock::new(move || TASKS.assertion_expired(id));
            let assertion = UIApplication::sharedApplication(mtm)
                .beginBackgroundTaskWithName_expirationHandler(
                    Some(&NSString::from_str("frust-long-task")),
                    Some(&expired),
                );
            // SAFETY: a constant UIKit exports and never writes.
            (assertion != unsafe { UIBackgroundTaskInvalid }).then_some(assertion)
        }

        fn end_assertion(&self, assertion: usize) {
            end_on_main(assertion);
        }

        fn on_main(&self, job: Job) {
            if MainThreadMarker::new().is_some() {
                TASKS.run(job);
            } else {
                DispatchQueue::main().exec_async(move || TASKS.run(job));
            }
        }

        fn arm_launch_timeout(&self, id: u64) {
            let job = Job::LaunchTimeout(id);
            let armed = DispatchTime::try_from(LAUNCH_TIMEOUT).is_ok_and(|when| {
                DispatchQueue::main()
                    .after(when, move || TASKS.run(job))
                    .is_ok()
            });
            if !armed {
                TASKS.run(job);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use frust_reactive::{LongTask, set_long_task_backend};

    use super::*;

    /// The core allows one live task per process, so these tests run one at a time.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    #[derive(Clone, Debug, PartialEq)]
    enum Call {
        Register,
        Submit(String, Option<String>),
        Watch(u32),
        Text(u32, String, Option<String>),
        Progress(u32, u64, u64),
        Complete(u32, bool),
        BeginAssertion(u64),
        EndAssertion(usize),
    }

    #[derive(Default)]
    struct Script {
        unsupported: bool,
        register_fails: bool,
        submit_fails: bool,
        assertion_refused: bool,
        calls: Vec<Call>,
        jobs: Vec<Job>,
        timeouts: Vec<u64>,
        watched: Vec<Arc<LongTaskState>>,
    }

    #[derive(Clone, Default)]
    struct FakePlatform(Arc<Mutex<Script>>);

    impl FakePlatform {
        fn script(&self) -> MutexGuard<'_, Script> {
            self.0.lock().unwrap_or_else(|e| e.into_inner())
        }

        fn record(&self, call: Call) {
            self.script().calls.push(call);
        }

        fn take(&self) -> Vec<Call> {
            std::mem::take(&mut self.script().calls)
        }
    }

    impl Platform for FakePlatform {
        type Task = u32;

        fn supported(&self) -> bool {
            !self.script().unsupported
        }
        fn register(&self) -> bool {
            self.record(Call::Register);
            !self.script().register_fails
        }
        fn submit(&self, shown: &Shown) -> Result<(), String> {
            self.record(Call::Submit(shown.title.clone(), shown.subtitle.clone()));
            match self.script().submit_fails {
                true => Err("busy".into()),
                false => Ok(()),
            }
        }
        fn watch_expiry(&self, task: &u32, state: Arc<LongTaskState>) {
            self.record(Call::Watch(*task));
            self.script().watched.push(state);
        }
        fn apply_text(&self, task: &u32, title: &str, subtitle: Option<&str>) {
            self.record(Call::Text(*task, title.into(), subtitle.map(str::to_owned)));
        }
        fn apply_progress(&self, task: &u32, done: u64, total: u64) {
            self.record(Call::Progress(*task, done, total));
        }
        fn complete(&self, task: &u32, success: bool) {
            self.record(Call::Complete(*task, success));
        }
        fn begin_assertion(&self, id: u64) -> Option<usize> {
            self.record(Call::BeginAssertion(id));
            (!self.script().assertion_refused).then_some(100 + id as usize)
        }
        fn end_assertion(&self, assertion: usize) {
            self.record(Call::EndAssertion(assertion));
        }
        fn on_main(&self, job: Job) {
            self.script().jobs.push(job);
        }
        fn arm_launch_timeout(&self, id: u64) {
            self.script().timeouts.push(id);
        }
    }

    struct Rig {
        tasks: Arc<LongTasks<FakePlatform>>,
        fake: FakePlatform,
        _serial: MutexGuard<'static, ()>,
    }

    impl Rig {
        fn new(script: Script) -> Rig {
            let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
            let fake = FakePlatform(Arc::new(Mutex::new(script)));
            let tasks = Arc::new(LongTasks::new(fake.clone()));
            set_long_task_backend(tasks.clone());
            Rig {
                tasks,
                fake,
                _serial: serial,
            }
        }

        /// Run the queued main-thread jobs and return every call made since the last look.
        fn pump(&self) -> Vec<Call> {
            loop {
                let jobs = std::mem::take(&mut self.fake.script().jobs);
                if jobs.is_empty() {
                    return self.fake.take();
                }
                for job in jobs {
                    self.tasks.run(job);
                }
            }
        }

        fn time_out(&self) {
            let ids = std::mem::take(&mut self.fake.script().timeouts);
            for id in ids {
                self.tasks.run(Job::LaunchTimeout(id));
            }
        }
    }

    fn begin() -> LongTask {
        LongTask::begin(&LongTaskRequest::new("export", "Exporting").subtitle("3 files"))
    }

    fn submitted() -> Call {
        Call::Submit("Exporting".into(), Some("3 files".into()))
    }

    fn original_text(task: u32) -> Call {
        Call::Text(task, "Exporting".into(), Some("3 files".into()))
    }

    #[test]
    fn the_identifier_extends_the_bundle_identifier() {
        assert_eq!(
            request_identifier("com.example.app"),
            "com.example.app.frust-long-task"
        );
    }

    #[test]
    fn a_task_registers_submits_reports_and_completes_in_order() {
        let rig = Rig::new(Script::default());
        assert_eq!(LongTask::available(), LongTaskGrant::Long);
        let task = begin();
        assert_eq!(task.grant(), LongTaskGrant::Long);
        assert_eq!(rig.pump(), [Call::Register, submitted()]);
        rig.tasks.deliver(1);
        assert_eq!(rig.pump(), [Call::Watch(1), original_text(1)]);
        task.set_progress(1, 3);
        assert_eq!(rig.pump(), [Call::Progress(1, 1, 3)]);
        task.set_text("Nearly done", None);
        assert_eq!(rig.pump(), [Call::Text(1, "Nearly done".into(), None)]);
        task.finish(true);
        assert_eq!(rig.pump(), [Call::Complete(1, true)]);
        rig.time_out();
        assert_eq!(rig.pump(), []);
    }

    #[test]
    fn updates_before_the_launch_are_applied_when_it_comes() {
        let rig = Rig::new(Script::default());
        let task = begin();
        task.set_progress(1, 4);
        task.set_progress(2, 4);
        task.set_text("Halfway", None);
        assert_eq!(rig.pump(), [Call::Register, submitted()]);
        rig.tasks.deliver(1);
        assert_eq!(
            rig.pump(),
            [
                Call::Watch(1),
                Call::Text(1, "Halfway".into(), None),
                Call::Progress(1, 2, 4)
            ]
        );
    }

    #[test]
    fn a_burst_of_updates_queues_one_job_with_the_latest_values() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.tasks.deliver(1);
        rig.pump();
        for done in 0..50 {
            task.set_progress(done, 50);
        }
        assert_eq!(rig.fake.script().jobs, [Job::Apply]);
        assert_eq!(rig.pump(), [Call::Progress(1, 49, 50)]);
    }

    #[test]
    fn a_finish_before_the_launch_completes_the_task_when_it_comes() {
        for success in [true, false] {
            let rig = Rig::new(Script::default());
            begin().finish(success);
            assert_eq!(rig.pump(), [Call::Register, submitted()]);
            rig.tasks.deliver(1);
            assert_eq!(rig.pump(), [Call::Complete(1, success)]);
            begin().finish(true);
            assert_eq!(rig.pump(), [submitted()]);
        }
    }

    #[test]
    fn an_expiry_then_a_finish_completes_once() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.tasks.deliver(1);
        rig.pump();
        rig.fake.script().watched[0].request_stop(LongTaskStop::CancelledOrExpired);
        assert_eq!(
            task.stop_requested(),
            Some(LongTaskStop::CancelledOrExpired)
        );
        assert_eq!(rig.pump(), []);
        task.finish(false);
        rig.tasks.run(Job::Complete);
        assert_eq!(rig.pump(), [Call::Complete(1, false)]);
    }

    #[test]
    fn the_next_task_starts_clean_on_the_same_registration() {
        let rig = Rig::new(Script::default());
        let first = begin();
        rig.tasks.deliver(1);
        first.set_progress(2, 3);
        rig.pump();
        first.finish(true);
        // The completion is still queued; it must go out before the next submit.
        let second = begin();
        assert_eq!(rig.pump(), [Call::Complete(1, true), submitted()]);
        assert_eq!(second.grant(), LongTaskGrant::Long);
        rig.tasks.deliver(2);
        assert_eq!(rig.pump(), [Call::Watch(2), original_text(2)]);
        // The first task's timeout has no say over the second.
        rig.time_out();
        assert_eq!(rig.pump(), []);
    }

    #[test]
    fn a_begin_while_a_task_is_live_never_submits() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.tasks.deliver(1);
        rig.pump();
        let other = rig.fake.script().watched[0].clone();
        let request = LongTaskRequest::new("other", "Other");
        assert_eq!(rig.tasks.begin(&request, &other), 0);
        assert_eq!(rig.pump(), []);
        task.finish(true);
        assert_eq!(rig.pump(), [Call::Complete(1, true)]);
    }

    #[test]
    fn a_begin_while_a_finished_task_awaits_its_launch_falls_back() {
        let rig = Rig::new(Script::default());
        begin().finish(true);
        rig.pump();
        let second = begin();
        assert_eq!(second.grant(), LongTaskGrant::ShortGrace);
        assert_eq!(rig.pump(), [Call::BeginAssertion(2)]);
        rig.tasks.deliver(1);
        assert_eq!(rig.pump(), [Call::Complete(1, true)]);
        second.finish(true);
        assert_eq!(rig.pump(), [Call::EndAssertion(102)]);
    }

    #[test]
    fn a_launch_timeout_falls_back_and_a_late_launch_is_ended() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.pump();
        rig.time_out();
        assert_eq!(task.grant(), LongTaskGrant::ShortGrace);
        assert_eq!(rig.pump(), [Call::BeginAssertion(1)]);
        rig.tasks.deliver(1);
        assert_eq!(rig.pump(), [Call::Complete(1, false)]);
        assert_eq!(task.stop_requested(), None);
        task.finish(true);
        assert_eq!(rig.pump(), [Call::EndAssertion(101)]);
        assert_eq!(begin().grant(), LongTaskGrant::Long);
    }

    #[test]
    fn a_launch_timeout_after_a_finish_only_frees_the_slot() {
        let rig = Rig::new(Script::default());
        begin().finish(true);
        rig.pump();
        rig.time_out();
        assert_eq!(rig.pump(), []);
        let _next = begin();
        assert_eq!(rig.pump(), [submitted()]);
    }

    #[test]
    fn a_second_launch_does_not_disturb_the_running_task() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.tasks.deliver(1);
        rig.pump();
        rig.tasks.deliver(2);
        assert_eq!(rig.pump(), [Call::Complete(2, false)]);
        task.finish(true);
        assert_eq!(rig.pump(), [Call::Complete(1, true)]);
    }

    #[test]
    fn a_failed_submit_falls_back_and_the_next_begin_does_not_register_again() {
        let rig = Rig::new(Script {
            submit_fails: true,
            ..Script::default()
        });
        let task = begin();
        assert_eq!(task.grant(), LongTaskGrant::ShortGrace);
        task.finish(true);
        assert_eq!(
            rig.pump(),
            [
                Call::Register,
                submitted(),
                Call::BeginAssertion(1),
                Call::EndAssertion(101)
            ]
        );
        rig.fake.script().submit_fails = false;
        assert_eq!(begin().grant(), LongTaskGrant::Long);
        assert_eq!(rig.pump(), [submitted()]);
    }

    #[test]
    fn a_refused_registration_is_remembered_and_never_submits() {
        let rig = Rig::new(Script {
            register_fails: true,
            ..Script::default()
        });
        begin().finish(true);
        begin().finish(true);
        assert_eq!(LongTask::available(), LongTaskGrant::ShortGrace);
        assert_eq!(
            rig.pump(),
            [
                Call::Register,
                Call::BeginAssertion(1),
                Call::EndAssertion(101),
                Call::BeginAssertion(2),
                Call::EndAssertion(102)
            ]
        );
    }

    #[test]
    fn an_unsupported_app_never_registers_or_submits() {
        let rig = Rig::new(Script {
            unsupported: true,
            ..Script::default()
        });
        assert_eq!(LongTask::available(), LongTaskGrant::ShortGrace);
        let task = begin();
        task.set_progress(1, 2);
        task.finish(true);
        assert_eq!(
            rig.pump(),
            [Call::BeginAssertion(1), Call::EndAssertion(101)]
        );
    }

    #[test]
    fn an_expired_assertion_stops_the_task_and_ends_once() {
        let rig = Rig::new(Script {
            unsupported: true,
            ..Script::default()
        });
        let task = begin();
        rig.tasks.assertion_expired(1);
        assert_eq!(task.stop_requested(), Some(LongTaskStop::Expired));
        rig.tasks.assertion_expired(1);
        task.finish(false);
        assert_eq!(
            rig.pump(),
            [Call::BeginAssertion(1), Call::EndAssertion(101)]
        );
    }

    #[test]
    fn a_refused_assertion_grants_nothing() {
        let rig = Rig::new(Script {
            unsupported: true,
            assertion_refused: true,
            ..Script::default()
        });
        let task = begin();
        assert_eq!(task.grant(), LongTaskGrant::None);
        task.finish(true);
        assert_eq!(rig.pump(), [Call::BeginAssertion(1)]);
    }
}
