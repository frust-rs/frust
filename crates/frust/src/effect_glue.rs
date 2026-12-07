//! The component-scoped signal effect: [`use_effect`] joins `frust-reactive`'s [`RepaintScope`]
//! (what notices a change) to `frust-core`'s effect registry (what runs the effect with the
//! component's state), the same seam [`repaint_on`](crate::repaint_on) sits on.
//!
//! The scope's callback only posts work: it sets the effect's dirty flag and asks for a frame.
//! On the UI thread it also owes the frame a `Housekeeping` pass, in which the component runs its
//! dirty effects and the root re-diffs the state they changed. Off the UI thread it cannot (that
//! flag is per-thread), so it wakes the frame loop and the component picks the flag up on its
//! next diff.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use frust_reactive::{OnChange, ReactiveRuntime, RepaintScope};

/// Run `effect` with the component's state whenever the value `deps` returns changes.
///
/// Call it in [`Component::init`](crate::Component::init) of a component hosted with
/// [`component`](crate::component), never in `build`: `build` only reads signals and returns a
/// view. The effect lives as long as the component, needs no handle and is dropped with it, after
/// which nothing runs even if a write is in flight. Anywhere else (a root component, which has no
/// hosting widget, a `build`, a handler) the call registers nothing and logs a warning.
///
/// `deps` runs on the UI thread at each check, subscribing the effect to exactly the signals it
/// read that time. The value is compared with the last one, and `effect` runs only when it
/// differs, and once with the first value after the component's first build. Several writes
/// before a frame run it once, with the latest value. It runs in the frame's `Housekeeping`
/// pass, untracked and under the component's owner, so a timer it arms stops with the component;
/// what it changes in the state shows in the same frame.
///
/// Effects react to signal writes made on the UI thread: such a write owes the next frame the
/// pass that runs them. A write from another thread marks the effect and asks for a frame; it is
/// picked up by the next frame that rebuilds, for whatever reason.
///
/// An effect that writes a signal its own `deps` read runs again until the value stops changing.
/// Each frame bounds that to the root's deferred-callback pass cap, carrying the rest to the next
/// frame (debug builds log it).
///
/// ```
/// use frust::{Component, Get, RwSignal, Update, View, button, column, text, use_effect};
///
/// pub struct Counter;
///
/// pub struct CounterState {
///     pub count: RwSignal<u32>,
///     pub milestone: u32,
/// }
///
/// impl Component for Counter {
///     type State = CounterState;
///
///     fn init(&self) -> CounterState {
///         let count = RwSignal::new(0);
///         use_effect(
///             move || count.get() / 10,
///             |state: &mut CounterState, tens: &u32| state.milestone = tens * 10,
///         );
///         CounterState {
///             count,
///             milestone: 0,
///         }
///     }
///
///     fn build(&self, state: &mut CounterState) -> impl View<CounterState> {
///         column()
///             .child(text(format!("Count: {}", state.count.get())))
///             .child(text(format!("Last milestone: {}", state.milestone)))
///             .child(button("Increment", |state: &mut CounterState| {
///                 state.count.update(|count| *count += 1)
///             }))
///     }
/// }
/// ```
pub fn use_effect<S, D>(deps: impl Fn() -> D + 'static, effect: impl Fn(&mut S, &D) + 'static)
where
    S: 'static,
    D: PartialEq + 'static,
{
    let dirty = Arc::new(AtomicBool::new(true));
    let scope = RepaintScope::new(wake(Arc::clone(&dirty)));
    let mut last: Option<D> = None;
    let run = move |state: &mut S| {
        let value = scope.track(&deps);
        if last.as_ref() != Some(&value) {
            effect(state, &value);
            last = Some(value);
        }
    };
    // Outside a hosted component's init this registers nothing; frust-core logs the warning.
    let _registered = frust_core::effects::register_effect(dirty, run);
}

/// The scope callback: mark the effect, owe a flush when on the UI thread, ask for a frame.
fn wake(dirty: Arc<AtomicBool>) -> OnChange {
    let ui_thread = std::thread::current().id();
    Arc::new(move || {
        dirty.store(true, Ordering::Release);
        if std::thread::current().id() == ui_thread {
            frust_core::mark_pending_result_flush();
        } else if let Some(runtime) = ReactiveRuntime::get() {
            runtime.wake();
        }
        frust_core::request_repaint();
    })
}
