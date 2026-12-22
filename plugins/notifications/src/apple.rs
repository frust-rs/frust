//! The iOS backend, over `UNUserNotificationCenter`.
//!
//! # The delegate
//!
//! One delegate object, kept for the life of the process, answers foreground
//! presentation and reports taps through [`crate::event::tap`]. It is set on
//! the main thread, once: at launch in an app that invokes [`ios_exports!`],
//! otherwise on the first call into this backend. The center holds a single
//! delegate, so one set earlier by other code is replaced.
//!
//! # Errors and threads
//!
//! The center reports a refused request only through a completion block. Off
//! the main thread a call waits for it, briefly, and returns the error. On the
//! main thread it never waits: it returns `Ok` and logs a later error.
//!
//! The `objc2-user-notifications` binding links `UserNotifications.framework`
//! whenever this crate is built for iOS. The run-time lookup of the center's
//! class is a defensive check: without the class a call returns
//! [`NotificationError::Platform`] instead of panicking.
//!
//! [`ios_exports!`]: crate::ios_exports

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::sync_channel;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use block2::{DynBlock, RcBlock};
use dispatch2::DispatchQueue;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyClass, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker, available, define_class, msg_send};
use objc2_foundation::{
    NSArray, NSCalendar, NSCalendarIdentifierGregorian, NSCalendarUnit, NSDate, NSDictionary,
    NSError, NSString, NSTimeZone,
};
use objc2_user_notifications::{
    UNCalendarNotificationTrigger, UNErrorCode, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions as Presentation, UNNotificationRequest,
    UNNotificationResponse, UNNotificationSound, UNNotificationTrigger,
    UNTimeIntervalNotificationTrigger, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

use crate::{ForegroundPresentation, Notification, NotificationError, NotificationId, Schedule};

/// How long a call off the main thread waits for the center's answer. Not a
/// platform value: the answer normally takes milliseconds.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);

/// A calendar trigger has whole-second precision and never fires once its
/// second has begun, so a time closer than this uses an interval instead.
const CALENDAR_TRIGGER_MIN: Duration = Duration::from_secs(2);

/// `userInfo` keys, and the prefix of a request's identifier.
const ID_KEY: &str = "frust.notifications.id";
const PAYLOAD_KEY: &str = "frust.notifications.payload";
const REQUEST_PREFIX: &str = "frust.notifications.";

/// The value of `UNNotificationDefaultActionIdentifier`: the user opened the
/// app from the notification. The symbol itself would make the framework a
/// link-time requirement.
const DEFAULT_ACTION: &str = "com.apple.UNNotificationDefaultActionIdentifier";
/// The value of `UNErrorDomain`; a literal for the same reason.
const ERROR_DOMAIN: &str = "UNErrorDomain";

/// `Banner | List` is what replaced the single alert option: shown on screen
/// and kept in Notification Center.
const BANNER: usize = Presentation::Banner.0 | Presentation::List.0;

/// What `willPresent` answers, as option bits; everything until the app calls
/// `set_foreground_presentation`.
static PRESENTATION: AtomicUsize =
    AtomicUsize::new(BANNER | Presentation::Sound.0 | Presentation::Badge.0);

// ---- the delegate ----------------------------------------------------------

/// Receive the tap that starts the app: invoke once, in the **app crate's root
/// module** (elsewhere it fails to compile). iOS only, hence the `#[cfg]`.
/// ```ignore
/// #[cfg(target_os = "ios")]
/// frust_notifications::ios_exports!();
/// ```
/// - **With it** the notification delegate is set during
///   `application(_:didFinishLaunchingWithOptions:)`, before any app code.
/// - **Without it** the delegate is set by the first call into this crate that
///   reaches iOS (`set_listener`, `take_launch_notification`, `show`, ...).
///   All works from then on, but iOS has dropped the tap that started the app:
///   it needs a delegate before launch finishes.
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
    // Each calls its completion handler exactly once.
    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion: &DynBlock<dyn Fn(Presentation)>,
        ) {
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
            if catch_unwind(AssertUnwindSafe(|| report_tap(response))).is_err() {
                log::error!("frust-notifications: panic while reporting a tap");
            }
            completion.call(());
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

/// Pass a response to the event core if the user opened one of this crate's
/// notifications; a dismissal, or a notification posted by other code, is not
/// a tap here.
fn report_tap(response: &UNNotificationResponse) {
    if response.actionIdentifier().to_string() != DEFAULT_ACTION {
        return;
    }
    let info = response.notification().request().content().userInfo();
    let text = |key| {
        let value = info.objectForKey(&NSString::from_str(key))?;
        value.downcast::<NSString>().ok().map(|s| s.to_string())
    };
    match text(ID_KEY).and_then(|id| id.parse().ok()) {
        Some(id) => crate::event::tap(NotificationId::new(id), text(PAYLOAD_KEY)),
        None => log::debug!("frust-notifications: ignored a tap on a foreign notification"),
    }
}

/// Set the delegate, once. The property is not atomic, so it is only ever
/// written on the main thread: now when called there, otherwise queued.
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
        log::warn!("frust-notifications: taps will not be reported: {error}");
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
        Ok(())
    })
}

pub(crate) fn cancel_all() -> Result<(), NotificationError> {
    autoreleasepool(|_| {
        let center = center()?;
        center.removeAllPendingNotificationRequests();
        center.removeAllDeliveredNotifications();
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
            set_application_badge(count);
            Ok(())
        }
    })
}

/// The badge below iOS 16: a `UIApplication` property, main thread only.
fn set_application_badge(count: isize) {
    DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            #[expect(deprecated, reason = "its replacement needs iOS 16")]
            objc2_ui_kit::UIApplication::sharedApplication(mtm)
                .setApplicationIconBadgeNumber(count);
        }
    });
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

// ---- requests --------------------------------------------------------------

fn request_id(id: NotificationId) -> Retained<NSString> {
    NSString::from_str(&format!("{REQUEST_PREFIX}{}", id.value()))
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
    // Without a sound of its own, the notification is silent everywhere.
    content.setSound(Some(&UNNotificationSound::defaultSound()));
    let info = user_info(id, notification.payload.as_deref());
    // SAFETY: `userInfo` accepts property-list types only; every key and value
    // is an `NSString`.
    unsafe { content.setUserInfo(&info) };
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &request_id(id),
        &content,
        trigger,
    );
    submit("post a notification", |done| {
        center.addNotificationRequest_withCompletionHandler(&request, Some(done));
    })
}

/// What `report_tap` reads back.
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

/// The trigger for `schedule`; `None` (now) once its time has passed, because
/// the system throws on an interval of zero.
fn trigger(
    schedule: Schedule,
    now: SystemTime,
) -> Result<Option<Retained<UNNotificationTrigger>>, NotificationError> {
    let delay = schedule.delay_from(now);
    match schedule {
        _ if delay.is_zero() => Ok(None),
        Schedule::At(time) if delay >= CALENDAR_TRIGGER_MIN => calendar_trigger(time).map(Some),
        Schedule::At(_) | Schedule::After(_) => Ok(Some(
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
    let detail = error.localizedDescription().to_string();
    if error.domain().to_string() != ERROR_DOMAIN {
        return NotificationError::Platform(detail);
    }
    match UNErrorCode(error.code()) {
        UNErrorCode::NotificationsNotAllowed => NotificationError::PermissionDenied,
        UNErrorCode::NotificationInvalidNoDate
        | UNErrorCode::NotificationInvalidNoContent
        | UNErrorCode::BadgeInputInvalid => NotificationError::Invalid(detail),
        _ => NotificationError::Platform(detail),
    }
}
