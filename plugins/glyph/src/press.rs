//! The catalog's pointer-button admission tests and its long-press timer.
//!
//! Every interactive component in this crate asks the same question before it
//! enters a press/activation state — "may this button start a press?"
//! ([`presses`]) — so the catalog has exactly one answer to it. The two
//! components that offer a context gesture ([`crate::tab_chips`] and
//! [`crate::list_row`]) also share [`secondary`] and [`LongPress`].

use frust::FrameTime;
use frust::authoring::{PaintCtx, PointerButton, PointerEvent, mark_pending_result_flush};
use frust::input::{LONG_PRESS_MS, TOUCH_SLOP};
use kurbo::Point;

/// Whether `p` carries a button that may begin a press.
///
/// A press/activation machine — a `pressed` visual or state layer, a pointer
/// capture, an up-inside callback, a drag, a scrim-dismiss arming — starts on
/// the **primary** button alone: the left mouse button, or any touch/pen
/// contact (which every shell reports as [`PointerButton::Primary`] too). A
/// secondary press is a context gesture and never activates the control under
/// the cursor. Tab chips and list rows react to a secondary click when the app
/// sets their `on_secondary_tap` handler ([`secondary`]); every other Glyph
/// component ignores it, leaving it for a context-menu consumer.
///
/// A modal barrier (a dialog/sheet/menu scrim) still **swallows** a secondary
/// press — it blocks the page behind it whatever button pressed — it just never
/// arms a dismiss from one.
///
/// Move/hover arms deliberately do **not** consult this: hover chrome and
/// cursor shapes are position-driven, and a move carries no meaningful button.
/// Neither do the focus-session arms (`request_focus`, an IME publish): the
/// root reads any `Down` that bubbles no claim as a blur, whatever button
/// carried it, so a secondary press inside an open overlay must still re-claim.
///
/// `frust_shadcn`'s `hit::presses` and `frust_widgets`' `authoring::presses` are
/// the same predicate for their own trees; each catalog keeps its own copy
/// rather than depending on a sibling design-system crate.
pub(crate) fn presses(p: &PointerEvent) -> bool {
    p.button == PointerButton::Primary
}

/// Whether `p` carries the secondary button (a right click): the context
/// gesture behind an `on_secondary_tap` handler. It never begins a press.
pub(crate) fn secondary(p: &PointerEvent) -> bool {
    p.button == PointerButton::Secondary
}

/// The record of a secondary-button press between its `Down` and its `Up`:
/// the `target` (a chip index, or `()` for a row) the button went down on,
/// and the root's pointer-press sequence (`EventCtx::pointer_press_seq`) at
/// that `Down`.
///
/// The `Up` fires the context gesture only when it is the `Up` of that same
/// press (the sequence still equals the record) and lands on that same
/// target. The press is uncaptured, so its `Up` reaches the component only
/// when it lands inside; any newer pointer `Down`, anywhere, moves the
/// sequence on, so a record a press elsewhere left behind never fires. A
/// `Cancel` clears the record.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SecondaryPress<T: Copy + PartialEq> {
    down: Option<(T, u64)>,
}

impl<T: Copy + PartialEq> Default for SecondaryPress<T> {
    fn default() -> Self {
        SecondaryPress { down: None }
    }
}

impl<T: Copy + PartialEq> SecondaryPress<T> {
    /// Record the target a secondary `Down` of press `seq` hit; `None` (a
    /// miss) clears.
    pub(crate) fn down(&mut self, target: Option<T>, seq: u64) {
        self.down = target.map(|t| (t, seq));
    }

    /// Whether a `Down` is awaiting its `Up`, of any press.
    pub(crate) fn armed(&self) -> bool {
        self.down.is_some()
    }

    /// Whether the `Down` awaiting its `Up` is press `seq`'s own.
    pub(crate) fn armed_for(&self, seq: u64) -> bool {
        self.down.is_some_and(|(_, s)| s == seq)
    }

    /// Take the record on an `Up` of press `seq`; returns its target only
    /// when the record is that press's and its target equals the `Up`'s
    /// `target`.
    pub(crate) fn up(&mut self, target: Option<T>, seq: u64) -> Option<T> {
        self.down
            .take()
            .filter(|&(t, s)| s == seq && Some(t) == target)
            .map(|(t, _)| t)
    }

    /// Drop the record (a `Cancel`, a primary `Down`, or a rebuild).
    pub(crate) fn cancel(&mut self) {
        self.down = None;
    }

    /// Drop the record only when it names `target`: a rebuild that
    /// invalidates one target leaves a press on another untouched.
    pub(crate) fn cancel_target(&mut self, target: T) {
        if self.down.is_some_and(|(t, _)| t == target) {
            self.down = None;
        }
    }
}

/// Where a [`LongPress`] stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Held, not yet past [`LONG_PRESS_MS`]: paint keeps asking for frames.
    Timing,
    /// Past the threshold: queued for the next `Housekeeping` pass.
    Queued,
    /// Delivered: the press is spent until its `Up`/`Cancel`.
    Delivered,
}

/// One timed press of a [`LongPress`].
#[derive(Clone, Copy, Debug)]
struct Timed<T> {
    target: T,
    started: FrameTime,
    origin: Point,
    stage: Stage,
}

/// Long-press timing for a component's primary press, carrying the `target`
/// the callback reports (a chip index, or `()` for a row).
///
/// An app callback never runs from paint (the stepper's rule): the event pass
/// [`arm`](Self::arm)s the timer on `Down` with the raw input clock; paint
/// calls [`advance`](Self::advance), which asks for frames while the press is
/// timed and, once it has been held for [`LONG_PRESS_MS`], queues it and owes
/// a `Housekeeping` pass; that pass [`take_due`](Self::take_due)s it and runs
/// the callback. Moving past [`TOUCH_SLOP`] from the press point before the
/// threshold ([`track`](Self::track)) disarms it. Once queued the press counts
/// as [`fired`](Self::fired), so its `Up` must activate nothing; an `Up`
/// ([`release`](Self::release)) still lets a queued press deliver, a `Cancel`
/// ([`cancel`](Self::cancel)) drops it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LongPress<T: Copy> {
    timed: Option<Timed<T>>,
    /// A queued press whose `Up` came before its `Housekeeping` delivery.
    released: Option<T>,
}

impl<T: Copy> Default for LongPress<T> {
    fn default() -> Self {
        LongPress {
            timed: None,
            released: None,
        }
    }
}

impl<T: Copy> LongPress<T> {
    /// Start timing a press on `target` at `origin`, from `now` on the raw
    /// input clock. Replaces any press still being timed.
    pub(crate) fn arm(&mut self, target: T, now: FrameTime, origin: Point) {
        self.timed = Some(Timed {
            target,
            started: now,
            origin,
            stage: Stage::Timing,
        });
    }

    /// Stop timing without delivering; a press already queued still delivers.
    pub(crate) fn disarm(&mut self) {
        if let Some(t) = self.timed
            && t.stage == Stage::Timing
        {
            self.timed = None;
        }
    }

    /// Follow the pointer of the press: past [`TOUCH_SLOP`] from where it went
    /// down, a press still being timed is disarmed.
    pub(crate) fn track(&mut self, at: Point) {
        if let Some(t) = self.timed
            && t.stage == Stage::Timing
            && (at - t.origin).hypot() > TOUCH_SLOP
        {
            self.timed = None;
        }
    }

    /// Whether this press has crossed the threshold (queued or delivered), so
    /// its `Up` must activate nothing.
    pub(crate) fn fired(&self) -> bool {
        self.timed.is_some_and(|t| t.stage != Stage::Timing)
    }

    /// End the press on its `Up`, returning whether it had [`fired`](Self::fired).
    /// A queued press still delivers on the next `Housekeeping` pass.
    pub(crate) fn release(&mut self) -> bool {
        let fired = self.fired();
        if let Some(t) = self.timed.take()
            && t.stage == Stage::Queued
        {
            self.released = Some(t.target);
        }
        fired
    }

    /// End the press on a `Cancel` (or a rebuild that invalidates its target):
    /// nothing is delivered, queued or not.
    pub(crate) fn cancel(&mut self) {
        self.timed = None;
        self.released = None;
    }

    /// Invalidate the timed press and the released-but-undelivered one
    /// independently, each only when it names `target`: a rebuild that
    /// invalidates one target leaves a press on another untouched.
    pub(crate) fn cancel_target(&mut self, target: T)
    where
        T: PartialEq,
    {
        if self.timed.is_some_and(|t| t.target == target) {
            self.timed = None;
        }
        if self.released == Some(target) {
            self.released = None;
        }
    }

    /// Paint's step: ask for a frame while the press is timed, and once it has
    /// been held for [`LONG_PRESS_MS`] queue it and owe a `Housekeeping` pass.
    /// Never runs a callback.
    pub(crate) fn advance(&mut self, ctx: &mut PaintCtx) {
        let Some(t) = self.timed.as_mut() else {
            return;
        };
        if t.stage != Stage::Timing {
            return;
        }
        let held = ctx.input_time().saturating_sub(t.started).as_secs_f64() * 1000.0;
        if held >= LONG_PRESS_MS {
            t.stage = Stage::Queued;
            mark_pending_result_flush();
            // Desktop shells run no frame for a pending flush: ask for one so
            // the callback is delivered at the threshold, not the next input.
            ctx.request_frame();
        } else {
            ctx.request_frame();
        }
    }

    /// The `Housekeeping` pass's step: the target of a queued press, once.
    pub(crate) fn take_due(&mut self) -> Option<T> {
        if let Some(target) = self.released.take() {
            return Some(target);
        }
        let t = self.timed.as_mut()?;
        if t.stage != Stage::Queued {
            return None;
        }
        t.stage = Stage::Delivered;
        Some(t.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::authoring::PointerPhase;
    use kurbo::Size;

    fn at(button: PointerButton) -> PointerEvent {
        PointerEvent {
            phase: PointerPhase::Down,
            position: Point::ORIGIN,
            button,
        }
    }

    fn ft_ms(ms: f64) -> FrameTime {
        FrameTime::from_nanos((ms * 1_000_000.0) as u64)
    }

    /// Run paint's step at `ms`, returning whether a frame was asked for.
    fn paint_at<T: Copy>(lp: &mut LongPress<T>, ms: f64) -> bool {
        let mut ctx = PaintCtx::for_test(Point::ZERO, Size::new(10.0, 10.0), ft_ms(ms));
        lp.advance(&mut ctx);
        ctx.needs_frame()
    }

    #[test]
    fn only_the_primary_button_presses() {
        assert!(presses(&at(PointerButton::Primary)));
        assert!(!presses(&at(PointerButton::Secondary)));
        assert!(!presses(&at(PointerButton::Middle)));
    }

    #[test]
    fn only_the_secondary_button_is_secondary() {
        assert!(secondary(&at(PointerButton::Secondary)));
        assert!(!secondary(&at(PointerButton::Primary)));
        assert!(!secondary(&at(PointerButton::Middle)));
    }

    #[test]
    fn a_held_press_queues_at_the_threshold_and_delivers_once() {
        let mut lp = LongPress::default();
        lp.arm(3usize, FrameTime::ZERO, Point::ORIGIN);
        assert!(paint_at(&mut lp, 0.0), "a timed press asks for frames");
        assert!(paint_at(&mut lp, LONG_PRESS_MS - 1.0));
        assert_eq!(lp.take_due(), None, "nothing before the threshold");
        assert!(!lp.fired());
        assert!(
            paint_at(&mut lp, LONG_PRESS_MS),
            "the threshold paint asks for the frame that delivers"
        );
        assert!(!paint_at(&mut lp, LONG_PRESS_MS + 10.0), "queued: no more");
        assert!(lp.fired());
        assert_eq!(lp.take_due(), Some(3));
        assert_eq!(lp.take_due(), None, "once");
        assert!(lp.release(), "its Up sees it fired");
        assert!(
            !paint_at(&mut lp, 2000.0),
            "a resting timer asks for nothing"
        );
    }

    #[test]
    fn moving_past_the_slop_disarms_but_a_small_move_does_not() {
        let mut lp = LongPress::default();
        lp.arm((), FrameTime::ZERO, Point::ORIGIN);
        lp.track(Point::new(TOUCH_SLOP - 1.0, 0.0));
        paint_at(&mut lp, LONG_PRESS_MS);
        assert_eq!(lp.take_due(), Some(()));

        lp.arm((), FrameTime::ZERO, Point::ORIGIN);
        lp.track(Point::new(TOUCH_SLOP, TOUCH_SLOP));
        assert!(!paint_at(&mut lp, LONG_PRESS_MS));
        assert_eq!(lp.take_due(), None);
    }

    #[test]
    fn an_up_keeps_a_queued_press_and_a_cancel_drops_it() {
        let mut lp = LongPress::default();
        lp.arm(1usize, FrameTime::ZERO, Point::ORIGIN);
        paint_at(&mut lp, LONG_PRESS_MS);
        assert!(lp.release());
        assert_eq!(lp.take_due(), Some(1), "the Up came before the delivery");

        lp.arm(2usize, FrameTime::ZERO, Point::ORIGIN);
        paint_at(&mut lp, LONG_PRESS_MS);
        lp.cancel();
        assert_eq!(lp.take_due(), None);

        lp.arm(4usize, FrameTime::ZERO, Point::ORIGIN);
        assert!(!lp.release(), "released before the threshold");
        assert!(!paint_at(&mut lp, LONG_PRESS_MS));
        assert_eq!(lp.take_due(), None);
    }

    #[test]
    fn a_secondary_up_fires_only_on_the_target_it_went_down_on() {
        let mut sp = SecondaryPress::default();
        sp.down(Some(2usize), 1);
        assert!(sp.armed());
        assert_eq!(sp.up(Some(2), 1), Some(2));
        assert!(!sp.armed(), "the Up takes the record");

        sp.down(Some(2), 2);
        assert_eq!(sp.up(Some(3), 2), None, "another target");
        assert!(!sp.armed(), "still taken");
        sp.down(Some(2), 3);
        assert_eq!(sp.up(None, 3), None, "outside every target");
        assert_eq!(sp.up(Some(2), 3), None, "nothing recorded");

        sp.down(Some(1), 4);
        sp.down(None, 5);
        assert!(!sp.armed(), "a miss clears");
        sp.down(Some(1), 6);
        sp.cancel();
        assert_eq!(sp.up(Some(1), 6), None);

        let mut row = SecondaryPress::<()>::default();
        row.down(Some(()), 7);
        assert_eq!(row.up(Some(()), 7), Some(()));
    }

    #[test]
    fn a_secondary_record_fires_only_for_the_up_of_its_own_press() {
        let mut sp = SecondaryPress::default();
        sp.down(Some(1usize), 4);
        assert!(sp.armed_for(4));
        assert!(!sp.armed_for(5), "a newer press");
        assert_eq!(sp.up(Some(1), 5), None, "the Up of a later press");
        assert!(!sp.armed(), "and that Up clears the stale record");

        sp.down(Some(1), 6);
        sp.cancel_target(2);
        assert!(sp.armed_for(6), "another target's invalidation leaves it");
        sp.cancel_target(1);
        assert!(!sp.armed());
    }

    #[test]
    fn a_timed_and_a_released_press_invalidate_by_their_own_target() {
        // Released on 1, timed on 2.
        let mut lp = LongPress::default();
        lp.arm(1usize, FrameTime::ZERO, Point::ORIGIN);
        paint_at(&mut lp, LONG_PRESS_MS);
        assert!(lp.release());
        lp.arm(2usize, FrameTime::ZERO, Point::ORIGIN);
        lp.cancel_target(2);
        assert_eq!(lp.take_due(), Some(1), "the released press survives");
        assert_eq!(lp.take_due(), None);

        // The reverse: cancelling the released target leaves the timed one.
        lp.arm(1usize, FrameTime::ZERO, Point::ORIGIN);
        paint_at(&mut lp, LONG_PRESS_MS);
        assert!(lp.release());
        lp.arm(2usize, FrameTime::ZERO, Point::ORIGIN);
        lp.cancel_target(1);
        paint_at(&mut lp, LONG_PRESS_MS);
        assert_eq!(lp.take_due(), Some(2), "the timed press survives");
        assert_eq!(lp.take_due(), None);
    }
}
