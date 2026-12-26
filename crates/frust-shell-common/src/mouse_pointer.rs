//! [`MousePointer`]: the mobile shells' mouse and trackpad adapter. Every event is a bare
//! [`InputEvent::Pointer`] (the mouse identity), never a touch contact, delivered directly rather
//! than resampled, with the desktop shell's conventions where it has one: a hover is a primary
//! `Move`, the secondary button passes a delivery latch, a scroll is `InputEvent::Scroll` at
//! the pointer, and a zoom-chord wheel turn is `InputEvent::Scale` there. Middle, which the desktop shell drops, passes a latch of its own like Secondary.
//! A press the platform takes back ends in `Cancel`, never `Up`, so it cannot click. Coordinates
//! and deltas are logical px. See `docs/shells/input-and-pointer.md`.

use frust_core::event::{
    InputEvent, PointerButton, PointerEvent, PointerPhase, ScaleEvent, ScalePhase, ScrollDelta,
};
use kurbo::Point;

/// Zoom rate per wheel step, as `exp(rate * steps)` (~10% per notch). Both the desktop shell's
/// ctrl/⌘+wheel zoom chord and the Android shell's Ctrl+wheel use it.
///
/// **Community-approximate**: there is no published wheel-zoom rate; this one is chosen to match
/// the feel of ctrl+wheel zoom in mainstream browsers and image viewers.
pub const WHEEL_SCALE_RATE_PER_STEP: f64 = 0.1;

/// Decode the FFI button-phase code the mobile mouse entries share: `0` down,
/// `1` up, `2` cancel (the platform took the press back). Any other code is
/// `None` and the call is dropped.
pub fn mouse_phase_from_code(code: u32) -> Option<PointerPhase> {
    match code {
        0 => Some(PointerPhase::Down),
        1 => Some(PointerPhase::Up),
        2 => Some(PointerPhase::Cancel),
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

/// One shell's mouse state: the last position it reported, whether the primary
/// button is down in the tree, and the secondary and middle buttons' delivery
/// latches, one each. Each method returns the event to dispatch through
/// `AppTree::event`, or `None` when nothing should reach the tree.
#[derive(Clone, Debug, Default)]
pub struct MousePointer {
    position: Option<Point>,
    primary_down_delivered: bool,
    secondary_down_delivered: bool,
    middle_down_delivered: bool,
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

    /// A button went down, up or was cancelled; `pointer_captured` is
    /// `AppTree::is_pointer_captured`. Primary always dispatches (a `Cancel` ends the capture
    /// without a click). A secondary or middle `Down` under a live capture is dropped (the root
    /// releases its one capture flag on phase alone); its `Up` or `Cancel` dispatches iff its
    /// `Down` did, whatever the capture flag says by then.
    pub fn button(
        &mut self,
        phase: PointerPhase,
        button: PointerButton,
        x: f64,
        y: f64,
        pointer_captured: bool,
    ) -> Option<InputEvent> {
        let position = self.place(x, y);
        let deliver = match button {
            PointerButton::Primary => {
                self.primary_down_delivered = match phase {
                    PointerPhase::Down => true,
                    PointerPhase::Up | PointerPhase::Cancel => false,
                    PointerPhase::Move => self.primary_down_delivered,
                };
                true
            }
            PointerButton::Secondary => {
                latch(&mut self.secondary_down_delivered, phase, pointer_captured)
            }
            PointerButton::Middle => {
                latch(&mut self.middle_down_delivered, phase, pointer_captured)
            }
        };
        deliver.then(|| pointer(phase, position, button))
    }

    /// A wheel or trackpad scroll. `dx`/`dy` are in frust's sense: a positive `dy` moves the
    /// content up (the offset grows; positive `dx` reveals content to the right), the opposite
    /// of most raw wheel readings, so the caller converts. A non-finite delta is dropped before
    /// its position is recorded.
    pub fn scroll(&mut self, x: f64, y: f64, dx: f64, dy: f64) -> Option<InputEvent> {
        if !(dx.is_finite() && dy.is_finite()) {
            return None;
        }
        let position = self.place(x, y);
        Some(InputEvent::Scroll {
            position,
            delta: ScrollDelta::Pixels(dx, dy),
        })
    }

    /// A wheel turn with the zoom chord held: `steps` wheel notches, positive away from the
    /// user (zoom in), about the pointer. Zero or non-finite steps, and steps so large that the
    /// factor leaves the normal range, are dropped before the position is recorded.
    pub fn zoom(&mut self, x: f64, y: f64, steps: f64) -> Option<InputEvent> {
        let scale_delta = (WHEEL_SCALE_RATE_PER_STEP * steps).exp();
        if steps == 0.0 || !scale_delta.is_normal() {
            return None;
        }
        let focal = self.place(x, y);
        Some(InputEvent::Scale(ScaleEvent {
            phase: ScalePhase::Update,
            scale_delta,
            focal,
            velocity: 0.0,
            rotation_delta: 0.0,
        }))
    }

    /// The host is losing the surface with buttons still down (Android's `surfaceDestroyed`),
    /// and no release for them will reach the tree: a `Cancel` for each button whose `Down` the
    /// tree saw, primary first, at the last known position (the origin if none is known), so the
    /// capture and pressed state they opened end without a click. Clears every button's state, so
    /// a release the platform still sends afterwards pairs with nothing; empty when none is held.
    pub fn cancel_held(&mut self) -> Vec<InputEvent> {
        let position = self.position.unwrap_or(Point::ORIGIN);
        [
            (&mut self.primary_down_delivered, PointerButton::Primary),
            (&mut self.secondary_down_delivered, PointerButton::Secondary),
            (&mut self.middle_down_delivered, PointerButton::Middle),
        ]
        .into_iter()
        .filter_map(|(held, button)| {
            std::mem::take(held).then(|| pointer(PointerPhase::Cancel, position, button))
        })
        .collect()
    }

    /// The pointer left: forget the position (the shell then calls `AppTree::pointer_left`).
    /// The latches are kept, so a release that still arrives pairs.
    pub fn left(&mut self) {
        self.position = None;
    }

    fn place(&mut self, x: f64, y: f64) -> Point {
        let position = Point::new(x, y);
        self.position = Some(position);
        position
    }
}

/// One latched button's delivery decision: a `Down` is delivered iff no capture is live and
/// records that; an `Up` or `Cancel` is delivered iff the recorded `Down` was, spending it.
fn latch(down_delivered: &mut bool, phase: PointerPhase, pointer_captured: bool) -> bool {
    match phase {
        PointerPhase::Down => {
            *down_delivered = !pointer_captured;
            *down_delivered
        }
        PointerPhase::Up | PointerPhase::Cancel => std::mem::take(down_delivered),
        PointerPhase::Move => true,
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
    use crate::app_tree::new_boxed_app_with;
    use frust_core::anim::FrameTime;
    use frust_core::layout::BoxConstraints;
    use frust_core::view::{BuildCtx, ChangeFlags, View};
    use frust_core::widget::{LayoutCtx, PaintCtx, Widget};
    use frust_core::{EventCtx, EventResult, PaintScene};
    use kurbo::Size;
    use std::cell::Cell;
    use std::rc::Rc;

    fn at(phase: PointerPhase, x: f64, y: f64, button: PointerButton) -> Option<InputEvent> {
        Some(pointer(phase, Point::new(x, y), button))
    }

    #[test]
    fn codes_decode_and_unknown_codes_drop() {
        assert_eq!(mouse_phase_from_code(0), Some(PointerPhase::Down));
        assert_eq!(mouse_phase_from_code(1), Some(PointerPhase::Up));
        assert_eq!(mouse_phase_from_code(2), Some(PointerPhase::Cancel));
        assert_eq!(mouse_phase_from_code(3), None);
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
        for phase in [PointerPhase::Down, PointerPhase::Up, PointerPhase::Cancel] {
            let event = mouse.button(phase, PointerButton::Primary, 1.0, 2.0, true);
            assert_eq!(event, at(phase, 1.0, 2.0, PointerButton::Primary));
        }
    }

    #[test]
    fn primary_down_then_cancel_yields_a_cancel() {
        let mut mouse = MousePointer::new();
        let primary = PointerButton::Primary;
        assert_eq!(
            mouse.button(PointerPhase::Down, primary, 1.0, 2.0, false),
            at(PointerPhase::Down, 1.0, 2.0, primary)
        );
        // The press is live, so the root reads captured; the Cancel still goes out.
        assert_eq!(
            mouse.button(PointerPhase::Cancel, primary, 3.0, 4.0, true),
            at(PointerPhase::Cancel, 3.0, 4.0, primary)
        );
    }

    #[test]
    fn a_latched_buttons_cancel_follows_its_down() {
        for button in [PointerButton::Secondary, PointerButton::Middle] {
            let mut mouse = MousePointer::new();
            assert_eq!(
                mouse.button(PointerPhase::Down, button, 1.0, 1.0, false),
                at(PointerPhase::Down, 1.0, 1.0, button)
            );
            assert_eq!(
                mouse.button(PointerPhase::Cancel, button, 2.0, 2.0, true),
                at(PointerPhase::Cancel, 2.0, 2.0, button),
                "{button:?}: a delivered Down's Cancel is delivered"
            );
            assert_eq!(
                mouse.button(PointerPhase::Cancel, button, 2.0, 2.0, false),
                None,
                "{button:?}: the latch is spent"
            );
            assert_eq!(
                mouse.button(PointerPhase::Down, button, 1.0, 1.0, true),
                None
            );
            assert_eq!(
                mouse.button(PointerPhase::Cancel, button, 2.0, 2.0, false),
                None,
                "{button:?}: a dropped Down's Cancel is dropped"
            );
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
    fn middle_down_under_capture_drops_its_up_too() {
        let mut mouse = MousePointer::new();
        let middle = PointerButton::Middle;
        assert_eq!(
            mouse.button(PointerPhase::Down, middle, 1.0, 1.0, true),
            None
        );
        assert_eq!(
            mouse.button(PointerPhase::Up, middle, 1.0, 1.0, false),
            None
        );
        // Uncaptured, it pairs like Secondary, even if a capture opens before the release.
        assert_eq!(
            mouse.button(PointerPhase::Down, middle, 1.0, 1.0, false),
            at(PointerPhase::Down, 1.0, 1.0, middle)
        );
        assert_eq!(
            mouse.button(PointerPhase::Up, middle, 1.0, 1.0, true),
            at(PointerPhase::Up, 1.0, 1.0, middle)
        );
    }

    #[test]
    fn secondary_and_middle_latch_independently() {
        let mut mouse = MousePointer::new();
        let (secondary, middle) = (PointerButton::Secondary, PointerButton::Middle);
        assert!(
            mouse
                .button(PointerPhase::Down, secondary, 0.0, 0.0, false)
                .is_some()
        );
        // Middle goes down under a capture: dropped, and its release must not spend
        // the secondary latch.
        assert_eq!(
            mouse.button(PointerPhase::Down, middle, 0.0, 0.0, true),
            None
        );
        assert_eq!(
            mouse.button(PointerPhase::Up, middle, 0.0, 0.0, false),
            None
        );
        assert!(
            mouse
                .button(PointerPhase::Up, secondary, 0.0, 0.0, false)
                .is_some()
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
    fn non_finite_scroll_is_dropped_without_moving_the_pointer() {
        let mut mouse = MousePointer::new();
        assert_eq!(mouse.scroll(0.0, 0.0, f64::NAN, 1.0), None);
        assert_eq!(mouse.position(), None, "a dropped scroll records nothing");
        mouse.hover(4.0, 5.0);
        assert_eq!(mouse.scroll(9.0, 9.0, 1.0, f64::INFINITY), None);
        assert_eq!(mouse.position(), Some(Point::new(4.0, 5.0)));
    }

    fn zoom_factor(event: Option<InputEvent>) -> f64 {
        match event {
            Some(InputEvent::Scale(scale)) => scale.scale_delta,
            other => panic!("expected a Scale, got {other:?}"),
        }
    }

    #[test]
    fn zoom_follows_the_desktop_wheel_curve() {
        let mut mouse = MousePointer::new();
        let zoom_in = zoom_factor(mouse.zoom(0.0, 0.0, 1.0));
        let zoom_out = zoom_factor(mouse.zoom(0.0, 0.0, -1.0));
        assert!(zoom_in > 1.0, "wheel up zooms in, got {zoom_in}");
        assert!(zoom_out < 1.0, "wheel down zooms out, got {zoom_out}");
        assert_eq!(zoom_in, 0.1_f64.exp());
        assert_eq!(zoom_out, (-0.1_f64).exp());
        assert_eq!(zoom_factor(mouse.zoom(0.0, 0.0, 2.5)), 0.25_f64.exp());
    }

    #[test]
    fn zoom_is_an_update_focused_at_the_pointer() {
        let mut mouse = MousePointer::new();
        assert_eq!(
            mouse.zoom(10.0, 20.0, 1.0),
            Some(InputEvent::Scale(ScaleEvent {
                phase: ScalePhase::Update,
                scale_delta: 0.1_f64.exp(),
                focal: Point::new(10.0, 20.0),
                velocity: 0.0,
                rotation_delta: 0.0,
            }))
        );
        assert_eq!(mouse.position(), Some(Point::new(10.0, 20.0)));
    }

    #[test]
    fn zoom_without_a_usable_step_is_dropped_without_moving_the_pointer() {
        let mut mouse = MousePointer::new();
        mouse.hover(4.0, 5.0);
        for steps in [
            0.0,
            -0.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            1e9,
            -1e9,
        ] {
            assert_eq!(mouse.zoom(9.0, 9.0, steps), None, "{steps}");
        }
        assert_eq!(mouse.position(), Some(Point::new(4.0, 5.0)));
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

    #[test]
    fn cancel_held_is_empty_when_nothing_is_held() {
        let mut mouse = MousePointer::new();
        assert!(mouse.cancel_held().is_empty(), "nothing ever pressed");
        mouse.hover(1.0, 1.0);
        let primary = PointerButton::Primary;
        mouse.button(PointerPhase::Down, primary, 1.0, 1.0, false);
        mouse.button(PointerPhase::Up, primary, 1.0, 1.0, true);
        let secondary = PointerButton::Secondary;
        mouse.button(PointerPhase::Down, secondary, 1.0, 1.0, false);
        mouse.button(PointerPhase::Cancel, secondary, 1.0, 1.0, false);
        // A secondary Down dropped under a capture was never seen by the tree.
        mouse.button(PointerPhase::Down, secondary, 1.0, 1.0, true);
        assert!(mouse.cancel_held().is_empty(), "every press already ended");
    }

    #[test]
    fn cancel_held_cancels_each_held_button_once_and_clears_the_state() {
        let mut mouse = MousePointer::new();
        let (primary, middle) = (PointerButton::Primary, PointerButton::Middle);
        assert!(
            mouse
                .button(PointerPhase::Down, primary, 2.0, 3.0, false)
                .is_some()
        );
        assert!(
            mouse
                .button(PointerPhase::Down, middle, 4.0, 5.0, false)
                .is_some()
        );
        mouse.hover(6.0, 7.0);
        assert_eq!(
            mouse.cancel_held(),
            vec![
                pointer(PointerPhase::Cancel, Point::new(6.0, 7.0), primary),
                pointer(PointerPhase::Cancel, Point::new(6.0, 7.0), middle),
            ],
            "primary first, at the last known position"
        );
        assert!(
            mouse.cancel_held().is_empty(),
            "each button is cancelled once"
        );
        // The platform's own late cancel finds the latch spent; the primary still dispatches
        // (it always does) but the root holds no capture for it to end.
        assert_eq!(
            mouse.button(PointerPhase::Cancel, middle, 6.0, 7.0, false),
            None
        );
        // A fresh press after the surface returns starts from a clear state.
        assert!(
            mouse
                .button(PointerPhase::Down, middle, 1.0, 1.0, false)
                .is_some()
        );
        assert_eq!(
            mouse.cancel_held(),
            vec![pointer(PointerPhase::Cancel, Point::new(1.0, 1.0), middle)]
        );
    }

    #[test]
    fn cancel_held_after_left_cancels_at_the_origin() {
        let mut mouse = MousePointer::new();
        let secondary = PointerButton::Secondary;
        assert!(
            mouse
                .button(PointerPhase::Down, secondary, 2.0, 2.0, false)
                .is_some()
        );
        mouse.left();
        assert_eq!(
            mouse.cancel_held(),
            vec![pointer(PointerPhase::Cancel, Point::ORIGIN, secondary)]
        );
    }

    /// A pressable leaf: captures on `Down`, clicks on an `Up` of its own press, and forgets
    /// the press on `Cancel`, the way a button's press tracking does.
    struct PressProbe(Rc<Cell<u32>>, bool);
    impl Widget for PressProbe {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(50.0, 50.0))
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            let InputEvent::Pointer(p) = event else {
                return EventResult::Ignored;
            };
            match p.phase {
                PointerPhase::Down => {
                    ctx.capture_pointer();
                    self.1 = true;
                }
                PointerPhase::Up if std::mem::take(&mut self.1) => self.0.set(self.0.get() + 1),
                PointerPhase::Cancel => self.1 = false,
                _ => return EventResult::Ignored,
            }
            EventResult::Handled
        }
    }

    struct PressProbeView(Rc<Cell<u32>>);
    impl View<()> for PressProbeView {
        type Element = PressProbe;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> PressProbe {
            PressProbe(self.0.clone(), false)
        }
        fn rebuild(&self, _: &Self, _: &mut PressProbe, _: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    /// Drive `mouse`'s `Down` then `end` at the probe through a real `RenderRoot`; returns the
    /// clicks and whether the capture outlived `end`.
    fn press_then(end: PointerPhase) -> (u32, bool) {
        let clicks = Rc::new(Cell::new(0));
        let seen = clicks.clone();
        let mut app = new_boxed_app_with(|| (), move |_: &mut ()| PressProbeView(seen.clone()));
        app.rebuild();
        app.layout(Size::new(100.0, 100.0), &mut () as &mut dyn std::any::Any);
        let mut scene = frust_scene::Scene::new();
        app.paint(
            &mut frust_scene::SceneBuilder::new(&mut scene),
            FrameTime::ZERO,
        );
        let mut mouse = MousePointer::new();
        let primary = PointerButton::Primary;
        let down = mouse.button(
            PointerPhase::Down,
            primary,
            10.0,
            10.0,
            app.is_pointer_captured(),
        );
        app.event(&down.expect("primary always dispatches"));
        assert!(app.is_pointer_captured(), "the press captured the pointer");
        let end = mouse.button(end, primary, 10.0, 10.0, app.is_pointer_captured());
        app.event(&end.expect("primary always dispatches"));
        (clicks.get(), app.is_pointer_captured())
    }

    #[test]
    fn cancel_held_ends_a_live_press_capture_without_a_click() {
        let clicks = Rc::new(Cell::new(0));
        let seen = clicks.clone();
        let mut app = new_boxed_app_with(|| (), move |_: &mut ()| PressProbeView(seen.clone()));
        app.rebuild();
        app.layout(Size::new(100.0, 100.0), &mut () as &mut dyn std::any::Any);
        let mut scene = frust_scene::Scene::new();
        app.paint(
            &mut frust_scene::SceneBuilder::new(&mut scene),
            FrameTime::ZERO,
        );
        let mut mouse = MousePointer::new();
        let down = mouse.button(
            PointerPhase::Down,
            PointerButton::Primary,
            10.0,
            10.0,
            false,
        );
        app.event(&down.expect("primary always dispatches"));
        assert!(app.is_pointer_captured());
        for event in mouse.cancel_held() {
            app.event(&event);
        }
        assert!(
            !app.is_pointer_captured(),
            "the surface loss ended the capture"
        );
        assert_eq!(clicks.get(), 0, "and never clicked");
    }

    #[test]
    fn a_cancelled_mouse_press_ends_capture_without_a_click() {
        assert_eq!(
            press_then(PointerPhase::Up),
            (1, false),
            "the control: Up clicks"
        );
        assert_eq!(press_then(PointerPhase::Cancel), (0, false));
    }
}
