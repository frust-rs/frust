//! `background_handler!` and the dispatcher behind it, through the real linker
//! section: this binary registers one handler. The case without one is a unit
//! test of the library, whose test binary registers none.
//!
//! Targets without the link-time mechanism have nothing to test.
#![cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;
use std::time::Duration;

use frust_notifications::__background::{BackgroundOutcome, dispatch_background};
use frust_notifications::{BackgroundEvent, NotificationId};

/// Long enough for any run that is not stuck.
const PLENTY: Duration = Duration::from_secs(30);

/// What the handler saw of one event.
struct Seen {
    event: BackgroundEvent,
    thread: ThreadId,
}

/// What the handler reports to, and the gate its `wait` action stops at.
static SEEN: Mutex<Option<Sender<Seen>>> = Mutex::new(None);
static GATE: Mutex<Option<Receiver<()>>> = Mutex::new(None);

fn handler(event: BackgroundEvent) {
    let action = match &event {
        BackgroundEvent::ActionTapped { action_id, .. } => action_id.clone(),
        _ => String::new(),
    };
    if action == "wait" {
        let gate = lock(&GATE).take().expect("a gate");
        gate.recv_timeout(PLENTY).expect("the gate opens");
    }
    let seen = Seen {
        event,
        thread: std::thread::current().id(),
    };
    if let Some(sender) = lock(&SEEN).as_ref() {
        sender.send(seen).expect("the test listens");
    }
    assert_ne!(action, "panic", "the handler panics on purpose");
}

frust_notifications::background_handler!(handler);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The handler and its thread are process-wide, so the tests run one at a time.
fn listen() -> (MutexGuard<'static, ()>, Receiver<Seen>) {
    static SERIAL: Mutex<()> = Mutex::new(());
    let serial = lock(&SERIAL);
    // Behind whatever an earlier test left queued.
    *lock(&SEEN) = None;
    assert_eq!(
        dispatch_background(action("drain"), PLENTY),
        BackgroundOutcome::Completed
    );
    let (sender, receiver) = mpsc::channel();
    *lock(&SEEN) = Some(sender);
    (serial, receiver)
}

fn action(action_id: &str) -> BackgroundEvent {
    BackgroundEvent::ActionTapped {
        id: NotificationId::new(1),
        action_id: action_id.to_owned(),
        payload: Some("payload".to_owned()),
        data: BTreeMap::new(),
    }
}

fn push() -> BackgroundEvent {
    BackgroundEvent::RemoteReceived {
        data: [("k".to_owned(), "v".to_owned())].into(),
        title: Some("title".to_owned()),
        body: None,
    }
}

fn events(seen: &Receiver<Seen>) -> Vec<BackgroundEvent> {
    seen.try_iter().map(|seen| seen.event).collect()
}

#[test]
fn the_handler_is_called_once_per_event_on_a_thread_of_its_own() {
    let (_serial, seen) = listen();
    for event in [action("read"), push()] {
        assert_eq!(
            dispatch_background(event.clone(), PLENTY),
            BackgroundOutcome::Completed
        );
        let calls: Vec<_> = seen.try_iter().collect();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].event, event);
        assert_ne!(calls[0].thread, std::thread::current().id());
    }
}

#[test]
fn a_slow_handler_times_out_and_later_events_wait_for_it_in_order() {
    let (_serial, seen) = listen();
    let (open, gate) = mpsc::channel();
    *lock(&GATE) = Some(gate);
    let short = Duration::from_millis(50);
    assert_eq!(
        dispatch_background(action("wait"), short),
        BackgroundOutcome::TimedOut
    );
    // Queued behind the one still running: neither overtakes nor overlaps it.
    assert_eq!(
        dispatch_background(action("second"), short),
        BackgroundOutcome::TimedOut
    );
    assert_eq!(events(&seen), []);
    open.send(()).expect("the handler waits");
    assert_eq!(
        dispatch_background(action("third"), PLENTY),
        BackgroundOutcome::Completed
    );
    assert_eq!(
        events(&seen),
        [action("wait"), action("second"), action("third")]
    );
}

#[test]
fn a_panic_is_contained_and_later_events_are_handled() {
    let (_serial, seen) = listen();
    assert_eq!(
        dispatch_background(action("panic"), PLENTY),
        BackgroundOutcome::Panicked
    );
    assert_eq!(
        dispatch_background(push(), PLENTY),
        BackgroundOutcome::Completed
    );
    assert_eq!(events(&seen), [action("panic"), push()]);
}
