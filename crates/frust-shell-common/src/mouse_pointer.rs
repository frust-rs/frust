//! [`MousePointer`]: the mobile shells' mouse and trackpad adapter. Every event is a bare
//! [`InputEvent::Pointer`] (the mouse identity), never a touch contact, delivered directly rather
//! than resampled, with the desktop shell's conventions: a hover is a primary `Move`, the
//! secondary button passes a delivery latch, Middle has none, and a scroll is
//! `InputEvent::Scroll` at the pointer. Coordinates and deltas are logical px. See
//! `docs/shells/input-and-pointer.md`.

use frust_core::event::{InputEvent, PointerButton, PointerEvent, PointerPhase, ScrollDelta};
use kurbo::Point;

/// Decode the FFI button-phase code the mobile mouse entries share: `0` down,
/// `1` up. Any other code is `None` and the call is dropped.
pub fn mouse_phase_from_code(code: u32) -> Option<PointerPhase> {
    match code {
        0 => Some(PointerPhase::Down),
        1 => Some(PointerPhase::Up),
        _ => None,
    }
}

/// Decode the FFI button code the mobile mouse entries share: `0` primary, `1`
/// secondary, `2` middle. Any other code is `None` and the call is dropped.
pub fn mouse_button_from_code(code: u32) -> Option<PointerButton> {
    match code {
        0 => Some(PointerButton::Primary),
        1 => Some(PointerButton::Secondary),
        2 => Some(PointerButton::Middle),
        _ => None,
    }
}

/// One shell's mouse state: the last position it reported and the secondary
/// button's delivery latch. Each method returns the event to dispatch through
/// `AppTree::event`, or `None` when nothing should reach the tree.
#[derive(Clone, Debug, Default)]
pub struct MousePointer {
    position: Option<Point>,
    secondary_down_delivered: bool,
}

impl MousePointer {
    pub fn new() -> Self {
        Self::default()
    }

    /// The last position any entry reported, `None` before the first and after
    /// [`Self::left`].
    pub fn position(&self) -> Option<Point> {
        self.position
    }

    /// The pointer moved, with or without a button held: a primary `Move`, which both
    /// drives a mouse drag and makes the hover claim.
    pub fn hover(&mut self, x: f64, y: f64) -> InputEvent {
        let position = self.place(x, y);
        pointer(PointerPhase::Move, position, PointerButton::Primary)
    }

    /// A button went down or up; `pointer_captured` is `AppTree::is_pointer_captured`. Primary
    /// and Middle always dispatch. A secondary `Down` under a live capture is dropped (the root
    /// releases its one capture flag on phase alone), and a secondary `Up` or `Cancel`
    /// dispatches iff its `Down` did, whatever the capture flag says by then.
    pub fn button(
        &mut self,
        phase: PointerPhase,
        button: PointerButton,
        x: f64,
        y: f64,
        pointer_captured: bool,
    ) -> Option<InputEvent> {
        let position = self.place(x, y);
        let deliver = match (button, phase) {
            (PointerButton::Secondary, PointerPhase::Down) => {
                self.secondary_down_delivered = !pointer_captured;
                self.secondary_down_delivered
            }
            (PointerButton::Secondary, PointerPhase::Up | PointerPhase::Cancel) => {
                std::mem::take(&mut self.secondary_down_delivered)
            }
            _ => true,
        };
        deliver.then(|| pointer(phase, position, button))
    }

    /// A wheel or trackpad scroll. `dx`/`dy` are in frust's sense: a positive `dy` moves the
    /// content up (the offset grows; positive `dx` reveals content to the right), the opposite
    /// of most raw wheel readings, so the caller converts. A non-finite delta is dropped.
    pub fn scroll(&mut self, x: f64, y: f64, dx: f64, dy: f64) -> Option<InputEvent> {
        let position = self.place(x, y);
        (dx.is_finite() && dy.is_finite()).then_some(InputEvent::Scroll {
            position,
            delta: ScrollDelta::Pixels(dx, dy),
        })
    }

    /// The pointer left: forget the position (the shell then calls `AppTree::pointer_left`).
    /// The secondary latch is kept, so a release that still arrives pairs.
    pub fn left(&mut self) {
        self.position = None;
    }

    fn place(&mut self, x: f64, y: f64) -> Point {
        let position = Point::new(x, y);
        self.position = Some(position);
        position
    }
}

fn pointer(phase: PointerPhase, position: Point, button: PointerButton) -> InputEvent {
    InputEvent::Pointer(PointerEvent {
        phase,
        position,
        button,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(phase: PointerPhase, x: f64, y: f64, button: PointerButton) -> Option<InputEvent> {
        Some(pointer(phase, Point::new(x, y), button))
    }

    #[test]
    fn codes_decode_and_unknown_codes_drop() {
        assert_eq!(mouse_phase_from_code(0), Some(PointerPhase::Down));
        assert_eq!(mouse_phase_from_code(1), Some(PointerPhase::Up));
        assert_eq!(mouse_phase_from_code(2), None);
        assert_eq!(mouse_button_from_code(0), Some(PointerButton::Primary));
        assert_eq!(mouse_button_from_code(1), Some(PointerButton::Secondary));
        assert_eq!(mouse_button_from_code(2), Some(PointerButton::Middle));
        assert_eq!(mouse_button_from_code(3), None);
    }

    #[test]
    fn hover_is_a_primary_mouse_move() {
        let mut mouse = MousePointer::new();
        assert_eq!(
            Some(mouse.hover(3.0, 4.0)),
            at(PointerPhase::Move, 3.0, 4.0, PointerButton::Primary)
        );
    }

    #[test]
    fn primary_is_a_mouse_identity_pointer_even_under_capture() {
        let mut mouse = MousePointer::new();
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            let event = mouse.button(phase, PointerButton::Primary, 1.0, 2.0, true);
            assert_eq!(event, at(phase, 1.0, 2.0, PointerButton::Primary));
        }
    }

    #[test]
    fn secondary_down_under_capture_drops_its_up_too() {
        let mut mouse = MousePointer::new();
        let secondary = PointerButton::Secondary;
        assert_eq!(
            mouse.button(PointerPhase::Down, secondary, 0.0, 0.0, true),
            None
        );
        // The capture ended before the release; the Up still follows its Down.
        assert_eq!(
            mouse.button(PointerPhase::Up, secondary, 0.0, 0.0, false),
            None
        );
    }

    #[test]
    fn secondary_up_is_delivered_iff_its_down_was() {
        let mut mouse = MousePointer::new();
        let secondary = PointerButton::Secondary;
        assert_eq!(
            mouse.button(PointerPhase::Down, secondary, 5.0, 6.0, false),
            at(PointerPhase::Down, 5.0, 6.0, secondary)
        );
        // A capture opened between the two; the Up still pairs with its Down.
        assert_eq!(
            mouse.button(PointerPhase::Up, secondary, 7.0, 8.0, true),
            at(PointerPhase::Up, 7.0, 8.0, secondary)
        );
        // The latch is spent: a stray second Up is dropped.
        assert_eq!(
            mouse.button(PointerPhase::Up, secondary, 7.0, 8.0, false),
            None
        );
    }

    #[test]
    fn middle_is_delivered_with_no_latch() {
        let mut mouse = MousePointer::new();
        let middle = PointerButton::Middle;
        assert_eq!(
            mouse.button(PointerPhase::Down, middle, 1.0, 1.0, true),
            at(PointerPhase::Down, 1.0, 1.0, middle)
        );
        assert_eq!(
            mouse.button(PointerPhase::Up, middle, 1.0, 1.0, true),
            at(PointerPhase::Up, 1.0, 1.0, middle)
        );
    }

    #[test]
    fn scroll_is_pixels_in_frusts_sense_at_the_pointer() {
        let mut mouse = MousePointer::new();
        assert_eq!(
            mouse.scroll(10.0, 20.0, 3.0, 12.5),
            Some(InputEvent::Scroll {
                position: Point::new(10.0, 20.0),
                delta: ScrollDelta::Pixels(3.0, 12.5),
            })
        );
        assert_eq!(
            mouse.scroll(10.0, 20.0, -1.0, -2.0),
            Some(InputEvent::Scroll {
                position: Point::new(10.0, 20.0),
                delta: ScrollDelta::Pixels(-1.0, -2.0),
            })
        );
    }

    #[test]
    fn non_finite_scroll_is_dropped() {
        let mut mouse = MousePointer::new();
        assert_eq!(mouse.scroll(0.0, 0.0, f64::NAN, 1.0), None);
        assert_eq!(mouse.scroll(0.0, 0.0, 1.0, f64::INFINITY), None);
    }

    #[test]
    fn hover_then_left_forgets_the_position_but_keeps_the_latch() {
        let mut mouse = MousePointer::new();
        assert_eq!(mouse.position(), None);
        mouse.hover(2.0, 3.0);
        assert_eq!(mouse.position(), Some(Point::new(2.0, 3.0)));
        let secondary = PointerButton::Secondary;
        assert!(
            mouse
                .button(PointerPhase::Down, secondary, 2.0, 3.0, false)
                .is_some()
        );
        mouse.left();
        assert_eq!(mouse.position(), None);
        assert!(
            mouse
                .button(PointerPhase::Up, secondary, 9.0, 9.0, false)
                .is_some()
        );
    }
}
