//! Per-thread rebuild flags a pass deep in a view diff raises for `RenderRoot::rebuild` to drain.
//! Per-thread, not global `AtomicBool`s: the `!Send` callbacks they stand for run only on the
//! queuing thread, so another thread's root must never drain them. [`mark_effects_owed`] reaches
//! across threads but names the one it owes, so only that thread's readers take the mark.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::ThreadId;

use crate::thread_state;

/// The threads owed a pass by [`mark_effects_owed`], and a lock-free "any at all" hint.
struct Owed {
    any: AtomicBool,
    threads: Mutex<Vec<ThreadId>>,
}

impl Owed {
    const fn new() -> Self {
        Self {
            any: AtomicBool::new(false),
            threads: Mutex::new(Vec::new()),
        }
    }

    fn mark(&self, thread: ThreadId) {
        let mut threads = self.threads.lock().unwrap_or_else(|e| e.into_inner());
        if !threads.contains(&thread) {
            threads.push(thread);
        }
        self.any.store(true, Ordering::Release);
    }

    /// Move a mark owed to `thread` into `flush`; another thread's mark is left standing.
    fn fold(&self, thread: ThreadId, flush: &Cell<bool>) {
        if !self.any.load(Ordering::Acquire) {
            return;
        }
        let mut threads = self.threads.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = threads.iter().position(|owed| *owed == thread) {
            threads.swap_remove(at);
            flush.set(true);
        }
        self.any.store(!threads.is_empty(), Ordering::Release);
    }
}

static EFFECTS_OWED: Owed = Owed::new();

/// Owe one [`InputEvent::Housekeeping`](crate::event::InputEvent::Housekeeping) broadcast before
/// the frame ends, for a callback queued needing `&mut State`. Idempotent; a no-op during the
/// thread's teardown, where a dropping callback may still call it.
pub fn mark_pending_result_flush() {
    let _ = thread_state::try_with(|t| t.pending_result_flush.set(true));
}

/// From any thread, owe `frame_thread` a `Housekeeping` pass for a dirtied component effect:
/// the thread whose root hosts the effect. Only that thread's flush readers take the mark.
pub fn mark_effects_owed(frame_thread: ThreadId) {
    EFFECTS_OWED.mark(frame_thread);
}

/// Take (and clear) the flag, [`mark_effects_owed`] folded in; drained by `RenderRoot::rebuild`.
pub fn take_pending_result_flush() -> bool {
    thread_state::with(|t| {
        EFFECTS_OWED.fold(std::thread::current().id(), &t.pending_result_flush);
        t.pending_result_flush.replace(false)
    })
}

/// Peek the flag, [`mark_effects_owed`] folded in, for a mobile shell's frame gate deciding to run.
pub fn has_pending_result_flush() -> bool {
    thread_state::with(|t| {
        EFFECTS_OWED.fold(std::thread::current().id(), &t.pending_result_flush);
        t.pending_result_flush.get()
    })
}

/// Owe a full focus/IME session release: a rebuild severed the live focus path. Raise only when the
/// pod's `focused` flag AND [`BuildCtx::has_focus`](crate::view::BuildCtx::has_focus) hold — a
/// stale deeper flag must never release a field focused elsewhere. Idempotent; a no-op during the
/// thread's teardown.
pub fn mark_focus_orphaned() {
    let _ = thread_state::try_with(|t| t.focus_orphaned.set(true));
}

/// Take (and clear) the [`mark_focus_orphaned`] flag; drained by `RenderRoot::rebuild`.
pub fn take_focus_orphaned() -> bool {
    thread_state::with(|t| t.focus_orphaned.replace(false))
}

/// Owe `root` a hover end; raised from `Drop` by a pod whose stamp names the live link.
pub(crate) fn mark_hover_orphaned(root: u64) {
    thread_state::with(|t| t.hover_orphaned.set(Some(root)));
}

/// Take (and clear) a mark raised for `root`; another root's mark is left standing.
pub(crate) fn take_hover_orphaned(root: u64) -> bool {
    thread_state::with(|t| {
        if t.hover_orphaned.get() == Some(root) {
            t.hover_orphaned.set(None);
            true
        } else {
            false
        }
    })
}

/// Publish `root`'s live hover epoch on this thread (`0` while nothing holds the link).
pub(crate) fn set_live_hover_link(root: u64, epoch: u64) {
    thread_state::with(|t| t.live_hover_link.set((root, epoch)));
}

/// Whether `(root, epoch)` is the live link; epoch `0` never matches.
pub(crate) fn live_hover_link_is(root: u64, epoch: u64) -> bool {
    epoch != 0 && thread_state::with(|t| t.live_hover_link.get()) == (root, epoch)
}

#[cfg(test)]
mod tests {
    use super::*;

    // A local `Owed`, not `EFFECTS_OWED`: parallel tests read the process-wide one.
    #[test]
    fn a_mark_folds_once_into_the_thread_it_names_and_no_other() {
        let (owed, flush) = (Owed::new(), Cell::new(false));
        let here = std::thread::current().id();
        let other = std::thread::spawn(|| std::thread::current().id())
            .join()
            .expect("the helper thread ran");
        owed.fold(here, &flush);
        assert!(!flush.get(), "nothing owed, nothing raised");
        owed.mark(other);
        owed.fold(here, &flush);
        assert!(!flush.get(), "a mark for another thread is not ours");
        owed.mark(here);
        owed.mark(here);
        owed.fold(here, &flush);
        assert!(flush.get(), "our mark is moved into the flush");
        flush.set(false);
        owed.fold(here, &flush);
        assert!(!flush.get(), "a fold consumes the mark");
        owed.fold(other, &flush);
        assert!(flush.get(), "the other thread's mark was left standing");
    }
}
