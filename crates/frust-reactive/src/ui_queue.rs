//! [`ui_queue`]: carries updates from any thread to the UI thread, in order.
//!
//! An unbounded channel whose receiver is a task on the UI thread's local queue. A send wakes
//! that task through the executor's composite waker, which also fires the shell's frame waker,
//! so an idle app applies the update without waiting for input. The task applies a bounded batch,
//! then sleeps for a moment, so neither a backlog nor a fast sender keeps the shell from drawing.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use reactive_graph::owner::on_cleanup;

use crate::executor::is_ui_thread;
use crate::{sleep, spawn_local_scoped};

/// The most updates one queue applies before it pauses. A fixed number, not "what was queued
/// when the poll began": that is still a whole backlog in one pump. Large enough that ordinary
/// progress reports never split, small enough that a batch of signal writes fits in a frame.
const BATCH: usize = 1024;

/// How long the queue's task sleeps after a full batch.
///
/// The task cannot wake itself and return `Pending`: `LocalPool::run_until_stalled` polls again
/// for as long as anything was woken during the pump, so the next batch would run in the same
/// pump. A timer wakes it instead, after the pump has returned, and through the composite waker
/// also asks the shell for another pump. In a browser this is a `setTimeout`, which lets the page
/// draw where a microtask would not.
///
/// The bound is per queue and rests on the timer: a pump that other tasks keep busy past the
/// pause, a second queue with a slow `apply` included, still runs a further batch.
const PAUSE: Duration = Duration::from_millis(1);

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
/// A queue applies at most 1024 waiting updates and then pauses briefly, so the shell can draw a
/// frame and take input; the rest follow, in order. The bound is per queue. It is a guard against
/// one queue holding the UI thread, not a hard limit on the work per frame: a pump that other work
/// keeps busy past the pause can apply further batches. A queue thus drains about 1024 updates per
/// pause and pump, however cheap `apply` is, and updates pile up behind a faster sender: have it
/// coalesce, sending the latest value now and then instead of every step.
///
/// On a phone the UI thread's local queue is not serviced regularly while the app is in the
/// background, so updates can wait, unbounded in number, until the app returns, and are then
/// cleared a batch at a time. Do not rely on them being applied in the background.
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
        let mut applied = 0;
        while let Some(update) = next_update(&mut updates, &mut applied).await {
            // Before the next update, not after a full batch: a queue that is then empty has
            // nothing to wake the shell for.
            if applied == BATCH {
                sleep(PAUSE).await;
                applied = 0;
            }
            if owner_gone.load(Ordering::Acquire) {
                return;
            }
            apply(update);
            applied += 1;
        }
    });
    UiSender { updates: sender }
}

/// The next update, or `None` once every sender is gone and the queue is empty. Starts a new
/// batch if the queue stayed empty for a while.
///
/// An empty queue alone must not start one: a worker about as fast as `apply` empties it again
/// and again, and each of its sends wakes the task within the same pump.
async fn next_update<U>(updates: &mut UnboundedReceiver<U>, applied: &mut usize) -> Option<U> {
    if let Poll::Ready(update) = futures::poll!(updates.next()) {
        return update;
    }
    // A browser has no other thread to send during a poll, and no std clock.
    #[cfg(not(target_family = "wasm"))]
    let empty_since = std::time::Instant::now();
    let update = updates.next().await;
    #[cfg(not(target_family = "wasm"))]
    if empty_since.elapsed() < PAUSE {
        return update;
    }
    *applied = 0;
    update
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::MutexGuard;
    use std::sync::atomic::AtomicUsize;
    use std::thread;
    use std::time::{Duration, Instant};

    use reactive_graph::owner::{Owner, provide_context, use_context};
    use reactive_graph::signal::RwSignal;
    use reactive_graph::traits::{GetUntracked, Set};

    use crate::time::test_support::{advance, install_virtual_clock};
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

    /// A queue whose `apply` sends the next number itself, up to `last`, so it is never empty.
    fn self_feeding_queue(last: u32) -> Rc<RefCell<Vec<u32>>> {
        let applied = Rc::new(RefCell::new(Vec::new()));
        let write = Rc::clone(&applied);
        let own_sender = Rc::new(RefCell::new(None::<UiSender<u32>>));
        let resend = Rc::clone(&own_sender);
        let sender = ui_queue(move |update| {
            write.borrow_mut().push(update);
            if update == last {
                resend.borrow_mut().take();
            } else if let Some(sender) = &*resend.borrow() {
                sender.send(update + 1);
            }
        });
        sender.send(1);
        *own_sender.borrow_mut() = Some(sender);
        applied
    }

    #[test]
    fn an_endless_producer_does_not_keep_the_pump_from_returning() {
        let (_guard, rt, wakes) = setup();
        // An end, far past one batch, so a pump that never yields fails instead of hanging.
        let last = 100_000;
        let applied = self_feeding_queue(last);
        // Read before the pump: on a busy machine the pause can end before the next line runs.
        let before = wakes.load(Ordering::SeqCst);
        rt.pump_local();
        let after_one_pump = applied.borrow().len();
        assert!(
            (1..last as usize).contains(&after_one_pump),
            "one pump applied {after_one_pump} updates"
        );

        // The shell is told to pump again without a send or any other input.
        let deadline = Instant::now() + Duration::from_secs(5);
        while wakes.load(Ordering::SeqCst) == before && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert!(wakes.load(Ordering::SeqCst) > before, "no wake came");
        rt.pump_local();
        assert!(applied.borrow().len() > after_one_pump);
        assert!(
            applied
                .borrow()
                .iter()
                .copied()
                .eq(1..=applied.borrow().len() as u32)
        );

        // Later pumps carry on to the end, in order.
        let deadline = Instant::now() + Duration::from_secs(30);
        while task_is_alive(&applied) && Instant::now() < deadline {
            rt.pump_local();
            thread::sleep(Duration::from_millis(1));
        }
        assert!(applied.borrow().iter().copied().eq(1..=last));
    }

    /// The pause runs on the virtual clock here, so each pump's share is exact.
    #[test]
    fn a_backlog_is_applied_in_batches_over_several_pumps_in_send_order() {
        let (_guard, rt, _wakes) = setup();
        let _clock = install_virtual_clock();
        let (sender, applied) = recording_queue();
        let total = 2 * BATCH + 10;
        (0..total).for_each(|n| sender.send(n as u32));
        drop(sender);

        rt.pump_local();
        assert_eq!(applied.borrow().len(), BATCH);
        rt.pump_local();
        assert_eq!(applied.borrow().len(), BATCH, "the pause is not over");
        advance(PAUSE);
        assert_eq!(applied.borrow().len(), 2 * BATCH);
        assert!(task_is_alive(&applied), "updates are still waiting");
        advance(PAUSE);
        assert!(applied.borrow().iter().copied().eq(0..total as u32));
        assert!(!task_is_alive(&applied), "the queue is drained");
    }

    #[test]
    fn a_backlog_of_one_batch_is_applied_in_one_pump() {
        let (_guard, rt, _wakes) = setup();
        let _clock = install_virtual_clock();
        let (sender, applied) = recording_queue();
        for round in 1..=3 {
            (0..BATCH).for_each(|n| sender.send(n as u32));
            rt.pump_local();
            assert_eq!(applied.borrow().len(), round * BATCH);
            // The queue is empty for longer than a pause, as between two bursts.
            thread::sleep(2 * PAUSE);
        }
    }

    #[test]
    fn a_sender_that_lets_the_queue_run_empty_does_not_hold_the_pump() {
        let (_guard, rt, _wakes) = setup();
        let _clock = install_virtual_clock();
        let (sender, applied) = recording_queue();
        // Sends one update per turn of the pool, so the queue is empty after each.
        let last = 100 * BATCH;
        crate::spawn_local_scoped(async move {
            for n in 0..last {
                sender.send(n as u32);
                let mut yielded = false;
                std::future::poll_fn(|cx| {
                    if std::mem::replace(&mut yielded, true) {
                        return Poll::Ready(());
                    }
                    cx.waker().wake_by_ref();
                    Poll::Pending
                })
                .await;
            }
        });
        rt.pump_local();
        assert!(
            applied.borrow().len() < last / 2,
            "one pump applied {} updates",
            applied.borrow().len()
        );
    }

    #[test]
    fn cleanup_during_the_pause_drops_the_waiting_updates() {
        let (_guard, rt, _wakes) = setup();
        let _clock = install_virtual_clock();
        let owner = Owner::new();
        let (sender, applied) = owner.with(recording_queue);
        (0..2 * BATCH).for_each(|n| sender.send(n as u32));
        rt.pump_local();
        owner.cleanup();
        advance(PAUSE);
        assert_eq!(applied.borrow().len(), BATCH);
        assert!(!task_is_alive(&applied), "cleanup ends the task");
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
