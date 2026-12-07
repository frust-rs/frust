//! Component-scoped effects: a dirty flag plus a closure over `&mut State`, built by the
//! facade's `use_effect` (its subscriber lives in `frust-reactive`) and handed to the hidden seam
//! `register_effect` during `Component::init`. `init` reaches its component through the reactive
//! `Owner` it runs under: the component provides a private slot context on its own owner for the
//! length of `init` only. The [`ComponentWidget`](crate::ComponentWidget) drains its dirty entries
//! in the `Housekeeping` broadcast (never in `build`) and drops them all at teardown. A change owes
//! that broadcast itself (the writer raises its thread's flush, or [`crate::mark_effects_owed`]
//! from another thread), so a diff never re-raises
//! it; a component the broadcast never reaches costs nothing per frame.

use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use reactive_graph::graph::untrack;
use reactive_graph::owner::{
    LocalStorage, StoredValue, provide_context, take_context, use_context,
};
use reactive_graph::traits::{IntoInner, UpdateValue};

use crate::app::MAX_PENDING_RESULT_FLUSH_PASSES;

/// Full capped cycles between two runaway warnings for one effect (about a second at 60 Hz).
const WARN_EVERY_CYCLES: usize = 60;

/// One registered effect: the flag a change sets and the closure the drain runs.
struct Entry<S> {
    dirty: Arc<AtomicBool>,
    run: Box<dyn FnMut(&mut S)>,
    /// Consecutive drains whose run left this entry dirty again, for the runaway warning.
    redirty_streak: usize,
}

/// The slot a component under `init` provides; entries are type-erased until the component,
/// which knows its state type, takes them.
#[derive(Clone, Copy)]
pub(crate) struct InitSlot(StoredValue<Vec<Box<dyn Any>>, LocalStorage>);

/// Register an effect with the component whose `init` is running on this thread.
///
/// The facade's seam for its `use_effect`, not an app API. `run` executes in the component's
/// `Housekeeping` drain, untracked and under its owner, each time it takes `dirty` set; a setter
/// also owes this thread its pass (see [`crate::mark_effects_owed`]). Returns `false`, dropping both with a warning, outside
/// a hosted component's `init` (a root component, `build`, a handler).
#[doc(hidden)]
pub fn register_effect<S: 'static>(
    dirty: Arc<AtomicBool>,
    run: impl FnMut(&mut S) + 'static,
) -> bool {
    let Some(slot) = use_context::<InitSlot>() else {
        log::warn!(
            "frust-core: an effect registered outside a hosted component's init is dropped; \
             register it in the init of a component mounted with component(..)"
        );
        return false;
    };
    let entry: Box<dyn Any> = Box::new(Entry::<S> {
        dirty,
        run: Box::new(run),
        redirty_streak: 0,
    });
    slot.0
        .try_update_value(|entries| entries.push(entry))
        .is_some()
}

/// The effects one component owns, in registration order.
pub(crate) struct ComponentEffects<S> {
    entries: Vec<Entry<S>>,
}

impl<S: 'static> ComponentEffects<S> {
    /// Provide the slot on the current (the component's) owner; call right before `init`.
    pub(crate) fn open() -> InitSlot {
        let slot = InitSlot(StoredValue::new_local(Vec::new()));
        provide_context(slot);
        slot
    }

    /// Withdraw the slot `open` provided and keep the entries typed for `S`; call right after
    /// `init`, under the same owner. An entry registered for another state type is dropped.
    pub(crate) fn close(slot: InitSlot) -> Self {
        let _ = take_context::<InitSlot>();
        let mut entries = Vec::new();
        for erased in slot.0.into_inner().unwrap_or_default() {
            match erased.downcast::<Entry<S>>() {
                Ok(entry) => entries.push(*entry),
                Err(_) => log::warn!(
                    "frust-core: an effect registered for another state type than {} is dropped",
                    std::any::type_name::<S>()
                ),
            }
        }
        Self { entries }
    }

    /// Whether any entry is owed a run.
    pub(crate) fn any_dirty(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.dirty.load(Ordering::Acquire))
    }

    /// Run every dirty entry once over `state`, clearing its flag first so a change made by the
    /// run itself re-owes it.
    pub(crate) fn drain(&mut self, state: &mut S) {
        for entry in &mut self.entries {
            if !entry.dirty.swap(false, Ordering::AcqRel) {
                entry.redirty_streak = 0;
                continue;
            }
            untrack(|| (entry.run)(state));
            if !entry.dirty.load(Ordering::Acquire) {
                entry.redirty_streak = 0;
                continue;
            }
            entry.redirty_streak += 1;
            if runaway_warning_due(entry.redirty_streak) {
                log::warn!(
                    "frust-core: an effect on {} is still dirty after {} full cycles of \
                     {MAX_PENDING_RESULT_FLUSH_PASSES} flush passes (it writes a signal its deps \
                     read); the rest waits for the next frame",
                    std::any::type_name::<S>(),
                    entry.redirty_streak / MAX_PENDING_RESULT_FLUSH_PASSES
                );
            }
        }
    }

    /// Drop every entry, unsubscribing its scope; nothing runs afterwards.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }
}

impl<S> Default for ComponentEffects<S> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

/// Whether a re-dirty streak of `streak` drains warrants the runaway warning: at the end of the
/// first full capped cycle, then once every [`WARN_EVERY_CYCLES`] cycles while it keeps going.
fn runaway_warning_due(streak: usize) -> bool {
    let cap = MAX_PENDING_RESULT_FLUSH_PASSES;
    streak.is_multiple_of(cap)
        && (streak == cap || (streak / cap).is_multiple_of(WARN_EVERY_CYCLES))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use reactive_graph::owner::Owner;

    use super::*;

    fn counting(
        dirty: bool,
        runs: &Rc<Cell<u32>>,
    ) -> (Arc<AtomicBool>, impl FnMut(&mut u32) + use<>) {
        let runs = Rc::clone(runs);
        (Arc::new(AtomicBool::new(dirty)), move |s: &mut u32| {
            *s += 1;
            runs.set(runs.get() + 1);
        })
    }

    #[test]
    fn registration_needs_an_open_slot_and_the_drain_runs_dirty_entries_once() {
        let owner = Owner::new();
        let runs = Rc::new(Cell::new(0));
        let (dirty, run) = counting(true, &runs);
        assert!(!owner.with(|| register_effect::<u32>(Arc::clone(&dirty), run)));

        let mut effects = owner.with(|| {
            let slot = ComponentEffects::<u32>::open();
            let (dirty, run) = counting(true, &runs);
            assert!(register_effect::<u32>(dirty, run));
            let (dirty, run) = counting(false, &runs);
            assert!(register_effect::<u32>(dirty, run));
            ComponentEffects::<u32>::close(slot)
        });
        let (late, run) = counting(true, &runs);
        assert!(
            !owner.with(|| register_effect::<u32>(late, run)),
            "slot closed"
        );

        let mut state = 0;
        assert!(effects.any_dirty());
        effects.drain(&mut state);
        assert_eq!((state, runs.get()), (1, 1), "only the dirty entry runs");
        assert!(!effects.any_dirty());
        effects.drain(&mut state);
        assert_eq!(runs.get(), 1);
        effects.clear();
        assert!(!effects.any_dirty());
    }

    #[test]
    fn an_entry_for_another_state_type_is_dropped() {
        let owner = Owner::new();
        let effects = owner.with(|| {
            let slot = ComponentEffects::<u32>::open();
            assert!(register_effect::<String>(
                Arc::new(AtomicBool::new(true)),
                |_| {}
            ));
            ComponentEffects::<u32>::close(slot)
        });
        assert!(!effects.any_dirty());
    }

    #[test]
    fn the_runaway_warning_fires_per_full_capped_cycle_rate_limited() {
        let cap = MAX_PENDING_RESULT_FLUSH_PASSES;
        let due: Vec<usize> = (1..=cap * WARN_EVERY_CYCLES * 2)
            .filter(|&streak| runaway_warning_due(streak))
            .collect();
        assert_eq!(
            due,
            [cap, cap * WARN_EVERY_CYCLES, cap * WARN_EVERY_CYCLES * 2]
        );
    }

    #[test]
    fn a_self_dirtying_entry_counts_its_streak_and_a_settled_one_resets_it() {
        let owner = Owner::new();
        let dirty = Arc::new(AtomicBool::new(true));
        let again = Rc::new(Cell::new(true));
        let mut effects = owner.with(|| {
            let slot = ComponentEffects::<u32>::open();
            let (flag, again) = (Arc::clone(&dirty), Rc::clone(&again));
            assert!(register_effect::<u32>(Arc::clone(&dirty), move |_| {
                flag.store(again.get(), Ordering::Release);
            }));
            ComponentEffects::<u32>::close(slot)
        });
        let mut state = 0;
        for _ in 0..4 {
            effects.drain(&mut state);
        }
        assert_eq!(effects.entries[0].redirty_streak, 4);
        again.set(false);
        effects.drain(&mut state);
        assert_eq!(effects.entries[0].redirty_streak, 0);
        assert!(!effects.any_dirty());
    }
}
