//! App-delegate callback forwarding: the iOS shell publishes, plugins subscribe.
//!
//! UIKit hands some results (the APNs token) only to the application delegate,
//! which the shell owns and forwards here as [`AppDelegateEvent`]s, knowing
//! nothing of what a plugin does with them. std-only; only iOS dispatches.
//!
//! # Completion handlers
//!
//! Some callbacks arrive with a handler the OS waits on. A [`CompletionToken`]
//! is that handler as a one-shot value: whoever holds it completes it, and it
//! answers [`CompletionResult::NoData`] by itself when its cap runs out or it
//! is dropped. For a remote notification a subscriber takes one with
//! [`AppDelegateEvent::take_completion`]; a subscriber that does not changes
//! nothing, and when none does the shell answers as soon as dispatch ends. A
//! plugin wraps its own OS handlers with [`CompletionToken::new`].
//!
//! # Launch hooks
//!
//! No Rust app code has run at launch, so a [`launch_hook!`] function is called
//! then: a plugin sets there what UIKit wants set before launch ends (the
//! `UNUserNotificationCenter` delegate), and may subscribe.
//!
//! On Apple targets the macro emits a `#[used]` pointer in the Mach-O section
//! `__DATA,__frust_launch`, which survives LTO and dead stripping. It belongs in
//! the app crate's root: an unoptimized static library holds one object per
//! module and the linker takes only those defining a symbol it needs (the root's
//! defines the app's C exports). The macro rejects only non-root modules: at the
//! root of a plugin crate it compiles, but the entry is not certain to be linked
//! and nothing reports it.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

/// One callback UIKit delivered to the application delegate.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AppDelegateEvent {
    /// Launch finished and every hook ran; only a hook's subscriber can hear it.
    DidFinishLaunching,
    /// The raw APNs device token, of no fixed length.
    RemoteNotificationToken(Vec<u8>),
    /// The registration error's description, for a log rather than matching.
    RemoteNotificationRegistrationFailed(String),
    RemoteNotification {
        /// `userInfo` as a JSON object, without values JSON cannot represent.
        payload_json: String,
    },
}

/// Token and payload are printed as lengths only: both may reach a log.
impl fmt::Debug for AppDelegateEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DidFinishLaunching => f.write_str("DidFinishLaunching"),
            Self::RemoteNotificationToken(token) => f
                .debug_struct("RemoteNotificationToken")
                .field("len", &token.len())
                .finish(),
            Self::RemoteNotificationRegistrationFailed(message) => f
                .debug_tuple("RemoteNotificationRegistrationFailed")
                .field(message)
                .finish(),
            Self::RemoteNotification { payload_json } => f
                .debug_struct("RemoteNotification")
                .field("payload_json_len", &payload_json.len())
                .finish(),
        }
    }
}

impl AppDelegateEvent {
    /// Take over the OS completion handler of the remote notification being
    /// dispatched: the caller then completes it, within
    /// [`BACKGROUND_COMPLETION_CAP`] of its delivery.
    ///
    /// Call it inside the subscriber callback, on its thread; the token may
    /// then move anywhere. `None` for every other event, outside the dispatch,
    /// when the shell offered no handler, and after another subscriber took it
    /// (the first in subscription order wins).
    pub fn take_completion(&self) -> Option<CompletionToken> {
        if !matches!(self, Self::RemoteNotification { .. }) {
            return None;
        }
        let offer = match replace_offer(Offer::Taken) {
            Offer::Open { deadline, finish } => Some((deadline, finish)),
            other => {
                drop(replace_offer(other));
                None
            }
        };
        // Built outside the lock: a failed timer answers in this call.
        offer.map(|(deadline, finish)| CompletionToken::until(deadline, finish))
    }
}

/// How an OS completion handler is answered. [`Self::code`] carries the values
/// of UIKit's `UIBackgroundFetchResult`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionResult {
    NewData,
    NoData,
    Failed,
}

impl CompletionResult {
    /// The `UIBackgroundFetchResult` raw value.
    pub const fn code(self) -> u8 {
        match self {
            Self::NewData => 0,
            Self::NoData => 1,
            Self::Failed => 2,
        }
    }
}

/// How long the shell lets a taker of a background fetch completion run before
/// answering for it: Apple allows 30 seconds.
pub const BACKGROUND_COMPLETION_CAP: Duration = Duration::from_secs(25);

/// A cap longer than this is shortened to it, which keeps the deadline
/// representable.
const LONGEST_CAP: Duration = Duration::from_secs(24 * 60 * 60);

type Finish = Box<dyn FnOnce(CompletionResult) + Send>;

/// The handler until it is answered, shared by the token and its timer.
struct Pending {
    finish: Mutex<Option<Finish>>,
    answered: Condvar,
}

impl Pending {
    fn slot(&self) -> MutexGuard<'_, Option<Finish>> {
        self.finish.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Answer with `result`; `false` when it was already answered.
    fn answer(&self, result: CompletionResult) -> bool {
        // The guard is gone before the handler runs.
        let finish = self.slot().take();
        self.answered.notify_all();
        finish.map(|finish| finish(result)).is_some()
    }

    /// Wait for the answer until `deadline`, then give it.
    fn answer_at(&self, deadline: Instant) {
        let mut slot = self.slot();
        while slot.is_some() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            slot = self
                .answered
                .wait_timeout(slot, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        drop(slot);
        self.answer(CompletionResult::NoData);
    }
}

/// An OS completion handler that is answered exactly once.
///
/// [`complete`](Self::complete) answers it. It answers
/// [`CompletionResult::NoData`] by itself when dropped uncompleted, and when
/// its cap runs out while still held; a later `complete` then does nothing.
///
/// The handler runs on the completing, dropping or timer thread, so one that
/// belongs to a particular thread hops there itself.
#[must_use = "dropping a CompletionToken answers it with NoData at once"]
pub struct CompletionToken {
    pending: Arc<Pending>,
}

impl CompletionToken {
    /// Wrap `finish`, giving the holder `cap` from now to complete it. Each
    /// token waits on a thread of its own; if none can start, `finish` is
    /// answered with [`CompletionResult::NoData`] before this returns.
    pub fn new(cap: Duration, finish: impl FnOnce(CompletionResult) + Send + 'static) -> Self {
        Self::until(Instant::now() + cap.min(LONGEST_CAP), Box::new(finish))
    }

    fn until(deadline: Instant, finish: Finish) -> Self {
        let pending = Arc::new(Pending {
            finish: Mutex::new(Some(finish)),
            answered: Condvar::new(),
        });
        let timer = Arc::clone(&pending);
        let spawned = std::thread::Builder::new()
            .name("frust-completion-cap".into())
            .spawn(move || timer.answer_at(deadline));
        if spawned.is_err() {
            pending.answer(CompletionResult::NoData);
        }
        Self { pending }
    }

    /// Answer the handler. `false` when the cap had already answered it.
    pub fn complete(self, result: CompletionResult) -> bool {
        self.pending.answer(result)
    }
}

impl Drop for CompletionToken {
    fn drop(&mut self) {
        self.pending.answer(CompletionResult::NoData);
    }
}

impl fmt::Debug for CompletionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompletionToken")
            .field("answered", &self.pending.slot().is_none())
            .finish()
    }
}

/// The fetch completion on offer to this thread's subscribers.
enum Offer {
    None,
    Open { deadline: Instant, finish: Finish },
    Taken,
}

/// One offer per dispatching thread. A list under a lock, not a `thread_local!`
/// static: each of those costs a process-wide pthread key on Android.
static OFFERS: Mutex<Vec<(ThreadId, Offer)>> = Mutex::new(Vec::new());

/// Swap this thread's offer for `next` and return the earlier one, which the
/// caller drops after the lock is released.
fn replace_offer(next: Offer) -> Offer {
    let me = thread::current().id();
    let mut offers = OFFERS.lock().unwrap_or_else(PoisonError::into_inner);
    let earlier = match offers.iter().position(|(thread, _)| *thread == me) {
        Some(at) => offers.swap_remove(at).1,
        None => Offer::None,
    };
    if !matches!(next, Offer::None) {
        offers.push((me, next));
    }
    earlier
}

/// Put a completion handler on offer to the subscribers of the remote
/// notification about to be dispatched on this thread; `cap` counts from now.
/// **Shell-facing**: always followed by [`withdraw_fetch_completion`].
pub fn offer_fetch_completion(
    cap: Duration,
    finish: impl FnOnce(CompletionResult) + Send + 'static,
) {
    let offer = Offer::Open {
        deadline: Instant::now() + cap.min(LONGEST_CAP),
        finish: Box::new(finish),
    };
    drop(replace_offer(offer));
}

/// End the offer. `true` when a subscriber took it and will answer; on `false`
/// the handler given to [`offer_fetch_completion`] is dropped uncalled and the
/// shell answers the OS itself. **Shell-facing**.
pub fn withdraw_fetch_completion() -> bool {
    matches!(replace_offer(Offer::None), Offer::Taken)
}

type Callback = Box<dyn Fn(&AppDelegateEvent) + Send + Sync>;

struct Subscriber {
    id: u64,
    /// Cleared on unsubscribe: a dispatch under way skips it.
    active: AtomicBool,
    callback: Callback,
}

static SUBSCRIBERS: Mutex<Vec<Arc<Subscriber>>> = Mutex::new(Vec::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn subscribers() -> MutexGuard<'static, Vec<Arc<Subscriber>>> {
    SUBSCRIBERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps a subscriber registered; dropping it unsubscribes, without waiting for
/// a call in progress on another thread.
#[must_use = "dropping an AppDelegateSubscription unsubscribes; keep it while the callback should run"]
pub struct AppDelegateSubscription {
    subscriber: Arc<Subscriber>,
}

impl Drop for AppDelegateSubscription {
    fn drop(&mut self) {
        self.subscriber.active.store(false, Ordering::Release);
        // `self` keeps the callback, so its captures never drop under the lock.
        subscribers().retain(|s| s.id != self.subscriber.id);
    }
}

impl fmt::Debug for AppDelegateSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppDelegateSubscription")
            .field("id", &self.subscriber.id)
            .finish_non_exhaustive()
    }
}

/// Call `callback` for every [`AppDelegateEvent`] until the subscription drops;
/// earlier events are not replayed. It runs on the dispatching thread (main on
/// iOS), must return quickly, and may subscribe or unsubscribe.
pub fn subscribe_app_delegate(callback: Callback) -> AppDelegateSubscription {
    let subscriber = Arc::new(Subscriber {
        id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        active: AtomicBool::new(true),
        callback,
    });
    subscribers().push(Arc::clone(&subscriber));
    AppDelegateSubscription { subscriber }
}

/// Call every subscriber with `event`, in subscription order, on the calling
/// thread, and return how many panicked. **Shell-facing**: never a plugin's call.
///
/// No lock is held while a callback runs. A subscriber added by a callback
/// first hears the next event; one removed by a callback is not called again.
/// Each panic is contained so later subscribers still hear the event, except in
/// release builds, which abort on panic.
pub fn dispatch_app_delegate(event: AppDelegateEvent) -> usize {
    let snapshot = subscribers().clone();
    snapshot
        .iter()
        .filter(|subscriber| subscriber.active.load(Ordering::Acquire))
        .filter(|subscriber| {
            catch_unwind(AssertUnwindSafe(|| (subscriber.callback)(&event))).is_err()
        })
        .count()
}

/// What UIKit said about the launch, passed to every launch hook.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LaunchInfo {
    /// Launched with a remote notification; `false` does not rule one out.
    pub remote_notification: bool,
}

/// `repr(transparent)`: the linker section is read as an array of these.
#[doc(hidden)]
#[repr(transparent)]
pub struct LaunchHook(fn(&LaunchInfo));

impl LaunchHook {
    #[doc(hidden)]
    pub const fn new(hook: fn(&LaunchInfo)) -> Self {
        Self(hook)
    }
}

#[doc(hidden)]
pub const fn is_crate_root(module_path: &str) -> bool {
    let bytes = module_path.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b':' {
            return false;
        }
        i += 1;
    }
    true
}

/// Register a `fn(&LaunchInfo)` to run at UIKit's end of launch, before the
/// frust runtime starts (no signals, no UI). Invoke it in the **app crate's root
/// module** (a plugin wraps it in a macro for the app). Only non-root modules are
/// rejected: at a plugin crate's root it compiles but may silently not link.
/// ```
/// # fn at_launch(_: &frust_plugin::apple::LaunchInfo) {}
/// # fn main() {}
/// frust_plugin::apple::launch_hook!(at_launch);
/// ```
/// Only iOS calls it, on the main thread; launch waits, so return quickly. Order
/// is fixed per build but unspecified. A panic does not stop the other hooks,
/// except in release builds (`panic = "abort"`).
#[macro_export]
macro_rules! launch_hook {
    ($hook:path $(,)?) => {
        const _: () = ::core::assert!(
            $crate::apple::is_crate_root(::core::module_path!()),
            "launch_hook! must be invoked in the root module of the app crate"
        );
        $crate::launch_hook!(@register $hook);
    };
    (@register $hook:path) => {
        const _: () = {
            #[cfg_attr(target_vendor = "apple", used)]
            #[cfg_attr(
                target_vendor = "apple",
                unsafe(link_section = "__DATA,__frust_launch")
            )]
            #[cfg_attr(not(target_vendor = "apple"), allow(dead_code))]
            static HOOK: $crate::apple::LaunchHook = $crate::apple::LaunchHook::new($hook);
        };
    };
}
#[doc(inline)]
pub use crate::launch_hook;

#[cfg(target_vendor = "apple")]
fn linked_hooks() -> &'static [LaunchHook] {
    // Linker-defined even for an absent section; zero-sized, so may be equal.
    unsafe extern "C" {
        #[link_name = "\x01section$start$__DATA$__frust_launch"]
        static START: [u8; 0];
        #[link_name = "\x01section$end$__DATA$__frust_launch"]
        static END: [u8; 0];
    }
    // `black_box`: neither address may be reasoned about as a separate object's.
    let start = std::hint::black_box((&raw const START).expose_provenance());
    let end = std::hint::black_box((&raw const END).expose_provenance());
    let count = (end - start) / size_of::<LaunchHook>();
    if count == 0 {
        // An absent section's address need not be aligned for a pointer.
        return &[];
    }
    // SAFETY: `start..end` is the whole `__DATA,__frust_launch` section, mapped and
    // relocated for the life of the process and never written after load. Only
    // `launch_hook!` places anything there, always a `LaunchHook`: one pointer in
    // size and alignment, so the entries are contiguous and `start` is aligned.
    unsafe {
        std::slice::from_raw_parts(
            std::ptr::with_exposed_provenance::<LaunchHook>(start),
            count,
        )
    }
}

/// No Mach-O section, so no hooks.
#[cfg(not(target_vendor = "apple"))]
fn linked_hooks() -> &'static [LaunchHook] {
    &[]
}

/// How many hooks [`launch_hook!`] linked into this binary. **Shell-facing**.
pub fn launch_hook_count() -> usize {
    linked_hooks().len()
}

/// Call every registered hook once, on the calling thread, and return how many
/// panicked; a panic does not stop the rest. **Shell-facing**: once, at launch.
pub fn run_launch_hooks(info: &LaunchInfo) -> usize {
    run_hooks(linked_hooks(), info)
}

fn run_hooks(hooks: &[LaunchHook], info: &LaunchInfo) -> usize {
    hooks
        .iter()
        .filter(|hook| catch_unwind(AssertUnwindSafe(|| (hook.0)(info))).is_err())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The subscriber list is process-wide, so these tests run one at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn serial() -> MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
    }

    type Log = Arc<Mutex<Vec<(&'static str, AppDelegateEvent)>>>;

    fn recorder(log: &Log, name: &'static str) -> Callback {
        let log = Arc::clone(log);
        Box::new(move |event| log.lock().unwrap().push((name, event.clone())))
    }

    fn names(log: &Log) -> Vec<&'static str> {
        log.lock().unwrap().iter().map(|(name, _)| *name).collect()
    }

    fn token() -> AppDelegateEvent {
        AppDelegateEvent::RemoteNotificationToken(vec![1, 0, 255])
    }

    #[test]
    fn a_subscriber_receives_each_event_on_the_dispatching_thread() {
        let _serial = serial();
        let log = Log::default();
        let _sub = subscribe_app_delegate(recorder(&log, "a"));
        let thread = Arc::new(Mutex::new(None));
        let seen = Arc::clone(&thread);
        let _thread_sub = subscribe_app_delegate(Box::new(move |_| {
            *seen.lock().unwrap() = Some(std::thread::current().id());
        }));
        let events = [
            token(),
            AppDelegateEvent::RemoteNotificationRegistrationFailed("no network".into()),
            AppDelegateEvent::RemoteNotification {
                payload_json: r#"{"aps":{}}"#.into(),
            },
        ];
        for event in events.clone() {
            dispatch_app_delegate(event);
        }
        let got: Vec<_> = log.lock().unwrap().iter().map(|(_, e)| e.clone()).collect();
        assert_eq!(got, events);
        assert_eq!(*thread.lock().unwrap(), Some(std::thread::current().id()));
    }

    #[test]
    fn dropping_the_subscription_unsubscribes() {
        let _serial = serial();
        let log = Log::default();
        let sub = subscribe_app_delegate(recorder(&log, "a"));
        dispatch_app_delegate(token());
        drop(sub);
        dispatch_app_delegate(token());
        assert_eq!(names(&log), ["a"]);
        assert!(subscribers().is_empty());
    }

    #[test]
    fn dispatch_without_subscribers_does_nothing() {
        let _serial = serial();
        assert!(subscribers().is_empty());
        dispatch_app_delegate(token());
    }

    #[test]
    fn subscribers_are_called_in_subscription_order() {
        let _serial = serial();
        let log = Log::default();
        let _first = subscribe_app_delegate(recorder(&log, "first"));
        let _second = subscribe_app_delegate(recorder(&log, "second"));
        dispatch_app_delegate(token());
        assert_eq!(names(&log), ["first", "second"]);
    }

    #[test]
    fn a_panicking_subscriber_is_counted_and_the_rest_still_hear() {
        let _serial = serial();
        let log = Log::default();
        let _first = subscribe_app_delegate(recorder(&log, "first"));
        let _panicking = subscribe_app_delegate(Box::new(|_| panic!("simulated panic")));
        let _last = subscribe_app_delegate(recorder(&log, "last"));
        assert_eq!(dispatch_app_delegate(token()), 1);
        assert_eq!(names(&log), ["first", "last"]);
    }

    #[test]
    fn debug_output_carries_lengths_and_never_contents() {
        let token = AppDelegateEvent::RemoteNotificationToken(vec![171, 205, 239]);
        assert_eq!(format!("{token:?}"), "RemoteNotificationToken { len: 3 }");
        let notification = AppDelegateEvent::RemoteNotification {
            payload_json: r#"{"secret":"body"}"#.into(),
        };
        assert_eq!(
            format!("{notification:?}"),
            "RemoteNotification { payload_json_len: 17 }"
        );
        let failed = AppDelegateEvent::RemoteNotificationRegistrationFailed("offline".into());
        assert_eq!(
            format!("{failed:?}"),
            r#"RemoteNotificationRegistrationFailed("offline")"#
        );
    }

    #[test]
    fn subscribing_inside_a_callback_takes_effect_at_the_next_event() {
        let _serial = serial();
        let log = Log::default();
        let added = Arc::new(Mutex::new(None));
        let (slot, inner_log) = (Arc::clone(&added), Arc::clone(&log));
        let _outer = subscribe_app_delegate(Box::new(move |_| {
            slot.lock()
                .unwrap()
                .get_or_insert_with(|| subscribe_app_delegate(recorder(&inner_log, "inner")));
        }));
        dispatch_app_delegate(token());
        assert!(names(&log).is_empty());
        dispatch_app_delegate(token());
        assert_eq!(names(&log), ["inner"]);
        added.lock().unwrap().take();
    }

    #[test]
    fn unsubscribing_inside_a_callback_skips_the_removed_subscriber() {
        let _serial = serial();
        let log = Log::default();
        let victim: Arc<Mutex<Option<AppDelegateSubscription>>> = Arc::default();
        let slot = Arc::clone(&victim);
        let _outer = subscribe_app_delegate(Box::new(move |_| {
            slot.lock().unwrap().take();
        }));
        *victim.lock().unwrap() = Some(subscribe_app_delegate(recorder(&log, "victim")));
        dispatch_app_delegate(token());
        assert!(names(&log).is_empty());
    }

    #[test]
    fn a_callback_may_own_another_subscription() {
        let _serial = serial();
        let log = Log::default();
        let owned = subscribe_app_delegate(recorder(&log, "owned"));
        let outer = subscribe_app_delegate(Box::new(move |_| {
            let _keep = &owned;
        }));
        drop(outer);
        assert!(subscribers().is_empty());
    }

    /// The hooks below are plain `fn`s, so they record here.
    static HOOK_CALLS: Mutex<Vec<(&'static str, LaunchInfo)>> = Mutex::new(Vec::new());

    fn record_hook(name: &'static str, info: &LaunchInfo) {
        HOOK_CALLS.lock().unwrap().push((name, info.clone()));
    }

    fn take_hook_calls() -> Vec<(&'static str, LaunchInfo)> {
        std::mem::take(&mut *HOOK_CALLS.lock().unwrap())
    }

    fn first_hook(info: &LaunchInfo) {
        record_hook("first", info);
    }

    fn second_hook(info: &LaunchInfo) {
        record_hook("second", info);
    }

    fn panicking_hook(_: &LaunchInfo) {
        panic!("simulated launch-hook panic");
    }

    fn linked_hook(info: &LaunchInfo) {
        record_hook("linked", info);
    }

    fn other_linked_hook(info: &LaunchInfo) {
        record_hook("other linked", info);
    }

    // What `launch_hook!` emits, without its crate-root check.
    crate::launch_hook!(@register linked_hook);
    crate::launch_hook!(@register other_linked_hook);

    fn from_notification() -> LaunchInfo {
        LaunchInfo {
            remote_notification: true,
        }
    }

    #[test]
    fn each_launch_hook_is_called_once_in_order_with_the_info() {
        let _serial = serial();
        let info = from_notification();
        let hooks = [LaunchHook::new(first_hook), LaunchHook::new(second_hook)];
        assert_eq!(run_hooks(&hooks, &info), 0);
        assert_eq!(
            take_hook_calls(),
            [("first", info.clone()), ("second", info)]
        );
    }

    #[test]
    fn a_panicking_launch_hook_is_counted_and_the_rest_still_run() {
        let _serial = serial();
        let info = LaunchInfo::default();
        let hooks = [
            LaunchHook::new(first_hook),
            LaunchHook::new(panicking_hook),
            LaunchHook::new(second_hook),
        ];
        assert_eq!(run_hooks(&hooks, &info), 1);
        assert_eq!(
            take_hook_calls(),
            [("first", info.clone()), ("second", info)]
        );
    }

    #[test]
    fn no_registered_launch_hook_calls_nothing() {
        let _serial = serial();
        assert_eq!(run_hooks(&[], &LaunchInfo::default()), 0);
        assert!(take_hook_calls().is_empty());
    }

    /// Through the real linker section, which exists on a macOS host.
    #[cfg(target_vendor = "apple")]
    #[test]
    fn hooks_registered_by_the_macro_are_found_in_the_section() {
        let _serial = serial();
        assert_eq!(run_launch_hooks(&from_notification()), 0);
        let first_run = take_hook_calls();
        let mut names: Vec<_> = first_run.iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        assert_eq!(names, ["linked", "other linked"]);
        assert_eq!(launch_hook_count(), 2);
        run_launch_hooks(&from_notification());
        assert_eq!(take_hook_calls(), first_run, "the order must not change");
    }

    #[cfg(not(target_vendor = "apple"))]
    #[test]
    fn off_apple_the_macro_registers_nothing() {
        let _serial = serial();
        assert_eq!(launch_hook_count(), 0);
        assert_eq!(run_launch_hooks(&LaunchInfo::default()), 0);
        assert!(take_hook_calls().is_empty());
    }

    /// A launch hook may subscribe, and then hears the launch event.
    #[test]
    fn a_subscriber_added_by_a_hook_hears_did_finish_launching() {
        static SUBSCRIPTION: Mutex<Option<AppDelegateSubscription>> = Mutex::new(None);
        static HEARD: Mutex<Vec<AppDelegateEvent>> = Mutex::new(Vec::new());
        fn subscribing_hook(_: &LaunchInfo) {
            *SUBSCRIPTION.lock().unwrap() = Some(subscribe_app_delegate(Box::new(|event| {
                HEARD.lock().unwrap().push(event.clone());
            })));
        }
        let _serial = serial();
        run_hooks(&[LaunchHook::new(subscribing_hook)], &LaunchInfo::default());
        dispatch_app_delegate(AppDelegateEvent::DidFinishLaunching);
        SUBSCRIPTION.lock().unwrap().take();
        assert_eq!(
            *HEARD.lock().unwrap(),
            [AppDelegateEvent::DidFinishLaunching]
        );
    }

    #[test]
    fn only_a_crate_root_path_is_accepted() {
        assert!(is_crate_root("my_app"));
        assert!(!is_crate_root("my_app::pages"));
        assert!(!is_crate_root(module_path!()));
    }

    type Answers = std::sync::mpsc::Receiver<CompletionResult>;

    /// A handler that reports each call on a channel.
    fn handler() -> (impl FnOnce(CompletionResult) + Send + 'static, Answers) {
        let (tx, rx) = std::sync::mpsc::channel();
        (move |result| tx.send(result).unwrap(), rx)
    }

    /// Every answer the handler ever got: waits until it has been consumed.
    fn answers(rx: Answers) -> Vec<CompletionResult> {
        let mut got = Vec::new();
        loop {
            match rx.recv_timeout(Duration::from_secs(10)) {
                Ok(result) => got.push(result),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return got,
                Err(err) => panic!("the handler was neither called nor dropped: {err}"),
            }
        }
    }

    fn notification() -> AppDelegateEvent {
        AppDelegateEvent::RemoteNotification {
            payload_json: r#"{"aps":{}}"#.into(),
        }
    }

    type Taken = Arc<Mutex<Vec<CompletionToken>>>;

    fn taker(taken: &Taken) -> Callback {
        let taken = Arc::clone(taken);
        Box::new(move |event| taken.lock().unwrap().extend(event.take_completion()))
    }

    const LONG: Duration = Duration::from_secs(600);

    #[test]
    fn a_taken_completion_goes_to_one_subscriber_and_answers_once() {
        let _serial = serial();
        let (first, second) = (Taken::default(), Taken::default());
        let _first = subscribe_app_delegate(taker(&first));
        let _second = subscribe_app_delegate(taker(&second));
        let (finish, rx) = handler();
        offer_fetch_completion(LONG, finish);
        dispatch_app_delegate(notification());
        assert!(withdraw_fetch_completion());
        assert!(second.lock().unwrap().is_empty());
        let token = first.lock().unwrap().pop().expect("the first taker");
        assert!(rx.try_recv().is_err(), "the taker has not completed yet");
        std::thread::spawn(move || assert!(token.complete(CompletionResult::NewData)))
            .join()
            .unwrap();
        assert_eq!(answers(rx), [CompletionResult::NewData]);
    }

    #[test]
    fn a_completion_nobody_took_is_left_to_the_shell() {
        let _serial = serial();
        let log = Log::default();
        let _ignoring = subscribe_app_delegate(recorder(&log, "ignoring"));
        let (finish, rx) = handler();
        offer_fetch_completion(LONG, finish);
        dispatch_app_delegate(notification());
        assert!(!withdraw_fetch_completion());
        assert_eq!(names(&log), ["ignoring"]);
        assert!(answers(rx).is_empty(), "dropped uncalled");
        assert!(notification().take_completion().is_none());
    }

    #[test]
    fn the_cap_answers_for_a_taker_that_never_completes() {
        let _serial = serial();
        let taken = Taken::default();
        let _sub = subscribe_app_delegate(taker(&taken));
        let (finish, rx) = handler();
        let cap = Duration::from_millis(50);
        let offered = Instant::now();
        offer_fetch_completion(cap, finish);
        dispatch_app_delegate(notification());
        assert!(withdraw_fetch_completion());
        let token = taken.lock().unwrap().pop().expect("taken");
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)),
            Ok(CompletionResult::NoData)
        );
        assert!(offered.elapsed() >= cap);
        assert!(!token.complete(CompletionResult::NewData), "too late");
        assert!(answers(rx).is_empty());
    }

    #[test]
    fn a_dropped_token_answers_no_data() {
        let (finish, rx) = handler();
        drop(CompletionToken::new(Duration::MAX, finish));
        assert_eq!(answers(rx), [CompletionResult::NoData]);
    }

    #[test]
    fn a_token_of_a_plugins_own_reports_the_result_given() {
        let (finish, rx) = handler();
        assert!(CompletionToken::new(LONG, finish).complete(CompletionResult::Failed));
        assert_eq!(answers(rx), [CompletionResult::Failed]);
    }

    #[test]
    fn only_a_remote_notification_hands_out_the_offer() {
        let _serial = serial();
        let (finish, rx) = handler();
        offer_fetch_completion(LONG, finish);
        assert!(token().take_completion().is_none());
        assert!(
            AppDelegateEvent::DidFinishLaunching
                .take_completion()
                .is_none()
        );
        let elsewhere = std::thread::spawn(|| notification().take_completion().is_none());
        assert!(elsewhere.join().unwrap());
        assert!(!withdraw_fetch_completion());
        assert!(answers(rx).is_empty());
    }

    #[test]
    fn result_codes_match_the_uikit_fetch_result() {
        assert_eq!(CompletionResult::NewData.code(), 0);
        assert_eq!(CompletionResult::NoData.code(), 1);
        assert_eq!(CompletionResult::Failed.code(), 2);
        assert_eq!(BACKGROUND_COMPLETION_CAP, Duration::from_secs(25));
    }
}
