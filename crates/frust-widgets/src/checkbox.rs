//! The `Checkbox` interactive widget: a labelled box that reports a
//! requested toggle but is **not** its own source of truth.
//!
//! [`checkbox`] produces a [`CheckboxView`] carrying the current `checked` value,
//! a label, and an `on_toggle` closure. On release inside its bounds it fires
//! `on_toggle(state, !checked)` — it does **not** flip its own `checked` field.
//! The app mutates its state in the callback and the next rebuild feeds the new
//! value back in (the masonry rule: application state is the source of truth).
//!
//! A checkbox is a Tab stop; while focused, a bare Space or Enter requests the toggle exactly as
//! a click does. A primary mouse press also takes focus, so the next Tab continues from here; a touch tap never
//! claims it.
//!
//! # Label type and box size
//!
//! Under a theme the label takes size, weight, tracking, line height and family from the type
//! scale's `body_medium` slot, and [`CheckboxView::label_style`] replaces that with an explicit
//! style. With no theme the label is shaped in `TextStyle::default()`. The box is 20 logical px
//! square unless [`CheckboxView::box_size`] says otherwise; its corner radius and check mark
//! scale with it.

use std::rc::Rc;

use frust_core::accesskit::{Action, Role, Toggled};
use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, PointerPhase, SemanticsCtx, View, Widget, any,
};
use frust_text::TextStyle;
use frust_theme::Theme;
use kurbo::{Point, Size};
use peniko::Color;

use crate::authoring::presses;
use crate::shortcuts::{activation, press_claims_focus};
use crate::text;
use crate::text::ThemeTextType;

/// Default side length of the check box, in logical px. [`RADIUS`], [`CHECK_WIDTH`] and the
/// check-mark points are stated for this side and scale with [`CheckboxView::box_size`].
const BOX: f64 = 20.0;
/// Gap between the box and its label, in logical px.
const GAP: f64 = 8.0;
/// Corner radius of the box.
const RADIUS: f64 = 4.0;
/// Stroke width of the check mark.
const CHECK_WIDTH: f64 = 2.5;
/// Unchecked box fill (unthemed fallback; a theme resolves this from
/// `colors.outline`).
const FILL_OFF: Color = Color::from_rgb8(0xE5, 0xE7, 0xEB);
/// Checked box fill (unthemed fallback; a theme resolves this from
/// `colors.primary`).
const FILL_ON: Color = Color::from_rgb8(0x3B, 0x82, 0xF6);
/// Check-mark stroke color (unthemed fallback; a theme resolves this from
/// `colors.on_primary`).
const CHECK: Color = Color::from_rgb8(0xFF, 0xFF, 0xFF);

/// The resolved checkbox paint colors: `(off_fill, on_fill, check)`. Themed:
/// `outline`/`primary`/`on_primary`. Unthemed: the [`FILL_OFF`]/[`FILL_ON`]/
/// [`CHECK`] constants exactly, so a pre-theme app renders unchanged.
fn resolve_colors(theme: Option<&Theme>) -> (Color, Color, Color) {
    match theme {
        Some(theme) => {
            let scheme = theme.scheme();
            (scheme.outline, scheme.primary, scheme.on_primary)
        }
        None => (FILL_OFF, FILL_ON, CHECK),
    }
}

/// Build the type-erased label view: shaped in `label_style` when given, else in the theme's
/// `body_medium` slot. Shared by build/rebuild/teardown so the label stays consistent across the
/// child's whole lifecycle.
fn label_view<State: 'static>(
    label: String,
    label_style: Option<&TextStyle>,
) -> frust_core::AnyView<State> {
    let view = text(label);
    any::<State, _>(match label_style {
        Some(explicit) => view.style_keeping_role_color(explicit.clone()),
        None => view.themed_type(ThemeTextType::BodyMedium),
    })
}

/// A view-held, typed toggle callback (erased on build).
type OnToggle<State> = Rc<dyn Fn(&mut State, bool)>;

/// A declarative checkbox. See the [module docs](self).
pub struct CheckboxView<State: 'static> {
    checked: bool,
    label: String,
    on_toggle: OnToggle<State>,
    /// `None` = the theme's `body_medium` slot.
    label_style: Option<TextStyle>,
    box_size: f64,
}

/// Create a checkbox reflecting `checked`, labelled `label`, that fires
/// `on_toggle(state, !checked)` on release inside its bounds.
pub fn checkbox<State: 'static, F: Fn(&mut State, bool) + 'static>(
    checked: bool,
    label: impl Into<String>,
    on_toggle: F,
) -> CheckboxView<State> {
    CheckboxView {
        checked,
        label: label.into(),
        on_toggle: Rc::new(on_toggle),
        label_style: None,
        box_size: BOX,
    }
}

/// PascalCase alias for [`checkbox`].
#[allow(non_snake_case)]
pub fn Checkbox<State: 'static, F: Fn(&mut State, bool) + 'static>(
    checked: bool,
    label: impl Into<String>,
    on_toggle: F,
) -> CheckboxView<State> {
    checkbox(checked, label, on_toggle)
}

impl<State: 'static> CheckboxView<State> {
    /// Shape the label in `style` instead of the theme's `body_medium` slot. The whole style is
    /// taken as written, so the theme's family and text scale do not apply to it.
    ///
    /// The exception is the color: a style still carrying [`TextStyle::default`]'s color (opaque
    /// black) leaves the ink to the theme's `on_surface`; any other color wins. With no theme
    /// the style's color is used.
    pub fn label_style(mut self, style: TextStyle) -> Self {
        self.label_style = Some(style);
        self
    }

    /// Make the box `size` logical px square (default 20). The corner radius, the check mark and
    /// the focus ring follow it, and the row is at least this tall. A non-finite or non-positive
    /// `size` keeps the default.
    pub fn box_size(mut self, size: f64) -> Self {
        self.box_size = if size.is_finite() && size > 0.0 {
            size
        } else {
            BOX
        };
        self
    }

    /// This view's label child — see [`label_view`].
    fn label_child(&self) -> frust_core::AnyView<State> {
        label_view(self.label.clone(), self.label_style.as_ref())
    }
}

/// The retained widget for a [`CheckboxView`].
pub struct CheckboxWidget {
    checked: bool,
    label: ChildPod,
    /// The label text, retained for the semantics node's accessible name (a
    /// checkbox is a single a11y node reading its name from here rather than
    /// recursing into the inner `TextWidget`).
    label_text: String,
    /// The pressed *visual* state; follows the cursor in/out while captured.
    pressed: bool,
    /// Armed by a `Down` (alongside `capture_pointer`), cleared on `Up`/`Cancel`.
    /// Gates all `Move`/`Up` handling so a hover `Move` never latches `pressed`
    /// or fires `on_toggle` without a preceding press.
    captured: bool,
    on_toggle: crate::authoring::ErasedArgCallback<bool>,
    /// Side length of the box, in logical px.
    box_size: f64,
}

fn inside(pos: Point, size: Size) -> bool {
    pos.x >= 0.0 && pos.y >= 0.0 && pos.x < size.width && pos.y < size.height
}

impl<State: 'static> View<State> for CheckboxView<State> {
    type Element = CheckboxWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> CheckboxWidget {
        let label_view = self.label_child();
        CheckboxWidget {
            checked: self.checked,
            label: crate::authoring::build_child(&label_view, ctx),
            label_text: self.label.clone(),
            pressed: false,
            captured: false,
            on_toggle: crate::authoring::erase_callback_arg(&self.on_toggle),
            box_size: self.box_size,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut CheckboxWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.on_toggle = crate::authoring::erase_callback_arg(&self.on_toggle);
        let mut flags = ChangeFlags::NONE;
        if prev.checked != self.checked {
            // The app is the source of truth: adopt the new value on rebuild.
            element.checked = self.checked;
            flags |= ChangeFlags::PAINT;
        }
        if prev.label != self.label || prev.label_style != self.label_style {
            element.label_text = self.label.clone();
            let prev_view = prev.label_child();
            let next_view = self.label_child();
            flags |=
                crate::authoring::rebuild_child(&prev_view, &next_view, &mut element.label, ctx);
        }
        if prev.box_size != self.box_size {
            element.box_size = self.box_size;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut CheckboxWidget, ctx: &mut BuildCtx<'_>) {
        let label_view = self.label_child();
        crate::authoring::teardown_child(&label_view, &mut element.label, ctx);
    }
}

impl Widget for CheckboxWidget {
    fn baseline(&self) -> Option<f64> {
        if self.label_text.is_empty() {
            None
        } else {
            self.label.baseline_in_parent()
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let side = self.box_size;
        let label_max = Size::new((bc.max().width - side - GAP).max(0.0), bc.max().height);
        let label_size = self
            .label
            .layout_child(ctx, &BoxConstraints::loose(label_max));
        // An empty label contributes no height: its line height comes from
        // the host's UI font, which would otherwise grow the row per platform.
        let label_height = if self.label_text.is_empty() {
            0.0
        } else {
            label_size.height
        };
        let height = label_height.max(side);
        // Vertically centre the label against the box.
        self.label
            .set_origin(Point::new(side + GAP, (height - label_height) / 2.0));
        bc.constrain(Size::new(side + GAP + label_size.width, height))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let (off_fill, on_fill, check) = resolve_colors(Theme::from_paint_ctx(ctx));
        let side = self.box_size;
        // Exactly 1.0 at the default side.
        let scale = side / BOX;
        let radius = RADIUS * scale;
        let box_y = ctx.origin().y + (ctx.size().height - side) / 2.0;
        let box_origin = Point::new(ctx.origin().x, box_y);
        let fill = if self.checked { on_fill } else { off_fill };
        scene.fill_rounded_rect(box_origin, Size::new(side, side), radius, fill);
        if self.checked {
            // A two-segment check mark within the box.
            let p0 = Point::new(box_origin.x + side * 0.24, box_origin.y + side * 0.52);
            let p1 = Point::new(box_origin.x + side * 0.42, box_origin.y + side * 0.70);
            let p2 = Point::new(box_origin.x + side * 0.76, box_origin.y + side * 0.30);
            scene.stroke_line(p0, p1, CHECK_WIDTH * scale, check);
            scene.stroke_line(p1, p2, CHECK_WIDTH * scale, check);
        }
        crate::focus_ring::paint(ctx, scene, box_origin, Size::new(side, side), radius);
        self.label.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // A routed accessibility Click aimed at this checkbox's own node requests the toggle
        // directly, so no tap is synthesized and a float over the checkbox is irrelevant.
        if let InputEvent::Semantics(routed) = event {
            if ctx.semantics_slot() == Some(0) && routed.action == Action::Click {
                (self.on_toggle)(ctx, !self.checked);
                ctx.request_redraw();
                return EventResult::Handled;
            }
            return EventResult::Ignored;
        }
        if activation(ctx, event) {
            (self.on_toggle)(ctx, !self.checked);
            ctx.request_redraw();
            return EventResult::Handled;
        }
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        match p.phase {
            PointerPhase::Down => {
                if !presses(p) {
                    return EventResult::Ignored;
                }
                if press_claims_focus(ctx) {
                    ctx.request_focus();
                }
                self.pressed = true;
                self.captured = true;
                ctx.capture_pointer();
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Move => {
                // Only a press we armed on `Down` tracks the cursor; a hover
                // `Move` (no prior press) is not ours.
                if !self.captured {
                    return EventResult::Ignored;
                }
                self.pressed = inside(p.position, ctx.size());
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Up => {
                if !self.captured {
                    return EventResult::Ignored;
                }
                if inside(p.position, ctx.size()) {
                    // Report the *requested* value; never self-toggle.
                    let requested = !self.checked;
                    (self.on_toggle)(ctx, requested);
                }
                self.pressed = false;
                self.captured = false;
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                if !self.captured {
                    return EventResult::Ignored;
                }
                self.pressed = false;
                self.captured = false;
                ctx.request_redraw();
                EventResult::Handled
            }
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // A single CheckBox node carrying its toggle state and label; it fires a
        // Click to toggle.
        let id = ctx.push_node(Role::CheckBox, |node| {
            node.set_label(self.label_text.as_str());
            node.set_toggled(Toggled::from(self.checked));
            node.add_action(Action::Click);
        });
        if ctx.has_focus() {
            ctx.set_focused(id);
        }
    }

    /// Always a Tab stop; a primary mouse press also takes focus (see the module docs).
    fn is_focusable(&self) -> bool {
        true
    }

    crate::authoring::visit_children!(label);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::any::Any;

    #[derive(Default)]
    struct ToggleState {
        last: Option<bool>,
        toggles: u32,
    }

    fn widget(checked: bool) -> CheckboxWidget {
        let view = checkbox::<ToggleState, _>(checked, "on", |s: &mut ToggleState, v: bool| {
            s.last = Some(v);
            s.toggles += 1;
        });
        let mut counter = 0u64;
        View::<ToggleState>::build(&view, &mut BuildCtx::new(&mut counter))
    }

    fn ev(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: Point::new(x, y),
            button: frust_core::PointerButton::Primary,
        })
    }

    /// The same event on the secondary (right) button.
    fn secondary_ev(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: Point::new(x, y),
            button: frust_core::PointerButton::Secondary,
        })
    }

    fn dispatch(w: &mut CheckboxWidget, state: &mut ToggleState, event: &InputEvent) {
        let state_any: &mut dyn Any = state;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(120.0, 24.0));
        w.event(&mut ctx, event);
    }

    #[test]
    fn an_empty_label_checkbox_is_exactly_box_tall() {
        let view = checkbox::<ToggleState, _>(false, "", |_: &mut ToggleState, _| {});
        let mut counter = 0u64;
        let mut w = View::<ToggleState>::build(&view, &mut BuildCtx::new(&mut counter));
        let mut text_ctx = frust_text::TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut text_ctx);
        let size = w.layout(&mut lctx, &BoxConstraints::loose(Size::new(200.0, 200.0)));
        assert_eq!(size.height, BOX);
    }

    #[test]
    fn a_secondary_press_never_captures_or_toggles() {
        let mut w = widget(false);
        let mut state = ToggleState::default();
        dispatch(
            &mut w,
            &mut state,
            &secondary_ev(PointerPhase::Down, 5.0, 12.0),
        );
        assert!(!w.pressed);
        assert!(!w.captured, "no capture for the shell to get stuck on");
        dispatch(
            &mut w,
            &mut state,
            &secondary_ev(PointerPhase::Up, 5.0, 12.0),
        );
        assert_eq!(state.toggles, 0);

        // The primary gesture still toggles.
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 5.0, 12.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 5.0, 12.0));
        assert_eq!(state.toggles, 1);
    }

    #[test]
    fn unchecked_fires_true_and_does_not_self_toggle() {
        let mut w = widget(false);
        let mut state = ToggleState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 5.0, 12.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 5.0, 12.0));
        assert_eq!(state.last, Some(true));
        assert_eq!(state.toggles, 1);
        assert!(!w.checked, "checkbox must not mutate its own checked flag");
    }

    #[test]
    fn checked_fires_false() {
        let mut w = widget(true);
        let mut state = ToggleState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 5.0, 12.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 5.0, 12.0));
        assert_eq!(state.last, Some(false));
        assert!(w.checked, "still checked until the app rebuilds it");
    }

    #[test]
    fn up_outside_does_not_fire() {
        let mut w = widget(false);
        let mut state = ToggleState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 5.0, 12.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Move, 500.0, 12.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 500.0, 12.0));
        assert_eq!(state.toggles, 0);
    }

    #[test]
    fn hover_move_without_down_is_ignored_noop() {
        let mut w = widget(false);
        let mut state = ToggleState::default();
        let state_any: &mut dyn Any = &mut state;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(120.0, 24.0));
        let result = w.event(&mut ctx, &ev(PointerPhase::Move, 5.0, 12.0));
        assert!(matches!(result, EventResult::Ignored));
        assert!(!w.pressed, "hover must not press");
        assert!(!ctx.needs_redraw(), "hover must not request a redraw");
        assert_eq!(state.toggles, 0);
    }

    #[test]
    fn up_without_down_does_not_fire() {
        let mut w = widget(false);
        let mut state = ToggleState::default();
        let state_any: &mut dyn Any = &mut state;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(120.0, 24.0));
        let result = w.event(&mut ctx, &ev(PointerPhase::Up, 5.0, 12.0));
        assert!(matches!(result, EventResult::Ignored));
        assert_eq!(state.toggles, 0);
    }

    #[test]
    fn cancel_clears_armed_state() {
        let mut w = widget(false);
        let mut state = ToggleState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 5.0, 12.0));
        assert!(w.captured);
        dispatch(&mut w, &mut state, &ev(PointerPhase::Cancel, 5.0, 12.0));
        assert!(!w.captured, "Cancel disarms the press");
        // A follow-up hover Up must not fire.
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 5.0, 12.0));
        assert_eq!(state.toggles, 0);
    }

    /// A routed accessibility action aimed at `slot`, dispatched to `w`; returns the result and
    /// whether the checkbox asked for a redraw.
    fn routed(
        w: &mut CheckboxWidget,
        state: &mut ToggleState,
        slot: u16,
        action: Action,
    ) -> (EventResult, bool) {
        let event = InputEvent::Semantics(frust_core::SemanticsAction {
            target: frust_core::accesskit::NodeId(0),
            action,
            data: None,
        });
        let state_any: &mut dyn Any = state;
        let mut ctx =
            EventCtx::new(state_any, Point::ZERO, Size::new(120.0, 24.0)).with_semantics_slot(slot);
        let result = w.event(&mut ctx, &event);
        (result, ctx.needs_redraw())
    }

    #[test]
    fn a_routed_click_requests_the_toggle_once_without_a_press() {
        let mut w = widget(false);
        let mut state = ToggleState::default();
        let (result, redraw) = routed(&mut w, &mut state, 0, Action::Click);
        assert!(matches!(result, EventResult::Handled));
        assert!(redraw);
        assert_eq!((state.last, state.toggles), (Some(true), 1));
        assert!(!w.checked, "the checkbox still never toggles itself");
        assert!(
            !w.pressed && !w.captured,
            "no pointer press was synthesized"
        );

        let mut w = widget(true);
        let mut state = ToggleState::default();
        routed(&mut w, &mut state, 0, Action::Click);
        assert_eq!((state.last, state.toggles), (Some(false), 1));
    }

    #[test]
    fn a_routed_click_aimed_at_another_node_or_action_does_not_toggle() {
        let mut w = widget(false);
        let mut state = ToggleState::default();
        let (result, _) = routed(&mut w, &mut state, 1, Action::Click);
        assert!(matches!(result, EventResult::Ignored));
        let (result, _) = routed(&mut w, &mut state, 0, Action::Focus);
        assert!(matches!(result, EventResult::Ignored));
        assert_eq!(state.toggles, 0);
    }

    /// A float covering the checkbox takes a tap at the checkbox's centre, which is what an
    /// accessibility Click used to become; answered at the checkbox's own node, it no longer is.
    #[test]
    fn a_routed_click_toggles_a_checkbox_a_float_covers_and_never_presses_the_float() {
        use crate::overlay::{OverlayAlign, OverlayPlacement, OverlaySide, overlay_portal};
        use frust_core::{DiscardScene, FrameTime, RenderRoot};

        #[derive(Default)]
        struct App {
            toggles: u32,
            covers: u32,
        }

        let mut logic = |_: &mut App| {
            // A zero-height anchor at the top whose float, flush below it, is a 200x100 button
            // laid over the checkbox that follows the anchor in the column.
            let cover = crate::SizedBox(Some(200.0), Some(100.0))
                .child(crate::button("Cover", |s: &mut App| s.covers += 1));
            let portal = overlay_portal(crate::SizedBox::<App>(Some(200.0), Some(0.0)))
                .overlay(Some(cover))
                .placement(OverlayPlacement {
                    side: OverlaySide::Bottom,
                    align: OverlayAlign::Start,
                    offset: 0.0,
                    flip: false,
                    clamp: false,
                    padding: 0.0,
                });
            crate::column()
                .child(portal)
                .child(checkbox(false, "agree", |s: &mut App, _| s.toggles += 1))
        };
        let mut root: RenderRoot<App, crate::FlexView<App>> = RenderRoot::new();
        let mut state = App::default();
        let mut tcx = frust_text::TextContext::new();
        root.rebuild(&mut logic, &mut state);
        for _ in 0..2 {
            root.layout_with_text(Size::new(400.0, 400.0), &mut tcx as &mut dyn Any);
            root.paint(&mut DiscardScene, FrameTime::ZERO);
        }
        let update = root.semantics();
        let (id, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::CheckBox)
            .expect("the checkbox is published");
        let id = *id;
        let bounds = node.bounds().expect("the checkbox node has bounds");
        let center = Point::new((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);

        // Fixture: a real tap at the checkbox's centre lands on the float's button.
        root.event(&mut state, &ev(PointerPhase::Down, center.x, center.y));
        root.event(&mut state, &ev(PointerPhase::Up, center.x, center.y));
        assert_eq!(
            (state.toggles, state.covers),
            (0, 1),
            "fixture: the float covers the checkbox's centre"
        );

        let outcome = root.perform_accessibility_action(&mut state, id, Action::Click);
        assert!(outcome.handled);
        assert_eq!(
            (state.toggles, state.covers),
            (1, 1),
            "the checkbox toggled once and the float's button was not pressed"
        );
    }

    /// Records the box fill (rounded rect) and check-stroke colors.
    #[derive(Default)]
    struct BoxRecorder {
        rrects: Vec<Color>,
        strokes: Vec<Color>,
    }

    impl PaintScene for BoxRecorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, _o: Point, _s: Size, _r: f64, color: Color) {
            self.rrects.push(color);
        }
        fn stroke_line(&mut self, _a: Point, _b: Point, _w: f64, color: Color) {
            self.strokes.push(color);
        }
    }

    fn paint_rec(w: &mut CheckboxWidget, theme: Option<&Theme>) -> BoxRecorder {
        let mut rec = BoxRecorder::default();
        let mut ctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, Size::new(120.0, 24.0)).with_theme(t),
            None => PaintCtx::new(Point::ZERO, Size::new(120.0, 24.0)),
        };
        w.paint(&mut ctx, &mut rec);
        rec
    }

    #[test]
    fn unthemed_paint_uses_fallback_constants() {
        let mut off = widget(false);
        assert_eq!(paint_rec(&mut off, None).rrects, vec![FILL_OFF]);
        let mut on = widget(true);
        let rec = paint_rec(&mut on, None);
        assert_eq!(rec.rrects, vec![FILL_ON]);
        assert_eq!(rec.strokes, vec![CHECK, CHECK]);
    }

    #[test]
    fn themed_paint_resolves_roles() {
        let theme = Theme::neutral();
        let scheme = theme.scheme();
        let mut off = widget(false);
        assert_eq!(
            paint_rec(&mut off, Some(&theme)).rrects,
            vec![scheme.outline],
            "unchecked box uses the outline role"
        );
        let mut on = widget(true);
        let rec = paint_rec(&mut on, Some(&theme));
        assert_eq!(rec.rrects, vec![scheme.primary], "checked box uses primary");
        assert_eq!(
            rec.strokes,
            vec![scheme.on_primary, scheme.on_primary],
            "check mark uses on_primary"
        );
    }

    #[test]
    fn rebuild_adopts_new_checked_value() {
        let mut counter = 0u64;
        let prev = checkbox::<ToggleState, _>(false, "on", |_s, _v| {});
        let mut w = View::<ToggleState>::build(&prev, &mut BuildCtx::new(&mut counter));
        assert!(!w.checked);
        let next = checkbox::<ToggleState, _>(true, "on", |_s, _v| {});
        let flags =
            View::<ToggleState>::rebuild(&next, &prev, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(w.checked);
        assert!(flags.needs_paint());
    }

    mod keyboard {
        use super::*;
        use frust_core::{DiscardScene, FrameTime, Key, KeyEvent, Modifiers, NamedKey, RenderRoot};

        fn key(key: Key) -> InputEvent {
            InputEvent::Key(KeyEvent {
                key,
                modifiers: Modifiers::default(),
                repeat: false,
            })
        }

        #[test]
        fn a_press_keeps_focus_so_the_next_tab_moves_to_the_next_stop() {
            let mut logic = |_: &mut ToggleState| {
                crate::column()
                    .child(checkbox(false, "a", |s: &mut ToggleState, _| {
                        s.toggles += 1
                    }))
                    .child(checkbox(false, "b", |s: &mut ToggleState, _| {
                        s.toggles += 10
                    }))
            };
            let mut root: RenderRoot<ToggleState, crate::FlexView<ToggleState>> = RenderRoot::new();
            let mut state = ToggleState::default();
            let mut tcx = frust_text::TextContext::new();
            root.rebuild(&mut logic, &mut state);
            root.layout_with_text(Size::new(200.0, 200.0), &mut tcx as &mut dyn Any);
            root.paint(&mut DiscardScene, FrameTime::ZERO);
            root.event(&mut state, &ev(PointerPhase::Down, 5.0, 10.0));
            root.event(&mut state, &ev(PointerPhase::Up, 5.0, 10.0));
            root.event(&mut state, &key(Key::Named(NamedKey::Tab)));
            root.event(&mut state, &key(Key::Character(" ".to_string())));
            assert_eq!(state.toggles, 11, "Tab went to the second checkbox");
        }

        #[test]
        fn a_touch_tap_toggles_without_claiming_focus() {
            let mut logic = |_: &mut ToggleState| {
                crate::column().child(checkbox(false, "a", |s: &mut ToggleState, _| {
                    s.toggles += 1
                }))
            };
            let mut root: RenderRoot<ToggleState, crate::FlexView<ToggleState>> = RenderRoot::new();
            let mut state = ToggleState::default();
            let mut tcx = frust_text::TextContext::new();
            root.rebuild(&mut logic, &mut state);
            root.layout_with_text(Size::new(200.0, 200.0), &mut tcx as &mut dyn Any);
            root.paint(&mut DiscardScene, FrameTime::ZERO);
            for phase in [PointerPhase::Down, PointerPhase::Up] {
                let InputEvent::Pointer(event) = ev(phase, 5.0, 10.0) else {
                    unreachable!()
                };
                let contact = InputEvent::PointerContact {
                    pointer_id: frust_core::event::PointerId::touch(0),
                    event,
                };
                root.event(&mut state, &contact);
            }
            assert_eq!(state.toggles, 1);
            assert!(!root.is_focus_active(), "a tap leaves focus alone");
        }

        #[test]
        fn tab_focuses_the_checkbox_then_space_or_enter_requests_the_toggle() {
            assert!(widget(false).is_focusable());
            let mut logic = |s: &mut ToggleState| {
                let checked = s.last.unwrap_or(false);
                crate::column().child(checkbox(checked, "on", |s: &mut ToggleState, v| {
                    s.last = Some(v);
                    s.toggles += 1;
                }))
            };
            let mut root: RenderRoot<ToggleState, crate::FlexView<ToggleState>> = RenderRoot::new();
            let mut state = ToggleState::default();
            let mut tcx = frust_text::TextContext::new();
            root.rebuild(&mut logic, &mut state);
            root.layout_with_text(Size::new(200.0, 200.0), &mut tcx as &mut dyn Any);
            root.paint(&mut DiscardScene, FrameTime::ZERO);
            root.event(&mut state, &key(Key::Character(" ".to_string())));
            assert_eq!(state.toggles, 0, "an unfocused checkbox takes no keys");
            root.event(&mut state, &ev(PointerPhase::Down, 5.0, 10.0));
            root.event(&mut state, &ev(PointerPhase::Up, 5.0, 10.0));
            assert_eq!(state.toggles, 1);
            assert!(root.is_focus_active(), "a click claims focus");
            root.rebuild(&mut logic, &mut state);

            root.event(&mut state, &key(Key::Named(NamedKey::Tab)));
            assert!(root.is_focus_active());
            assert!(
                root.event(&mut state, &key(Key::Character(" ".to_string())))
                    .handled
            );
            assert_eq!(
                (state.last, state.toggles),
                (Some(false), 2),
                "requests !checked"
            );
            root.rebuild(&mut logic, &mut state);
            root.event(&mut state, &key(Key::Named(NamedKey::Enter)));
            assert_eq!((state.last, state.toggles), (Some(true), 3));
        }
    }

    #[test]
    fn focus_is_published_in_semantics_after_tab_and_cleared_after_an_empty_tap() {
        crate::focus_test_support::assert_tab_focuses_and_empty_tap_clears(
            Role::CheckBox,
            |_: &mut ()| crate::column().child(checkbox(false, "agree", |_: &mut (), _| {})),
        );
    }

    #[test]
    fn keyboard_focus_draws_a_ring_that_a_press_does_not() {
        crate::focus_test_support::assert_ring_follows_keyboard_focus(|_: &mut ()| {
            crate::column()
                .child(checkbox(false, "agree", |_: &mut (), _| {}))
                .child(crate::text_input("", |_: &mut (), _| {}))
        });
    }

    fn laid_out(label: &str) -> CheckboxWidget {
        let view = checkbox::<ToggleState, _>(false, label.to_string(), |_, _| {});
        let mut counter = 0u64;
        let mut w = View::<ToggleState>::build(&view, &mut BuildCtx::new(&mut counter));
        let mut text_ctx = frust_text::TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut text_ctx);
        w.layout(&mut lctx, &BoxConstraints::loose(Size::new(200.0, 200.0)));
        w
    }

    #[test]
    fn baseline_is_the_label_baseline_when_the_label_is_non_empty() {
        let w = laid_out("Agree");
        let own = w.label.baseline().expect("the label reports a baseline");
        assert_eq!(w.baseline(), Some(own + w.label.origin().y));
    }

    #[test]
    fn baseline_is_none_for_an_empty_label() {
        let w = laid_out("");
        assert!(
            w.label.baseline().is_some(),
            "the empty label still lays out"
        );
        assert_eq!(w.baseline(), None);
    }

    /// The style the label was last shaped with.
    fn shaped_style(w: &mut CheckboxWidget) -> TextStyle {
        // The label is type-erased: the pod holds the boxed text widget.
        w.label
            .widget_mut()
            .downcast_mut::<Box<dyn Widget>>()
            .and_then(|boxed| boxed.downcast_mut::<crate::TextWidget>())
            .and_then(|text| text.laid_out_style())
            .expect("a laid-out text label")
            .clone()
    }

    /// `slot`'s five type properties on the default style, inked `color`.
    fn slot_style(slot: &TextStyle, color: Color) -> TextStyle {
        let mut style = TextStyle::default().with_color(color);
        style.size = slot.size;
        style.weight = slot.weight;
        style.letter_spacing = slot.letter_spacing;
        style.line_height = slot.line_height;
        style.family = slot.family.clone();
        style
    }

    /// A theme whose `body_medium` slot differs from the neutral one in every property.
    fn distinct_body_theme() -> Theme {
        let mut theme = Theme::neutral();
        let slot = &mut theme.type_scale.body_medium;
        slot.size = 27.0;
        slot.line_height = frust_text::LineHeight::Absolute(36.0);
        slot.letter_spacing = 3.0;
        slot.weight = frust_text::FontWeight::BOLD;
        slot.family = frust_text::FontFamily::named("monospace");
        theme
    }

    fn lay_out(w: &mut CheckboxWidget, theme: Option<&Theme>) -> Size {
        let mut tcx = frust_text::TextContext::new();
        let mut lctx =
            LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), theme.map(|t| t as &dyn Any));
        w.layout(&mut lctx, &BoxConstraints::loose(Size::new(300.0, 200.0)))
    }

    fn agree() -> CheckboxView<ToggleState> {
        checkbox(false, "agree", |_: &mut ToggleState, _| {})
    }

    fn built(view: &CheckboxView<ToggleState>) -> CheckboxWidget {
        View::<ToggleState>::build(view, &mut BuildCtx::new(&mut 0u64))
    }

    fn rebuild(
        w: &mut CheckboxWidget,
        prev: &CheckboxView<ToggleState>,
        next: &CheckboxView<ToggleState>,
    ) -> ChangeFlags {
        View::<ToggleState>::rebuild(next, prev, w, &mut BuildCtx::new(&mut 0u64))
    }

    /// Records the box, check mark and ring geometry.
    #[derive(Default)]
    struct GeometryRecorder {
        boxes: Vec<(Point, Size, f64)>,
        lines: Vec<(Point, Point, f64)>,
    }

    impl PaintScene for GeometryRecorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, origin: Point, size: Size, radius: f64, _c: Color) {
            self.boxes.push((origin, size, radius));
        }
        fn stroke_line(&mut self, a: Point, b: Point, width: f64, _c: Color) {
            self.lines.push((a, b, width));
        }
    }

    fn geometry(w: &mut CheckboxWidget, size: Size) -> GeometryRecorder {
        let mut rec = GeometryRecorder::default();
        w.paint(&mut PaintCtx::new(Point::ZERO, size), &mut rec);
        rec
    }

    #[test]
    fn themed_label_is_shaped_in_the_body_medium_slot() {
        for theme in [Theme::neutral(), distinct_body_theme()] {
            let mut w = built(&agree());
            lay_out(&mut w, Some(&theme));
            assert_eq!(
                shaped_style(&mut w),
                slot_style(&theme.type_scale.body_medium, theme.scheme().on_surface)
            );
        }
    }

    #[test]
    fn unthemed_label_keeps_the_default_text_style() {
        let mut w = built(&agree());
        lay_out(&mut w, None);
        assert_eq!(shaped_style(&mut w), TextStyle::default());
    }

    #[test]
    fn label_style_wins_over_the_type_slot() {
        let theme = distinct_body_theme();
        let style = TextStyle::default().with_size(11.0);
        let mut w = built(&agree().label_style(style.clone()));
        lay_out(&mut w, Some(&theme));
        assert_eq!(
            shaped_style(&mut w),
            style.with_color(theme.scheme().on_surface),
            "a default color leaves the themed ink"
        );

        let inked = TextStyle::new(11.0, Color::from_rgb8(1, 2, 3));
        let mut w = built(&agree().label_style(inked.clone()));
        lay_out(&mut w, Some(&theme));
        assert_eq!(shaped_style(&mut w), inked);
    }

    #[test]
    fn box_size_lays_out_and_paints_the_box_and_check_mark() {
        let view = checkbox::<ToggleState, _>(true, "", |_, _| {}).box_size(18.0);
        let mut w = built(&view);
        let size = lay_out(&mut w, None);
        assert_eq!(size.height, 18.0);
        assert_eq!(w.label.origin().x, 18.0 + GAP);
        let rec = geometry(&mut w, Size::new(size.width, 30.0));
        assert_eq!(
            rec.boxes,
            [(Point::new(0.0, 6.0), Size::new(18.0, 18.0), RADIUS * 0.9)]
        );
        assert_eq!(rec.lines.len(), 2);
        assert_eq!(rec.lines[0].0, Point::new(18.0 * 0.24, 6.0 + 18.0 * 0.52));
        assert_eq!(rec.lines[0].2, CHECK_WIDTH * 0.9);
    }

    #[test]
    fn the_default_box_keeps_its_geometry() {
        let mut w = built(&checkbox(true, "", |_: &mut ToggleState, _| {}));
        let rec = geometry(&mut w, Size::new(28.0, 20.0));
        assert_eq!(rec.boxes, [(Point::ZERO, Size::new(20.0, 20.0), 4.0)]);
        assert_eq!(rec.lines[0].2, 2.5);
    }

    #[test]
    fn an_unusable_box_size_keeps_the_default() {
        for bad in [0.0, -4.0, f64::NAN, f64::INFINITY] {
            assert_eq!(agree().box_size(bad).box_size, BOX, "{bad}");
        }
    }

    #[test]
    fn rebuild_reacts_to_label_style_and_box_size() {
        let theme = Theme::neutral();
        let style = TextStyle::default().with_size(30.0);

        let mut w = built(&agree());
        lay_out(&mut w, Some(&theme));
        let styled = agree().label_style(style.clone());
        assert!(rebuild(&mut w, &agree(), &styled).contains(ChangeFlags::LAYOUT));
        lay_out(&mut w, Some(&theme));
        assert_eq!(shaped_style(&mut w).size, style.size);
        assert!(rebuild(&mut w, &styled, &agree()).contains(ChangeFlags::LAYOUT));
        lay_out(&mut w, Some(&theme));
        assert_eq!(shaped_style(&mut w).size, theme.type_scale.body_medium.size);

        let flags = rebuild(&mut w, &agree(), &agree().box_size(18.0));
        assert!(flags.contains(ChangeFlags::LAYOUT) && flags.needs_paint());
        assert_eq!(w.box_size, 18.0);
    }
}
