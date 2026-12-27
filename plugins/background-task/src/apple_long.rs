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
//! A launch normally follows its submit within milliseconds. When it has not come after a
//! few seconds, the task falls back to a background assertion and the slot is idle again.
//! If the task began right after another one completed, the system may have dropped its
//! request because it still counted the other as live, so the request goes in once more,
//! under the assertion. Launches of one identifier cannot be told apart, so a launch that
//! still arrives late is used by what is live then:
//!
//! - a live task whose own launch timed out takes it: its grant becomes `Long` and its
//!   assertion ends (a task that fell back for any other reason does not take one);
//! - a newer task still waiting for its own launch takes it;
//! - while another system task runs, it is completed at once, as a success: the work it
//!   was requested for is running or has reported its own result;
//! - otherwise it is completed with the result of the last task that ended.
//!
//! The launch handler runs off the main thread; the task it delivers is configured there,
//! handed over once, and from then on messaged only on the main thread. The lock is never
//! held across a [`Platform`] call, nor while the app's `on_change` callback runs or is
//! dropped, because that may call back into this backend.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use frust_reactive::{
    LongTaskBackend, LongTaskGrant, LongTaskRequest, LongTaskState, LongTaskStop,
};

/// The request identifier of the app with `bundle_id`: the system requires the bundle
/// identifier as its prefix, and the app's `Info.plist` lists the same value.
fn request_identifier(bundle_id: &str) -> String {
    format!("{bundle_id}.frust-long-task")
}

/// How soon after a completion the system may still count the completed task as live. An
/// estimate: a submit 2.2 s after a completion has been seen to launch.
const RESTART_WINDOW: Duration = Duration::from_secs(5);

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
    /// Whether the app is out of the background, where a request may be submitted. Main
    /// thread.
    fn in_foreground(&self) -> bool;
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

impl<T> System<T> {
    /// Whether the system has started a task for `id` that the app has not finished.
    fn runs(&self, id: u64) -> bool {
        matches!(self, Self::Launching { id: own, .. } | Self::Running { id: own, .. } if *own == id)
    }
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
    /// Begun within [`RESTART_WINDOW`] of a completion, and not yet submitted again.
    may_resubmit: bool,
    /// Its launch timeout has passed, so a late launch is still welcome.
    overdue: bool,
    /// Decided, but not yet given to `state` by [`LongTasks::report_grant`].
    new_grant: Option<LongTaskGrant>,
    /// A thread is in [`LongTasks::report_grant`] for this task.
    reporting: bool,
}

struct Inner<T> {
    registration: Registration,
    last_id: u64,
    system: System<T>,
    live: Option<Live>,
    /// When the last system task was completed.
    completed_at: Option<Instant>,
    /// How the last task ended, for a launch that arrives after it.
    last_result: bool,
}

impl<T> Inner<T> {
    /// Hand the result of task `id` to its system task. Returns whether that task runs, so
    /// that a [`Job::Complete`] is due.
    fn end(&mut self, id: u64, success: bool) -> bool {
        self.last_result = success;
        let system = std::mem::replace(&mut self.system, System::Idle);
        self.system = match system {
            System::Waiting { id: own, .. } if own == id => System::Waiting {
                id,
                finished: Some(success),
            },
            System::Launching { id: own, .. } if own == id => System::Launching {
                id,
                finished: Some(success),
            },
            System::Running { id: own, task } if own == id => {
                self.system = System::Ending { task, success };
                return true;
            }
            other => other,
        };
        false
    }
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
                completed_at: None,
                last_result: false,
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
    fn submit(&self, id: u64) -> bool {
        if !self.platform.supported() || !self.registered() {
            return false;
        }
        let shown = {
            let mut inner = self.inner();
            let Inner { system, live, .. } = &mut *inner;
            let (System::Idle, Some(live)) = (&system, live.as_ref().filter(|live| live.id == id))
            else {
                return false;
            };
            // Before the call: the launch handler may run before `submit` returns.
            *system = System::Waiting { id, finished: None };
            live.shown.clone()
        };
        match self.platform.submit(&shown) {
            Ok(()) => {
                self.platform.arm_launch_timeout(id);
                true
            }
            Err(reason) => {
                log::warn!("frust-background-task: long task not started: {reason}");
                let mut inner = self.inner();
                // Not if the late launch of an earlier request came meanwhile.
                if matches!(inner.system, System::Waiting { id: own, .. } if own == id) {
                    inner.system = System::Idle;
                }
                false
            }
        }
    }

    /// Give the state of the live task `id` the grant last decided under the lock.
    ///
    /// Setting a grant runs app code, so the lock is released first. The fallback on the
    /// main thread and a late launch on another may both have one to report: whichever
    /// comes second leaves its grant to the first, so that no older grant is set last.
    fn report_grant(&self, id: u64) {
        let mut mine = false;
        loop {
            let (state, grant) = {
                let mut inner = self.inner();
                let Some(live) = inner.live.as_mut().filter(|live| live.id == id) else {
                    return;
                };
                if live.reporting && !mine {
                    return;
                }
                let grant = live.new_grant.take();
                mine = grant.is_some();
                live.reporting = mine;
                let Some(grant) = grant else {
                    return;
                };
                (live.state.clone(), grant)
            };
            state.set_grant(grant);
        }
    }

    /// Protect the live task `id` with a background assertion. Main thread.
    fn fall_back(&self, id: u64) {
        let Some(name) = self
            .inner()
            .live
            .as_ref()
            .filter(|live| live.id == id)
            .map(|live| live.name.clone())
        else {
            return;
        };
        let assertion = self.platform.begin_assertion(id);
        if assertion.is_none() {
            log::warn!("frust-background-task: no background assertion for long task {name:?}");
        }
        let unused = {
            let mut inner = self.inner();
            let Inner { system, live, .. } = &mut *inner;
            match live.as_mut().filter(|live| live.id == id) {
                Some(live) if !system.runs(id) => {
                    live.new_grant = Some(match assertion {
                        Some(_) => LongTaskGrant::ShortGrace,
                        None => LongTaskGrant::None,
                    });
                    live.assertion = assertion;
                    None
                }
                // Finished, or launched late, on another thread meanwhile.
                _ => assertion,
            }
        };
        if let Some(assertion) = unused {
            self.platform.end_assertion(assertion);
        }
        self.report_grant(id);
    }

    /// The assertion of task `id` ran out. UIKit calls this on the main thread and kills
    /// an app that still holds the assertion when it returns.
    fn assertion_expired(&self, id: u64) {
        let (assertion, stopped) = {
            let mut inner = self.inner();
            let Some(live) = inner.live.as_mut().filter(|live| live.id == id) else {
                return;
            };
            let Some(assertion) = live.assertion.take() else {
                return;
            };
            // A task that has launched late no longer needs the assertion.
            let stopped = if inner.system.runs(id) {
                None
            } else {
                inner.end(id, false);
                inner.live.take()
            };
            (assertion, stopped)
        };
        // The app's callback runs here, with the assertion still held. If it finishes the
        // task, `finish` finds no live task and leaves the assertion to this call.
        if let Some(live) = stopped {
            live.state.request_stop(LongTaskStop::Expired);
            live.state.mark_ended();
        }
        self.platform.end_assertion(assertion);
    }

    /// The launch handler delivered `task`. Runs on the system's background queue. The
    /// module docs say who gets a late one.
    fn deliver(&self, task: P::Task) {
        let (id, state) = {
            let mut inner = self.inner();
            let claimed = match &inner.system {
                System::Waiting { id, finished } => Some((*id, *finished)),
                System::Idle => {
                    let live = inner.live.as_ref().filter(|live| live.overdue);
                    live.map(|live| (live.id, None))
                }
                _ => {
                    drop(inner);
                    log::debug!("frust-background-task: surplus long-task launch ended");
                    self.platform.complete(&task, true);
                    return;
                }
            };
            let Some((id, finished)) = claimed else {
                log::debug!("frust-background-task: late long-task launch ended");
                // Through the slot, so that no submit goes in before the completion.
                inner.system = System::Ending {
                    task,
                    success: inner.last_result,
                };
                drop(inner);
                self.platform.on_main(Job::Complete);
                return;
            };
            inner.system = System::Launching { id, finished };
            let live = inner.live.as_mut().filter(|live| live.id == id);
            let state = live.map(|live| {
                live.new_grant = Some(LongTaskGrant::Long);
                live.state.clone()
            });
            (id, state)
        };
        self.report_grant(id);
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
        let (task, shown, text, progress, assertion) = {
            let mut inner = self.inner();
            let Inner { system, live, .. } = &mut *inner;
            let (System::Running { task, .. }, Some(live)) = (system, live) else {
                return;
            };
            let text = std::mem::take(&mut live.text_changed);
            let progress = std::mem::take(&mut live.progress_changed);
            // Left from the fallback, if the launch came late.
            let assertion = live.assertion.take();
            (task.clone(), live.shown.clone(), text, progress, assertion)
        };
        if text {
            self.platform
                .apply_text(&task, &shown.title, shown.subtitle.as_deref());
        }
        if progress && let Some((done, total)) = shown.progress {
            self.platform.apply_progress(&task, done, total);
        }
        if let Some(assertion) = assertion {
            self.platform.end_assertion(assertion);
        }
    }

    fn complete(&self) {
        let ending = {
            let mut inner = self.inner();
            match std::mem::replace(&mut inner.system, System::Idle) {
                System::Ending { task, success } => {
                    inner.completed_at = Some(Instant::now());
                    Some((task, success))
                }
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

    /// The request of task `id` has waited long enough for its launch.
    fn launch_timeout(&self, id: u64) {
        let resubmit = {
            let mut inner = self.inner();
            if !matches!(inner.system, System::Waiting { id: own, .. } if own == id) {
                return;
            }
            inner.system = System::Idle;
            let Some(live) = inner.live.as_mut().filter(|live| live.id == id) else {
                return;
            };
            if std::mem::replace(&mut live.overdue, true) {
                // The second request got no launch either; the task has fallen back.
                return;
            }
            std::mem::take(&mut live.may_resubmit)
        };
        log::warn!("frust-background-task: the system has not started a long task it accepted");
        // Before another submit: nothing protects the task while that waits.
        self.fall_back(id);
        // Measured with a probe on an iPhone 13 mini (iOS 27.3): two submits of one
        // identifier in a row both return without error, and exactly one launch follows.
        // A request still pending after 3 seconds could not be produced there: a submit
        // after a completion launches within tens of milliseconds. Should a second launch
        // come all the same, `deliver` handles it.
        if resubmit && self.platform.in_foreground() {
            self.submit(id);
        }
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
        let id = {
            let mut inner = self.inner();
            if inner.live.is_some() {
                drop(inner);
                state.set_grant(LongTaskGrant::None);
                return 0;
            }
            inner.last_id += 1;
            let restart = inner
                .completed_at
                .is_some_and(|at| at.elapsed() < RESTART_WINDOW);
            inner.live = Some(Live {
                id: inner.last_id,
                name: request.name().to_owned(),
                state: state.clone(),
                shown: Shown {
                    title: request.title().to_owned(),
                    subtitle: request.subtitle_text().map(str::to_owned),
                    progress: None,
                },
                text_changed: false,
                progress_changed: false,
                assertion: None,
                may_resubmit: restart,
                overdue: false,
                new_grant: None,
                reporting: false,
            });
            inner.last_id
        };
        // Before the submit, so that no launch or fallback has set a grant yet.
        state.set_grant(LongTaskGrant::Long);
        if !self.submit(id) {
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
            (live.assertion, inner.end(id, success))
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
    use objc2_ui_kit::{UIApplication, UIApplicationState, UIBackgroundTaskInvalid};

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

        fn in_foreground(&self) -> bool {
            MainThreadMarker::new().is_some_and(|mtm| {
                UIApplication::sharedApplication(mtm).applicationState()
                    != UIApplicationState::Background
            })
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
            .map_err(|e| format!("{} code {}", e.domain(), e.code()))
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
    use std::sync::mpsc;

    use frust_reactive::{LongTask, LongTaskChange, set_long_task_backend};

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

    /// A platform call inside which a test runs something, as another thread could.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum During {
        Submit,
        Watch,
        BeginAssertion,
    }

    type Hook = Box<dyn FnOnce() + Send>;

    #[derive(Default)]
    struct Script {
        unsupported: bool,
        register_fails: bool,
        submit_fails: bool,
        assertion_refused: bool,
        in_background: bool,
        hooks: Vec<(During, Hook)>,
        calls: Vec<Call>,
        /// Every call ever made, for the checks at the end of each test.
        history: Vec<Call>,
        /// The ids refused a background assertion: there is nothing to end for them.
        refused: Vec<u64>,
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
            let mut script = self.script();
            script.history.push(call.clone());
            script.calls.push(call);
        }

        /// Run `hook` inside the next `during` call, once that call is recorded.
        fn hook(&self, during: During, hook: impl FnOnce() + Send + 'static) {
            self.script().hooks.push((during, Box::new(hook)));
        }

        fn reached(&self, during: During) {
            let hook = {
                let mut script = self.script();
                let next = script.hooks.iter().position(|(at, _)| *at == during);
                next.map(|index| script.hooks.remove(index).1)
            };
            if let Some(hook) = hook {
                hook();
            }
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
        fn in_foreground(&self) -> bool {
            !self.script().in_background
        }
        fn submit(&self, shown: &Shown) -> Result<(), String> {
            self.record(Call::Submit(shown.title.clone(), shown.subtitle.clone()));
            self.reached(During::Submit);
            match self.script().submit_fails {
                true => Err("busy".into()),
                false => Ok(()),
            }
        }
        fn watch_expiry(&self, task: &u32, state: Arc<LongTaskState>) {
            self.record(Call::Watch(*task));
            self.script().watched.push(state);
            self.reached(During::Watch);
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
            self.reached(During::BeginAssertion);
            let mut script = self.script();
            if script.assertion_refused {
                script.refused.push(id);
                return None;
            }
            Some(100 + id as usize)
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

    /// What must hold in every ordering: one registration, no submit while a watched
    /// system task is uncompleted, at most one end per system task and exactly one per
    /// assertion taken.
    impl Drop for Rig {
        fn drop(&mut self) {
            if std::thread::panicking() {
                return;
            }
            let (history, refused) = {
                let mut script = self.fake.script();
                (
                    std::mem::take(&mut script.history),
                    std::mem::take(&mut script.refused),
                )
            };
            let mut registered = false;
            let mut running = None;
            let mut completed = Vec::new();
            let mut held = Vec::new();
            for call in &history {
                match call {
                    Call::Register => {
                        assert!(!registered, "a second register: {history:?}");
                        registered = true;
                    }
                    Call::Submit(..) => {
                        assert!(registered, "a submit before the register: {history:?}");
                        assert_eq!(running, None, "a submit while live: {history:?}");
                    }
                    Call::Watch(task) => {
                        assert_eq!(running, None, "two live tasks: {history:?}");
                        running = Some(*task);
                    }
                    Call::Complete(task, _) => {
                        assert!(!completed.contains(task), "completed twice: {history:?}");
                        completed.push(*task);
                        running = running.filter(|live| live != task);
                    }
                    Call::BeginAssertion(id) if !refused.contains(id) => {
                        held.push(100 + *id as usize);
                    }
                    Call::BeginAssertion(_) => {}
                    Call::EndAssertion(assertion) => {
                        let index = held.iter().position(|held| held == assertion);
                        held.remove(index.expect("an assertion ended twice"));
                    }
                    Call::Text(..) | Call::Progress(..) => {}
                }
            }
            assert!(
                held.is_empty(),
                "assertions never ended: {held:?} {history:?}"
            );
        }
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

        /// Make the last completion older than [`RESTART_WINDOW`].
        fn age_completion(&self) {
            let mut inner = self.tasks.inner();
            let at = inner.completed_at.expect("a completed task");
            inner.completed_at = at.checked_sub(RESTART_WINDOW);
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

    /// A task that a hook begins, finishes or keeps.
    type Slot = Arc<Mutex<Option<LongTask>>>;

    fn slot(task: Option<LongTask>) -> Slot {
        Arc::new(Mutex::new(task))
    }

    fn take(slot: &Slot) -> LongTask {
        slot.lock().unwrap().take().expect("a task in the slot")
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
    fn a_launch_after_the_timeout_upgrades_the_task_that_fell_back() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.pump();
        rig.time_out();
        assert_eq!(task.grant(), LongTaskGrant::ShortGrace);
        assert_eq!(rig.pump(), [Call::BeginAssertion(1)]);
        task.set_progress(1, 3);
        rig.tasks.deliver(1);
        assert_eq!(task.grant(), LongTaskGrant::Long);
        assert_eq!(
            rig.pump(),
            [
                Call::Watch(1),
                original_text(1),
                Call::Progress(1, 1, 3),
                Call::EndAssertion(101)
            ]
        );
        assert_eq!(task.stop_requested(), None);
        task.set_progress(2, 3);
        assert_eq!(rig.pump(), [Call::Progress(1, 2, 3)]);
        task.finish(true);
        assert_eq!(rig.pump(), [Call::Complete(1, true)]);
        assert_eq!(begin().grant(), LongTaskGrant::Long);
    }

    #[test]
    fn a_finish_during_a_late_launch_ends_the_assertion_and_the_task() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.time_out();
        rig.pump();
        rig.fake.hook(During::Watch, move || task.finish(true));
        rig.tasks.deliver(1);
        assert_eq!(
            rig.pump(),
            [
                Call::Watch(1),
                Call::EndAssertion(101),
                Call::Complete(1, true)
            ]
        );
    }

    #[test]
    fn an_assertion_that_expires_during_a_late_launch_does_not_stop_the_task() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.time_out();
        rig.pump();
        let tasks = rig.tasks.clone();
        rig.fake
            .hook(During::Watch, move || tasks.assertion_expired(1));
        rig.tasks.deliver(1);
        assert_eq!(
            rig.pump(),
            [Call::Watch(1), Call::EndAssertion(101), original_text(1)]
        );
        assert_eq!(task.stop_requested(), None);
        assert_eq!(task.grant(), LongTaskGrant::Long);
        task.finish(true);
        assert_eq!(rig.pump(), [Call::Complete(1, true)]);
    }

    #[test]
    fn a_launch_during_the_fallback_keeps_the_long_grant() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.pump();
        let tasks = rig.tasks.clone();
        rig.fake
            .hook(During::BeginAssertion, move || tasks.deliver(1));
        rig.time_out();
        assert_eq!(task.grant(), LongTaskGrant::Long);
        assert_eq!(
            rig.pump(),
            [
                Call::BeginAssertion(1),
                Call::Watch(1),
                Call::EndAssertion(101),
                original_text(1)
            ]
        );
        task.finish(true);
        assert_eq!(rig.pump(), [Call::Complete(1, true)]);
    }

    #[test]
    fn a_finish_while_the_assertion_is_taken_ends_it_once() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.pump();
        rig.fake
            .hook(During::BeginAssertion, move || task.finish(true));
        rig.time_out();
        assert_eq!(
            rig.pump(),
            [Call::BeginAssertion(1), Call::EndAssertion(101)]
        );
    }

    #[test]
    fn an_assertion_that_expires_after_the_timeout_fails_a_late_launch() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.time_out();
        rig.pump();
        rig.tasks.assertion_expired(1);
        assert_eq!(task.stop_requested(), Some(LongTaskStop::Expired));
        rig.tasks.deliver(1);
        assert_eq!(
            rig.pump(),
            [Call::EndAssertion(101), Call::Complete(1, false)]
        );
        task.finish(false);
        assert_eq!(rig.pump(), []);
    }

    #[test]
    fn a_launch_after_an_early_finish_and_the_timeout_gets_the_result() {
        for success in [true, false] {
            let rig = Rig::new(Script::default());
            begin().finish(success);
            rig.time_out();
            rig.pump();
            rig.tasks.deliver(1);
            assert_eq!(rig.pump(), [Call::Complete(1, success)]);
        }
    }

    #[test]
    fn a_late_launch_is_completed_before_the_next_submit() {
        let rig = Rig::new(Script::default());
        begin().finish(true);
        rig.time_out();
        rig.pump();
        rig.tasks.deliver(1);
        let _next = begin();
        assert_eq!(rig.pump(), [Call::Complete(1, true), submitted()]);
    }

    #[test]
    fn a_newer_waiting_task_takes_a_late_launch_and_its_own_ends_as_a_success() {
        // Its own launch comes while it runs, or after it finished.
        for finished_first in [false, true] {
            let rig = Rig::new(Script::default());
            begin().finish(false);
            rig.time_out();
            let second = begin();
            rig.pump();
            rig.tasks.deliver(1);
            assert_eq!(rig.pump(), [Call::Watch(1), original_text(1)]);
            if finished_first {
                second.finish(true);
                assert_eq!(rig.pump(), [Call::Complete(1, true)]);
                rig.tasks.deliver(2);
                assert_eq!(rig.pump(), [Call::Complete(2, true)]);
            } else {
                rig.tasks.deliver(2);
                assert_eq!(rig.pump(), [Call::Complete(2, true)]);
                assert_eq!(second.grant(), LongTaskGrant::Long);
                second.finish(false);
                assert_eq!(rig.pump(), [Call::Complete(1, false)]);
            }
        }
    }

    /// The known edge of launches that cannot be told apart: a surplus one reports the
    /// last result, so the newer task's own launch, coming after that task failed, is
    /// completed as a failure too.
    #[test]
    fn a_surplus_launch_after_the_newer_task_failed_completes_as_a_failure() {
        let rig = Rig::new(Script::default());
        begin().finish(true);
        rig.time_out();
        let second = begin();
        rig.pump();
        rig.tasks.deliver(1);
        rig.pump();
        second.finish(false);
        assert_eq!(rig.pump(), [Call::Complete(1, false)]);
        rig.tasks.deliver(2);
        assert_eq!(rig.pump(), [Call::Complete(2, false)]);
    }

    #[test]
    fn a_finish_during_the_launch_completes_the_task() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.pump();
        rig.fake.hook(During::Watch, move || task.finish(true));
        rig.tasks.deliver(1);
        assert_eq!(rig.pump(), [Call::Watch(1), Call::Complete(1, true)]);
    }

    #[test]
    fn a_begin_during_the_launch_of_a_finished_task_falls_back() {
        let rig = Rig::new(Script::default());
        let first = begin();
        rig.pump();
        let second = slot(None);
        let begun = second.clone();
        rig.fake.hook(During::Watch, move || {
            first.finish(true);
            *begun.lock().unwrap() = Some(begin());
        });
        rig.tasks.deliver(1);
        let second = take(&second);
        assert_eq!(second.grant(), LongTaskGrant::ShortGrace);
        assert_eq!(
            rig.pump(),
            [
                Call::Watch(1),
                Call::BeginAssertion(2),
                Call::Complete(1, true)
            ]
        );
        second.finish(true);
        assert_eq!(rig.pump(), [Call::EndAssertion(102)]);
    }

    #[test]
    fn the_timeout_during_the_launch_changes_nothing() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.pump();
        let tasks = rig.tasks.clone();
        rig.fake
            .hook(During::Watch, move || tasks.run(Job::LaunchTimeout(1)));
        rig.tasks.deliver(1);
        assert_eq!(rig.pump(), [Call::Watch(1), original_text(1)]);
        assert_eq!(task.grant(), LongTaskGrant::Long);
        task.finish(true);
        assert_eq!(rig.pump(), [Call::Complete(1, true)]);
    }

    #[test]
    fn a_launch_before_submit_returns_is_taken() {
        let rig = Rig::new(Script::default());
        let tasks = rig.tasks.clone();
        rig.fake.hook(During::Submit, move || tasks.deliver(1));
        let task = begin();
        assert_eq!(task.grant(), LongTaskGrant::Long);
        rig.time_out();
        assert_eq!(
            rig.pump(),
            [
                Call::Register,
                submitted(),
                Call::Watch(1),
                original_text(1)
            ]
        );
        task.finish(true);
        assert_eq!(rig.pump(), [Call::Complete(1, true)]);
    }

    /// The first task ran and was finished, the second begun right after it, and the
    /// system dropped the second's request.
    fn restarted(rig: &Rig) -> LongTask {
        let first = begin();
        rig.tasks.deliver(1);
        rig.pump();
        first.finish(true);
        let second = begin();
        assert_eq!(rig.pump(), [Call::Complete(1, true), submitted()]);
        second
    }

    #[test]
    fn a_dropped_restart_is_submitted_once_more_under_an_assertion() {
        let rig = Rig::new(Script::default());
        let second = restarted(&rig);
        second.set_text("Still exporting", None);
        rig.time_out();
        assert_eq!(second.grant(), LongTaskGrant::ShortGrace);
        let resubmitted = Call::Submit("Still exporting".into(), None);
        assert_eq!(rig.pump(), [Call::BeginAssertion(2), resubmitted]);
        rig.tasks.deliver(2);
        assert_eq!(second.grant(), LongTaskGrant::Long);
        assert_eq!(
            rig.pump(),
            [
                Call::Watch(2),
                Call::Text(2, "Still exporting".into(), None),
                Call::EndAssertion(102)
            ]
        );
        rig.time_out();
        // The first request was live after all, and launches too.
        rig.tasks.deliver(3);
        assert_eq!(rig.pump(), [Call::Complete(3, true)]);
        second.finish(true);
        assert_eq!(rig.pump(), [Call::Complete(2, true)]);
    }

    #[test]
    fn a_restart_dropped_twice_stays_on_its_assertion() {
        let rig = Rig::new(Script::default());
        let second = restarted(&rig);
        rig.time_out();
        assert_eq!(rig.pump(), [Call::BeginAssertion(2), submitted()]);
        rig.time_out();
        rig.time_out();
        assert_eq!(rig.pump(), []);
        assert_eq!(second.grant(), LongTaskGrant::ShortGrace);
        // Even now a late launch is used.
        rig.tasks.deliver(2);
        assert_eq!(second.grant(), LongTaskGrant::Long);
        second.finish(true);
        assert_eq!(
            rig.pump(),
            [
                Call::Watch(2),
                Call::EndAssertion(102),
                Call::Complete(2, true)
            ]
        );
    }

    #[test]
    fn a_resubmit_needs_a_recent_completion_the_foreground_and_no_launch() {
        // Long after the completion.
        let rig = Rig::new(Script::default());
        let first = begin();
        rig.tasks.deliver(1);
        first.finish(true);
        rig.pump();
        rig.age_completion();
        let second = begin();
        rig.time_out();
        assert_eq!(rig.pump(), [submitted(), Call::BeginAssertion(2)]);
        drop(second);
        drop(rig);

        let rig = Rig::new(Script::default());
        let second = restarted(&rig);
        rig.fake.script().in_background = true;
        rig.time_out();
        assert_eq!(rig.pump(), [Call::BeginAssertion(2)]);
        drop(second);
        drop(rig);

        // The launch comes while the fallback is being set up.
        let rig = Rig::new(Script::default());
        let second = restarted(&rig);
        let tasks = rig.tasks.clone();
        rig.fake
            .hook(During::BeginAssertion, move || tasks.deliver(2));
        rig.time_out();
        assert_eq!(second.grant(), LongTaskGrant::Long);
        assert_eq!(
            rig.pump(),
            [
                Call::BeginAssertion(2),
                Call::Watch(2),
                Call::EndAssertion(102),
                original_text(2)
            ]
        );
    }

    #[test]
    fn a_refused_resubmit_does_not_disturb_a_launch_that_came_meanwhile() {
        let rig = Rig::new(Script::default());
        let second = restarted(&rig);
        let tasks = rig.tasks.clone();
        rig.fake.script().submit_fails = true;
        rig.fake.hook(During::Submit, move || tasks.deliver(2));
        rig.time_out();
        assert_eq!(second.grant(), LongTaskGrant::Long);
        rig.pump();
        second.finish(true);
        assert_eq!(rig.pump(), [Call::Complete(2, true)]);
    }

    #[test]
    fn a_task_that_ends_after_its_resubmit_completes_the_launch() {
        for expires in [false, true] {
            let rig = Rig::new(Script::default());
            let second = restarted(&rig);
            rig.time_out();
            rig.pump();
            if expires {
                rig.tasks.assertion_expired(2);
                assert_eq!(second.stop_requested(), Some(LongTaskStop::Expired));
            }
            second.finish(true);
            assert_eq!(rig.pump(), [Call::EndAssertion(102)]);
            rig.tasks.deliver(2);
            assert_eq!(rig.pump(), [Call::Complete(2, !expires)]);
            assert_eq!(begin().grant(), LongTaskGrant::Long);
        }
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
        assert_eq!(rig.pump(), [Call::Complete(2, true)]);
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

    /// The three places that report a change to the app, with what each reports.
    #[derive(Clone, Copy, Debug)]
    enum Notice {
        Fallback,
        LateLaunch,
        Expiry,
    }

    impl Notice {
        const ALL: [Notice; 3] = [Notice::Fallback, Notice::LateLaunch, Notice::Expiry];

        fn change(self) -> LongTaskChange {
            match self {
                Notice::Fallback => LongTaskChange::Grant(LongTaskGrant::ShortGrace),
                Notice::LateLaunch => LongTaskChange::Grant(LongTaskGrant::Long),
                Notice::Expiry => LongTaskChange::Stop(LongTaskStop::Expired),
            }
        }

        /// Begin a task whose next change is this one.
        fn prepare(self, rig: &Rig) -> LongTask {
            let task = begin();
            if !matches!(self, Notice::Fallback) {
                rig.time_out();
            }
            rig.pump();
            task
        }

        /// Make the change on another thread, and fail if that deadlocks.
        fn give(self, rig: &Rig) {
            let tasks = rig.tasks.clone();
            let (done, returned) = mpsc::channel();
            std::thread::spawn(move || {
                match self {
                    Notice::Fallback => tasks.run(Job::LaunchTimeout(1)),
                    Notice::LateLaunch => tasks.deliver(1),
                    Notice::Expiry => tasks.assertion_expired(1),
                }
                let _ = done.send(());
            });
            returned
                .recv_timeout(Duration::from_secs(10))
                .unwrap_or_else(|e| panic!("{self:?} did not return: {e}"));
        }
    }

    #[test]
    fn a_callback_may_update_the_task_and_ask_what_is_available() {
        for notice in Notice::ALL {
            let rig = Rig::new(Script::default());
            let task = Arc::new(notice.prepare(&rig));
            let seen = Arc::new(Mutex::new(Vec::new()));
            let (weak, write) = (Arc::downgrade(&task), seen.clone());
            task.on_change(move |change| {
                let task = weak.upgrade().expect("the test holds the task");
                task.set_progress(1, 3);
                task.set_text("From the callback", None);
                write.lock().unwrap().push((change, LongTask::available()));
            });
            notice.give(&rig);
            let expected = [(notice.change(), LongTaskGrant::Long)];
            assert_eq!(*seen.lock().unwrap(), expected);
            let text = Call::Text(1, "From the callback".into(), None);
            let calls = match notice {
                Notice::Fallback => vec![Call::BeginAssertion(1)],
                Notice::LateLaunch => vec![
                    Call::Watch(1),
                    text,
                    Call::Progress(1, 1, 3),
                    Call::EndAssertion(101),
                ],
                Notice::Expiry => vec![Call::EndAssertion(101)],
            };
            assert_eq!(rig.pump(), calls, "{notice:?}");
        }
    }

    #[test]
    fn a_callback_may_finish_the_task() {
        for notice in Notice::ALL {
            let rig = Rig::new(Script::default());
            let held = slot(Some(notice.prepare(&rig)));
            let weak = Arc::downgrade(&held);
            held.lock().unwrap().as_ref().unwrap().on_change(move |_| {
                let held = weak.upgrade().expect("the test holds the slot");
                take(&held).finish(false);
            });
            notice.give(&rig);
            assert!(held.lock().unwrap().is_none());
            let mut calls = rig.pump();
            if !matches!(notice, Notice::LateLaunch) {
                rig.tasks.deliver(1);
                calls.extend(rig.pump());
            }
            let expected = match notice {
                Notice::Fallback => vec![
                    Call::BeginAssertion(1),
                    Call::EndAssertion(101),
                    Call::Complete(1, false),
                ],
                Notice::LateLaunch => vec![
                    Call::EndAssertion(101),
                    Call::Watch(1),
                    Call::Complete(1, false),
                ],
                Notice::Expiry => vec![Call::EndAssertion(101), Call::Complete(1, false)],
            };
            assert_eq!(calls, expected, "{notice:?}");
        }
    }

    #[test]
    fn a_callback_that_panics_leaves_the_backend_working() {
        for notice in Notice::ALL {
            let rig = Rig::new(Script::default());
            let task = notice.prepare(&rig);
            task.on_change(|change| panic!("a test panic on {change:?}"));
            notice.give(&rig);
            task.finish(false);
            // Dropping the rig checks that the assertion was ended.
            rig.pump();
            assert_eq!(LongTask::available(), LongTaskGrant::Long);
        }
    }

    #[test]
    fn a_launch_while_the_fallback_is_reported_is_reported_after_it() {
        let rig = Rig::new(Script::default());
        let task = begin();
        rig.pump();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (tasks, write) = (rig.tasks.clone(), seen.clone());
        task.on_change(move |change| {
            if change == Notice::Fallback.change() {
                let tasks = tasks.clone();
                std::thread::spawn(move || tasks.deliver(1)).join().unwrap();
            }
            write.lock().unwrap().push(change);
        });
        Notice::Fallback.give(&rig);
        assert_eq!(
            *seen.lock().unwrap(),
            [Notice::Fallback.change(), Notice::LateLaunch.change()]
        );
        assert_eq!(task.grant(), LongTaskGrant::Long);
        task.finish(true);
        assert_eq!(
            rig.pump(),
            [
                Call::BeginAssertion(1),
                Call::Watch(1),
                Call::EndAssertion(101),
                Call::Complete(1, true)
            ]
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
