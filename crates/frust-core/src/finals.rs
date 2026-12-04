//! Final callbacks: closures a view queues on its [`BuildCtx`](crate::view::BuildCtx) during a
//! diff ([`BuildCtx::defer_final`](crate::view::BuildCtx::defer_final)) and that run once, after
//! that diff returns, against the state of the boundary owning the context: the nearest enclosing
//! `Component`, else the root. See `docs/core/view-and-component.md`.

use std::any::{Any, TypeId};

use kurbo::{Point, Size};

use crate::event::{EventCtx, RequestPass};

type Final = Box<dyn FnOnce(&mut EventCtx<'_>)>;

/// The final callbacks one diff queued, each tagged with the state type it was written against.
#[derive(Default)]
pub struct FinalCallbacks {
    entries: Vec<(TypeId, Final)>,
}

/// What [`FinalCallbacks::run`] did: entries run, entries dropped for a state-type mismatch, and
/// whether any ran entry asked for a redraw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FinalOutcome {
    pub ran: usize,
    pub skipped: usize,
    pub needs_redraw: bool,
}

impl FinalCallbacks {
    /// Whether nothing is queued.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many callbacks are queued.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn push<State: 'static>(&mut self, f: impl FnOnce(&mut EventCtx<'_>) + 'static) {
        self.entries.push((TypeId::of::<State>(), Box::new(f)));
    }

    /// Run every entry once, in push order. An entry tagged with `state`'s concrete type runs
    /// over `state`; one tagged `()` runs over a fresh `()`; any other is dropped unrun and
    /// counted in [`FinalOutcome::skipped`]. Requests other than `state_mut` and
    /// `request_redraw` are discarded. A panicking entry is not caught.
    pub fn run(mut self, state: &mut dyn Any) -> FinalOutcome {
        let target = (*state).type_id();
        let entries = std::mem::take(&mut self.entries);
        let _requests = RequestPass::enter();
        let mut unit = ();
        let mut unit_ctx = EventCtx::new(&mut unit, Point::ZERO, Size::ZERO);
        let mut ctx = EventCtx::new(state, Point::ZERO, Size::ZERO);
        let mut outcome = FinalOutcome::default();
        for (tag, f) in entries {
            if tag == target {
                f(&mut ctx);
            } else if tag == TypeId::of::<()>() {
                f(&mut unit_ctx);
            } else {
                outcome.skipped += 1;
                continue;
            }
            outcome.ran += 1;
        }
        outcome.needs_redraw = ctx.needs_redraw() || unit_ctx.needs_redraw();
        if outcome.skipped > 0 {
            log::debug!(
                "frust-core: dropped {} final callback(s) written for another state type",
                outcome.skipped
            );
        }
        outcome
    }
}

#[cfg(debug_assertions)]
impl Drop for FinalCallbacks {
    fn drop(&mut self) {
        if !self.entries.is_empty() {
            log::debug!(
                "frust-core: {} final callback(s) dropped undelivered",
                self.entries.len()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::CursorIcon;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn run_skips_and_counts_an_entry_tagged_for_another_state_type() {
        let mut finals = FinalCallbacks::default();
        finals.push::<u32>(|ctx| *ctx.state_mut::<u32>() += 1);
        finals.push::<String>(|ctx| ctx.state_mut::<String>().push('x'));
        finals.push::<u32>(|ctx| *ctx.state_mut::<u32>() *= 10);
        assert_eq!(finals.len(), 3);
        let mut state = 4u32;
        let outcome = finals.run(&mut state);
        assert_eq!(state, 50, "matching entries ran in push order");
        assert_eq!(
            outcome,
            FinalOutcome {
                ran: 2,
                skipped: 1,
                needs_redraw: false
            }
        );
    }

    #[test]
    fn a_unit_tagged_final_runs_under_a_non_unit_boundary() {
        let hit = Rc::new(Cell::new(false));
        let h = hit.clone();
        let mut finals = FinalCallbacks::default();
        finals.push::<()>(move |ctx| {
            ctx.state_mut::<()>();
            ctx.request_redraw();
            h.set(true);
        });
        let mut state = 7u8;
        let outcome = finals.run(&mut state);
        assert!(hit.get());
        assert_eq!(state, 7);
        assert_eq!(
            outcome,
            FinalOutcome {
                ran: 1,
                skipped: 0,
                needs_redraw: true
            }
        );
    }

    #[test]
    fn requests_other_than_state_and_redraw_are_discarded() {
        let mut finals = FinalCallbacks::default();
        finals.push::<u8>(|ctx| {
            ctx.set_cursor(CursorIcon::Pointer);
            ctx.write_clipboard("leak".into());
            ctx.request_paste();
        });
        assert!(!finals.is_empty());
        finals.run(&mut 0u8);
        crate::thread_state::with(|t| {
            assert_eq!(t.cursor_request.take(), None);
            assert_eq!(t.clipboard_write.take(), None);
            assert!(!t.paste_request.take());
        });
    }
}
