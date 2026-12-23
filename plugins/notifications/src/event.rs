//! The listener slot, the held tap and the plugin-owned delivery thread.
//!
//! Backends call [`tap`], [`action_tap`], [`remote_received`] (or [`emit`]) from
//! whatever thread the platform reports on, once per platform event. None runs
//! the listener or blocks.
//!
//! # Delivery
//!
//! Events reach the listener on one thread, `frust-notifications-events`, in
//! order (one exception below). An event goes to the listener registered when it
//! is delivered, so replacing a listener loses nothing queued. A listener panic is caught and
//! logged. The state lock is never held while a listener runs or is dropped.
//!
//! # The held tap
//!
//! A tap is a `Tapped` or an `ActionTapped` event: both are what started or
//! reopened the app, so both are held by the rules below, in the one slot.
//!
//! While no listener is registered, the latest tap is held, for whichever comes
//! first: [`take`] or the next [`register`]. A newer tap replaces it. A tap
//! still queued when its listener goes away is held too, unless a newer one has
//! been held or handed over since. If the queue has no room for the held tap at
//! [`register`], it stays held.
//!
//! The exception: a tap held again after its listener went away, or kept for
//! lack of room, can reach a later listener after newer events that were still
//! queued when that listener was set.
//!
//! No state says that the app "has started": an Android process outlives its
//! app instance, and the tap that starts the next instance arrives before that
//! instance can register. For the same reason an empty [`take`] changes nothing.
//!
//! The latest push token is held by the same rules, for [`register`] only. Every
//! other event without a listener is dropped.
//!
//! # Unregistering
//!
//! [`mark_unregistered`] drops every token reported before it, and every one
//! reported after it until [`mark_registered`]: a platform may still answer a
//! registration the app has withdrawn.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::types::{remote_data, token_hex};
use crate::{LaunchNotification, NotificationEvent, NotificationId, PushProvider};

type Listener = Box<dyn Fn(NotificationEvent) + Send + Sync>;

/// Undelivered events the queue holds before the newest is dropped.
const QUEUE_CAPACITY: usize = 64;

/// The thread every listener runs on.
const THREAD_NAME: &str = "frust-notifications-events";

/// How the Kotlin `FrustNotificationsFcm` starts the message of a token it could
/// not delete. It reports that through the same native as a failed registration.
#[cfg(feature = "fcm")]
const FCM_DELETE_FAILED_PREFIX: &str = "the FCM token could not be deleted";

struct State {
    /// The registered listener and its registration number.
    listener: Option<(u64, Arc<Listener>)>,
    /// Numbers registrations and events, in one increasing sequence.
    next_id: u64,
    /// The latest tap nobody has received, and its event number.
    held: Option<(u64, LaunchNotification)>,
    /// The highest number of any tap held or handed over; no older one is held.
    newest_tap: u64,
    /// The latest push token if no listener has received it, and its number.
    held_token: Option<(u64, NotificationEvent)>,
    /// The number of the latest push token; no other one is held.
    newest_token: u64,
    /// No push token with this number or a lower one is delivered or held.
    forgotten: u64,
    /// The app's latest push call unregistered: no token is taken.
    unregistered: bool,
}

impl State {
    const fn new() -> Self {
        Self {
            listener: None,
            next_id: 1,
            held: None,
            newest_tap: 0,
            held_token: None,
            newest_token: 0,
            forgotten: 0,
            unregistered: false,
        }
    }

    fn number(&mut self) -> u64 {
        let number = self.next_id;
        self.next_id += 1;
        number
    }

    /// Record that tap `number` is being handed to a listener, which makes any
    /// older held tap stale.
    fn handed_over(&mut self, number: u64) {
        self.newest_tap = self.newest_tap.max(number);
        self.held.take_if(|(held, _)| *held < number);
    }

    /// Drop every token reported so far, held or queued.
    fn forget_token(&mut self) {
        self.forgotten = self.number();
        self.held_token = None;
    }

    /// Queue the held tap; it stays held if there is no room.
    fn replay_tap(&mut self) {
        if let Some((number, launch)) = self.held.take()
            && !send(Delivery::Event(number, tap_event(launch.clone())))
        {
            self.held = Some((number, launch));
        }
    }

    /// Queue the held token; it stays held if there is no room.
    fn replay_token(&mut self) {
        if let Some((number, event)) = self.held_token.take()
            && !send(Delivery::Event(number, event.clone()))
        {
            self.held_token = Some((number, event));
        }
    }

    fn hold(
        &mut self,
        number: u64,
        id: NotificationId,
        action_id: Option<String>,
        payload: Option<String>,
        data: BTreeMap<String, String>,
    ) {
        self.newest_tap = number;
        let launch = LaunchNotification {
            id,
            payload,
            action_id,
            data,
        };
        self.held = Some((number, launch));
    }

    /// Hold event `number` if it is the latest tap or push token; otherwise drop it.
    fn unheard(&mut self, number: u64, event: NotificationEvent) {
        match event {
            // An equal number is this tap, queued for a listener that left.
            NotificationEvent::Tapped { id, payload, data } if number >= self.newest_tap => {
                self.hold(number, id, None, payload, data);
            }
            NotificationEvent::ActionTapped {
                id,
                action_id,
                payload,
                data,
            } if number >= self.newest_tap => {
                self.hold(number, id, Some(action_id), payload, data);
            }
            token @ NotificationEvent::TokenRefreshed { .. } if number == self.newest_token => {
                self.held_token = Some((number, token));
            }
            other => log::debug!(
                "frust-notifications: no listener; a `{}` event was dropped",
                kind(&other)
            ),
        }
    }
}

static STATE: Mutex<State> = Mutex::new(State::new());

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps the listener registered; **dropping it unregisters the listener**.
///
/// `let _ = set_listener(..);` therefore unregisters on the same statement.
/// Keep the handle in component state, so that it goes away with the app
/// instance: from then on the latest tap is held for the next listener, even
/// when Android starts the next instance in the same process.
///
/// The handle of a listener that has since been replaced does nothing when
/// dropped. A delivery already under way still finishes.
#[must_use = "dropping the handle unregisters the listener immediately"]
#[derive(Debug)]
pub struct ListenerHandle {
    id: u64,
}

impl Drop for ListenerHandle {
    fn drop(&mut self) {
        let mut state = state();
        let removed = state.listener.take_if(|(id, _)| *id == self.id);
        // The listener's captures may call back into this module.
        drop(state);
        drop(removed);
    }
}

/// Make `listener` the only listener, and queue what is held for it.
pub(crate) fn register(listener: Listener) -> ListenerHandle {
    let mut state = state();
    let id = state.number();
    let replaced = state.listener.replace((id, Arc::new(listener)));
    // Under the lock, so they are queued ahead of every later event.
    let tap = state.held.as_ref().map(|(number, _)| *number);
    let token = state.held_token.as_ref().map(|(number, _)| *number);
    if token < tap {
        state.replay_token();
        state.replay_tap();
    } else {
        state.replay_tap();
        state.replay_token();
    }
    drop(state);
    drop(replaced);
    ListenerHandle { id }
}

/// Hand over the held tap, if there is one.
pub(crate) fn take() -> Option<LaunchNotification> {
    state().held.take().map(|(_, launch)| launch)
}

/// Report that the user tapped a notification. Callable from any thread.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "called by the platform backends that report taps")
)]
pub(crate) fn tap(id: NotificationId, payload: Option<String>) {
    let data = tap_data(id, payload.as_deref());
    emit(NotificationEvent::Tapped { id, payload, data });
}

/// Report that the user tapped a foreground action. Callable from any thread. A
/// remote notification must be reported with [`NotificationId::REMOTE`], as for
/// [`tap`], for its `data` to be filled.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "for the platform backends that report actions")
)]
pub(crate) fn action_tap(id: NotificationId, action_id: String, payload: Option<String>) {
    let data = tap_data(id, payload.as_deref());
    emit(NotificationEvent::ActionTapped {
        id,
        action_id,
        payload,
        data,
    });
}

/// Report a remote push that arrived in the foreground. `data` is what
/// [`remote_data`] gives for the platform's message. Callable from any thread.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "for the platform backends that report pushes")
)]
pub(crate) fn remote_received(
    data: BTreeMap<String, String>,
    title: Option<String>,
    body: Option<String>,
) {
    emit(NotificationEvent::RemoteReceived { data, title, body });
}

/// The `data` of a tap: a remote notification's payload is a JSON object.
fn tap_data(id: NotificationId, payload: Option<&str>) -> BTreeMap<String, String> {
    match payload {
        Some(json) if id == NotificationId::REMOTE => remote_data(json, cfg!(target_os = "ios")),
        _ => BTreeMap::new(),
    }
}

/// The event a held tap is replayed as.
fn tap_event(launch: LaunchNotification) -> NotificationEvent {
    let LaunchNotification {
        id,
        payload,
        action_id,
        data,
    } = launch;
    match action_id {
        Some(action_id) => NotificationEvent::ActionTapped {
            id,
            action_id,
            payload,
            data,
        },
        None => NotificationEvent::Tapped { id, payload, data },
    }
}

/// Report an event under the module doc's rules. Callable from any thread.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "called by the platform backends that report events"
    )
)]
pub(crate) fn emit(event: NotificationEvent) {
    let mut state = state();
    let number = state.number();
    if state.listener.is_some() {
        send(Delivery::Event(number, event));
    } else {
        state.unheard(number, event);
    }
}

/// Report the device token APNs issued. It replaces an earlier one, and is held
/// while no listener can receive it.
#[cfg_attr(
    not(any(test, target_os = "ios")),
    allow(dead_code, reason = "called by the iOS backend")
)]
pub(crate) fn apns_token(token: &[u8]) {
    push_token(PushProvider::Apns, token_hex(token));
}

/// [`apns_token`] for the registration token Firebase issued.
#[cfg(feature = "fcm")]
#[cfg_attr(
    not(any(test, target_os = "android")),
    allow(dead_code, reason = "called by the Android backend")
)]
pub(crate) fn fcm_token(token: String) {
    push_token(PushProvider::Fcm, token);
}

#[cfg_attr(
    not(any(test, target_os = "ios", all(target_os = "android", feature = "fcm"))),
    allow(
        dead_code,
        reason = "called by the platform backends that report tokens"
    )
)]
fn push_token(provider: PushProvider, token: String) {
    let event = NotificationEvent::TokenRefreshed { provider, token };
    let mut state = state();
    if state.unregistered {
        return;
    }
    let number = state.number();
    state.newest_token = number;
    state.held_token = None;
    if state.listener.is_none() || !send(Delivery::Event(number, event.clone())) {
        state.unheard(number, event);
    }
}

/// Report that registering with APNs failed.
#[cfg_attr(
    not(any(test, target_os = "ios")),
    allow(dead_code, reason = "called by the iOS backend")
)]
pub(crate) fn apns_failed(message: &str) {
    emit(NotificationEvent::RegistrationFailed {
        provider: PushProvider::Apns,
        message: message.to_owned(),
    });
}

/// Report a failure of the Kotlin Firebase host: a token it could not delete
/// ([`FCM_DELETE_FAILED_PREFIX`]), else a failed registration.
#[cfg(feature = "fcm")]
#[cfg_attr(
    not(any(test, target_os = "android")),
    allow(dead_code, reason = "called by the Android backend")
)]
pub(crate) fn fcm_failed(message: String) {
    let provider = PushProvider::Fcm;
    emit(if message.starts_with(FCM_DELETE_FAILED_PREFIX) {
        NotificationEvent::UnregistrationFailed { provider, message }
    } else {
        NotificationEvent::RegistrationFailed { provider, message }
    });
}

/// The app asked to register: tokens are taken again.
#[cfg_attr(
    not(any(test, target_os = "ios", all(target_os = "android", feature = "fcm"))),
    allow(
        dead_code,
        reason = "called by the platform backends that report tokens"
    )
)]
pub(crate) fn mark_registered() {
    state().unregistered = false;
}

/// The app unregistered: drop every token reported so far, held or queued, and
/// take no other until [`mark_registered`]. Only a delivery already under way
/// still finishes.
#[cfg_attr(
    not(any(test, target_os = "ios", all(target_os = "android", feature = "fcm"))),
    allow(
        dead_code,
        reason = "called by the platform backends that report tokens"
    )
)]
pub(crate) fn mark_unregistered() {
    let mut state = state();
    state.unregistered = true;
    state.forget_token();
}

/// All a log may say about an event.
fn kind(event: &NotificationEvent) -> &'static str {
    match event {
        NotificationEvent::Tapped { .. } => "tapped",
        NotificationEvent::ActionTapped { .. } => "actionTapped",
        NotificationEvent::RemoteReceived { .. } => "remoteReceived",
        NotificationEvent::TokenRefreshed { .. } => "tokenRefreshed",
        NotificationEvent::RegistrationFailed { .. } => "registrationFailed",
        NotificationEvent::UnregistrationFailed { .. } => "unregistrationFailed",
    }
}

enum Delivery {
    /// An event and its number.
    Event(u64, NotificationEvent),
    #[cfg(test)]
    Barrier(mpsc::Sender<()>),
}

fn queue() -> &'static SyncSender<Delivery> {
    static QUEUE: OnceLock<SyncSender<Delivery>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (sender, receiver) = mpsc::sync_channel::<Delivery>(QUEUE_CAPACITY);
        let spawned = std::thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || {
                for delivery in receiver {
                    match delivery {
                        Delivery::Event(number, event) => {
                            // Covers the listener's drop too, when this held
                            // the last reference to a replaced one.
                            if catch_unwind(AssertUnwindSafe(|| deliver(number, event))).is_err() {
                                log::warn!(
                                    "frust-notifications: the listener panicked; delivery \
                                     continues"
                                );
                            }
                        }
                        #[cfg(test)]
                        Delivery::Barrier(ack) => drop(ack.send(())),
                    }
                }
            });
        if let Err(error) = spawned {
            log::error!(
                "frust-notifications: could not spawn the delivery thread ({error}); events \
                 cannot be delivered"
            );
        }
        sender
    })
}

/// Queue one item without blocking; `false` if it was not queued.
fn send(delivery: Delivery) -> bool {
    let (reason, refused) = match queue().try_send(delivery) {
        Ok(()) => return true,
        Err(TrySendError::Full(refused)) => ("the event queue is full", refused),
        Err(TrySendError::Disconnected(refused)) => ("the delivery thread is not running", refused),
    };
    let refused = match &refused {
        Delivery::Event(_, event) => kind(event),
        #[cfg(test)]
        Delivery::Barrier(_) => "barrier",
    };
    log::warn!("frust-notifications: {reason}; a `{refused}` event was not queued");
    false
}

fn deliver(number: u64, event: NotificationEvent) {
    let mut state = state();
    if matches!(event, NotificationEvent::TokenRefreshed { .. }) && number <= state.forgotten {
        return;
    }
    let Some((_, listener)) = &state.listener else {
        // Its listener went away while the event was queued.
        state.unheard(number, event);
        return;
    };
    let listener = Arc::clone(listener);
    if matches!(
        event,
        NotificationEvent::Tapped { .. } | NotificationEvent::ActionTapped { .. }
    ) {
        state.handed_over(number);
    }
    drop(state);
    listener(event);
}

/// Block until every event queued so far has been delivered.
#[cfg(test)]
pub(crate) fn flush() {
    let (ack, acked) = mpsc::channel();
    if queue().send(Delivery::Barrier(ack)).is_ok() {
        let _ = acked.recv();
    }
}

/// Serialize a test over the process-global state and start it clean, as a
/// freshly launched app.
#[cfg(test)]
pub(crate) fn test_guard() -> MutexGuard<'static, ()> {
    static TEST_LOCK: Mutex<()> = Mutex::new(());
    let guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    flush();
    let old = std::mem::replace(&mut *state(), State::new());
    drop(old);
    guard
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::sync::mpsc::Receiver;

    use super::*;

    fn listen() -> (ListenerHandle, Receiver<NotificationEvent>) {
        let (tx, rx) = mpsc::channel();
        let handle = register(Box::new(move |event| tx.send(event).unwrap()));
        (handle, rx)
    }

    /// A listener that is inside its first delivery until the barrier is met.
    fn listen_parked() -> (ListenerHandle, Arc<Barrier>) {
        let parked = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let handle = {
            let parked = Arc::clone(&parked);
            let release = Arc::clone(&release);
            register(Box::new(move |_| {
                parked.wait();
                release.wait();
            }))
        };
        report(1);
        parked.wait();
        (handle, release)
    }

    fn received(rx: &Receiver<NotificationEvent>) -> Vec<NotificationEvent> {
        flush();
        rx.try_iter().collect()
    }

    fn tapped(id: i32) -> NotificationEvent {
        NotificationEvent::Tapped {
            id: NotificationId::new(id),
            payload: Some(format!("p{id}")),
            data: BTreeMap::new(),
        }
    }

    fn report(id: i32) {
        tap(NotificationId::new(id), Some(format!("p{id}")));
    }

    /// Forget without closing the gate, which [`mark_unregistered`] also does.
    fn forget_token() {
        state().forget_token();
    }

    fn taken_id() -> Option<i32> {
        take().map(|launch| launch.id.value())
    }

    #[test]
    fn a_set_listener_receives_events() {
        let _guard = test_guard();
        let (_handle, rx) = listen();
        report(1);
        assert_eq!(received(&rx), [tapped(1)]);
    }

    #[test]
    fn a_new_listener_replaces_the_old_one() {
        let _guard = test_guard();
        let (old_handle, old) = listen();
        let (_new_handle, new) = listen();
        // The replaced handle must not unregister its successor.
        drop(old_handle);
        report(1);
        assert_eq!(received(&new), [tapped(1)]);
        assert_eq!(received(&old), []);
    }

    #[test]
    fn a_tap_after_the_handle_is_dropped_goes_once_to_the_next_listener() {
        let _guard = test_guard();
        let (old_handle, old) = listen();
        report(1);
        assert_eq!(received(&old), [tapped(1)]);
        drop(old_handle);
        // The next app instance in the same process: its tap comes first.
        report(2);
        let (new_handle, new) = listen();
        assert_eq!(received(&new), [tapped(2)]);
        assert_eq!(received(&old), []);
        assert_eq!(taken_id(), None);
        drop(new_handle);
        let (_third_handle, third) = listen();
        assert_eq!(received(&third), []);
    }

    #[test]
    fn a_tap_after_the_handle_is_dropped_is_taken_once() {
        let _guard = test_guard();
        let (handle, old) = listen();
        drop(handle);
        report(1);
        assert_eq!(taken_id(), Some(1));
        assert_eq!(taken_id(), None);
        let (_handle, new) = listen();
        assert_eq!(received(&new), []);
        assert_eq!(received(&old), []);
    }

    #[test]
    fn replacing_a_listener_holds_nothing() {
        let _guard = test_guard();
        let (old_handle, old) = listen();
        let (_new_handle, new) = listen();
        report(1);
        assert_eq!(taken_id(), None);
        drop(old_handle);
        report(2);
        assert_eq!(taken_id(), None);
        assert_eq!(received(&new), [tapped(1), tapped(2)]);
        assert_eq!(received(&old), []);
        assert_eq!(taken_id(), None);
    }

    #[test]
    fn a_tap_still_queued_when_the_handle_is_dropped_is_held() {
        let _guard = test_guard();
        let (handle, release) = listen_parked();
        report(2);
        report(3);
        drop(handle);
        release.wait();
        flush();
        assert_eq!(taken_id(), Some(3));
        assert_eq!(taken_id(), None);
    }

    #[test]
    fn a_queued_tap_does_not_replace_a_later_one() {
        let _guard = test_guard();
        let (handle, release) = listen_parked();
        report(2);
        drop(handle);
        report(3);
        release.wait();
        flush();
        let (_handle, rx) = listen();
        assert_eq!(received(&rx), [tapped(3)]);
        assert_eq!(taken_id(), None);
    }

    #[test]
    fn a_queued_tap_is_not_held_after_a_later_one_was_taken() {
        let _guard = test_guard();
        let (handle, release) = listen_parked();
        report(2);
        drop(handle);
        report(3);
        assert_eq!(taken_id(), Some(3));
        release.wait();
        flush();
        assert_eq!(taken_id(), None);
        let (_handle, rx) = listen();
        assert_eq!(received(&rx), []);
    }

    #[test]
    fn a_new_listener_gets_an_older_queued_tap_before_the_held_one() {
        let _guard = test_guard();
        let (handle, release) = listen_parked();
        report(2);
        drop(handle);
        report(3);
        let (_handle, rx) = listen();
        release.wait();
        assert_eq!(received(&rx), [tapped(2), tapped(3)]);
        assert_eq!(taken_id(), None);
    }

    #[test]
    fn a_held_tap_that_finds_the_queue_full_stays_held() {
        let _guard = test_guard();
        let (handle, release) = listen_parked();
        let filler = NotificationEvent::TokenRefreshed {
            provider: PushProvider::Apns,
            token: "token".to_owned(),
        };
        (0..QUEUE_CAPACITY).for_each(|_| emit(filler.clone()));
        drop(handle);
        report(2);
        let (_handle, rx) = listen();
        release.wait();
        assert_eq!(received(&rx), vec![filler; QUEUE_CAPACITY]);
        assert_eq!(taken_id(), Some(2));
    }

    #[test]
    fn a_tap_kept_for_lack_of_room_is_stale_once_a_newer_one_is_delivered() {
        let _guard = test_guard();
        let (handle, release) = listen_parked();
        let filler = NotificationEvent::RegistrationFailed {
            provider: PushProvider::Apns,
            message: "failed".to_owned(),
        };
        (0..QUEUE_CAPACITY).for_each(|_| emit(filler.clone()));
        drop(handle);
        report(2);
        let (_handle, rx) = listen();
        release.wait();
        flush();
        report(3);
        assert_eq!(received(&rx).last(), Some(&tapped(3)));
        assert_eq!(taken_id(), None);
    }

    #[test]
    fn the_launch_tap_taken_first_never_reaches_a_listener() {
        let _guard = test_guard();
        report(1);
        assert_eq!(taken_id(), Some(1));
        assert_eq!(taken_id(), None);
        let (_handle, rx) = listen();
        assert_eq!(received(&rx), []);
    }

    #[test]
    fn the_launch_tap_goes_to_the_first_listener_and_is_then_not_taken() {
        let _guard = test_guard();
        report(1);
        let (first_handle, first) = listen();
        report(2);
        assert_eq!(received(&first), [tapped(1), tapped(2)]);
        assert_eq!(taken_id(), None);
        drop(first_handle);
        let (_second_handle, second) = listen();
        assert_eq!(received(&second), []);
    }

    #[test]
    fn a_listener_set_before_the_launch_tap_receives_it_once() {
        let _guard = test_guard();
        let (_handle, rx) = listen();
        report(1);
        assert_eq!(received(&rx), [tapped(1)]);
        assert_eq!(taken_id(), None);
    }

    #[test]
    fn a_launch_tap_reported_after_an_empty_take_is_still_held() {
        let _guard = test_guard();
        assert_eq!(taken_id(), None);
        report(1);
        assert_eq!(taken_id(), Some(1));
    }

    #[test]
    fn only_the_latest_tap_is_held() {
        let _guard = test_guard();
        report(1);
        report(2);
        assert_eq!(taken_id(), Some(2));
        assert_eq!(taken_id(), None);
        report(3);
        report(4);
        let (_handle, rx) = listen();
        assert_eq!(received(&rx), [tapped(4)]);
        assert_eq!(taken_id(), None);
    }

    /// An app that never sets a listener, started twice in one process.
    #[test]
    fn a_take_only_app_gets_the_tap_of_every_start() {
        let _guard = test_guard();
        for id in [1, 2] {
            report(id);
            assert_eq!(taken_id(), Some(id));
            assert_eq!(taken_id(), None);
        }
    }

    #[test]
    fn events_other_than_taps_are_not_held() {
        let _guard = test_guard();
        emit(NotificationEvent::TokenRefreshed {
            provider: PushProvider::Apns,
            token: "token".to_owned(),
        });
        let (_handle, rx) = listen();
        assert_eq!(received(&rx), []);
    }

    fn token(hex: &str) -> NotificationEvent {
        NotificationEvent::TokenRefreshed {
            provider: PushProvider::Apns,
            token: hex.to_owned(),
        }
    }

    #[test]
    fn a_token_reaches_the_listener_as_hex_and_is_not_replayed() {
        let _guard = test_guard();
        let (_handle, rx) = listen();
        apns_token(&[0x00, 0x0f, 0xab, 0xff]);
        assert_eq!(received(&rx), [token("000fabff")]);
        let (_next_handle, next) = listen();
        assert_eq!(received(&next), []);
    }

    #[test]
    fn a_registration_failure_reaches_the_listener_and_is_not_held() {
        let _guard = test_guard();
        apns_failed("unheard");
        let (_handle, rx) = listen();
        apns_failed("offline");
        let failed = NotificationEvent::RegistrationFailed {
            provider: PushProvider::Apns,
            message: "offline".to_owned(),
        };
        assert_eq!(received(&rx), [failed]);
    }

    #[test]
    fn the_latest_token_is_replayed_once_to_a_late_listener() {
        let _guard = test_guard();
        apns_token(&[1]);
        apns_token(&[2]);
        let (handle, rx) = listen();
        assert_eq!(received(&rx), [token("02")]);
        drop(handle);
        let (_next_handle, next) = listen();
        assert_eq!(received(&next), []);
    }

    #[test]
    fn a_held_token_and_a_held_tap_are_replayed_in_the_order_they_happened() {
        let _guard = test_guard();
        apns_token(&[1]);
        report(1);
        let (handle, rx) = listen();
        assert_eq!(received(&rx), [token("01"), tapped(1)]);
        drop(handle);
        report(2);
        apns_token(&[2]);
        let (_handle, rx) = listen();
        assert_eq!(received(&rx), [tapped(2), token("02")]);
    }

    #[test]
    fn taking_the_held_tap_leaves_the_token() {
        let _guard = test_guard();
        apns_token(&[1]);
        report(1);
        assert_eq!(taken_id(), Some(1));
        let (_handle, rx) = listen();
        assert_eq!(received(&rx), [token("01")]);
    }

    #[test]
    fn only_the_latest_token_still_queued_when_the_handle_is_dropped_is_held() {
        let _guard = test_guard();
        let (handle, release) = listen_parked();
        apns_token(&[1]);
        apns_token(&[2]);
        drop(handle);
        release.wait();
        flush();
        let (_handle, rx) = listen();
        assert_eq!(received(&rx), [token("02")]);
    }

    #[test]
    fn a_token_that_finds_the_queue_full_is_held() {
        let _guard = test_guard();
        let (_old, release) = listen_parked();
        (0..QUEUE_CAPACITY).for_each(|_| apns_failed("filler"));
        apns_token(&[1]);
        // Still no room for it here.
        let (_handle, rx) = listen();
        release.wait();
        let heard = received(&rx);
        assert_eq!(heard.len(), QUEUE_CAPACITY);
        assert!(!heard.contains(&token("01")));
        let (_next_handle, next) = listen();
        assert_eq!(received(&next), [token("01")]);
    }

    #[test]
    fn a_forgotten_token_is_not_replayed() {
        let _guard = test_guard();
        apns_token(&[1]);
        forget_token();
        let (handle, rx) = listen();
        assert_eq!(received(&rx), []);
        drop(handle);

        let (handle, release) = listen_parked();
        apns_token(&[2]);
        drop(handle);
        forget_token();
        release.wait();
        flush();
        let (_handle, rx) = listen();
        assert_eq!(received(&rx), []);
    }

    #[test]
    fn a_token_queued_before_a_forget_reaches_no_listener() {
        let _guard = test_guard();
        let (_old, release) = listen_parked();
        apns_token(&[1]);
        report(2);
        forget_token();
        apns_token(&[2]);
        // What is queued goes to the listener set when it is delivered.
        let (_handle, rx) = listen();
        release.wait();
        assert_eq!(received(&rx), [tapped(2), token("02")]);
    }

    #[test]
    fn a_token_that_arrives_after_unregistering_is_dropped_until_registering() {
        let _guard = test_guard();
        apns_token(&[1]);
        mark_unregistered();
        apns_token(&[2]);
        let (handle, rx) = listen();
        assert_eq!(received(&rx), []);
        apns_token(&[3]);
        assert_eq!(received(&rx), []);
        mark_registered();
        apns_token(&[4]);
        assert_eq!(received(&rx), [token("04")]);
        drop(handle);
        let (_handle, rx) = listen();
        assert_eq!(received(&rx), []);
    }

    #[cfg(feature = "fcm")]
    #[test]
    fn a_failed_firebase_deletion_is_not_a_failed_registration() {
        let _guard = test_guard();
        let (_handle, rx) = listen();
        mark_unregistered();
        let deletion = format!("{FCM_DELETE_FAILED_PREFIX}: offline");
        let registration = format!("FCM registration failed: {FCM_DELETE_FAILED_PREFIX}");
        fcm_failed(deletion.clone());
        fcm_failed(registration.clone());
        let provider = PushProvider::Fcm;
        assert_eq!(
            received(&rx),
            [
                NotificationEvent::UnregistrationFailed {
                    provider,
                    message: deletion,
                },
                NotificationEvent::RegistrationFailed {
                    provider,
                    message: registration,
                },
            ]
        );
    }

    #[cfg(feature = "fcm")]
    #[test]
    fn a_firebase_token_is_held_and_forgotten_like_an_apns_one() {
        let _guard = test_guard();
        let token = |token: &str| NotificationEvent::TokenRefreshed {
            provider: PushProvider::Fcm,
            token: token.to_owned(),
        };
        fcm_token("first".to_owned());
        fcm_token("Second:x_Y-z".to_owned());
        let (handle, rx) = listen();
        assert_eq!(received(&rx), [token("Second:x_Y-z")]);
        fcm_failed("no Google Play services".to_owned());
        let failed = NotificationEvent::RegistrationFailed {
            provider: PushProvider::Fcm,
            message: "no Google Play services".to_owned(),
        };
        assert_eq!(received(&rx), [failed]);
        drop(handle);
        fcm_token("third".to_owned());
        forget_token();
        let (_handle, rx) = listen();
        assert_eq!(received(&rx), []);
    }

    #[test]
    fn events_arrive_in_order_on_the_plugin_thread() {
        let _guard = test_guard();
        let (tx, rx) = mpsc::channel();
        let _handle = register(Box::new(move |event| {
            let thread = std::thread::current();
            tx.send((thread.id(), thread.name().map(str::to_owned), event))
                .unwrap();
        }));
        let caller = std::thread::spawn(|| {
            (1..=20).for_each(report);
            std::thread::current().id()
        })
        .join()
        .unwrap();
        flush();
        let seen: Vec<_> = rx.try_iter().collect();
        assert!(
            seen.iter()
                .map(|(_, _, event)| event.clone())
                .eq((1..=20).map(tapped))
        );
        for (thread, name, _) in &seen {
            assert_eq!(*thread, seen[0].0);
            assert_ne!(*thread, caller);
            assert_ne!(*thread, std::thread::current().id());
            assert_eq!(name.as_deref(), Some(THREAD_NAME));
        }
    }

    #[test]
    fn a_panicking_listener_does_not_stop_later_events() {
        let _guard = test_guard();
        let (tx, rx) = mpsc::channel();
        let _handle = register(Box::new(move |event| {
            tx.send(event.clone()).unwrap();
            if event == tapped(1) {
                panic!("listener panicked on purpose");
            }
        }));
        report(1);
        report(2);
        assert_eq!(received(&rx), [tapped(1), tapped(2)]);
    }

    #[test]
    fn an_event_queued_across_a_replacement_reaches_the_new_listener() {
        let _guard = test_guard();
        let (_old, release) = listen_parked();
        report(2);
        let (_handle, rx) = listen();
        release.wait();
        assert_eq!(received(&rx), [tapped(2)]);
    }

    #[test]
    fn a_listener_may_replace_itself_from_its_callback() {
        let _guard = test_guard();
        let (tx, rx) = mpsc::channel();
        let next = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&next);
        let _first = register(Box::new(move |_| {
            let tx = tx.clone();
            *slot.lock().unwrap() = Some(register(Box::new(move |event| tx.send(event).unwrap())));
        }));
        report(1);
        flush();
        report(2);
        assert_eq!(received(&rx), [tapped(2)]);
    }

    fn action(id: i32) -> NotificationEvent {
        NotificationEvent::ActionTapped {
            id: NotificationId::new(id),
            action_id: format!("a{id}"),
            payload: Some(format!("p{id}")),
            data: BTreeMap::new(),
        }
    }

    fn report_action(id: i32) {
        action_tap(
            NotificationId::new(id),
            format!("a{id}"),
            Some(format!("p{id}")),
        );
    }

    #[test]
    fn the_launch_action_is_taken_once_with_its_action_id() {
        let _guard = test_guard();
        report_action(1);
        let launch = take().unwrap();
        assert_eq!(launch.action_id.as_deref(), Some("a1"));
        assert_eq!(launch.payload.as_deref(), Some("p1"));
        assert_eq!(take(), None);
        let (_handle, rx) = listen();
        assert_eq!(received(&rx), []);
    }

    #[test]
    fn the_launch_action_goes_to_the_first_listener_and_is_then_not_taken() {
        let _guard = test_guard();
        report_action(1);
        let (first_handle, first) = listen();
        assert_eq!(received(&first), [action(1)]);
        assert_eq!(taken_id(), None);
        drop(first_handle);
        let (_second_handle, second) = listen();
        assert_eq!(received(&second), []);
    }

    #[test]
    fn a_tap_and_an_action_share_the_held_slot() {
        let _guard = test_guard();
        report(1);
        report_action(2);
        assert_eq!(take().unwrap().action_id.as_deref(), Some("a2"));
        report_action(3);
        report(4);
        assert_eq!(take().unwrap().action_id, None);
        assert_eq!(take(), None);
    }

    #[test]
    fn an_action_still_queued_when_the_handle_is_dropped_is_held() {
        let _guard = test_guard();
        let (handle, release) = listen_parked();
        report_action(2);
        drop(handle);
        release.wait();
        flush();
        let (_handle, rx) = listen();
        assert_eq!(received(&rx), [action(2)]);
        assert_eq!(taken_id(), None);
    }

    #[test]
    fn a_remote_tap_and_action_carry_the_data_of_their_payload() {
        let _guard = test_guard();
        let json = r#"{"aps":{"alert":"x"},"k":"v","n":1}"#;
        let data: BTreeMap<String, String> = [("k".to_owned(), "v".to_owned())].into();
        let id = NotificationId::REMOTE;
        let (_handle, rx) = listen();
        tap(id, Some(json.to_owned()));
        action_tap(id, "a".to_owned(), Some(json.to_owned()));
        // A local payload is the app's own text, whatever it looks like.
        tap(NotificationId::new(1), Some(json.to_owned()));
        let payload = Some(json.to_owned());
        assert_eq!(
            received(&rx),
            [
                NotificationEvent::Tapped {
                    id,
                    payload: payload.clone(),
                    data: data.clone(),
                },
                NotificationEvent::ActionTapped {
                    id,
                    action_id: "a".to_owned(),
                    payload: payload.clone(),
                    data,
                },
                NotificationEvent::Tapped {
                    id: NotificationId::new(1),
                    payload,
                    data: BTreeMap::new(),
                },
            ]
        );
    }

    #[test]
    fn a_foreground_push_reaches_the_listener_and_is_not_held() {
        let _guard = test_guard();
        let data: BTreeMap<String, String> = [("k".to_owned(), "v".to_owned())].into();
        remote_received(data.clone(), None, None);
        let (_handle, rx) = listen();
        remote_received(data.clone(), Some("t".to_owned()), Some("b".to_owned()));
        assert_eq!(
            received(&rx),
            [NotificationEvent::RemoteReceived {
                data,
                title: Some("t".to_owned()),
                body: Some("b".to_owned()),
            }]
        );
        assert_eq!(taken_id(), None);
    }
}
