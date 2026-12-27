//! [`ui_queue`]: carries updates from any thread to the UI thread, in order.
//!
//! An unbounded channel whose receiver is a task on the UI thread's local queue. A send wakes
//! that task through the executor's composite waker, which also fires the shell's frame waker,
//! so an idle app applies the update without waiting for input.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use reactive_graph::owner::on_cleanup;

use crate::executor::is_ui_thread;
use crate::spawn_local_scoped;

/// The sending half of a [`ui_queue`]: clone it into every worker that reports to the UI.
///
/// The queue's task runs until the last clone is dropped, so a worker keeps its sender only
/// for as long as it may still report.
pub struct UiSender<U> {
    updates: UnboundedSender<U>,
}

impl<U> UiSender<U> {
    /// Queues `update` behind every earlier one and wakes the UI thread to apply it.
    ///
    /// Call it from any thread, the UI thread included; it never waits for the UI thread. Once
    /// the scope that made the queue is gone, the update is dropped.
    pub fn send(&self, update: U) {
        // The only error is a closed channel: the owning scope is gone.
        let _ = self.updates.unbounded_send(update);
    }
}

// Not derived: a derive would ask for `U: Clone`.
impl<U> Clone for UiSender<U> {
    fn clone(&self) -> Self {
        Self {
            updates: self.updates.clone(),
        }
    }
}

impl<U> fmt::Debug for UiSender<U> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UiSender").finish_non_exhaustive()
    }
}

/// Makes a queue that applies updates sent from any thread on the UI thread, in send order.
///
/// Write signals only on the UI thread: a read takes a signal's lock without waiting, so a UI
/// read that meets another thread's write panics with a "disposed" message. Off the UI thread, a
/// tracked write (`set`, `update`) waits for readers. An untracked one does not:
/// `update_untracked` panics when it cannot take the lock, and only `try_update_untracked`
/// returns `None` and drops the change. This queue is the supported route from a worker: send
/// the value, and let `apply` write the signal.
///
/// `apply` runs under the calling owner, so it may read context. The queue ends when every
/// [`UiSender`] is dropped and the waiting updates are applied, or when that owner is cleaned
/// up, which drops them. Make it once, in `Component::init` or an event handler, not in `build`.
///
/// On a phone the UI thread's local queue is not serviced regularly while the app is in the
/// background, so updates can wait, unbounded in number, until the app returns. Do not rely on
/// them being applied in the background.
///
/// ```no_run
/// # use frust_reactive::{RwSignal, spawn_blocking, ui_queue};
/// # use reactive_graph::traits::Set;
/// fn start_export(progress: RwSignal<u32>) {
///     let updates = ui_queue(move |percent| progress.set(percent));
///     spawn_blocking(move || {
///         for percent in 1..=100 {
///             // ... write one part of the file ...
///             updates.send(percent);
///         }
///     });
/// }
/// ```
///
/// # Panics
///
/// Off the UI thread, or before the shell has initialized the runtime.
#[track_caller]
pub fn ui_queue<U: Send + 'static>(mut apply: impl FnMut(U) + 'static) -> UiSender<U> {
    assert!(
        is_ui_thread(),
        "frust-reactive: ui_queue was called off the UI thread. Make the queue on the UI thread \
         (the one `ReactiveRuntime::init` ran on) and move its `UiSender` to the worker."
    );
    let (sender, mut updates) = unbounded();
    // The scoped task is aborted at its next poll; the flag also stops a drain that is already
    // running when `apply` itself cleans the owner up.
    let owner_gone = Arc::new(AtomicBool::new(false));
    on_cleanup({
        let owner_gone = Arc::clone(&owner_gone);
        move || owner_gone.store(true, Ordering::Release)
    });
    spawn_local_scoped(async move {
        while let Some(update) = updates.next().await {
            if owner_gone.load(Ordering::Acquire) {
                return;
            }
            apply(update);
        }
    });
    UiSender { updates: sender }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::MutexGuard;
    use std::sync::atomic::AtomicUsize;
    use std::thread;

    use reactive_graph::owner::{Owner, provide_context, use_context};
    use reactive_graph::signal::RwSignal;
    use reactive_graph::traits::{GetUntracked, Set};

    use crate::{ReactiveRuntime, WAKER_TEST_LOCK};

    /// The runtime with a waker that counts its calls, on this thread as the UI thread.
    fn setup() -> (
        MutexGuard<'static, ()>,
        &'static ReactiveRuntime,
        Arc<AtomicUsize>,
    ) {
        let guard = WAKER_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&wakes);
        let rt = ReactiveRuntime::init(Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }));
        (guard, rt, wakes)
    }

    /// A queue that records what it applies. The `Rc` has a second holder while its task lives.
    fn recording_queue() -> (UiSender<u32>, Rc<RefCell<Vec<u32>>>) {
        let applied = Rc::new(RefCell::new(Vec::new()));
        let write = Rc::clone(&applied);
        let sender = ui_queue(move |update| write.borrow_mut().push(update));
        (sender, applied)
    }

    fn task_is_alive(applied: &Rc<RefCell<Vec<u32>>>) -> bool {
        Rc::strong_count(applied) > 1
    }

    #[test]
    fn a_sender_is_send_and_sync_for_an_update_that_is_only_send() {
        fn check<T: Clone + Send + Sync>() {}
        check::<UiSender<Cell<u32>>>();
    }

    #[test]
    fn updates_from_a_worker_are_applied_on_the_ui_thread_in_send_order() {
        let (_guard, rt, _wakes) = setup();
        let owner = Owner::new();
        let ui = thread::current().id();
        let applied = Rc::new(RefCell::new(Vec::new()));
        let write = Rc::clone(&applied);
        let last = owner.with(|| RwSignal::new(0));
        let sender = owner.with(|| {
            ui_queue(move |update: u32| {
                assert_eq!(thread::current().id(), ui, "applied off the UI thread");
                write.borrow_mut().push(update);
                last.set(update);
            })
        });

        let worker = thread::spawn(move || (1..=1_000).for_each(|n| sender.send(n)));
        while !worker.is_finished() {
            rt.pump_local();
        }
        worker.join().expect("the worker sends without panicking");
        rt.pump_local();

        assert_eq!(*applied.borrow(), (1..=1_000).collect::<Vec<_>>());
        assert_eq!(last.get_untracked(), 1_000);
        owner.cleanup();
    }

    #[test]
    fn a_send_from_the_ui_thread_is_applied_at_the_next_pump() {
        let (_guard, rt, _wakes) = setup();
        let (sender, applied) = recording_queue();
        sender.send(1);
        sender.clone().send(2);
        assert!(applied.borrow().is_empty(), "send must not apply in place");
        rt.pump_local();
        assert_eq!(*applied.borrow(), [1, 2]);
    }

    #[test]
    fn dropping_every_sender_ends_the_task_after_the_waiting_updates() {
        let (_guard, rt, _wakes) = setup();
        let (sender, applied) = recording_queue();
        let second = sender.clone();
        rt.pump_local();

        drop(sender);
        rt.pump_local();
        assert!(task_is_alive(&applied), "one sender is still alive");

        second.send(7);
        drop(second);
        rt.pump_local();
        assert_eq!(*applied.borrow(), [7]);
        assert!(!task_is_alive(&applied), "no sender is left");
    }

    #[test]
    fn a_send_from_a_worker_fires_the_frame_waker() {
        let (_guard, rt, wakes) = setup();
        let (sender, applied) = recording_queue();
        rt.pump_local();
        let before = wakes.load(Ordering::SeqCst);

        let worker = sender.clone();
        thread::spawn(move || worker.send(1))
            .join()
            .expect("the worker sends without panicking");
        assert!(
            wakes.load(Ordering::SeqCst) > before,
            "an idle shell would never pump the update"
        );
        rt.pump_local();
        assert_eq!(*applied.borrow(), [1]);
    }

    #[test]
    fn updates_are_dropped_once_the_owner_is_cleaned_up() {
        let (_guard, rt, _wakes) = setup();
        let owner = Owner::new();
        let (sender, applied) = owner.with(recording_queue);
        rt.pump_local();

        sender.send(1);
        owner.cleanup();
        sender.send(2);
        rt.pump_local();
        assert!(!task_is_alive(&applied), "cleanup ends the task");
        sender.send(3);
        rt.pump_local();
        assert!(applied.borrow().is_empty());
    }

    #[test]
    fn an_update_that_cleans_the_owner_up_is_the_last_one_applied() {
        let (_guard, rt, _wakes) = setup();
        let owner = Owner::new();
        let applied = Rc::new(Cell::new(0));
        let (write, scope) = (Rc::clone(&applied), owner.clone());
        let sender = owner.with(|| {
            ui_queue(move |()| {
                write.set(write.get() + 1);
                scope.cleanup();
            })
        });
        sender.send(());
        sender.send(());
        rt.pump_local();
        assert_eq!(applied.get(), 1);
    }

    #[test]
    fn apply_reads_context_of_the_owner_that_made_the_queue() {
        let (_guard, rt, _wakes) = setup();
        let owner = Owner::new();
        let seen = Rc::new(Cell::new(None));
        let write = Rc::clone(&seen);
        let sender = owner.with(|| {
            provide_context(7_u32);
            ui_queue(move |()| write.set(use_context::<u32>()))
        });
        sender.send(());
        rt.pump_local();
        assert_eq!(seen.get(), Some(7));
        owner.cleanup();
    }

    #[test]
    fn making_a_queue_off_the_ui_thread_panics_with_the_rule() {
        let (_guard, _rt, _wakes) = setup();
        let payload = thread::spawn(|| drop(ui_queue(|()| {})))
            .join()
            .expect_err("ui_queue off the UI thread must panic");
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default();
        assert!(
            message.contains("ui_queue") && message.contains("on the UI thread"),
            "got: {message}"
        );
    }
}
