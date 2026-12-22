//! The `Radio` interactive widget: a labelled circular indicator
//! that reports a requested selection but is **not** its own source of truth.
//!
//! [`radio`] produces a [`RadioView`] carrying the current `selected` value
//! and a label; [`RadioView::on_select`] attaches an `on_select(state)`
//! closure fired on release inside its bounds. Unlike [`crate::checkbox`]'s
//! `on_toggle`, `on_select` carries no value argument — a radio's release
//! always means "select me", and the app-level callback is the one that knows
//! *which* radio it is (e.g. `radio(freq == Daily, "Daily")
//! .on_select(|s| s.freq = Freq::Daily)`). The widget never flips its own
//! `selected` field; the app mutates its state in the callback and the next
//! rebuild feeds the confirmed selection back in (the masonry rule:
//! application state is the source of truth).
//!
//! A radio is a Tab stop; while focused, a bare Space or Enter fires `on_select` exactly as a
//! click does. A primary mouse press also takes focus, so the next Tab continues from here; a touch tap
//! never claims it. There
//! is no arrow-key movement within a group (there is no group widget, below).
//!
//! **Label type and indicator size.** Under a theme the label takes size, weight, tracking, line
//! height and family from the type scale's `body_medium` slot, and [`RadioView::label_style`]
//! replaces that with an explicit style. With no theme the label is shaped in
//! `TextStyle::default()`. The ring is 20 logical px across unless
//! [`RadioView::indicator_size`] says otherwise; its stroke and dot scale with it.
//!
//! **No group container in v1.** A radio group is app-level: a column of
//! [`radio`] views sharing one piece of app state that records which is
//! selected (see the module doc example above).
//! There is no `RadioGroup` widget here — compare
//! [`crate::material::button_group`], whose `Role::RadioGroup` semantics
//! container is a *different*, already-shipped single-select control.

use std::rc::Rc;

use frust_core::accesskit::{Action, Role};
use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, PointerPhase, SemanticsCtx, View, Widget, any,
};
use frust_scene::arc_path;
use frust_text::TextStyle;
use frust_theme::Theme;
use kurbo::{Point, Size};
use peniko::{Brush, Color};

use crate::authoring::presses;
use crate::shortcuts::{activation, press_claims_focus};
use crate::text;
use crate::text::ThemeTextType;

/// Default outer diameter of the radio ring, in logical px (matches
/// [`crate::checkbox`]'s default box side so a mixed column of checkboxes/radios
/// lines up). [`RING_STROKE`] and [`DOT_RADIUS`] are stated for this diameter
/// and scale with [`RadioView::indicator_size`].
const DIAMETER: f64 = 20.0;
/// Gap between the ring and its label, in logical px.
const GAP: f64 = 8.0;
/// Stroke width of the outer ring.
const RING_STROKE: f64 = 2.0;
/// Radius of the filled inner dot, painted only when selected.
const DOT_RADIUS: f64 = 5.0;
/// Unselected ring stroke color (unthemed fallback; a theme resolves this
/// from `colors.outline`).
const RING_OFF: Color = Color::from_rgb8(0xE5, 0xE7, 0xEB);
/// Selected ring stroke + inner dot fill color (unthemed fallback; a theme
/// resolves this from `colors.primary`). A filled dot inside a same-colored
/// ring is the correct M3 shape — the ring is stroked over a transparent
/// interior, not filled, so there is no primary-colored surface underneath
/// the dot that would call for an `on_primary`-contrast fill the way
/// [`crate::checkbox`]'s check mark needs one.
const RING_ON: Color = Color::from_rgb8(0x3B, 0x82, 0xF6);

/// The resolved radio ring/dot color for the given `selected` state. Themed:
/// `outline`/`primary`. Unthemed: [`RING_OFF`]/[`RING_ON`] exactly, so a
/// pre-theme app renders unchanged.
fn resolve_color(theme: Option<&Theme>, selected: bool) -> Color {
    match theme {
        Some(theme) => {
            let scheme = theme.scheme();
            if selected {
                scheme.primary
            } else {
                scheme.outline
            }
        }
        None => {
            if selected {
                RING_ON
            } else {
                RING_OFF
            }
        }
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

/// A view-held, typed select callback (erased on build).
type OnSelect<State> = Rc<dyn Fn(&mut State)>;

/// A declarative radio button. See the [module docs](self).
pub struct RadioView<State: 'static> {
    selected: bool,
    label: String,
    on_select: Option<OnSelect<State>>,
    /// `None` = the theme's `body_medium` slot.
    label_style: Option<TextStyle>,
    indicator_size: f64,
}

/// Create a radio reflecting `selected`, labelled `label`. Attach a callback
/// with [`RadioView::on_select`]; a radio with none is inert (still paints
/// and captures the press, but never fires) — the same optional-callback
/// shape a design system's own list-item row uses.
pub fn radio<State: 'static>(selected: bool, label: impl Into<String>) -> RadioView<State> {
    RadioView {
        selected,
        label: label.into(),
        on_select: None,
        label_style: None,
        indicator_size: DIAMETER,
    }
}

/// PascalCase alias for [`radio`].
#[allow(non_snake_case)]
pub fn Radio<State: 'static>(selected: bool, label: impl Into<String>) -> RadioView<State> {
    radio(selected, label)
}

impl<State: 'static> RadioView<State> {
    /// Fire `on_select(state)` on release inside this radio's bounds. Never
    /// self-mutates `selected` — see the [module docs](self).
    pub fn on_select<F: Fn(&mut State) + 'static>(mut self, on_select: F) -> Self {
        self.on_select = Some(Rc::new(on_select));
        self
    }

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

    /// Make the ring `size` logical px across (default 20). Its stroke, the selected dot and the
    /// focus ring follow it, and the row is at least this tall. A non-finite or non-positive
    /// `size` keeps the default.
    pub fn indicator_size(mut self, size: f64) -> Self {
        self.indicator_size = if size.is_finite() && size > 0.0 {
            size
        } else {
            DIAMETER
        };
        self
    }

    /// This view's label child — see [`label_view`].
    fn label_child(&self) -> frust_core::AnyView<State> {
        label_view(self.label.clone(), self.label_style.as_ref())
    }
}

/// The retained widget for a [`RadioView`].
pub struct RadioWidget {
    selected: bool,
    label: ChildPod,
    /// The label text, retained for the semantics node's accessible name (a
    /// radio is a single a11y node reading its name from here rather than
    /// recursing into the inner `TextWidget`).
    label_text: String,
    /// The pressed *visual* state; follows the cursor in/out while captured.
    pressed: bool,
    /// Armed by a `Down` (alongside `capture_pointer`), cleared on `Up`/`Cancel`.
    /// Gates all `Move`/`Up` handling so a hover `Move` never latches `pressed`
    /// or fires `on_select` without a preceding press.
    captured: bool,
    on_select: Option<crate::authoring::ErasedCallback>,
    /// Outer diameter of the ring, in logical px.
    indicator_size: f64,
}

fn inside(pos: Point, size: Size) -> bool {
    pos.x >= 0.0 && pos.y >= 0.0 && pos.x < size.width && pos.y < size.height
}

impl<State: 'static> View<State> for RadioView<State> {
    type Element = RadioWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> RadioWidget {
        let label_view = self.label_child();
        RadioWidget {
            selected: self.selected,
            label: crate::authoring::build_child(&label_view, ctx),
            label_text: self.label.clone(),
            pressed: false,
            captured: false,
            on_select: self
                .on_select
                .as_ref()
                .map(crate::authoring::erase_callback),
            indicator_size: self.indicator_size,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut RadioWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        // Closures are not comparable — always reinstall the adapter.
        element.on_select = self
            .on_select
            .as_ref()
            .map(crate::authoring::erase_callback);
        let mut flags = ChangeFlags::NONE;
        if prev.selected != self.selected {
            // The app is the source of truth: adopt the new value on rebuild.
            element.selected = self.selected;
            flags |= ChangeFlags::PAINT;
        }
        if prev.label != self.label || prev.label_style != self.label_style {
            element.label_text = self.label.clone();
            let prev_view = prev.label_child();
            let next_view = self.label_child();
            flags |=
                crate::authoring::rebuild_child(&prev_view, &next_view, &mut element.label, ctx);
        }
        if prev.indicator_size != self.indicator_size {
            element.indicator_size = self.indicator_size;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut RadioWidget, ctx: &mut BuildCtx<'_>) {
        let label_view = self.label_child();
        crate::authoring::teardown_child(&label_view, &mut element.label, ctx);
    }
}

impl Widget for RadioWidget {
    fn baseline(&self) -> Option<f64> {
        // An empty label shows no text, so it must not give the radio a baseline in a row.
        if self.label_text.is_empty() {
            None
        } else {
            self.label.baseline_in_parent()
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let diameter = self.indicator_size;
        let label_max = Size::new((bc.max().width - diameter - GAP).max(0.0), bc.max().height);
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
        let height = label_height.max(diameter);
        // Vertically centre the label against the ring.
        self.label
            .set_origin(Point::new(diameter + GAP, (height - label_height) / 2.0));
        bc.constrain(Size::new(diameter + GAP + label_size.width, height))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let color = resolve_color(Theme::from_paint_ctx(ctx), self.selected);
        let brush = Brush::Solid(color);
        let diameter = self.indicator_size;
        // Exactly 1.0 at the default diameter.
        let scale = diameter / DIAMETER;
        let stroke = RING_STROKE * scale;
        let center = Point::new(
            ctx.origin().x + diameter / 2.0,
            ctx.origin().y + ctx.size().height / 2.0,
        );
        let ring_radius = (diameter - stroke) / 2.0;
        let ring_path = arc_path(center, ring_radius, 0.0, std::f64::consts::TAU);
        scene.stroke_path(Point::ZERO, &ring_path, stroke, &brush);
        if self.selected {
            let dot_path = arc_path(center, DOT_RADIUS * scale, 0.0, std::f64::consts::TAU);
            scene.fill_path(Point::ZERO, &dot_path, &brush);
        }
        let box_origin = Point::new(
            ctx.origin().x,
            ctx.origin().y + (ctx.size().height - diameter) / 2.0,
        );
        crate::focus_ring::paint(
            ctx,
            scene,
            box_origin,
            Size::new(diameter, diameter),
            diameter / 2.0,
        );
        self.label.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // A routed accessibility Click aimed at this radio's own node requests the selection
        // directly, so no tap is synthesized and a float over the radio is irrelevant.
        if let InputEvent::Semantics(routed) = event {
            if ctx.semantics_slot() == Some(0)
                && routed.action == Action::Click
                && let Some(on_select) = self.on_select.as_mut()
            {
                (on_select)(ctx);
                ctx.request_redraw();
                return EventResult::Handled;
            }
            return EventResult::Ignored;
        }
        if activation(ctx, event) {
            if let Some(on_select) = self.on_select.as_mut() {
                (on_select)(ctx);
            }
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
                if inside(p.position, ctx.size())
                    && let Some(on_select) = self.on_select.as_mut()
                {
                    // Fire unconditionally: a release always requests
                    // "select me", never self-mutating `selected`.
                    (on_select)(ctx);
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
        // A single RadioButton node carrying its selected state and label; it
        // fires a Click to select, but only when there is a callback to run.
        let selectable = self.on_select.is_some();
        let id = ctx.push_node(Role::RadioButton, |node| {
            node.set_label(self.label_text.as_str());
            node.set_selected(self.selected);
            if selectable {
                node.add_action(Action::Click);
            }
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
    use frust_core::RenderRoot;
    use std::any::Any;

    #[derive(Default)]
    struct SelectState {
        selects: u32,
    }

    fn widget(selected: bool) -> RadioWidget {
        let view = radio::<SelectState>(selected, "daily").on_select(|s: &mut SelectState| {
            s.selects += 1;
        });
        let mut counter = 0u64;
        View::<SelectState>::build(&view, &mut BuildCtx::new(&mut counter))
    }

    fn ev(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: Point::new(x, y),
            button: frust_core::PointerButton::Primary,
        })
    }

    fn dispatch(w: &mut RadioWidget, state: &mut SelectState, event: &InputEvent) {
        let state_any: &mut dyn Any = state;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(120.0, 24.0));
        w.event(&mut ctx, event);
    }

    #[test]
    fn an_empty_label_radio_is_exactly_diameter_tall() {
        let view = radio::<SelectState>(false, "");
        let mut counter = 0u64;
        let mut w = View::<SelectState>::build(&view, &mut BuildCtx::new(&mut counter));
        let mut text_ctx = frust_text::TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut text_ctx);
        let size = w.layout(&mut lctx, &BoxConstraints::loose(Size::new(200.0, 200.0)));
        assert_eq!(size.height, DIAMETER);
    }

    #[test]
    fn unselected_fires_on_select_and_does_not_self_mutate() {
        let mut w = widget(false);
        let mut state = SelectState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 5.0, 12.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 5.0, 12.0));
        assert_eq!(state.selects, 1);
        assert!(!w.selected, "radio must not mutate its own selected flag");
    }

    #[test]
    fn already_selected_still_fires() {
        let mut w = widget(true);
        let mut state = SelectState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 5.0, 12.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 5.0, 12.0));
        assert_eq!(state.selects, 1);
        assert!(w.selected, "still selected until the app rebuilds it");
    }

    #[test]
    fn up_outside_does_not_fire() {
        let mut w = widget(false);
        let mut state = SelectState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 5.0, 12.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Move, 500.0, 12.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 500.0, 12.0));
        assert_eq!(state.selects, 0);
    }

    #[test]
    fn hover_move_without_down_is_ignored_noop() {
        let mut w = widget(false);
        let mut state = SelectState::default();
        let state_any: &mut dyn Any = &mut state;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(120.0, 24.0));
        let result = w.event(&mut ctx, &ev(PointerPhase::Move, 5.0, 12.0));
        assert!(matches!(result, EventResult::Ignored));
        assert!(!w.pressed, "hover must not press");
        assert!(!ctx.needs_redraw(), "hover must not request a redraw");
        assert_eq!(state.selects, 0);
    }

    #[test]
    fn up_without_down_does_not_fire() {
        let mut w = widget(false);
        let mut state = SelectState::default();
        let state_any: &mut dyn Any = &mut state;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(120.0, 24.0));
        let result = w.event(&mut ctx, &ev(PointerPhase::Up, 5.0, 12.0));
        assert!(matches!(result, EventResult::Ignored));
        assert_eq!(state.selects, 0);
    }

    #[test]
    fn cancel_clears_armed_state() {
        let mut w = widget(false);
        let mut state = SelectState::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 5.0, 12.0));
        assert!(w.captured);
        dispatch(&mut w, &mut state, &ev(PointerPhase::Cancel, 5.0, 12.0));
        assert!(!w.captured, "Cancel disarms the press");
        // A follow-up hover Up must not fire.
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 5.0, 12.0));
        assert_eq!(state.selects, 0);
    }

    /// A routed accessibility action aimed at `slot`, dispatched to `w`; returns the result and
    /// whether the radio asked for a redraw.
    fn routed(
        w: &mut RadioWidget,
        state: &mut SelectState,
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
    fn a_routed_click_selects_once_without_a_press() {
        let mut w = widget(false);
        let mut state = SelectState::default();
        let (result, redraw) = routed(&mut w, &mut state, 0, Action::Click);
        assert!(matches!(result, EventResult::Handled));
        assert!(redraw);
        assert_eq!(state.selects, 1);
        assert!(!w.selected, "the radio still never selects itself");
        assert!(
            !w.pressed && !w.captured,
            "no pointer press was synthesized"
        );
    }

    #[test]
    fn a_routed_click_aimed_at_another_node_or_action_does_not_select() {
        let mut w = widget(false);
        let mut state = SelectState::default();
        let (result, _) = routed(&mut w, &mut state, 1, Action::Click);
        assert!(matches!(result, EventResult::Ignored));
        let (result, _) = routed(&mut w, &mut state, 0, Action::Focus);
        assert!(matches!(result, EventResult::Ignored));
        assert_eq!(state.selects, 0);
    }

    #[test]
    fn a_radio_without_a_callback_advertises_no_click_and_ignores_a_routed_one() {
        fn logic(_s: &mut SelectState) -> RadioView<SelectState> {
            radio::<SelectState>(false, "daily")
        }
        let mut root: RenderRoot<SelectState, RadioView<SelectState>> = RenderRoot::new();
        let mut state = SelectState::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = frust_text::TextContext::new();
        root.layout_with_text(Size::new(200.0, 200.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::RadioButton)
            .expect("radio contributes a Role::RadioButton node");
        assert!(
            !node.supports_action(Action::Click),
            "no callback, no Click"
        );
        // Not advertised, so never routed: the tap fallback only presses and captures.
        assert_eq!(state.selects, 0);

        let mut view = radio::<SelectState>(false, "daily");
        let mut counter = 0u64;
        let mut w = View::<SelectState>::build(&view, &mut BuildCtx::new(&mut counter));
        let mut state = SelectState::default();
        let (result, _) = routed(&mut w, &mut state, 0, Action::Click);
        assert!(matches!(result, EventResult::Ignored));
        view = view.on_select(|s: &mut SelectState| s.selects += 1);
        let mut w = View::<SelectState>::build(&view, &mut BuildCtx::new(&mut counter));
        let (result, _) = routed(&mut w, &mut state, 0, Action::Click);
        assert!(matches!(result, EventResult::Handled));
    }

    /// A float covering the radio takes a tap at its centre, which is what an accessibility
    /// Click used to become; answered at the radio's own node, it no longer is.
    #[test]
    fn a_routed_click_selects_a_radio_a_float_covers_and_never_presses_the_float() {
        use crate::overlay::{OverlayAlign, OverlayPlacement, OverlaySide, overlay_portal};
        use frust_core::{DiscardScene, FrameTime};

        #[derive(Default)]
        struct App {
            selects: u32,
            covers: u32,
        }

        let mut logic = |_: &mut App| {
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
                .child(radio(false, "daily").on_select(|s: &mut App| s.selects += 1))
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
            .find(|(_, n)| n.role() == Role::RadioButton)
            .expect("the radio is published");
        let id = *id;
        let bounds = node.bounds().expect("the radio node has bounds");
        let center = Point::new((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);

        // Fixture: a real tap at the radio's centre lands on the float's button.
        root.event(&mut state, &ev(PointerPhase::Down, center.x, center.y));
        root.event(&mut state, &ev(PointerPhase::Up, center.x, center.y));
        assert_eq!(
            (state.selects, state.covers),
            (0, 1),
            "fixture: the float covers the radio's centre"
        );

        let outcome = root.perform_accessibility_action(&mut state, id, Action::Click);
        assert!(outcome.handled);
        assert_eq!(
            (state.selects, state.covers),
            (1, 1),
            "the radio selected once and the float's button was not pressed"
        );
    }

    /// Records the ring stroke and dot fill colors.
    #[derive(Default)]
    struct RingRecorder {
        strokes: Vec<Color>,
        fills: Vec<Color>,
    }

    impl PaintScene for RingRecorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn stroke_path(&mut self, _o: Point, _path: &kurbo::BezPath, _width: f64, brush: &Brush) {
            if let Brush::Solid(c) = brush {
                self.strokes.push(*c);
            }
        }
        fn fill_path(&mut self, _o: Point, _path: &kurbo::BezPath, brush: &Brush) {
            if let Brush::Solid(c) = brush {
                self.fills.push(*c);
            }
        }
    }

    fn paint_rec(w: &mut RadioWidget, theme: Option<&Theme>) -> RingRecorder {
        let mut rec = RingRecorder::default();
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
        let rec = paint_rec(&mut off, None);
        assert_eq!(rec.strokes, vec![RING_OFF]);
        assert!(rec.fills.is_empty(), "unselected radio paints no dot");
        let mut on = widget(true);
        let rec = paint_rec(&mut on, None);
        assert_eq!(rec.strokes, vec![RING_ON]);
        assert_eq!(rec.fills, vec![RING_ON]);
    }

    #[test]
    fn themed_paint_resolves_roles() {
        let theme = Theme::neutral();
        let scheme = theme.scheme();
        let mut off = widget(false);
        assert_eq!(
            paint_rec(&mut off, Some(&theme)).strokes,
            vec![scheme.outline],
            "unselected ring uses the outline role"
        );
        let mut on = widget(true);
        let rec = paint_rec(&mut on, Some(&theme));
        assert_eq!(
            rec.strokes,
            vec![scheme.primary],
            "selected ring uses primary"
        );
        assert_eq!(rec.fills, vec![scheme.primary], "dot uses primary");
    }

    #[test]
    fn rebuild_adopts_new_selected_value() {
        let mut counter = 0u64;
        let prev = radio::<SelectState>(false, "daily");
        let mut w = View::<SelectState>::build(&prev, &mut BuildCtx::new(&mut counter));
        assert!(!w.selected);
        let next = radio::<SelectState>(true, "daily");
        let flags =
            View::<SelectState>::rebuild(&next, &prev, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(w.selected);
        assert!(flags.needs_paint());
    }

    #[test]
    fn semantics_reports_role_label_selected_and_bounds() {
        fn logic(_s: &mut ()) -> RadioView<()> {
            radio::<()>(true, "daily")
        }
        let mut root: frust_core::RenderRoot<(), RadioView<()>> = frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = frust_text::TextContext::new();
        root.layout_with_text(Size::new(200.0, 200.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::RadioButton)
            .expect("radio contributes a Role::RadioButton node");
        assert_eq!(node.label(), Some("daily"));
        assert_eq!(node.is_selected(), Some(true));
        let bounds = node.bounds().expect("radio node has bounds");
        assert_eq!((bounds.x0, bounds.y0), (0.0, 0.0));
    }

    mod keyboard {
        use super::*;
        use frust_core::{
            DiscardScene, FrameTime, Key, KeyEvent, Modifiers, NamedKey, PointerButton,
            PointerEvent, RenderRoot,
        };

        fn key(key: Key, repeat: bool) -> InputEvent {
            InputEvent::Key(KeyEvent {
                key,
                modifiers: Modifiers::default(),
                repeat,
            })
        }

        fn pointer(phase: PointerPhase) -> InputEvent {
            InputEvent::Pointer(PointerEvent {
                phase,
                position: Point::new(5.0, 10.0),
                button: PointerButton::Primary,
            })
        }

        #[test]
        fn a_press_keeps_focus_so_the_next_tab_moves_to_the_next_stop() {
            let mut logic = |_: &mut SelectState| {
                crate::column()
                    .child(radio(false, "a").on_select(|s: &mut SelectState| s.selects += 1))
                    .child(radio(false, "b").on_select(|s: &mut SelectState| s.selects += 10))
            };
            let mut root: RenderRoot<SelectState, crate::FlexView<SelectState>> = RenderRoot::new();
            let mut state = SelectState::default();
            let mut tcx = frust_text::TextContext::new();
            root.rebuild(&mut logic, &mut state);
            root.layout_with_text(Size::new(200.0, 200.0), &mut tcx as &mut dyn Any);
            root.paint(&mut DiscardScene, FrameTime::ZERO);
            root.event(&mut state, &pointer(PointerPhase::Down));
            root.event(&mut state, &pointer(PointerPhase::Up));
            root.event(&mut state, &key(Key::Named(NamedKey::Tab), false));
            root.event(&mut state, &key(Key::Character(" ".into()), false));
            assert_eq!(state.selects, 11, "Tab went to the second radio");
        }

        #[test]
        fn a_touch_tap_selects_without_claiming_focus() {
            let mut logic = |_: &mut SelectState| {
                crate::column()
                    .child(radio(false, "a").on_select(|s: &mut SelectState| s.selects += 1))
            };
            let mut root: RenderRoot<SelectState, crate::FlexView<SelectState>> = RenderRoot::new();
            let mut state = SelectState::default();
            let mut tcx = frust_text::TextContext::new();
            root.rebuild(&mut logic, &mut state);
            root.layout_with_text(Size::new(200.0, 200.0), &mut tcx as &mut dyn Any);
            root.paint(&mut DiscardScene, FrameTime::ZERO);
            for phase in [PointerPhase::Down, PointerPhase::Up] {
                let InputEvent::Pointer(event) = pointer(phase) else {
                    unreachable!()
                };
                let contact = InputEvent::PointerContact {
                    pointer_id: frust_core::event::PointerId::touch(0),
                    event,
                };
                root.event(&mut state, &contact);
            }
            assert_eq!(state.selects, 1);
            assert!(!root.is_focus_active(), "a tap leaves focus alone");
        }

        #[test]
        fn tab_focuses_the_radio_then_space_or_enter_selects_it() {
            let mut logic = |_: &mut SelectState| {
                let daily = radio(false, "daily").on_select(|s: &mut SelectState| s.selects += 1);
                crate::column().child(daily)
            };
            let mut root: RenderRoot<SelectState, crate::FlexView<SelectState>> = RenderRoot::new();
            let mut state = SelectState::default();
            let mut tcx = frust_text::TextContext::new();
            root.rebuild(&mut logic, &mut state);
            root.layout_with_text(Size::new(200.0, 200.0), &mut tcx as &mut dyn Any);
            root.paint(&mut DiscardScene, FrameTime::ZERO);
            root.event(&mut state, &key(Key::Named(NamedKey::Enter), false));
            assert_eq!(state.selects, 0, "an unfocused radio takes no keys");
            root.event(&mut state, &pointer(PointerPhase::Down));
            root.event(&mut state, &pointer(PointerPhase::Up));
            assert_eq!(state.selects, 1);
            assert!(root.is_focus_active(), "a click claims focus");

            root.event(&mut state, &key(Key::Named(NamedKey::Tab), false));
            assert!(root.is_focus_active());
            assert!(
                root.event(&mut state, &key(Key::Character(" ".into()), false))
                    .handled
            );
            root.event(&mut state, &key(Key::Named(NamedKey::Enter), false));
            assert_eq!(state.selects, 3);
            root.event(&mut state, &key(Key::Named(NamedKey::Enter), true));
            assert_eq!(state.selects, 3, "an auto-repeat does not select again");
            assert!(widget(true).is_focusable());
        }
    }

    #[test]
    fn focus_is_published_in_semantics_after_tab_and_cleared_after_an_empty_tap() {
        crate::focus_test_support::assert_tab_focuses_and_empty_tap_clears(
            Role::RadioButton,
            |_: &mut ()| crate::column().child(radio::<()>(false, "daily")),
        );
    }

    #[test]
    fn keyboard_focus_draws_a_ring_that_a_press_does_not() {
        crate::focus_test_support::assert_ring_follows_keyboard_focus(|_: &mut ()| {
            crate::column()
                .child(radio::<()>(false, "daily"))
                .child(crate::text_input("", |_: &mut (), _| {}))
        });
    }

    #[test]
    fn baseline_is_the_label_baseline_in_radio_coordinates() {
        let view = radio::<SelectState>(false, "Option");
        let mut counter = 0u64;
        let mut w = View::<SelectState>::build(&view, &mut BuildCtx::new(&mut counter));
        let mut text_ctx = frust_text::TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut text_ctx);
        w.layout(&mut lctx, &BoxConstraints::loose(Size::new(200.0, 200.0)));
        let own = w.label.baseline().expect("the label reports a baseline");
        let reported = w.baseline().expect("the radio forwards it");
        assert_eq!(reported, own + w.label.origin().y);
    }

    #[test]
    fn baseline_is_none_for_an_empty_label() {
        let view = radio::<SelectState>(false, "");
        let mut counter = 0u64;
        let mut w = View::<SelectState>::build(&view, &mut BuildCtx::new(&mut counter));
        let mut text_ctx = frust_text::TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut text_ctx);
        w.layout(&mut lctx, &BoxConstraints::loose(Size::new(200.0, 200.0)));
        assert!(
            w.label.baseline().is_some(),
            "the empty label still lays out"
        );
        assert_eq!(w.baseline(), None);
    }

    #[test]
    fn an_empty_label_radio_does_not_shift_a_baseline_row() {
        let mut logic = |_: &mut SelectState| {
            crate::row()
                .cross_axis(crate::CrossAxisAlignment::Baseline)
                .child(radio::<SelectState>(false, ""))
                .child(crate::text("Name"))
        };
        let mut root: RenderRoot<SelectState, crate::FlexView<SelectState>> = RenderRoot::new();
        let mut state = SelectState::default();
        let mut tcx = frust_text::TextContext::new();
        root.rebuild(&mut logic, &mut state);
        root.layout_with_text(Size::new(200.0, 200.0), &mut tcx as &mut dyn Any);
        let nodes = root.inspect();
        let name = nodes
            .iter()
            .rev()
            .find(|n| n.type_name.contains("TextWidget"))
            .expect("the sibling text is in the tree");
        assert_eq!(name.bounds.y0, 0.0, "the text sits at the row top");
    }

    /// The style the label was last shaped with.
    fn shaped_style(w: &mut RadioWidget) -> TextStyle {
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

    fn lay_out(w: &mut RadioWidget, theme: Option<&Theme>) -> Size {
        let mut tcx = frust_text::TextContext::new();
        let mut lctx =
            LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), theme.map(|t| t as &dyn Any));
        w.layout(&mut lctx, &BoxConstraints::loose(Size::new(300.0, 200.0)))
    }

    fn daily() -> RadioView<SelectState> {
        radio(false, "daily")
    }

    fn built(view: &RadioView<SelectState>) -> RadioWidget {
        View::<SelectState>::build(view, &mut BuildCtx::new(&mut 0u64))
    }

    fn rebuild(
        w: &mut RadioWidget,
        prev: &RadioView<SelectState>,
        next: &RadioView<SelectState>,
    ) -> ChangeFlags {
        View::<SelectState>::rebuild(next, prev, w, &mut BuildCtx::new(&mut 0u64))
    }

    /// Records the ring and dot bounds.
    #[derive(Default)]
    struct GeometryRecorder {
        strokes: Vec<(kurbo::Rect, f64)>,
        fills: Vec<kurbo::Rect>,
    }

    impl PaintScene for GeometryRecorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn stroke_path(&mut self, _o: Point, path: &kurbo::BezPath, width: f64, _b: &Brush) {
            self.strokes.push((kurbo::Shape::bounding_box(path), width));
        }
        fn fill_path(&mut self, _o: Point, path: &kurbo::BezPath, _b: &Brush) {
            self.fills.push(kurbo::Shape::bounding_box(path));
        }
    }

    #[test]
    fn themed_label_is_shaped_in_the_body_medium_slot() {
        for theme in [Theme::neutral(), distinct_body_theme()] {
            let mut w = built(&daily());
            lay_out(&mut w, Some(&theme));
            assert_eq!(
                shaped_style(&mut w),
                slot_style(&theme.type_scale.body_medium, theme.scheme().on_surface)
            );
        }
    }

    #[test]
    fn unthemed_label_keeps_the_default_text_style() {
        let mut w = built(&daily());
        lay_out(&mut w, None);
        assert_eq!(shaped_style(&mut w), TextStyle::default());
    }

    #[test]
    fn label_style_wins_over_the_type_slot() {
        let theme = distinct_body_theme();
        let style = TextStyle::default().with_size(11.0);
        let mut w = built(&daily().label_style(style.clone()));
        lay_out(&mut w, Some(&theme));
        assert_eq!(
            shaped_style(&mut w),
            style.with_color(theme.scheme().on_surface),
            "a default color leaves the themed ink"
        );

        let inked = TextStyle::new(11.0, Color::from_rgb8(1, 2, 3));
        let mut w = built(&daily().label_style(inked.clone()));
        lay_out(&mut w, Some(&theme));
        assert_eq!(shaped_style(&mut w), inked);
    }

    #[test]
    fn indicator_size_scales_the_ring_dot_and_row() {
        for (side, view) in [
            (20.0, radio::<SelectState>(true, "")),
            (30.0, radio::<SelectState>(true, "").indicator_size(30.0)),
        ] {
            let mut w = built(&view);
            let size = lay_out(&mut w, None);
            assert_eq!(size.height, side);
            assert_eq!(w.label.origin().x, side + GAP);
            let mut rec = GeometryRecorder::default();
            w.paint(&mut PaintCtx::new(Point::ZERO, size), &mut rec);
            let scale = side / 20.0;
            let (ring, width) = rec.strokes[0];
            assert_eq!(width, 2.0 * scale);
            assert!((ring.width() - (side - width)).abs() < 1e-6, "{ring:?}");
            assert!((rec.fills[0].width() - 10.0 * scale).abs() < 1e-6);
        }
    }

    #[test]
    fn an_unusable_indicator_size_keeps_the_default() {
        for bad in [0.0, -4.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                daily().indicator_size(bad).indicator_size,
                DIAMETER,
                "{bad}"
            );
        }
    }

    #[test]
    fn rebuild_reacts_to_label_style_and_indicator_size() {
        let theme = Theme::neutral();
        let style = TextStyle::default().with_size(30.0);

        let mut w = built(&daily());
        lay_out(&mut w, Some(&theme));
        let styled = daily().label_style(style.clone());
        assert!(rebuild(&mut w, &daily(), &styled).contains(ChangeFlags::LAYOUT));
        lay_out(&mut w, Some(&theme));
        assert_eq!(shaped_style(&mut w).size, style.size);
        assert!(rebuild(&mut w, &styled, &daily()).contains(ChangeFlags::LAYOUT));
        lay_out(&mut w, Some(&theme));
        assert_eq!(shaped_style(&mut w).size, theme.type_scale.body_medium.size);

        let flags = rebuild(&mut w, &daily(), &daily().indicator_size(16.0));
        assert!(flags.contains(ChangeFlags::LAYOUT) && flags.needs_paint());
        assert_eq!(w.indicator_size, 16.0);
    }
}
