//! App-delegate callback forwarding: the iOS shell publishes each callback,
//! plugins subscribe.
//!
//! UIKit hands some results only to the application delegate (the APNs device
//! token is one), and an app has exactly one delegate, owned by the shell. The
//! shell's delegate forwards those callbacks here as [`AppDelegateEvent`]s and
//! knows nothing about what a plugin does with them, the way Flutter's engine
//! fans app-delegate callbacks out to its plugins.
//!
//! std-only and compiled on every target. Off iOS no shell calls
//! [`dispatch_app_delegate`], so a subscriber there is simply never called.
//!
//! # Thread
//!
//! Subscribers run on the thread that dispatches: the **main thread** on iOS.
//! Each one must return quickly, because UIKit waits for the callback; hand
//! real work to another thread.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// One callback UIKit delivered to the application delegate.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AppDelegateEvent {
    /// `application(_:didRegisterForRemoteNotificationsWithDeviceToken:)`: the
    /// raw APNs device token. Its length is not fixed; never assume one.
    RemoteNotificationToken(Vec<u8>),
    /// `application(_:didFailToRegisterForRemoteNotificationsWithError:)`: the
    /// error's localized description, for a log rather than for matching.
    RemoteNotificationRegistrationFailed(String),
    /// `application(_:didReceiveRemoteNotification:fetchCompletionHandler:)`.
    RemoteNotification {
        /// The notification's `userInfo` as a JSON object. Values JSON cannot
        /// represent are left out.
        payload_json: String,
    },
}

type Callback = Box<dyn Fn(&AppDelegateEvent) + Send + Sync>;

struct Subscriber {
    id: u64,
    /// Cleared on unsubscribe, so a dispatch already under way skips it.
    active: AtomicBool,
    callback: Callback,
}

/// In subscription order.
static SUBSCRIBERS: Mutex<Vec<Arc<Subscriber>>> = Mutex::new(Vec::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn subscribers() -> MutexGuard<'static, Vec<Arc<Subscriber>>> {
    SUBSCRIBERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps a subscriber registered; dropping it unsubscribes.
///
/// A drop on another thread does not wait for a call already in progress.
#[must_use = "dropping an AppDelegateSubscription unsubscribes; keep it while the callback should run"]
pub struct AppDelegateSubscription {
    subscriber: Arc<Subscriber>,
}

impl Drop for AppDelegateSubscription {
    fn drop(&mut self) {
        self.subscriber.active.store(false, Ordering::Release);
        // `self` still holds the callback here, so its captures (which may own
        // another subscription) are never dropped under the lock.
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

/// Call `callback` for every [`AppDelegateEvent`] until the returned
/// subscription is dropped. Works on any thread.
///
/// The callback runs on the dispatching thread (the main thread on iOS) and
/// must return quickly. It may itself subscribe or unsubscribe. Events are not
/// kept: one dispatched before this call is not replayed.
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
/// thread. **Shell-facing**: a plugin subscribes and never calls this.
///
/// No lock is held while a callback runs. A subscriber added by a callback
/// first hears the next event; one removed by a callback is not called again.
pub fn dispatch_app_delegate(event: AppDelegateEvent) {
    let snapshot = subscribers().clone();
    for subscriber in snapshot {
        if subscriber.active.load(Ordering::Acquire) {
            (subscriber.callback)(&event);
        }
    }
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
}
