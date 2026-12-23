//! The iOS backend, over `UNUserNotificationCenter`. Tags, buttons and where a
//! remote push goes are described in the plugin README.
//!
//! - **Delegate**: one, for the life of the process, set on the main thread at
//!   launch ([`ios_exports!`](crate::ios_exports)) or else by the first call.
//!   It replaces one set by other code.
//! - **Identifiers**: a tagged request is filed under its tag, so an id is also
//!   looked up by `userInfo`, once this install has used a tag.
//! - **Button taps** carry only ids. `set_categories` stores which actions are
//!   foreground ones, so the route is known at once; the center is asked only
//!   when nothing is stored. Every response is completed exactly once.
//! - **Pushes**: each is delivered once ([`push_route`]).
//! - **Threads**: the center reports a refusal only to a completion block. Off
//!   the main thread a call waits for it, briefly; on it, it returns `Ok` and
//!   logs a later error.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::c_char;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Once, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use block2::{DynBlock, RcBlock};
use dispatch2::{DispatchQueue, DispatchQueueGlobalPriority, GlobalQueueIdentifier};
use frust_plugin::apple::{
    AppDelegateEvent, AppDelegateSubscription, CompletionResult, CompletionToken,
    subscribe_app_delegate,
};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker, available, define_class, msg_send};
use objc2_foundation::{
    NSArray, NSCalendar, NSCalendarIdentifierGregorian, NSCalendarUnit, NSDate, NSDictionary,
    NSError, NSSet, NSString, NSTimeZone,
};
use objc2_ui_kit::{UIApplication, UIApplicationState, UIBackgroundTaskInvalid};
use objc2_user_notifications::{
    UNCalendarNotificationTrigger, UNErrorCode, UNMutableNotificationContent, UNNotification,
    UNNotificationAction, UNNotificationActionOptions as ActionOptions, UNNotificationCategory,
    UNNotificationCategoryOptions, UNNotificationPresentationOptions as Presentation,
    UNNotificationRequest, UNNotificationResponse, UNNotificationSound, UNNotificationTrigger,
    UNPushNotificationTrigger, UNTimeIntervalNotificationTrigger, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};

use crate::background::{BackgroundEvent, BackgroundOutcome, dispatch_background, has_handler};
use crate::types::{IosTrigger, json_array, json_object, json_string, remote_data, un_error};
use crate::{
    ForegroundPresentation, Notification, NotificationAction, NotificationCategory,
    NotificationError, NotificationId, Schedule,
};

/// How long a call off the main thread waits for the center's answer. Not a
/// platform value: the answer normally takes milliseconds.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);

/// `userInfo` keys.
const ID_KEY: &str = "frust.notifications.id";
const PAYLOAD_KEY: &str = "frust.notifications.payload";

/// Levels of nesting kept in a remote payload; anything deeper is dropped, so
/// no payload can exhaust the stack.
const MAX_JSON_DEPTH: usize = 128;

/// How long a background action's handler may run before the response is
/// completed. Apple documents no figure.
const ACTION_BUDGET: Duration = Duration::from_secs(20);

/// How long the center may take to list the categories before the action is
/// delivered without them.
const CATEGORY_QUERY_CAP: Duration = Duration::from_secs(5);

/// When a button tap's response is completed whatever else happens: the query
/// and then the handler, each at its limit.
const ACTION_COMPLETION_CAP: Duration = CATEGORY_QUERY_CAP.saturating_add(ACTION_BUDGET);

/// `NSUserDefaults` key: the foreground actions of the stored categories, as a
/// flat list of category and action id pairs.
const FOREGROUND_KEY: &str = "frust.notifications.foregroundActions";
/// `NSUserDefaults` key: set once this install has used a tag.
const TAGS_KEY: &str = "frust.notifications.tagsUsed";

/// How long the headless handler may run on a remote push before the fetch is
/// completed: under the 30 seconds Apple allows, and under the 25 after which
/// [`frust_plugin::apple::CompletionToken`] answers by itself.
const REMOTE_BUDGET: Duration = Duration::from_secs(22);

/// What a tagged notification's request identifier starts with.
const TAG_PREFIX: &str = "frust.notifications.tag.";

/// `NSUTF8StringEncoding`.
const UTF8: usize = 4;

/// Mirrors `UNNotificationDefaultActionIdentifier`: the user opened the app
/// from the notification. A literal compares without `unsafe`.
const DEFAULT_ACTION: &str = "com.apple.UNNotificationDefaultActionIdentifier";
/// Mirrors `UNNotificationDismissActionIdentifier`, likewise.
const DISMISS_ACTION: &str = "com.apple.UNNotificationDismissActionIdentifier";
/// Mirrors `UNErrorDomain`; a literal for the same reason.
const ERROR_DOMAIN: &str = "UNErrorDomain";
/// The center's "Source is not authorized" code, what an add request can report
/// after the user chose Don't Allow. It is private: `UNErrorCode`, and so the
/// binding, has no name for it.
const SOURCE_NOT_AUTHORIZED: isize = 2003;

const _: () = assert!(
    un_error::NOT_ALLOWED == UNErrorCode::NotificationsNotAllowed.0
        && un_error::INVALID_NO_DATE == UNErrorCode::NotificationInvalidNoDate.0
        && un_error::INVALID_NO_CONTENT == UNErrorCode::NotificationInvalidNoContent.0
        && un_error::BADGE_INPUT_INVALID == UNErrorCode::BadgeInputInvalid.0
);

/// `Banner | List` is what replaced the single alert option: shown on screen
/// and kept in Notification Center.
const BANNER: usize = Presentation::Banner.0 | Presentation::List.0;

/// What `willPresent` answers, as option bits; everything until the app calls
/// `set_foreground_presentation`.
static PRESENTATION: AtomicUsize =
    AtomicUsize::new(BANNER | Presentation::Sound.0 | Presentation::Badge.0);

// ---- the delegate ----------------------------------------------------------

/// Receive the tap that starts the app: invoke once, in the **app crate's root
/// module**. iOS only, hence the `#[cfg]`. A non-root module is rejected; another
/// crate's root compiles, but the hook may silently not be linked.
/// ```ignore
/// #[cfg(target_os = "ios")]
/// frust_notifications::ios_exports!();
/// ```
/// - **With it** the notification delegate is set during
///   `application(_:didFinishLaunchingWithOptions:)`, before any app code.
/// - **Without it** the delegate is set by the first call into this crate that
///   reaches iOS, and iOS has by then dropped the tap that started the app.
#[macro_export]
macro_rules! ios_exports {
    () => {
        $crate::__launch::launch_hook!($crate::__launch::install_delegate);
    };
}

/// What [`ios_exports!`](crate::ios_exports) expands to; not public API. The app
/// crate reaches it through the crate root's hidden `__launch` re-export.
#[allow(
    dead_code,
    unused_imports,
    reason = "used only by the expansion in an app crate"
)]
pub mod launch {
    pub use frust_plugin::apple::launch_hook;

    /// The launch hook: runs on the main thread, before the frust runtime.
    pub fn install_delegate(_: &frust_plugin::apple::LaunchInfo) {
        super::start();
    }
}

define_class!(
    // SAFETY:
    // - `NSObject` has no subclassing requirements.
    // - The class has no ivars and no `Drop` impl.
    #[unsafe(super(NSObject))]
    #[name = "FrustNotificationsDelegate"]
    struct Delegate;

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: both methods have the signature the protocol declares, and touch
    // only thread-safe state, so the queue they are called on does not matter.
    // Each calls its completion handler exactly once. `did_receive` does so
    // before it returns, or for a button tap later, on the main queue, through
    // a `CompletionToken`, which also answers when dropped or out of time.
    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            notification: &UNNotification,
            completion: &DynBlock<dyn Fn(Presentation)>,
        ) {
            // No unwind may cross into the framework's frames.
            if catch_unwind(AssertUnwindSafe(|| report_push(notification))).is_err() {
                log::error!("frust-notifications: panic while reporting a push");
            }
            completion.call((Presentation(PRESENTATION.load(Ordering::Relaxed)),));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion: &DynBlock<dyn Fn()>,
        ) {
            // No unwind may cross into the framework's frames.
            match catch_unwind(AssertUnwindSafe(|| report_response(response))) {
                // The action's own path completes the response.
                Ok(Some(action)) => {
                    let token = completion_token(completion);
                    // A panic drops the token, which completes the response.
                    if catch_unwind(AssertUnwindSafe(|| answer_action(action, token))).is_err() {
                        log::error!("frust-notifications: panic while reporting an action");
                    }
                }
                Ok(None) => completion.call(()),
                Err(_) => {
                    log::error!("frust-notifications: panic while reporting a response");
                    completion.call(());
                }
            }
        }
    }
);

impl Delegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: `NSObject`'s designated initializer, on a fresh allocation.
        unsafe { msg_send![super(this), init] }
    }
}

// ---- responses -------------------------------------------------------------

/// What a response's action identifier asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Response {
    /// The notification itself was tapped.
    Tap,
    /// One of a category's buttons.
    Action,
    /// Nothing to report.
    Dismissal,
}

fn response_kind(action: &str) -> Response {
    match action {
        DEFAULT_ACTION => Response::Tap,
        DISMISS_ACTION => Response::Dismissal,
        _ => Response::Action,
    }
}

/// Where a tapped button goes; `options` is `None` when no stored category has
/// the action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionRoute {
    Listener,
    Headless,
}

fn action_route(options: Option<ActionOptions>) -> ActionRoute {
    match options {
        Some(options) if options.contains(ActionOptions::Foreground) => ActionRoute::Listener,
        _ => ActionRoute::Headless,
    }
}

/// What a notification says about itself, in owned values.
struct Source {
    id: NotificationId,
    payload: Option<String>,
}

/// A tapped button, waiting for its category's options.
struct Action {
    source: Source,
    category: String,
    action_id: String,
}

/// Whether `request` came from APNs. By trigger and not by the `userInfo` keys,
/// which a server could send too.
fn is_remote(request: &UNNotificationRequest) -> bool {
    request
        .trigger()
        .is_some_and(|trigger| trigger.downcast::<UNPushNotificationTrigger>().is_ok())
}

/// The string under `key`.
fn text(info: &NSDictionary, key: &str) -> Option<String> {
    let value = info.objectForKey(&NSString::from_str(key))?;
    value.downcast::<NSString>().ok().map(|s| s.to_string())
}

/// `None` for a local notification posted by other code.
fn source(request: &UNNotificationRequest) -> Option<Source> {
    let info = request.content().userInfo();
    if is_remote(request) {
        return Some(Source {
            id: NotificationId::REMOTE,
            payload: json(&info, 0),
        });
    }
    let id = text(&info, ID_KEY)?.parse().ok()?;
    Some(Source {
        id: NotificationId::new(id),
        payload: text(&info, PAYLOAD_KEY),
    })
}

/// Pass a tap on a remote notification or one of this crate's own to the event
/// core. A tap on a button is returned instead: where it goes is not known yet.
fn report_response(response: &UNNotificationResponse) -> Option<Action> {
    let action_id = response.actionIdentifier().to_string();
    let kind = response_kind(&action_id);
    if kind == Response::Dismissal {
        return None;
    }
    let request = response.notification().request();
    let Some(source) = source(&request) else {
        log::debug!("frust-notifications: ignored a tap on a foreign notification");
        return None;
    };
    if kind == Response::Tap {
        crate::event::tap(source.id, source.payload);
        return None;
    }
    Some(Action {
        source,
        category: request.content().categoryIdentifier().to_string(),
        action_id,
    })
}

/// A heap copy of a response's completion block.
struct ResponseHandler(RcBlock<dyn Fn()>);

// SAFETY: a heap copy of the block, owned by the one `finish` closure below,
// which moves it between threads and calls it, once, on the main queue.
unsafe impl Send for ResponseHandler {}

impl ResponseHandler {
    fn call(self) {
        self.0.call(());
    }
}

/// `completion` as a token: completing or dropping it, or its cap running out,
/// calls the block once on the main queue.
fn completion_token(completion: &DynBlock<dyn Fn()>) -> CompletionToken {
    let handler = ResponseHandler(completion.copy());
    CompletionToken::new(ACTION_COMPLETION_CAP, move |_| {
        DispatchQueue::main().exec_async(move || handler.call());
    })
}

/// A value that goes to whoever takes it first.
type Held<T> = Arc<Mutex<Option<T>>>;

fn claim<T>(held: &Held<T>) -> Option<T> {
    held.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// Hold `value` for a [`claim`]; if none came within `cap`, or the returned
/// timer is dropped first, `expired` gets it.
fn capped<T: Send + 'static>(
    value: T,
    cap: Duration,
    expired: impl FnOnce(T) + Send + 'static,
) -> (Held<T>, CompletionToken) {
    let held: Held<T> = Arc::new(Mutex::new(Some(value)));
    let late = Arc::clone(&held);
    let timer = CompletionToken::new(cap, move |_| {
        if let Some(value) = claim(&late) {
            expired(value);
        }
    });
    (held, timer)
}

/// The route the stored flags give; `None` when nothing is stored. An action not
/// listed is a background one, or no longer exists.
fn stored_route(stored: Option<&[String]>, category: &str, action_id: &str) -> Option<ActionRoute> {
    let foreground = stored?
        .as_chunks::<2>()
        .0
        .iter()
        .any(|[of, action]| of == category && action == action_id);
    Some(if foreground {
        ActionRoute::Listener
    } else {
        ActionRoute::Headless
    })
}

/// Deliver `action` and complete its response: at once by the stored flags,
/// otherwise after asking the center for its categories.
fn answer_action(action: Action, completion: CompletionToken) {
    let stored = stored_foreground();
    if let Some(route) = stored_route(stored.as_deref(), &action.category, &action.action_id) {
        deliver_action(action, route, completion);
        return;
    }
    let (held, timer) = capped(
        (action, completion),
        CATEGORY_QUERY_CAP,
        |(action, completion)| {
            log::warn!("frust-notifications: the categories were not listed");
            deliver_action(action, action_route(None), completion);
        },
    );
    let found = RcBlock::new(move |categories: NonNull<NSSet<UNNotificationCategory>>| {
        // The block owns the timer: released uncalled, it delivers at once.
        let _ = &timer;
        let Some((action, completion)) = claim(&held) else {
            return;
        };
        // No unwind may cross into the framework's frames.
        let delivered = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: the center passes a set that lives for this call.
            let categories = unsafe { categories.as_ref() };
            let options = action_options(categories, &action.category, &action.action_id);
            deliver_action(action, action_route(options), completion);
        }));
        if delivered.is_err() {
            log::error!("frust-notifications: panic while reporting an action");
        }
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .getNotificationCategoriesWithCompletionHandler(&found);
}

fn action_options(
    categories: &NSSet<UNNotificationCategory>,
    category: &str,
    action_id: &str,
) -> Option<ActionOptions> {
    let categories = categories.allObjects().to_vec();
    let category = categories
        .iter()
        .find(|c| c.identifier().to_string() == category)?;
    let actions = category.actions().to_vec();
    let action = actions
        .iter()
        .find(|a| a.identifier().to_string() == action_id)?;
    Some(action.options())
}

fn deliver_action(action: Action, route: ActionRoute, completion: CompletionToken) {
    let Action {
        source: Source { id, payload },
        action_id,
        ..
    } = action;
    match route {
        ActionRoute::Listener => {
            crate::event::action_tap(id, action_id, payload);
            completion.complete(CompletionResult::NoData);
        }
        ActionRoute::Headless if !has_handler() => {
            // Dropping `completion` answers the response at once.
            log::warn!("frust-notifications: no background handler for an action");
        }
        ActionRoute::Headless => {
            let data = match &payload {
                Some(json) if id == NotificationId::REMOTE => remote_data(json, true),
                _ => BTreeMap::new(),
            };
            let event = BackgroundEvent::ActionTapped {
                id,
                action_id,
                payload,
                data,
            };
            // `UIApplication` is reached on the main thread.
            DispatchQueue::main().exec_async(move || run_action(event, completion));
        }
    }
}

/// Run the headless handler on a background action under a `UIApplication`
/// background task, then complete the response. Call on the main thread.
fn run_action(event: BackgroundEvent, completion: CompletionToken) {
    // SAFETY: a constant UIKit exports and never writes.
    let invalid = unsafe { UIBackgroundTaskInvalid };
    let task = Arc::new(AtomicUsize::new(invalid));
    if let Some(mtm) = MainThreadMarker::new() {
        let expired = Arc::clone(&task);
        let expiration = RcBlock::new(move || end_task(&expired));
        let begun = UIApplication::sharedApplication(mtm)
            .beginBackgroundTaskWithName_expirationHandler(
                Some(&NSString::from_str("frust.notifications.action")),
                Some(&expiration),
            );
        task.store(begun, Ordering::SeqCst);
    }
    off_main(move || {
        report_outcome(dispatch_background(event, ACTION_BUDGET));
        // Queued on the main queue ahead of the end of the task.
        completion.complete(CompletionResult::NoData);
        DispatchQueue::main().exec_async(move || end_task(&task));
    });
}

/// End the background task once, whether it finished or expired. Call on the
/// main thread.
fn end_task(task: &AtomicUsize) {
    // SAFETY: a constant UIKit exports and never writes.
    let invalid = unsafe { UIBackgroundTaskInvalid };
    let id = task.swap(invalid, Ordering::SeqCst);
    if id != invalid
        && let Some(mtm) = MainThreadMarker::new()
    {
        UIApplication::sharedApplication(mtm).endBackgroundTask(id);
    }
}

/// Run `work`, which blocks on the headless handler, on a system queue.
fn off_main(work: impl FnOnce() + Send + 'static) {
    DispatchQueue::global_queue(GlobalQueueIdentifier::Priority(
        DispatchQueueGlobalPriority::Default,
    ))
    .exec_async(work);
}

fn report_outcome(outcome: BackgroundOutcome) {
    if outcome != BackgroundOutcome::Completed {
        log::warn!("frust-notifications: the headless delivery ended as {outcome:?}");
    }
}

// ---- remote notifications --------------------------------------------------

/// Where a remote push goes from the app-delegate callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PushRoute {
    Listener,
    Headless,
    /// `willPresent` reports it, so the callback must not.
    WillPresent,
}

/// One push is never delivered twice. A presentable one in the foreground is
/// `willPresent`'s, which also covers the second call UIKit may make when the
/// user opens the app from the alert. The callback exists only with
/// `UIBackgroundModes` `remote-notification`.
fn push_route(state: UIApplicationState, silent: bool) -> PushRoute {
    if state != UIApplicationState::Active && state != UIApplicationState::Inactive {
        PushRoute::Headless
    } else if !silent {
        PushRoute::WillPresent
    } else if state == UIApplicationState::Active {
        PushRoute::Listener
    } else {
        PushRoute::Headless
    }
}

/// Whether the callback takes over the OS fetch completion. Without a handler
/// this plugin runs nothing, so a later subscriber may still take it.
fn takes_completion(route: PushRoute, has_handler: bool) -> bool {
    route == PushRoute::Headless && has_handler
}

/// What routing and the headless handler need from a payload's `aps`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Aps {
    /// It has an `alert`, a `sound` or a `badge`.
    presentable: bool,
    title: Option<String>,
    body: Option<String>,
}

/// Read `aps` from the `userInfo` in `payload_json`. A payload that cannot be
/// read has nothing to present.
fn aps(payload_json: &str) -> Aps {
    let Some(serialization) = AnyClass::get(c"NSJSONSerialization") else {
        return Aps::default();
    };
    let text_value = NSString::from_str(payload_json);
    // SAFETY: the declared signature: an `NSUInteger` encoding, a nullable
    // `NSData` back.
    let data: Option<Retained<NSObject>> =
        unsafe { msg_send![&*text_value, dataUsingEncoding: UTF8] };
    let Some(data) = data else {
        return Aps::default();
    };
    // SAFETY: the declared signature: an `NSData`, `NSUInteger` options and an
    // `NSError **` that may be null; it returns a nullable object.
    let object: Option<Retained<AnyObject>> = unsafe {
        msg_send![
            serialization,
            JSONObjectWithData: &*data,
            options: 0_usize,
            error: ptr::null_mut::<*mut NSError>(),
        ]
    };
    let member = |of: &NSDictionary, key: &str| of.objectForKey(&NSString::from_str(key));
    let Some(aps) = object
        .and_then(|object| object.downcast::<NSDictionary>().ok())
        .and_then(|info| member(&info, "aps"))
        .and_then(|aps| aps.downcast::<NSDictionary>().ok())
    else {
        return Aps::default();
    };
    let presentable = ["alert", "sound", "badge"]
        .iter()
        .any(|key| member(&aps, key).is_some());
    // An alert is the body text itself, or a dictionary of title and body.
    let (title, body) = match member(&aps, "alert") {
        Some(alert) => match alert.downcast::<NSString>() {
            Ok(body) => (None, Some(body.to_string())),
            Err(alert) => alert
                .downcast::<NSDictionary>()
                .map_or((None, None), |alert| {
                    (text(&alert, "title"), text(&alert, "body"))
                }),
        },
        None => (None, None),
    };
    Aps {
        presentable,
        title,
        body,
    }
}

/// The app-delegate callback for a remote notification, on the main thread.
fn remote_arrived(event: &AppDelegateEvent, payload_json: &str) {
    let state = MainThreadMarker::new().map_or(UIApplicationState::Background, |mtm| {
        UIApplication::sharedApplication(mtm).applicationState()
    });
    let Aps {
        presentable,
        title,
        body,
    } = aps(payload_json);
    let data = || remote_data(payload_json, true);
    let route = push_route(state, !presentable);
    match route {
        PushRoute::WillPresent => {}
        PushRoute::Listener => crate::event::remote_received(data(), None, None),
        PushRoute::Headless => {
            let has_handler = has_handler();
            if !takes_completion(route, has_handler) {
                log::debug!("frust-notifications: no background handler for a push");
                return;
            }
            // Taken here: it is only offered during this callback.
            let completion = event.take_completion();
            let push = BackgroundEvent::RemoteReceived {
                data: data(),
                title,
                body,
            };
            off_main(move || {
                let outcome = dispatch_background(push, REMOTE_BUDGET);
                report_outcome(outcome);
                if let Some(completion) = completion {
                    completion.complete(match outcome {
                        BackgroundOutcome::Completed => CompletionResult::NewData,
                        _ => CompletionResult::NoData,
                    });
                }
            });
        }
    }
}

/// Report a remote push that arrived in the foreground.
fn report_push(notification: &UNNotification) {
    let request = notification.request();
    if !is_remote(&request) {
        return;
    }
    let content = request.content();
    let data = json(&content.userInfo(), 0)
        .map(|json| remote_data(&json, true))
        .unwrap_or_default();
    let line = |text: Retained<NSString>| Some(text.to_string()).filter(|text| !text.is_empty());
    crate::event::remote_received(data, line(content.title()), line(content.body()));
}

/// `value` as JSON, without the parts JSON cannot represent; `None` when nothing
/// is left of it. A dictionary or an array always leaves at least an empty one.
fn json(value: &AnyObject, depth: usize) -> Option<String> {
    if depth == MAX_JSON_DEPTH {
        return None;
    }
    if let Some(text) = value.downcast_ref::<NSString>() {
        return Some(json_string(&utf8(text)?));
    }
    if let Some(dictionary) = value.downcast_ref::<NSDictionary>() {
        let members: BTreeMap<_, _> = dictionary
            .allKeys()
            .to_vec()
            .iter()
            .filter_map(|key| {
                let member = json(&*dictionary.objectForKey(key)?, depth + 1)?;
                Some((utf8(key.downcast_ref()?)?, member))
            })
            .collect();
        return Some(json_object(&members));
    }
    if let Some(array) = value.downcast_ref::<NSArray>() {
        let elements: Vec<_> = array
            .to_vec()
            .iter()
            .filter_map(|element| json(element, depth + 1))
            .collect();
        return Some(json_array(&elements));
    }
    json_scalar(value)
}

/// `text`, or `None` if it has no UTF-8 form (an unpaired surrogate). The
/// binding's own conversion does not check for that null.
fn utf8(text: &NSString) -> Option<String> {
    // SAFETY: the declared signature: no argument, a nullable C string back,
    // which is only compared with null.
    let bytes: *const c_char = unsafe { msg_send![text, UTF8String] };
    (!bytes.is_null()).then(|| text.to_string())
}

/// A number, boolean or null as JSON; `None` for anything else, such as a date,
/// data or a number that is not finite.
fn json_scalar(value: &AnyObject) -> Option<String> {
    let serialization = AnyClass::get(c"NSJSONSerialization")?;
    // The serializer accepts a scalar only inside a container.
    let array = NSArray::from_slice(&[value]);
    // SAFETY: `+isValidJSONObject:` takes any object and returns a `BOOL`.
    let valid: bool = unsafe { msg_send![serialization, isValidJSONObject: &*array] };
    if !valid {
        return None;
    }
    // SAFETY: the declared signature: an object, `NSUInteger` options and an
    // `NSError **` that may be null; it returns a nullable `NSData`. It throws
    // only on an object the check above refuses.
    let data: Option<Retained<NSObject>> = unsafe {
        msg_send![
            serialization,
            dataWithJSONObject: &*array,
            options: 0_usize,
            error: ptr::null_mut::<*mut NSError>(),
        ]
    };
    let data = data?;
    // SAFETY: the declared signature: an `NSData`, which `data` is, and an
    // `NSUInteger` encoding, on a fresh allocation; nil if it does not decode.
    let text: Option<Retained<NSString>> =
        unsafe { msg_send![NSString::alloc(), initWithData: &*data, encoding: UTF8] };
    let text = text?.to_string();
    Some(text.strip_prefix('[')?.strip_suffix(']')?.to_owned())
}

/// Held by a push call while it marks the token gate and queues its request on
/// the main thread, so that both agree on the latest call.
fn push_calls() -> MutexGuard<'static, ()> {
    static PUSH_CALLS: Mutex<()> = Mutex::new(());
    PUSH_CALLS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Hear the app-delegate callbacks the shell forwards, for the life of the
/// process.
fn subscribe() {
    static SUBSCRIPTION: OnceLock<AppDelegateSubscription> = OnceLock::new();
    SUBSCRIPTION.get_or_init(|| {
        subscribe_app_delegate(Box::new(|event| match event {
            // Dropped there if the app has since given the registration up.
            AppDelegateEvent::RemoteNotificationToken(token) => crate::event::apns_token(token),
            AppDelegateEvent::RemoteNotificationRegistrationFailed(message) => {
                crate::event::apns_failed(message);
            }
            AppDelegateEvent::RemoteNotification { payload_json } => {
                remote_arrived(event, payload_json);
            }
            // A tap on a remote notification is reported by the delegate above.
            _ => {}
        }))
    });
}

/// Subscribe, and set the delegate, each once. The delegate property is not
/// atomic, so it is only ever written on the main thread: now when called there,
/// otherwise queued.
fn install() {
    static INSTALLED: Once = Once::new();

    fn set() {
        INSTALLED.call_once(|| {
            let delegate = Delegate::new();
            UNUserNotificationCenter::currentNotificationCenter()
                .setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            // The center's reference is weak: this one keeps the delegate alive
            // for the life of the process.
            std::mem::forget(delegate);
        });
    }

    subscribe();
    if INSTALLED.is_completed() {
        return;
    }
    if MainThreadMarker::new().is_some() {
        set();
    } else {
        DispatchQueue::main().exec_async(set);
    }
}

/// The notification center with the delegate installed, or a typed error where
/// the framework is absent.
fn center() -> Result<Retained<UNUserNotificationCenter>, NotificationError> {
    // The binding's class methods panic on a missing class: look it up first.
    if !is_supported() {
        return Err(NotificationError::Platform(
            "UserNotifications.framework is not linked into the app".into(),
        ));
    }
    install();
    Ok(UNUserNotificationCenter::currentNotificationCenter())
}

// ---- the backend -----------------------------------------------------------

pub(crate) fn start() {
    if let Err(error) = center() {
        log::warn!("frust-notifications: no event will be reported: {error}");
    }
}

pub(crate) fn is_supported() -> bool {
    AnyClass::get(c"UNUserNotificationCenter").is_some()
}

pub(crate) fn show(
    id: NotificationId,
    notification: &Notification,
) -> Result<(), NotificationError> {
    autoreleasepool(|_| add(id, notification, None))
}

pub(crate) fn schedule(
    id: NotificationId,
    notification: &Notification,
    schedule: Schedule,
) -> Result<(), NotificationError> {
    autoreleasepool(|_| {
        // Before the trigger is built: its classes need the framework too.
        center()?;
        let trigger = trigger(schedule, SystemTime::now())?;
        add(id, notification, trigger.as_deref())
    })
}

pub(crate) fn cancel(id: NotificationId) -> Result<(), NotificationError> {
    autoreleasepool(|_| {
        let center = center()?;
        let ids = NSArray::from_retained_slice(&[request_id(id)]);
        center.removePendingNotificationRequestsWithIdentifiers(&ids);
        center.removeDeliveredNotificationsWithIdentifiers(&ids);
        added().forget(&id.request_identifier());
        // A tagged notification is filed under its tag.
        if sweep_needed(true, tags_used()) {
            sweep(&center, id, None);
        }
        Ok(())
    })
}

pub(crate) fn cancel_all() -> Result<(), NotificationError> {
    autoreleasepool(|_| {
        let center = center()?;
        center.removeAllPendingNotificationRequests();
        center.removeAllDeliveredNotifications();
        added().clear();
        Ok(())
    })
}

pub(crate) fn set_badge_count(count: Option<u32>) -> Result<(), NotificationError> {
    // Lossless: every iOS target is 64-bit.
    let count = count.unwrap_or(0) as isize;
    autoreleasepool(|_| {
        let center = center()?;
        if available!(ios = 16.0) {
            submit("set the badge count", |done| {
                center.setBadgeCount_withCompletionHandler(count, Some(done));
            })
        } else {
            with_application(move |application| {
                #[expect(deprecated, reason = "its replacement needs iOS 16")]
                application.setApplicationIconBadgeNumber(count);
            });
            Ok(())
        }
    })
}

/// Queue `call` on the main thread, the only one `UIApplication` may be used on.
/// Queued even from there, so that calls keep their order.
fn with_application(call: impl FnOnce(&UIApplication) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            call(&UIApplication::sharedApplication(mtm));
        }
    });
}

pub(crate) fn register_for_push() -> Result<(), NotificationError> {
    autoreleasepool(|_| {
        center()?;
        let _calls = push_calls();
        crate::event::mark_registered();
        with_application(UIApplication::registerForRemoteNotifications);
        Ok(())
    })
}

pub(crate) fn unregister_for_push() -> Result<(), NotificationError> {
    autoreleasepool(|_| {
        center()?;
        let _calls = push_calls();
        crate::event::mark_unregistered();
        with_application(UIApplication::unregisterForRemoteNotifications);
        Ok(())
    })
}

pub(crate) fn set_foreground_presentation(
    presentation: ForegroundPresentation,
) -> Result<(), NotificationError> {
    let options = [
        (presentation.banner, BANNER),
        (presentation.sound, Presentation::Sound.0),
        (presentation.badge, Presentation::Badge.0),
    ];
    let bits = options
        .into_iter()
        .filter(|(enabled, _)| *enabled)
        .fold(0, |bits, (_, option)| bits | option);
    PRESENTATION.store(bits, Ordering::Relaxed);
    center().map(drop)
}

impl crate::Backend {
    /// The system stores the set, so it outlives the process; the foreground
    /// flags are stored beside it, to route a tap without asking for it.
    pub(crate) fn set_categories(
        categories: &[NotificationCategory],
    ) -> Result<(), NotificationError> {
        autoreleasepool(|_| {
            let center = center()?;
            store_foreground(&foreground_pairs(categories));
            let categories: Vec<_> = categories.iter().map(category).collect();
            center.setNotificationCategories(&NSSet::from_retained_slice(&categories));
            Ok(())
        })
    }
}

fn category(category: &NotificationCategory) -> Retained<UNNotificationCategory> {
    let actions: Vec<_> = category
        .actions
        .iter()
        .map(|action| {
            UNNotificationAction::actionWithIdentifier_title_options(
                &NSString::from_str(&action.id),
                &NSString::from_str(&action.title),
                action_flags(action),
            )
        })
        .collect();
    UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
        &NSString::from_str(&category.id),
        &NSArray::from_retained_slice(&actions),
        &NSArray::from_retained_slice(&[]),
        UNNotificationCategoryOptions::empty(),
    )
}

fn action_flags(action: &NotificationAction) -> ActionOptions {
    let mut flags = ActionOptions::empty();
    flags.set(ActionOptions::Foreground, action.foreground);
    flags.set(ActionOptions::Destructive, action.destructive);
    flags.set(
        ActionOptions::AuthenticationRequired,
        action.authentication_required,
    );
    flags
}

// ---- stored flags ----------------------------------------------------------

/// The list [`FOREGROUND_KEY`] holds for `categories`.
fn foreground_pairs(categories: &[NotificationCategory]) -> Vec<String> {
    let mut pairs = Vec::new();
    for category in categories {
        for action in category.actions.iter().filter(|action| action.foreground) {
            pairs.extend([category.id.clone(), action.id.clone()]);
        }
    }
    pairs
}

/// `NSUserDefaults.standardUserDefaults`, which is safe on any thread. Reached
/// by name: the binding's feature for it is not enabled.
fn defaults() -> Option<Retained<NSObject>> {
    let class = AnyClass::get(c"NSUserDefaults")?;
    // SAFETY: the declared signature: no argument, the shared object back.
    unsafe { msg_send![class, standardUserDefaults] }
}

fn store_foreground(pairs: &[String]) {
    let Some(defaults) = defaults() else {
        return;
    };
    let pairs: Vec<_> = pairs.iter().map(|id| NSString::from_str(id)).collect();
    let pairs = NSArray::from_retained_slice(&pairs);
    let key = NSString::from_str(FOREGROUND_KEY);
    // SAFETY: the declared signature: a property-list object, here an array of
    // strings, and a key; no return value.
    let () = unsafe { msg_send![&*defaults, setObject: &*pairs, forKey: &*key] };
}

fn stored_foreground() -> Option<Vec<String>> {
    let defaults = defaults()?;
    let key = NSString::from_str(FOREGROUND_KEY);
    // SAFETY: the declared signature: a key, and back an array of strings or
    // nil, nil also for a value of another type.
    let pairs: Option<Retained<NSArray<NSString>>> =
        unsafe { msg_send![&*defaults, stringArrayForKey: &*key] };
    Some(pairs?.to_vec().iter().map(|id| id.to_string()).collect())
}

fn tags_used() -> bool {
    let Some(defaults) = defaults() else {
        return false;
    };
    let key = NSString::from_str(TAGS_KEY);
    // SAFETY: the declared signature: a key, a `BOOL` back.
    unsafe { msg_send![&*defaults, boolForKey: &*key] }
}

fn mark_tags_used() {
    let Some(defaults) = defaults() else {
        return;
    };
    let key = NSString::from_str(TAGS_KEY);
    // SAFETY: the declared signature: a `BOOL` and a key; no return value.
    let () = unsafe { msg_send![&*defaults, setBool: true, forKey: &*key] };
}

// ---- requests --------------------------------------------------------------

fn request_id(id: NotificationId) -> Retained<NSString> {
    NSString::from_str(&id.request_identifier())
}

/// The identifier a notification is filed under; see the module docs.
fn identifier(id: NotificationId, tag: Option<&str>) -> String {
    match tag {
        Some(tag) => format!("{TAG_PREFIX}{tag}"),
        None => id.request_identifier(),
    }
}

/// Additions and sweeps, numbered in one increasing sequence, so that a late
/// sweep does not remove what was added after it began.
#[derive(Default)]
struct Additions {
    last: u64,
    /// The numbers of the sweeps under way.
    sweeping: BTreeSet<u64>,
    /// The latest addition under each identifier that one of them must spare.
    added: HashMap<String, u64>,
}

impl Additions {
    fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// Remembered only while a sweep, necessarily an earlier one, is under way.
    fn add(&mut self, identifier: &str) {
        let number = self.number();
        if !self.sweeping.is_empty() {
            self.added.insert(identifier.to_owned(), number);
        }
    }

    fn begin_sweep(&mut self) -> u64 {
        let number = self.number();
        self.sweeping.insert(number);
        number
    }

    /// Forget what no remaining sweep has to spare.
    fn end_sweep(&mut self, started: u64) {
        self.sweeping.remove(&started);
        match self.sweeping.first() {
            Some(&oldest) => self.added.retain(|_, at| *at > oldest),
            None => self.added.clear(),
        }
    }

    fn added_since(&self, identifier: &str, started: u64) -> bool {
        self.added.get(identifier).is_some_and(|at| *at > started)
    }

    fn forget(&mut self, identifier: &str) {
        self.added.remove(identifier);
    }

    fn clear(&mut self) {
        self.added.clear();
    }
}

static ADDED: LazyLock<Mutex<Additions>> = LazyLock::new(Mutex::default);

fn added() -> MutexGuard<'static, Additions> {
    ADDED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether an id may also be on a request under another identifier: an id a
/// caller knows, in an install that has used a tag.
fn sweep_needed(known_id: bool, tags_used: bool) -> bool {
    known_id && tags_used
}

/// What one sweep looks for.
struct Sweep {
    /// The `userInfo` value of the id.
    id: String,
    /// The identifier to leave alone: the notification just added.
    keep: Option<String>,
    started: u64,
}

/// The center has released both blocks: the sweep is over.
impl Drop for Sweep {
    fn drop(&mut self) {
        added().end_sweep(self.started);
    }
}

impl Sweep {
    /// The identifier of `request` if it holds this id and is to be removed.
    fn matches(&self, request: &UNNotificationRequest) -> Option<Retained<NSString>> {
        if is_remote(request) || text(&request.content().userInfo(), ID_KEY)? != self.id {
            return None;
        }
        let identifier = request.identifier();
        let name = identifier.to_string();
        let newer = added().added_since(&name, self.started);
        (!newer && self.keep.as_ref() != Some(&name)).then_some(identifier)
    }
}

/// Remove the pending and delivered notifications that carry `id` under any
/// identifier but `keep`. Off the main thread this waits for both lists; on it,
/// the removal happens later.
fn sweep(center: &UNUserNotificationCenter, id: NotificationId, keep: Option<String>) {
    let sweep = Arc::new(Sweep {
        id: id.value().to_string(),
        keep,
        started: added().begin_sweep(),
    });
    let (done, finished) = sync_channel::<()>(2);

    let (matching, tx): (_, SyncSender<()>) = (Arc::clone(&sweep), done.clone());
    let pending = RcBlock::new(move |requests: NonNull<NSArray<UNNotificationRequest>>| {
        // SAFETY: the center passes an array that lives for this call.
        let requests = unsafe { requests.as_ref() }.to_vec();
        let ids: Vec<_> = requests
            .iter()
            .filter_map(|request| matching.matches(request))
            .collect();
        UNUserNotificationCenter::currentNotificationCenter()
            .removePendingNotificationRequestsWithIdentifiers(&NSArray::from_retained_slice(&ids));
        let _ = tx.try_send(());
    });
    center.getPendingNotificationRequestsWithCompletionHandler(&pending);

    let delivered = RcBlock::new(move |shown: NonNull<NSArray<UNNotification>>| {
        // SAFETY: the center passes an array that lives for this call.
        let shown = unsafe { shown.as_ref() }.to_vec();
        let ids: Vec<_> = shown
            .iter()
            .filter_map(|notification| sweep.matches(&notification.request()))
            .collect();
        UNUserNotificationCenter::currentNotificationCenter()
            .removeDeliveredNotificationsWithIdentifiers(&NSArray::from_retained_slice(&ids));
        let _ = done.try_send(());
    });
    center.getDeliveredNotificationsWithCompletionHandler(&delivered);

    if MainThreadMarker::new().is_some() {
        return;
    }
    for _ in 0..2 {
        if finished.recv_timeout(REPLY_TIMEOUT).is_err() {
            log::warn!(
                "frust-notifications: an earlier notification may remain: \
                 the notification center did not answer"
            );
            return;
        }
    }
}

/// Hand a request to the center; no trigger means now.
fn add(
    id: NotificationId,
    notification: &Notification,
    trigger: Option<&UNNotificationTrigger>,
) -> Result<(), NotificationError> {
    let center = center()?;
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&notification.title));
    content.setBody(&NSString::from_str(&notification.body));
    if let Some(category) = &notification.category {
        content.setCategoryIdentifier(&NSString::from_str(category));
    }
    if let Some(thread) = &notification.thread {
        content.setThreadIdentifier(&NSString::from_str(thread));
    }
    // Without a sound of its own, the notification is silent everywhere.
    content.setSound(Some(&UNNotificationSound::defaultSound()));
    let info = user_info(id, notification.payload.as_deref());
    // SAFETY: `userInfo` accepts property-list types only; every key and value
    // is an `NSString`.
    unsafe { content.setUserInfo(&info) };
    let identifier = identifier(id, notification.tag.as_deref());
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(&identifier),
        &content,
        trigger,
    );
    // Only an id the app chose can be on an earlier notification.
    let chosen = notification.id.is_some();
    let tagged = notification.tag.is_some();
    if tagged {
        mark_tags_used();
    }
    if chosen || tagged {
        added().add(&identifier);
    }
    submit("post a notification", |done| {
        center.addNotificationRequest_withCompletionHandler(&request, Some(done));
    })?;
    // The same id may be filed under another tag, or under none.
    if sweep_needed(chosen, tags_used()) {
        sweep(&center, id, Some(identifier));
    }
    Ok(())
}

/// The `userInfo` of a local notification, which [`source`] reads back.
fn user_info(id: NotificationId, payload: Option<&str>) -> Retained<NSDictionary> {
    let entries = [
        Some((ID_KEY, id.value().to_string())),
        payload.map(|payload| (PAYLOAD_KEY, payload.to_owned())),
    ];
    let (keys, values): (Vec<_>, Vec<_>) = entries
        .into_iter()
        .flatten()
        .map(|(key, value)| (NSString::from_str(key), NSString::from_str(&value)))
        .unzip();
    let keys: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
    let info = NSDictionary::from_retained_objects(&keys, &values);
    // SAFETY: only erases the key and value types; the dictionary is immutable
    // and every object is an `NSString`, which is an `AnyObject`.
    unsafe { Retained::cast_unchecked(info) }
}

/// The trigger for `schedule`; `None` means now.
fn trigger(
    schedule: Schedule,
    now: SystemTime,
) -> Result<Option<Retained<UNNotificationTrigger>>, NotificationError> {
    match schedule.ios_trigger(now) {
        IosTrigger::Now => Ok(None),
        IosTrigger::Calendar(time) => calendar_trigger(time).map(Some),
        IosTrigger::Interval(delay) => Ok(Some(
            UNTimeIntervalNotificationTrigger::triggerWithTimeInterval_repeats(
                delay.as_secs_f64(),
                false,
            )
            .into_super(),
        )),
    }
}

/// A trigger for the instant `time`, rounded up to a whole second. Its
/// components are in UTC, so a later time-zone change does not move it.
fn calendar_trigger(
    time: SystemTime,
) -> Result<Retained<UNNotificationTrigger>, NotificationError> {
    let out_of_range = || NotificationError::Invalid("the scheduled time is out of range".into());
    let since_epoch = time
        .duration_since(UNIX_EPOCH)
        .map_err(|_| out_of_range())?;
    let date = NSDate::dateWithTimeIntervalSince1970(since_epoch.as_secs_f64().ceil());

    // SAFETY: a constant `NSString` that Foundation defines.
    let gregorian = unsafe { NSCalendarIdentifierGregorian };
    let calendar = NSCalendar::calendarWithIdentifier(gregorian)
        .ok_or_else(|| NotificationError::Platform("no Gregorian calendar".into()))?;
    calendar.setTimeZone(&NSTimeZone::timeZoneForSecondsFromGMT(0));
    let units = NSCalendarUnit::Calendar
        | NSCalendarUnit::TimeZone
        | NSCalendarUnit::Era
        | NSCalendarUnit::Year
        | NSCalendarUnit::Month
        | NSCalendarUnit::Day
        | NSCalendarUnit::Hour
        | NSCalendarUnit::Minute
        | NSCalendarUnit::Second;
    let components = calendar.components_fromDate(units, &date);
    let trigger = UNCalendarNotificationTrigger::triggerWithDateMatchingComponents_repeats(
        &components,
        false,
    );
    // Nil for a date the system cannot represent: it would never fire.
    if trigger.nextTriggerDate().is_none() {
        return Err(out_of_range());
    }
    Ok(trigger.into_super())
}

/// Run `call` with a completion block and return what the block reports, under
/// the module doc's thread rule. An expired wait is an error, although the
/// center may still act on the call.
fn submit(
    what: &'static str,
    call: impl FnOnce(&DynBlock<dyn Fn(*mut NSError)>),
) -> Result<(), NotificationError> {
    let on_main = MainThreadMarker::new().is_some();
    let (tx, rx) = sync_channel::<Result<(), NotificationError>>(1);
    let done = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: `error` is nil or an `NSError` the center keeps alive for the
        // duration of this block; only owned copies leave it.
        let result = unsafe { error.as_ref() }.map_or(Ok(()), |error| Err(refusal(error)));
        match result {
            Err(NotificationError::PermissionDenied) if on_main => {
                log::warn!("frust-notifications: could not {what}: permission denied");
            }
            Err(error) if on_main => {
                log::warn!("frust-notifications: could not {what}: {error}");
            }
            // One slot, one message: never blocks. After an expired wait there
            // is no receiver, and nothing left to tell.
            result => drop(tx.try_send(result)),
        }
    });
    call(&done);
    if on_main {
        return Ok(());
    }
    rx.recv_timeout(REPLY_TIMEOUT).unwrap_or_else(|_| {
        Err(NotificationError::Platform(format!(
            "could not {what}: the notification center did not answer"
        )))
    })
}

/// The typed form of the center's error.
fn refusal(error: &NSError) -> NotificationError {
    typed_error(
        &error.domain().to_string(),
        error.code(),
        error.localizedDescription().to_string(),
    )
}

/// [`refusal`] on the parts of an `NSError`.
fn typed_error(domain: &str, code: isize, message: String) -> NotificationError {
    match (domain, code) {
        (ERROR_DOMAIN, SOURCE_NOT_AUTHORIZED) => NotificationError::PermissionDenied,
        (ERROR_DOMAIN, _) => NotificationError::from_un_error(code, message),
        _ => NotificationError::Platform(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_identifier_is_a_tap_a_dismissal_or_a_button() {
        assert_eq!(response_kind(DEFAULT_ACTION), Response::Tap);
        assert_eq!(response_kind(DISMISS_ACTION), Response::Dismissal);
        assert_eq!(response_kind("reply"), Response::Action);
    }

    #[test]
    fn only_a_foreground_button_reaches_the_listener() {
        let foreground = ActionOptions::Foreground | ActionOptions::Destructive;
        assert_eq!(action_route(Some(foreground)), ActionRoute::Listener);
        for options in [
            Some(ActionOptions::empty()),
            Some(ActionOptions::AuthenticationRequired),
            None,
        ] {
            assert_eq!(action_route(options), ActionRoute::Headless);
        }
    }

    #[test]
    fn one_push_is_never_delivered_twice() {
        use UIApplicationState as State;
        // `willPresent` runs for what is presentable, in the foreground only.
        for (state, silent, route) in [
            (State::Active, false, PushRoute::WillPresent),
            (State::Inactive, false, PushRoute::WillPresent),
            (State::Background, false, PushRoute::Headless),
            (State::Active, true, PushRoute::Listener),
            (State::Inactive, true, PushRoute::Headless),
            (State::Background, true, PushRoute::Headless),
        ] {
            assert_eq!(push_route(state, silent), route);
        }
    }

    #[test]
    fn aps_tells_a_silent_push_from_one_to_present() {
        for silent in [
            r#"{"aps":{"content-available":1},"alert":"x"}"#,
            r#"{"k":"v"}"#,
            "not json",
        ] {
            assert_eq!(aps(silent), Aps::default());
        }
        for key in ["sound", "badge"] {
            assert!(aps(&format!(r#"{{"aps":{{"{key}":1}}}}"#)).presentable);
        }
        let plain = aps(r#"{"aps":{"alert":"b"}}"#);
        assert_eq!((plain.title, plain.body.as_deref()), (None, Some("b")));
        let full = aps(r#"{"aps":{"alert":{"title":"t","body":"b"}}}"#);
        assert_eq!(full.title.as_deref(), Some("t"));
        assert_eq!(full.body.as_deref(), Some("b"));
    }

    #[test]
    fn a_tag_names_the_request_and_an_id_does_otherwise() {
        let id = NotificationId::new(7);
        assert_eq!(identifier(id, None), "frust.notifications.7");
        assert_eq!(identifier(id, Some("7")), "frust.notifications.tag.7");
    }

    #[test]
    fn the_completion_is_taken_only_for_a_headless_push_with_a_handler() {
        assert!(takes_completion(PushRoute::Headless, true));
        assert!(!takes_completion(PushRoute::Headless, false));
        for route in [PushRoute::Listener, PushRoute::WillPresent] {
            assert!(!takes_completion(route, true));
        }
    }

    #[test]
    fn stored_flags_route_a_button_and_their_absence_does_not() {
        let categories = [NotificationCategory::new("mail")
            .action(NotificationAction::new("open", "Open").foreground())
            .action(NotificationAction::new("mark", "Mark"))];
        let pairs = foreground_pairs(&categories);
        assert_eq!(pairs, ["mail", "open"]);
        let route = |category, action| stored_route(Some(&pairs), category, action);
        assert_eq!(route("mail", "open"), Some(ActionRoute::Listener));
        for (category, action) in [("mail", "mark"), ("other", "open"), ("open", "mail")] {
            assert_eq!(route(category, action), Some(ActionRoute::Headless));
        }
        assert_eq!(
            stored_route(Some(&[]), "mail", "open"),
            Some(ActionRoute::Headless)
        );
        assert_eq!(stored_route(None, "mail", "open"), None);
    }

    /// Through the real `NSUserDefaults`, so the message signatures are checked.
    #[test]
    fn the_flags_are_read_back_from_the_user_defaults() {
        for pairs in [vec!["mail".to_owned(), "open".to_owned()], Vec::new()] {
            store_foreground(&pairs);
            assert_eq!(stored_foreground(), Some(pairs));
        }
        mark_tags_used();
        assert!(tags_used());
    }

    #[test]
    fn only_a_known_id_in_an_install_with_tags_is_swept() {
        assert!(sweep_needed(true, true));
        for (known_id, tags_used) in [(true, false), (false, true), (false, false)] {
            assert!(!sweep_needed(known_id, tags_used));
        }
    }

    #[test]
    fn additions_are_remembered_only_while_a_sweep_needs_them() {
        let mut additions = Additions::default();
        additions.add("a");
        assert!(additions.added.is_empty());
        let first = additions.begin_sweep();
        additions.add("b");
        let second = additions.begin_sweep();
        additions.add("c");
        assert!(additions.added_since("b", first));
        assert!(!additions.added_since("b", second));
        additions.end_sweep(first);
        assert_eq!(additions.added.keys().collect::<Vec<_>>(), ["c"]);
        additions.forget("c");
        assert!(additions.added.is_empty());
        additions.add("d");
        additions.end_sweep(second);
        assert!(additions.added.is_empty());
    }

    #[test]
    fn a_value_nobody_claims_in_time_expires() {
        let (tx, rx) = sync_channel(1);
        let (held, _timer) = capped(7, Duration::from_millis(20), move |value| {
            let _ = tx.send(value);
        });
        assert_eq!(rx.recv_timeout(REPLY_TIMEOUT), Ok(7));
        assert_eq!(claim(&held), None);
    }

    #[test]
    fn a_claimed_value_does_not_expire() {
        let (tx, rx) = sync_channel(1);
        let (held, timer) = capped(7, REPLY_TIMEOUT, move |value| {
            let _ = tx.send(value);
        });
        assert_eq!(claim(&held), Some(7));
        drop(timer);
        assert!(rx.recv_timeout(REPLY_TIMEOUT).is_err());
    }

    #[test]
    fn a_not_allowed_request_is_permission_denied() {
        for code in [un_error::NOT_ALLOWED, SOURCE_NOT_AUTHORIZED] {
            let error = typed_error(ERROR_DOMAIN, code, "why".to_owned());
            assert!(matches!(error, NotificationError::PermissionDenied));
        }
    }

    #[test]
    fn other_errors_stay_platform_errors() {
        for (domain, code) in [
            (ERROR_DOMAIN, 2000),
            ("NSCocoaErrorDomain", un_error::NOT_ALLOWED),
            ("NSCocoaErrorDomain", SOURCE_NOT_AUTHORIZED),
        ] {
            let error = typed_error(domain, code, "why".to_owned());
            assert!(matches!(error, NotificationError::Platform(message) if message == "why"));
        }
    }
}
