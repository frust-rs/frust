//! The listener slot, the launch tap and the plugin-owned delivery thread.
//!
//! Backends call [`tap`] (or [`emit`]) from whatever thread the platform
//! reports on. Neither runs the listener nor blocks.
//!
//! # Delivery
//!
//! Events reach the listener on one thread, `frust-notifications-events`, in
//! the order they were emitted. An event goes to the listener registered at
//! the moment it is delivered, so replacing a listener loses nothing queued.
//! A listener panic is caught and logged; later events are still delivered.
//! The state lock is never held while a listener runs or is dropped.
//!
//! # The launch-tap rule
//!
//! The app is *starting* until a listener is first registered or a launch tap
//! is first taken.
//!
//! - With a listener registered, every event is delivered to it.
//! - While the app is starting, the first tap is held. It goes to whichever
//!   comes first, [`take`] or the first [`register`], and to that one only.
//! - Every other event without a listener is dropped: a second tap while one
//!   is held, anything that is not a tap, and everything after the app has
//!   started.
//!
//! [`take`] returning `None` does not end the start: a platform may report the
//! launch tap after the app first asks for it, and it is then still held.
//!
//! A backend therefore reports the launch tap like any other tap. It must
//! report one platform tap only once (for example, not again when an Android
//! Activity is recreated with the same intent).

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::{LaunchNotification, NotificationEvent, NotificationId};

type Listener = Box<dyn Fn(NotificationEvent) + Send + Sync>;

/// Undelivered events the queue holds before the newest is dropped.
const QUEUE_CAPACITY: usize = 64;

/// The thread every listener runs on.
const THREAD_NAME: &str = "frust-notifications-events";

struct State {
    /// The registered listener and its registration number.
    listener: Option<(u64, Arc<Listener>)>,
    next_id: u64,
    /// The launch tap, while nobody has received it.
    held: Option<LaunchNotification>,
    /// Set once the app has started (module doc's launch-tap rule).
    started: bool,
}

impl State {
    const fn new() -> Self {
        Self {
            listener: None,
            next_id: 1,
            held: None,
            started: false,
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

/// Make `listener` the only listener, and queue the held launch tap for it.
pub(crate) fn register(listener: Listener) -> ListenerHandle {
    let mut state = state();
    let id = state.next_id;
    state.next_id += 1;
    let replaced = state.listener.replace((id, Arc::new(listener)));
    state.started = true;
    if let Some(LaunchNotification { id, payload }) = state.held.take() {
        // Under the lock, so it is queued ahead of every later event.
        send(Delivery::Event(NotificationEvent::Tapped { id, payload }));
    }
    drop(state);
    drop(replaced);
    ListenerHandle { id }
}

/// Hand over the held launch tap, if there is one.
pub(crate) fn take() -> Option<LaunchNotification> {
    let mut state = state();
    let held = state.held.take();
    if held.is_some() {
        state.started = true;
    }
    held
}

/// Report that the user tapped a notification. Callable from any thread.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "called by the platform backends that report taps")
)]
pub(crate) fn tap(id: NotificationId, payload: Option<String>) {
    emit(NotificationEvent::Tapped { id, payload });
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
    if state.listener.is_some() {
        send(Delivery::Event(event));
        return;
    }
    match event {
        NotificationEvent::Tapped { id, payload } if !state.started && state.held.is_none() => {
            state.held = Some(LaunchNotification { id, payload });
        }
        other => log::debug!(
            "frust-notifications: no listener; a `{}` event was dropped",
            kind(&other)
        ),
    }
}

/// All a log may say about an event.
fn kind(event: &NotificationEvent) -> &'static str {
    match event {
        NotificationEvent::Tapped { .. } => "tapped",
        NotificationEvent::TokenRefreshed { .. } => "tokenRefreshed",
        NotificationEvent::RegistrationFailed { .. } => "registrationFailed",
    }
}

enum Delivery {
    Event(NotificationEvent),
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
                        Delivery::Event(event) => {
                            // Covers the listener's drop too, when this held
                            // the last reference to a replaced one.
                            if catch_unwind(AssertUnwindSafe(|| deliver(event))).is_err() {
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

/// Queue one item without blocking.
fn send(delivery: Delivery) {
    let (reason, dropped) = match queue().try_send(delivery) {
        Ok(()) => return,
        Err(TrySendError::Full(dropped)) => ("the event queue is full", dropped),
        Err(TrySendError::Disconnected(dropped)) => ("the delivery thread is not running", dropped),
    };
    let dropped = match &dropped {
        Delivery::Event(event) => kind(event),
        #[cfg(test)]
        Delivery::Barrier(_) => "barrier",
    };
    log::warn!("frust-notifications: {reason}; a `{dropped}` event was dropped");
}

fn deliver(event: NotificationEvent) {
    let listener = state()
        .listener
        .as_ref()
        .map(|(_, listener)| Arc::clone(listener));
    if let Some(listener) = listener {
        listener(event);
    }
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
    use crate::PushProvider;

    fn listen() -> (ListenerHandle, Receiver<NotificationEvent>) {
        let (tx, rx) = mpsc::channel();
        let handle = register(Box::new(move |event| tx.send(event).unwrap()));
        (handle, rx)
    }

    fn received(rx: &Receiver<NotificationEvent>) -> Vec<NotificationEvent> {
        flush();
        rx.try_iter().collect()
    }

    fn tapped(id: i32) -> NotificationEvent {
        NotificationEvent::Tapped {
            id: NotificationId::new(id),
            payload: Some(format!("p{id}")),
        }
    }

    fn report(id: i32) {
        tap(NotificationId::new(id), Some(format!("p{id}")));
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
    fn dropping_the_handle_unregisters_the_listener() {
        let _guard = test_guard();
        let (handle, rx) = listen();
        drop(handle);
        report(1);
        assert_eq!(received(&rx), []);
        assert_eq!(taken_id(), None, "the app had started: not held");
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
    fn only_the_first_tap_of_the_start_is_held() {
        let _guard = test_guard();
        report(1);
        report(2);
        assert_eq!(taken_id(), Some(1));
        report(3);
        assert_eq!(taken_id(), None, "the app has started");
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
        let parked = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let _old = {
            let parked = Arc::clone(&parked);
            let release = Arc::clone(&release);
            register(Box::new(move |_| {
                parked.wait();
                release.wait();
            }))
        };
        report(1);
        parked.wait();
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
}
