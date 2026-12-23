//! A minimal `std`-only oneshot: the future behind the `*_with_result` calls
//! (no `futures`/`tokio`, per the platform-plugin charter). A backend resolves
//! it once, from any thread; the caller polls it on whatever executor it likes.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

use crate::{ShareError, ShareResult};

/// What a [`Sender`]/[`Receiver`] pair carries.
type Value = Result<ShareResult, ShareError>;

#[derive(Default)]
struct State {
    /// Set once by the sender; taken by the first poll that sees it.
    value: Option<Value>,
    /// The waker of the last poll that found no value.
    waker: Option<Waker>,
}

/// Lock the state, recovering from poisoning: a panic on one side must not
/// become a panic on the other, possibly inside a platform callback.
fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The resolving half. Dropped without [`Self::send`], it resolves the
/// [`Receiver`] to `Ok(ShareResult::Unknown)` rather than leaving it pending.
pub(crate) struct Sender {
    state: Arc<Mutex<State>>,
    sent: bool,
}

impl Sender {
    /// Resolve the channel with `value` and wake the receiver.
    pub(crate) fn send(mut self, value: Value) {
        self.resolve(value);
    }

    fn resolve(&mut self, value: Value) {
        self.sent = true;
        let waker = {
            let mut state = lock(&self.state);
            state.value = Some(value);
            state.waker.take()
        };
        // Woken outside the lock: a waker may poll on the spot.
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        if !self.sent {
            self.resolve(Ok(ShareResult::Unknown));
        }
    }
}

/// The awaiting half. Dropping it has no effect on the share in progress.
pub(crate) struct Receiver {
    state: Arc<Mutex<State>>,
}

impl Future for Receiver {
    type Output = Value;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = lock(&self.state);
        if let Some(value) = state.value.take() {
            return Poll::Ready(value);
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// A fresh, unresolved pair.
pub(crate) fn channel() -> (Sender, Receiver) {
    let state = Arc::new(Mutex::new(State::default()));
    (
        Sender {
            state: Arc::clone(&state),
            sent: false,
        },
        Receiver { state },
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Wake;
    use std::thread::Thread;

    use super::*;

    /// Counts wakes and unparks the thread that built it.
    struct Unpark {
        thread: Thread,
        wakes: AtomicUsize,
    }

    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.wakes.fetch_add(1, Ordering::SeqCst);
            self.thread.unpark();
        }
    }

    fn unpark() -> Arc<Unpark> {
        Arc::new(Unpark {
            thread: std::thread::current(),
            wakes: AtomicUsize::new(0),
        })
    }

    /// Drive `future` to completion on the current thread.
    pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
        let waker = Waker::from(unpark());
        let mut cx = Context::from_waker(&waker);
        let mut future = std::pin::pin!(future);
        loop {
            if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
                return output;
            }
            std::thread::park();
        }
    }

    #[test]
    fn send_then_await() {
        let (sender, receiver) = channel();
        sender.send(Ok(ShareResult::Cancelled));
        assert!(matches!(block_on(receiver), Ok(ShareResult::Cancelled)));
    }

    #[test]
    fn await_then_send_from_another_thread() {
        let (sender, mut receiver) = channel();
        let counter = unpark();
        let waker = Waker::from(Arc::clone(&counter));
        let mut cx = Context::from_waker(&waker);
        assert!(Pin::new(&mut receiver).poll(&mut cx).is_pending());

        std::thread::spawn(move || sender.send(Err(ShareError::NoPresenter)))
            .join()
            .unwrap();
        assert_eq!(counter.wakes.load(Ordering::SeqCst), 1);
        assert!(matches!(
            Pin::new(&mut receiver).poll(&mut cx),
            Poll::Ready(Err(ShareError::NoPresenter))
        ));

        let (sender, receiver) = channel();
        let thread = std::thread::spawn(move || sender.send(Ok(ShareResult::CopiedToClipboard)));
        assert!(matches!(
            block_on(receiver),
            Ok(ShareResult::CopiedToClipboard)
        ));
        thread.join().unwrap();
    }

    #[test]
    fn dropped_sender_resolves_unknown() {
        let (sender, receiver) = channel();
        drop(sender);
        assert!(matches!(block_on(receiver), Ok(ShareResult::Unknown)));
    }
}
