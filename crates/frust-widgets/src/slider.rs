//! The `Slider` interactive widget: a horizontal track with a thumb
//! that reports a `0.0..=1.0` value as it is dragged.
//!
//! [`slider`] produces a [`SliderView`] carrying the current `value` and an
//! `on_change` closure. A `Down` on the track captures the pointer and reports
//! the value at that x-position; each captured `Move` reports the updated value
//! (continuous drag); `Up`/`Cancel` release. Like [`crate::Checkbox`] it is not
//! its own source of truth — it fires `on_change` and the next rebuild feeds the
//! new value back in. Horizontal only for v1.
//!
//! A slider is a Tab stop; while focused, a bare Left/Down arrow requests the value one step
//! (default `0.05`, see [`SliderView::step`]) lower, Right/Up one step higher, Home `0.0` and
//! End `1.0` (auto-repeat included). A primary mouse press also takes focus, so the next Tab
//! continues from here; a touch tap never claims it.
//!
//! A screen reader sees a slider with an optional [`SliderView::label`] and
//! [`SliderView::value_text`], and can Increment, Decrement or SetValue it; those actions
//! need no focus and report through `on_change` like a key does. A step starts from the last
//! value the slider reported since the view last supplied one, so several steps a shell
//! drains before the next rebuild each count; that rebuild resets the baseline to the app's
//! value.
//!
//! # Nested drags
//!
//! A primary press on the track declares a horizontal drag with [`claim_drag`]
//! (`DragAxes::HORIZONTAL`), so a `GestureDetector` above that opted in with
//! [`defer_to_nested_drags`](crate::GestureDetectorView::defer_to_nested_drags)
//! stands down for a horizontal drag that starts on the slider. The slider
//! claims its own axis only: a vertical drag that starts on it still starts an
//! opted-in vertical parent, so a finger that lands on a horizontal slider inside
//! a vertical sheet scrolls the sheet.
//!
//! Inside a scroll surface that scrolls vertically, the surface and the slider
//! arbitrate by which slop the finger crosses first. Once the slider's drag has
//! travelled past the touch slop sideways it holds the surface off
//! ([`DragHoldTrack`]) until the press ends, however far the finger then drifts
//! up or down.
//!
//! # Design-language branch
//!
//! `paint` reads [`Theme::design_language`] and re-skins the knob only when it
//! is [`DesignLanguage::Cupertino`] — groove/fill geometry, colors, event
//! handling, and the entire `Material3`/unthemed path are **untouched**: a
//! Material-tagged or unthemed paint runs the exact same sequence as before
//! this branch was added (same `fill_rounded_rect` call count/order/values),
//! so Material rendering stays byte-identical. The kit's mined data
//! (`kit-colors-type-metrics.json`) has **no `Sliders` size record at all**
//! (only shadow recipes for the knob in `glass-recipes.json`, with no
//! width/height fields). Per the same evidence rule this repo applies to any
//! unsourced platform metric,
//! [`CUPERTINO_THUMB`] is therefore **community-approximate**, not kit-cited
//! (see its doc comment); the groove thickness ([`TRACK_H`]) is shared with
//! the Material path unchanged, since there is no evidence either way to
//! diverge it. The knob's reflective treatment (drop shadow + specular
//! gradient) reads the theme's own `glass.control` tier (buttons/toggles/
//! sliders — the "control" glass tier covers interactive controls generally,
//! see `frust-theme/src/glass.rs`'s module docs), so the recipe is whatever
//! the active design system authored, never a value named here. iOS 26.2's
//! "Liquid Glass
//! slider" claims (a user-facing OS tint-adjustment control) are **not**
//! what this branch re-skins — this is Frust's `Slider` widget, a different
//! control; this widget ships a visual re-skin only, no behavior changes.

use std::rc::Rc;

use frust_core::accesskit::{Action, Role};
use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, InputEvent, Key, KeyEvent,
    LayoutCtx, Modifiers, NamedKey, PaintCtx, PaintScene, PointerPhase, ScrollAxis, SemanticsCtx,
    View, Widget,
};
use frust_theme::{DesignLanguage, GlassMaterial, GlassScale, Theme};
use kurbo::{Point, Size};
use peniko::{Brush, Color, Gradient};

use crate::authoring::{DragHoldTrack, presses};
use crate::shortcuts::press_claims_focus;
use crate::{DragAxes, claim_drag};

/// How far one arrow key or accessibility increment moves a slider by default: twenty steps
/// across the track.
const KEY_STEP: f64 = 0.05;
/// Slider control height, in logical px.
const HEIGHT: f64 = 24.0;
/// Default track width when the incoming constraints are unbounded.
const DEFAULT_WIDTH: f64 = 200.0;
/// Track (groove) thickness, in logical px. Shared by both design-language
/// paths (see the module docs' Design-language branch section — no kit or
/// community evidence to diverge it for Cupertino).
const TRACK_H: f64 = 4.0;
/// Thumb diameter, in logical px — the Material path only (see [`THUMB_FILL`]
/// for its color; [`CUPERTINO_THUMB`] is the Cupertino-branch equivalent).
const THUMB: f64 = 18.0;
/// Cupertino knob diameter, in logical px.
///
/// **Community-approximate**, not kit-cited: the kit's mined data has no
/// `Sliders` size record at all (see the module docs) — 28pt is the
/// widely-cited default `UISlider` thumb diameter community reimplementations
/// converge on, distinctly larger than the Material path's 18pt (M3's own
/// slider spec).
const CUPERTINO_THUMB: f64 = 28.0;
/// The Cupertino knob's fill — plain white, mirroring
/// [`crate::cupertino::switch`]'s knob and `UISlider`'s stock white-circle
/// thumb (its `minimumTrackTintColor`/active-fill carries the tint instead;
/// see [`resolve_colors`]'s `fill`, reused unchanged for the active track on
/// both design-language paths).
const CUPERTINO_THUMB_FILL: Color = Color::from_rgb8(0xFF, 0xFF, 0xFF);
/// Peak alpha of the Cupertino knob's specular-highlight gradient at its
/// center — see [`crate::cupertino::switch`]'s constant of the same name and
/// role (this module mirrors that treatment exactly).
const SPECULAR_PEAK_SCALE: f32 = 1.8;
/// Unfilled (inactive) track color (unthemed fallback; a theme resolves this
/// from `colors.surface_container_highest`, per the M3 slider spec).
const TRACK: Color = Color::from_rgb8(0xD1, 0xD5, 0xDB);
/// Filled (active) track color (unthemed fallback; a theme resolves this from
/// `colors.primary`).
const FILL: Color = Color::from_rgb8(0x3B, 0x82, 0xF6);
/// Thumb color (unthemed fallback; a theme resolves this from `colors.primary`).
const THUMB_FILL: Color = Color::from_rgb8(0x1D, 0x4E, 0xD8);

/// The resolved slider paint colors: `(inactive_track, active_track, thumb)`.
/// Themed per the Material 3 slider spec: the inactive track is
/// `surface_container_highest`, the active track and thumb are `primary`.
/// Unthemed: the [`TRACK`]/[`FILL`]/[`THUMB_FILL`] constants exactly, so a
/// pre-theme app renders unchanged.
fn resolve_colors(theme: Option<&Theme>) -> (Color, Color, Color) {
    match theme {
        Some(theme) => {
            let scheme = theme.scheme();
            (
                scheme.surface_container_highest,
                scheme.primary,
                scheme.primary,
            )
        }
        None => (TRACK, FILL, THUMB_FILL),
    }
}

/// `true` when `theme` is tagged [`DesignLanguage::Cupertino`] — the sole
/// gate on the Cupertino knob branch (see the module docs). An unthemed paint
/// (`None`) and a `Material3`-tagged one both return `false`, running the
/// Material path unchanged.
fn is_cupertino(theme: Option<&Theme>) -> bool {
    theme.map(|t| t.design_language) == Some(DesignLanguage::Cupertino)
}

/// The `control` glass tier (buttons/toggles/sliders) the Cupertino knob's
/// shadow/highlight reads: `theme.glass.control`.
///
/// The unthemed arm is **unreachable by construction** — the sole call site
/// sits inside the `is_cupertino(theme)` guard in `paint`, and
/// `is_cupertino(None)` is `false`, so `theme` is always `Some` here. It
/// therefore resolves to the language-free [`GlassScale::opaque_material`]
/// tier rather than naming a design language's glass recipe: a fallback no
/// paint pass can observe must not pin this baseline widget to a catalog's
/// token table.
fn resolve_control_glass(theme: Option<&Theme>) -> GlassMaterial {
    theme
        .map(|t| t.glass.control.clone())
        .unwrap_or_else(|| GlassScale::opaque_material().control)
}

/// Return `color` with its alpha channel replaced by `alpha` (mirrors the
/// per-module helper of the same shape used across `frust-widgets`).
fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

/// A view-held, typed change callback (erased on build).
type OnChange<State> = Rc<dyn Fn(&mut State, f64)>;

/// A declarative slider. See the [module docs](self).
pub struct SliderView<State: 'static> {
    value: f64,
    on_change: OnChange<State>,
    label: Option<String>,
    value_text: Option<String>,
    step: f64,
}

impl<State: 'static> SliderView<State> {
    /// The accessible name a screen reader announces for the slider.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The spoken value (for example `"+0.35 EV"`). Without it no string value is published,
    /// so the platform keeps announcing the numeric percentage.
    pub fn value_text(mut self, text: impl Into<String>) -> Self {
        self.value_text = Some(text.into());
        self
    }

    /// The step for arrow keys and accessibility increments; a non-positive or non-finite
    /// step falls back to the default `0.05`.
    pub fn step(mut self, step: f64) -> Self {
        self.step = sanitize_step(step);
        self
    }
}

/// `step` when it is a positive finite number, else [`KEY_STEP`].
fn sanitize_step(step: f64) -> f64 {
    if step.is_finite() && step > 0.0 {
        step
    } else {
        KEY_STEP
    }
}

/// Create a slider at `value` (clamped to `0.0..=1.0`) that fires
/// `on_change(state, new_value)` as it is dragged.
pub fn slider<State: 'static, F: Fn(&mut State, f64) + 'static>(
    value: f64,
    on_change: F,
) -> SliderView<State> {
    SliderView {
        value: value.clamp(0.0, 1.0),
        on_change: Rc::new(on_change),
        label: None,
        value_text: None,
        step: KEY_STEP,
    }
}

/// PascalCase alias for [`slider`].
#[allow(non_snake_case)]
pub fn Slider<State: 'static, F: Fn(&mut State, f64) + 'static>(
    value: f64,
    on_change: F,
) -> SliderView<State> {
    slider(value, on_change)
}

/// The retained widget for a [`SliderView`].
pub struct SliderWidget {
    value: f64,
    /// The last value this widget reported since the view last supplied `value`: the baseline an
    /// accessibility step starts from, so steps a shell drains before a rebuild all count.
    reported: f64,
    /// Armed by a `Down` (alongside `capture_pointer`), cleared on `Up`/`Cancel`.
    /// Gates `Move` so a hover `Move` (no prior press) never fires `on_change`;
    /// a `Down` still jumps to and reports the tapped value regardless.
    captured: bool,
    /// The scroll surfaces this press's drag holds off.
    drag_hold: DragHoldTrack,
    on_change: crate::authoring::ErasedArgCallback<f64>,
    label: Option<String>,
    value_text: Option<String>,
    step: f64,
}

/// The value a bare navigation `key` asks for from `value`, or `None` for any other key.
fn value_from_key(key: &KeyEvent, value: f64, step: f64) -> Option<f64> {
    if key.modifiers != Modifiers::default() {
        return None;
    }
    let Key::Named(named) = &key.key else {
        return None;
    };
    let next = match named {
        NamedKey::ArrowLeft | NamedKey::ArrowDown => value - step,
        NamedKey::ArrowRight | NamedKey::ArrowUp => value + step,
        NamedKey::Home => 0.0,
        NamedKey::End => 1.0,
        _ => return None,
    };
    Some(next.clamp(0.0, 1.0))
}

/// Map a widget-local x (in `0..=width`) to a `0.0..=1.0` value, clamped.
fn value_from_x(x: f64, width: f64) -> f64 {
    if width <= 0.0 {
        0.0
    } else {
        (x / width).clamp(0.0, 1.0)
    }
}

impl<State: 'static> View<State> for SliderView<State> {
    type Element = SliderWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> SliderWidget {
        SliderWidget {
            value: self.value,
            reported: self.value,
            captured: false,
            drag_hold: DragHoldTrack::default(),
            on_change: crate::authoring::erase_callback_arg(&self.on_change),
            label: self.label.clone(),
            value_text: self.value_text.clone(),
            step: self.step,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut SliderWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.on_change = crate::authoring::erase_callback_arg(&self.on_change);
        let mut flags = ChangeFlags::NONE;
        // Reset even when the app kept the old value, so a refused step never moves the baseline.
        element.reported = self.value;
        if prev.value != self.value {
            element.value = self.value;
            flags = ChangeFlags::PAINT;
        }
        if element.label != self.label
            || element.value_text != self.value_text
            || element.step != self.step
        {
            element.label = self.label.clone();
            element.value_text = self.value_text.clone();
            element.step = self.step;
            flags = ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut SliderWidget, _ctx: &mut BuildCtx<'_>) {
        element.drag_hold.end();
    }
}

impl SliderWidget {
    /// Fire `on_change` with `value` and remember it as the accessibility step baseline.
    fn report(&mut self, ctx: &mut EventCtx, value: f64) {
        self.reported = value;
        (self.on_change)(ctx, value);
    }
}

impl Widget for SliderWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let width = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            DEFAULT_WIDTH
        };
        bc.constrain(Size::new(width, HEIGHT))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (track, fill, thumb_fill) = resolve_colors(theme);
        let o = ctx.origin();
        let w = ctx.size().width;
        let mid_y = o.y + ctx.size().height / 2.0;
        // Groove.
        scene.fill_rounded_rect(
            Point::new(o.x, mid_y - TRACK_H / 2.0),
            Size::new(w, TRACK_H),
            TRACK_H / 2.0,
            track,
        );
        // Filled portion up to the thumb.
        let thumb_x = o.x + self.value.clamp(0.0, 1.0) * w;
        scene.fill_rounded_rect(
            Point::new(o.x, mid_y - TRACK_H / 2.0),
            Size::new((thumb_x - o.x).max(0.0), TRACK_H),
            TRACK_H / 2.0,
            fill,
        );

        if is_cupertino(theme) {
            // Cupertino re-skin: larger reflective knob — see
            // the module docs' Design-language branch section.
            let diam = CUPERTINO_THUMB;
            let thumb_origin = Point::new(thumb_x - diam / 2.0, mid_y - diam / 2.0);
            let thumb_size = Size::new(diam, diam);
            let glass_control = resolve_control_glass(theme);
            scene.draw_shadow(
                Point::new(
                    thumb_origin.x,
                    thumb_origin.y + glass_control.shadow.y_offset,
                ),
                thumb_size,
                diam / 2.0,
                glass_control.shadow.blur_std_dev,
                with_alpha(Color::BLACK, glass_control.shadow.color_alpha),
            );
            scene.fill_rounded_rect(thumb_origin, thumb_size, diam / 2.0, CUPERTINO_THUMB_FILL);
            let highlight_center = Point::new(thumb_x - diam * 0.18, mid_y - diam * 0.28);
            let peak_alpha = (glass_control.hairline_alpha * SPECULAR_PEAK_SCALE).min(1.0);
            let highlight = Gradient::new_radial(highlight_center, (diam * 0.65) as f32)
                .with_stops([
                    (0.0f32, with_alpha(CUPERTINO_THUMB_FILL, peak_alpha)),
                    (1.0f32, with_alpha(CUPERTINO_THUMB_FILL, 0.0)),
                ]);
            scene.fill_rounded_rect_brush(
                thumb_origin,
                thumb_size,
                diam / 2.0,
                &Brush::Gradient(highlight),
            );
        } else {
            // Material path (and unthemed): byte-identical to the pre-Cupertino
            // behavior — thumb (rounded-rect stand-in for a circle in v1).
            scene.fill_rounded_rect(
                Point::new(thumb_x - THUMB / 2.0, mid_y - THUMB / 2.0),
                Size::new(THUMB, THUMB),
                THUMB / 2.0,
                thumb_fill,
            );
        }
        let diam = if is_cupertino(theme) {
            CUPERTINO_THUMB
        } else {
            THUMB
        };
        crate::focus_ring::paint(
            ctx,
            scene,
            Point::new(thumb_x - diam / 2.0, mid_y - diam / 2.0),
            Size::new(diam, diam),
            diam / 2.0,
        );
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if let InputEvent::Semantics(action) = event {
            if ctx.semantics_slot() != Some(0) {
                return EventResult::Ignored;
            }
            let next = match action.action {
                Action::Increment => self.reported + self.step,
                Action::Decrement => self.reported - self.step,
                Action::SetValue => match action.numeric_value() {
                    Some(v) => v,
                    None => return EventResult::Ignored,
                },
                _ => return EventResult::Ignored,
            }
            .clamp(0.0, 1.0);
            if next != self.reported {
                self.report(ctx, next);
                ctx.request_redraw();
            }
            return EventResult::Handled;
        }
        if let InputEvent::Key(key) = event {
            let Some(v) = value_from_key(key, self.value, self.step).filter(|_| ctx.has_focus())
            else {
                return EventResult::Ignored;
            };
            // An arrow at either end is still answered, so it never scrolls an ancestor.
            if v != self.value {
                self.report(ctx, v);
                ctx.request_redraw();
            }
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
                // The press will drag the value along x, so declare that drag up
                // to an opted-in enclosing detector before taking the pointer.
                claim_drag(DragAxes::HORIZONTAL);
                if press_claims_focus(ctx) {
                    ctx.request_focus();
                }
                self.captured = true;
                self.drag_hold.press(p.position);
                ctx.capture_pointer();
                let v = value_from_x(p.position.x, ctx.size().width);
                self.report(ctx, v);
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Move => {
                // A hover `Move` (no prior press) never reports a value.
                if !self.captured {
                    return EventResult::Ignored;
                }
                self.drag_hold.drag_to(p.position, ScrollAxis::Horizontal);
                let v = value_from_x(p.position.x, ctx.size().width);
                self.report(ctx, v);
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Up | PointerPhase::Cancel => {
                if !self.captured {
                    return EventResult::Ignored;
                }
                self.captured = false;
                self.drag_hold.end();
                ctx.request_redraw();
                EventResult::Handled
            }
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // A Slider node exposing its normalized `0.0..=1.0` value and range.
        let id = ctx.push_node(Role::Slider, |node| {
            node.set_numeric_value(self.value);
            node.set_min_numeric_value(0.0);
            node.set_max_numeric_value(1.0);
            node.set_numeric_value_step(self.step);
            if let Some(label) = &self.label {
                node.set_label(label.as_str());
            }
            // A string value would make Android drop the percent range and set-level action.
            if let Some(text) = &self.value_text {
                node.set_value(text.as_str());
            }
            node.add_action(Action::Increment);
            node.add_action(Action::Decrement);
            node.add_action(Action::SetValue);
        });
        if ctx.has_focus() {
            ctx.set_focused(id);
        }
    }

    /// Always a Tab stop; a primary mouse press also takes focus (see the module docs).
    fn is_focusable(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::any::Any;

    #[derive(Default)]
    struct Val {
        value: f64,
        changes: u32,
    }

    fn widget(value: f64) -> SliderWidget {
        let view = slider::<Val, _>(value, |s: &mut Val, v: f64| {
            s.value = v;
            s.changes += 1;
        });
        let mut counter = 0u64;
        View::<Val>::build(&view, &mut BuildCtx::new(&mut counter))
    }

    fn ev(phase: PointerPhase, x: f64) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: Point::new(x, 12.0),
            button: frust_core::PointerButton::Primary,
        })
    }

    /// The same event on the secondary (right) button.
    fn secondary_ev(phase: PointerPhase, x: f64) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: Point::new(x, 12.0),
            button: frust_core::PointerButton::Secondary,
        })
    }

    fn action(action: Action, data: Option<frust_core::accesskit::ActionData>) -> InputEvent {
        InputEvent::Semantics(frust_core::SemanticsAction {
            target: frust_core::accesskit::NodeId(0),
            action,
            data,
        })
    }

    /// Dispatch a routed action to slot `slot`; returns the result and whether a redraw was asked.
    fn act(
        w: &mut SliderWidget,
        state: &mut Val,
        slot: Option<u16>,
        event: &InputEvent,
    ) -> (EventResult, bool) {
        let state_any: &mut dyn Any = state;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(200.0, HEIGHT));
        if let Some(slot) = slot {
            ctx = ctx.with_semantics_slot(slot);
        }
        let r = w.event(&mut ctx, event);
        (r, ctx.needs_redraw())
    }

    fn published(view: SliderView<Val>) -> frust_core::accesskit::Node {
        let mut view = Some(view);
        let mut logic = move |_: &mut Val| view.take().expect("one rebuild");
        let mut root: frust_core::RenderRoot<Val, SliderView<Val>> = frust_core::RenderRoot::new();
        let mut state = Val::default();
        root.rebuild(&mut logic, &mut state);
        root.layout(Size::new(200.0, 100.0));
        root.semantics()
            .nodes
            .into_iter()
            .map(|(_, n)| n)
            .find(|n| n.role() == Role::Slider)
            .expect("slider node")
    }

    fn view(value: f64) -> SliderView<Val> {
        slider::<Val, _>(value, |s: &mut Val, v: f64| {
            s.value = v;
            s.changes += 1;
        })
    }

    #[test]
    fn semantics_advertises_step_and_the_three_actions() {
        let node = published(view(0.4));
        assert_eq!(node.numeric_value(), Some(0.4));
        assert_eq!(node.min_numeric_value(), Some(0.0));
        assert_eq!(node.max_numeric_value(), Some(1.0));
        assert_eq!(node.numeric_value_step(), Some(KEY_STEP));
        for a in [Action::Increment, Action::Decrement, Action::SetValue] {
            assert!(node.supports_action(a), "{a:?}");
        }
    }

    #[test]
    fn increment_and_decrement_move_by_the_step_and_clamp() {
        let mut w = widget(0.5);
        let mut state = Val::default();
        let (r, redraw) = act(
            &mut w,
            &mut state,
            Some(0),
            &action(Action::Increment, None),
        );
        assert!(matches!(r, EventResult::Handled) && redraw);
        assert!((state.value - 0.55).abs() < 1e-9);
        let (_, _) = act(
            &mut w,
            &mut state,
            Some(0),
            &action(Action::Decrement, None),
        );
        // Steps from the value it last reported, not the stale `0.5` no rebuild replaced.
        assert!((state.value - 0.5).abs() < 1e-9);

        let mut top = widget(1.0);
        let mut state = Val::default();
        let (r, redraw) = act(
            &mut top,
            &mut state,
            Some(0),
            &action(Action::Increment, None),
        );
        assert!(matches!(r, EventResult::Handled));
        assert!(!redraw && state.changes == 0, "no change at the end stop");
        let mut bottom = widget(0.02);
        act(
            &mut bottom,
            &mut state,
            Some(0),
            &action(Action::Decrement, None),
        );
        assert_eq!(state.value, 0.0);
    }

    #[test]
    fn two_steps_before_a_rebuild_both_count() {
        let mut w = widget(0.5);
        let mut state = Val::default();
        let mut reports = Vec::new();
        for _ in 0..2 {
            act(
                &mut w,
                &mut state,
                Some(0),
                &action(Action::Increment, None),
            );
            reports.push(state.value);
        }
        assert!((reports[0] - 0.55).abs() < 1e-9, "{reports:?}");
        assert!((reports[1] - 0.6).abs() < 1e-9, "{reports:?}");

        // A rebuild that kept the old value (the app refused both) resets the baseline to it.
        let mut counter = 0u64;
        View::<Val>::rebuild(
            &view(0.5),
            &view(0.5),
            &mut w,
            &mut BuildCtx::new(&mut counter),
        );
        act(
            &mut w,
            &mut state,
            Some(0),
            &action(Action::Increment, None),
        );
        assert!((state.value - 0.55).abs() < 1e-9, "{}", state.value);
    }

    #[test]
    fn set_value_clamps_and_ignores_a_missing_number() {
        use frust_core::accesskit::ActionData;
        let mut w = widget(0.5);
        let mut state = Val::default();
        act(
            &mut w,
            &mut state,
            Some(0),
            &action(Action::SetValue, Some(ActionData::NumericValue(7.0))),
        );
        assert_eq!(state.value, 1.0);
        act(
            &mut w,
            &mut state,
            Some(0),
            &action(Action::SetValue, Some(ActionData::NumericValue(-3.0))),
        );
        assert_eq!(state.value, 0.0);
        let changes = state.changes;
        for data in [None, Some(ActionData::NumericValue(f64::NAN))] {
            let (r, _) = act(&mut w, &mut state, Some(0), &action(Action::SetValue, data));
            assert!(matches!(r, EventResult::Ignored));
        }
        assert_eq!(state.changes, changes);
        let (r, _) = act(&mut w, &mut state, Some(0), &action(Action::Click, None));
        assert!(matches!(r, EventResult::Ignored));
        let (r, _) = act(
            &mut w,
            &mut state,
            Some(1),
            &action(Action::Increment, None),
        );
        assert!(
            matches!(r, EventResult::Ignored),
            "another slot is not ours"
        );
    }

    #[test]
    fn an_action_needs_no_focus() {
        let mut w = widget(0.5);
        let mut state = Val::default();
        let state_any: &mut dyn Any = &mut state;
        let mut ctx =
            EventCtx::new(state_any, Point::ZERO, Size::new(200.0, HEIGHT)).with_semantics_slot(0);
        assert!(!ctx.has_focus());
        let r = w.event(&mut ctx, &action(Action::Increment, None));
        assert!(matches!(r, EventResult::Handled));
        assert!(!w.captured);
        assert_eq!(state.changes, 1);
    }

    #[test]
    fn a_custom_step_drives_keys_and_actions_alike() {
        let v = view(0.5).step(0.1);
        let mut counter = 0u64;
        let mut w = View::<Val>::build(&v, &mut BuildCtx::new(&mut counter));
        let mut state = Val::default();
        act(
            &mut w,
            &mut state,
            Some(0),
            &action(Action::Increment, None),
        );
        assert!((state.value - 0.6).abs() < 1e-9);
        let right = KeyEvent {
            key: Key::Named(NamedKey::ArrowRight),
            modifiers: Modifiers::default(),
            repeat: false,
        };
        assert!((value_from_key(&right, 0.5, w.step).unwrap() - 0.6).abs() < 1e-9);
        assert_eq!(
            published(view(0.5).step(0.1)).numeric_value_step(),
            Some(0.1)
        );
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(view(0.5).step(bad).step, KEY_STEP);
        }
    }

    #[test]
    fn label_and_value_text_are_published_and_republish_on_change() {
        let node = published(view(0.5).label("Exposure").value_text("+0.35 EV"));
        assert_eq!(node.label(), Some("Exposure"));
        assert_eq!(node.value(), Some("+0.35 EV"));

        let prev = view(0.5).label("Exposure").value_text("+0.35 EV");
        let mut counter = 0u64;
        let mut w = View::<Val>::build(&prev, &mut BuildCtx::new(&mut counter));
        let same = view(0.5).label("Exposure").value_text("+0.35 EV");
        let flags = View::<Val>::rebuild(&same, &prev, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(!flags.needs_paint());
        for next in [
            view(0.5).label("Gain").value_text("+0.35 EV"),
            view(0.5).label("Exposure").value_text("+0.40 EV"),
            view(0.5).label("Exposure").value_text("+0.35 EV").step(0.1),
        ] {
            let flags =
                View::<Val>::rebuild(&next, &prev, &mut w, &mut BuildCtx::new(&mut counter));
            assert!(flags.needs_paint());
            w = View::<Val>::build(&prev, &mut BuildCtx::new(&mut counter));
        }
    }

    #[test]
    fn no_value_text_means_no_string_value() {
        let node = published(view(0.5).label("Exposure"));
        assert_eq!(node.value(), None);
        assert_eq!(node.numeric_value(), Some(0.5));
    }

    #[test]
    fn a_primary_press_claims_the_horizontal_drag_and_a_secondary_press_claims_nothing() {
        use crate::drag_claim::{DragClaim, with_drag_claim};
        use std::cell::Cell;

        let mut w = widget(0.0);
        let mut state = Val::default();
        let primary = Rc::new(Cell::new(DragClaim::for_host(false)));
        with_drag_claim(&primary, || {
            dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 50.0));
        });
        assert_eq!(primary.get().axes, DragAxes::HORIZONTAL);
        assert_eq!(state.value, 0.25, "the press still reports");

        let secondary = Rc::new(Cell::new(DragClaim::for_host(false)));
        with_drag_claim(&secondary, || {
            dispatch(&mut w, &mut state, &secondary_ev(PointerPhase::Down, 150.0));
        });
        assert!(secondary.get().axes.is_empty());
    }

    /// What the app saw while a `GestureDetector` wraps a slider.
    #[derive(Default)]
    struct Drags {
        value: f64,
        outer_starts: u32,
    }

    /// Builds a `GestureDetector` around a slider that starts a vertical or
    /// horizontal drag, opted into nested drags or not.
    fn detector_over_slider(defer: bool, horizontal: bool) -> crate::GestureDetectorView<Drags> {
        let slider = slider::<Drags, _>(0.0, |s: &mut Drags, v: f64| s.value = v);
        let detector = crate::GestureDetector::<Drags, _>(slider);
        let detector = if horizontal {
            detector.on_horizontal_drag_start(|s: &mut Drags, _| s.outer_starts += 1)
        } else {
            detector.on_vertical_drag_start(|s: &mut Drags, _| s.outer_starts += 1)
        };
        if defer {
            detector.defer_to_nested_drags()
        } else {
            detector
        }
    }

    struct DragHarness {
        defer: bool,
        horizontal: bool,
        root: frust_core::RenderRoot<Drags, crate::GestureDetectorView<Drags>>,
        state: Drags,
        clock_ms: f64,
    }

    struct NullScene;

    impl frust_core::PaintScene for NullScene {
        fn fill_rect(&mut self, _origin: Point, _size: Size, _color: Color) {}
        fn draw_text(&mut self, _origin: Point, _text: &str) {}
    }

    impl DragHarness {
        fn new(defer: bool, horizontal: bool) -> Self {
            let mut h = Self {
                defer,
                horizontal,
                root: frust_core::RenderRoot::new(),
                state: Drags::default(),
                clock_ms: 0.0,
            };
            h.frame();
            h.frame();
            h
        }

        fn frame(&mut self) {
            let (defer, horizontal) = (self.defer, self.horizontal);
            let mut logic = move |_: &mut Drags| detector_over_slider(defer, horizontal);
            self.root.rebuild(&mut logic, &mut self.state);
            self.root.layout(Size::new(200.0, 400.0));
            self.root.paint(
                &mut NullScene,
                frust_core::FrameTime::from_nanos((self.clock_ms * 1_000_000.0) as u64),
            );
            self.clock_ms += 16.0;
        }

        fn pointer(&mut self, phase: PointerPhase, at: Point) {
            let event = InputEvent::Pointer(frust_core::PointerEvent {
                phase,
                position: at,
                button: frust_core::PointerButton::Primary,
            });
            self.root.event(&mut self.state, &event);
        }

        /// A steady drag from `from` to `to` in 12 steps, a frame between each.
        fn drag(&mut self, from: Point, to: Point) {
            self.pointer(PointerPhase::Down, from);
            self.frame();
            for step in 1..=12 {
                let t = f64::from(step) / 12.0;
                let at = Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
                self.pointer(PointerPhase::Move, at);
                self.frame();
            }
            self.pointer(PointerPhase::Up, to);
            self.frame();
        }
    }

    #[test]
    fn a_horizontal_drag_on_the_slider_stands_down_an_opted_in_horizontal_outer() {
        let mut h = DragHarness::new(true, true);
        h.drag(Point::new(20.0, 12.0), Point::new(180.0, 12.0));
        assert!(h.state.value > 0.5, "the slider follows the drag");
        assert_eq!(h.state.outer_starts, 0, "the outer stands down");
    }

    #[test]
    fn without_the_opt_in_a_horizontal_drag_on_the_slider_still_starts_the_outer() {
        let mut h = DragHarness::new(false, true);
        h.drag(Point::new(20.0, 12.0), Point::new(180.0, 12.0));
        assert!(h.state.value > 0.5, "the slider follows the drag");
        assert_eq!(h.state.outer_starts, 1, "the outer starts once, as before");
    }

    #[test]
    fn a_vertical_drag_from_the_slider_starts_an_opted_in_vertical_outer_once() {
        // The slider claims its horizontal axis only, so the vertical outer keeps its drag.
        let mut h = DragHarness::new(true, false);
        h.drag(Point::new(100.0, 12.0), Point::new(100.0, 132.0));
        assert_eq!(h.state.outer_starts, 1);
    }

    #[test]
    fn without_the_opt_in_a_vertical_drag_from_the_slider_starts_the_outer_once() {
        let mut h = DragHarness::new(false, false);
        h.drag(Point::new(100.0, 12.0), Point::new(100.0, 132.0));
        assert_eq!(h.state.outer_starts, 1);
    }

    fn dispatch(w: &mut SliderWidget, state: &mut Val, event: &InputEvent) {
        let state_any: &mut dyn Any = state;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(200.0, HEIGHT));
        w.event(&mut ctx, event);
    }

    #[test]
    fn a_secondary_press_never_captures_or_reports_a_value() {
        let mut w = widget(0.0);
        let mut state = Val::default();
        dispatch(&mut w, &mut state, &secondary_ev(PointerPhase::Down, 50.0));
        assert!(!w.captured, "no capture opened");
        assert_eq!(state.changes, 0, "and no value reported");
        // A move after it is an ordinary uncaptured pass, not a drag.
        dispatch(&mut w, &mut state, &ev(PointerPhase::Move, 120.0));
        assert_eq!(state.changes, 0);

        // The primary press still reports.
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 50.0));
        assert!(w.captured);
        assert_eq!(state.value, 0.25);
    }

    #[test]
    fn value_math_maps_position_to_fraction() {
        assert_eq!(value_from_x(0.0, 200.0), 0.0);
        assert_eq!(value_from_x(100.0, 200.0), 0.5);
        assert_eq!(value_from_x(200.0, 200.0), 1.0);
        // Clamps outside the track.
        assert_eq!(value_from_x(-40.0, 200.0), 0.0);
        assert_eq!(value_from_x(9000.0, 200.0), 1.0);
        // Degenerate zero-width track.
        assert_eq!(value_from_x(10.0, 0.0), 0.0);
    }

    #[test]
    fn down_reports_value_at_position() {
        let mut w = widget(0.0);
        let mut state = Val::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 50.0));
        assert_eq!(state.value, 0.25);
        assert_eq!(state.changes, 1);
    }

    #[test]
    fn drag_reports_continuously_and_clamps() {
        let mut w = widget(0.0);
        let mut state = Val::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 100.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Move, 300.0)); // past the end
        assert_eq!(state.value, 1.0);
        dispatch(&mut w, &mut state, &ev(PointerPhase::Move, -20.0)); // before the start
        assert_eq!(state.value, 0.0);
        assert_eq!(state.changes, 3);
        // Up does not report a value.
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 0.0));
        assert_eq!(state.changes, 3);
    }

    #[test]
    fn hover_move_without_down_is_ignored_noop() {
        let mut w = widget(0.3);
        let mut state = Val::default();
        let state_any: &mut dyn Any = &mut state;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(200.0, HEIGHT));
        let result = w.event(&mut ctx, &ev(PointerPhase::Move, 100.0));
        assert!(matches!(result, EventResult::Ignored));
        assert!(!ctx.needs_redraw(), "hover must not request a redraw");
        assert_eq!(state.changes, 0, "hover must not report a value");
    }

    #[test]
    fn cancel_clears_captured_state() {
        let mut w = widget(0.0);
        let mut state = Val::default();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 100.0));
        assert!(w.captured);
        dispatch(&mut w, &mut state, &ev(PointerPhase::Cancel, 100.0));
        assert!(!w.captured, "Cancel disarms the drag");
        // A follow-up hover Move must not report.
        let before = state.changes;
        dispatch(&mut w, &mut state, &ev(PointerPhase::Move, 40.0));
        assert_eq!(state.changes, before, "hover after Cancel does not report");
    }

    /// Records rounded-rect fill colors in paint order (track, fill, thumb).
    /// `shadows`/`brushes` separately record the Cupertino knob's reflective-
    /// treatment calls (`draw_shadow`/`fill_rounded_rect_brush`), which never
    /// fire on the Material path (see `material_and_unthemed_paint_have_no_reflective_treatment`).
    #[derive(Default)]
    struct TrackRecorder {
        rrects: Vec<Color>,
        shadows: Vec<(Point, Size, f64, f64, Color)>,
        brushes: Vec<(Point, Size, f64, Brush)>,
    }

    impl PaintScene for TrackRecorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, _o: Point, _s: Size, _r: f64, color: Color) {
            self.rrects.push(color);
        }
        fn draw_shadow(&mut self, o: Point, s: Size, radius: f64, std_dev: f64, color: Color) {
            self.shadows.push((o, s, radius, std_dev, color));
        }
        fn fill_rounded_rect_brush(&mut self, o: Point, s: Size, radius: f64, brush: &Brush) {
            self.brushes.push((o, s, radius, brush.clone()));
        }
    }

    fn paint_colors(value: f64, theme: Option<&Theme>) -> Vec<Color> {
        let mut w = widget(value);
        let mut rec = TrackRecorder::default();
        let mut ctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, Size::new(200.0, HEIGHT)).with_theme(t),
            None => PaintCtx::new(Point::ZERO, Size::new(200.0, HEIGHT)),
        };
        w.paint(&mut ctx, &mut rec);
        rec.rrects
    }

    #[test]
    fn unthemed_paint_uses_fallback_constants() {
        assert_eq!(paint_colors(0.5, None), vec![TRACK, FILL, THUMB_FILL]);
    }

    #[test]
    fn themed_paint_resolves_the_scheme_s_slider_roles() {
        let theme = Theme::neutral();
        let scheme = theme.scheme();
        assert_eq!(
            paint_colors(0.5, Some(&theme)),
            vec![
                scheme.surface_container_highest,
                scheme.primary,
                scheme.primary
            ],
        );
    }

    #[test]
    fn non_cupertino_and_unthemed_paint_have_no_reflective_treatment() {
        // No draw_shadow/fill_rounded_rect_brush call leaks into the default
        // (or unthemed) path — only a `Cupertino`-tagged theme takes the
        // reflective branch.
        let mut unthemed = widget(0.5);
        let mut rec = TrackRecorder::default();
        let mut ctx = PaintCtx::new(Point::ZERO, Size::new(200.0, HEIGHT));
        unthemed.paint(&mut ctx, &mut rec);
        assert_eq!(rec.rrects.len(), 3, "track + fill + thumb, nothing else");
        assert!(rec.shadows.is_empty());
        assert!(rec.brushes.is_empty());

        let theme = Theme::neutral();
        assert_ne!(
            theme.design_language,
            DesignLanguage::Cupertino,
            "the default path under test must not be the Cupertino one"
        );
        let mut themed = widget(0.5);
        let mut rec = TrackRecorder::default();
        let mut ctx = PaintCtx::new(Point::ZERO, Size::new(200.0, HEIGHT)).with_theme(&theme);
        themed.paint(&mut ctx, &mut rec);
        assert_eq!(rec.rrects.len(), 3);
        assert!(rec.shadows.is_empty());
        assert!(rec.brushes.is_empty());
    }

    /// A `Cupertino`-tagged theme carrying a translucent `control` glass tier
    /// — the shape a Cupertino design system installs, built inline here
    /// because no design language ships in this crate. The shadow/hairline
    /// values are arbitrary-but-distinctive: the branch under test reads them
    /// straight off the theme, so what matters is that the assertions below
    /// track THESE numbers rather than a hardcoded recipe.
    fn cupertino_theme() -> Theme {
        Theme::builder(Theme::neutral())
            .design_language(DesignLanguage::Cupertino)
            .map_glass(|mut g| {
                g.control = GlassMaterial {
                    blur_radius_intent: 15.0,
                    fills_light: Vec::new(),
                    fills_dark: Vec::new(),
                    hairline_alpha: 0.3,
                    shadow: frust_theme::ShadowSpec {
                        y_offset: 2.0,
                        blur_std_dev: 4.0,
                        color_alpha: 0.12,
                    },
                };
                g
            })
            .build()
    }

    #[test]
    fn cupertino_themed_paint_uses_the_larger_reflective_knob() {
        let theme = cupertino_theme();
        assert_eq!(theme.design_language, DesignLanguage::Cupertino);
        let mut w = widget(0.5);
        let mut rec = TrackRecorder::default();
        let mut ctx = PaintCtx::new(Point::ZERO, Size::new(200.0, HEIGHT)).with_theme(&theme);
        w.paint(&mut ctx, &mut rec);

        // track + fill + knob base fill (white, unlike the Material path's
        // tinted `THUMB_FILL`).
        assert_eq!(rec.rrects.len(), 3);
        assert_eq!(rec.rrects[2], CUPERTINO_THUMB_FILL);

        assert_eq!(rec.shadows.len(), 1, "one drop shadow under the knob");
        let expected = theme.glass.control.shadow;
        assert_eq!(
            rec.shadows[0].2,
            CUPERTINO_THUMB / 2.0,
            "circular, knob radius"
        );
        assert_eq!(rec.shadows[0].3, expected.blur_std_dev);

        assert_eq!(rec.brushes.len(), 1, "one specular gradient highlight");
        assert_eq!(
            rec.brushes[0].2,
            CUPERTINO_THUMB / 2.0,
            "circular, knob radius"
        );
        match &rec.brushes[0].3 {
            Brush::Gradient(g) => assert_eq!(g.stops.len(), 2, "peak + fade-to-transparent"),
            _ => panic!("expected a gradient brush for the specular highlight"),
        }
    }

    #[test]
    fn rebuild_adopts_new_value_without_self_mutation() {
        let mut counter = 0u64;
        let prev = slider::<Val, _>(0.2, |_s, _v| {});
        let mut w = View::<Val>::build(&prev, &mut BuildCtx::new(&mut counter));
        assert_eq!(w.value, 0.2);
        let next = slider::<Val, _>(0.8, |_s, _v| {});
        View::<Val>::rebuild(&next, &prev, &mut w, &mut BuildCtx::new(&mut counter));
        assert_eq!(w.value, 0.8);
    }

    mod keyboard {
        use super::*;
        use frust_core::{DiscardScene, FrameTime, RenderRoot};

        fn key(named: NamedKey, repeat: bool) -> InputEvent {
            InputEvent::Key(KeyEvent {
                key: Key::Named(named),
                modifiers: Modifiers::default(),
                repeat,
            })
        }

        #[test]
        fn a_press_keeps_focus_so_the_next_tab_moves_to_the_next_stop() {
            let mut logic = |s: &mut Val| {
                crate::column()
                    .child(slider(0.5, |s: &mut Val, _| s.changes += 1))
                    .child(slider(s.value, |s: &mut Val, _| s.changes += 10))
            };
            let mut root: RenderRoot<Val, crate::FlexView<Val>> = RenderRoot::new();
            let mut state = Val {
                value: 0.5,
                changes: 0,
            };
            root.rebuild(&mut logic, &mut state);
            root.layout(Size::new(200.0, 100.0));
            root.paint(&mut DiscardScene, FrameTime::ZERO);
            root.event(&mut state, &ev(PointerPhase::Down, 50.0));
            root.event(&mut state, &ev(PointerPhase::Up, 50.0));
            assert_eq!(state.changes, 1);
            root.event(&mut state, &key(NamedKey::Tab, false));
            root.event(&mut state, &key(NamedKey::ArrowRight, false));
            assert_eq!(state.changes, 11, "Tab went to the second slider");
        }

        #[test]
        fn a_touch_tap_changes_the_value_without_claiming_focus() {
            let mut logic = |s: &mut Val| {
                crate::column().child(slider(s.value, |s: &mut Val, _| s.changes += 1))
            };
            let mut root: RenderRoot<Val, crate::FlexView<Val>> = RenderRoot::new();
            let mut state = Val {
                value: 0.5,
                changes: 0,
            };
            root.rebuild(&mut logic, &mut state);
            root.layout(Size::new(200.0, 100.0));
            root.paint(&mut DiscardScene, FrameTime::ZERO);
            for phase in [PointerPhase::Down, PointerPhase::Up] {
                let InputEvent::Pointer(event) = ev(phase, 50.0) else {
                    unreachable!()
                };
                let contact = InputEvent::PointerContact {
                    pointer_id: frust_core::event::PointerId::touch(0),
                    event,
                };
                root.event(&mut state, &contact);
            }
            assert_eq!(state.changes, 1);
            assert!(!root.is_focus_active(), "a tap leaves focus alone");
        }

        #[test]
        fn tab_focuses_the_slider_then_arrows_step_it() {
            assert!(widget(0.5).is_focusable());
            let mut logic = |s: &mut Val| {
                crate::column().child(slider(s.value, |s: &mut Val, v: f64| {
                    s.value = v;
                    s.changes += 1;
                }))
            };
            let mut root: RenderRoot<Val, crate::FlexView<Val>> = RenderRoot::new();
            let mut state = Val {
                value: 0.5,
                changes: 0,
            };
            let mut frame = |root: &mut RenderRoot<Val, _>, state: &mut Val| {
                root.rebuild(&mut logic, state);
                root.layout(Size::new(200.0, 100.0));
                root.paint(&mut DiscardScene, FrameTime::ZERO);
            };
            frame(&mut root, &mut state);
            root.event(&mut state, &key(NamedKey::ArrowRight, false));
            assert_eq!(state.changes, 0, "an unfocused slider takes no keys");

            root.event(&mut state, &key(NamedKey::Tab, false));
            assert!(root.is_focus_active());
            assert!(
                root.event(&mut state, &key(NamedKey::ArrowRight, false))
                    .handled
            );
            assert!((state.value - 0.55).abs() < 1e-9);
            frame(&mut root, &mut state);
            root.event(&mut state, &key(NamedKey::ArrowDown, true));
            assert!((state.value - 0.5).abs() < 1e-9, "auto-repeat steps too");
            frame(&mut root, &mut state);
            root.event(&mut state, &key(NamedKey::End, false));
            assert_eq!(state.value, 1.0);
            frame(&mut root, &mut state);
            let changes = state.changes;
            assert!(
                root.event(&mut state, &key(NamedKey::ArrowUp, false))
                    .handled
            );
            assert_eq!(
                state.changes, changes,
                "the end of the track reports nothing"
            );
            root.event(&mut state, &key(NamedKey::Home, false));
            assert_eq!(state.value, 0.0);
        }

        #[test]
        fn chorded_and_other_keys_are_not_navigation() {
            let shift = Modifiers {
                shift: true,
                ..Modifiers::default()
            };
            let chorded = KeyEvent {
                key: Key::Named(NamedKey::ArrowLeft),
                modifiers: shift,
                repeat: false,
            };
            assert_eq!(value_from_key(&chorded, 0.5, KEY_STEP), None);
            let enter = KeyEvent {
                key: Key::Named(NamedKey::Enter),
                modifiers: Modifiers::default(),
                repeat: false,
            };
            assert_eq!(value_from_key(&enter, 0.5, KEY_STEP), None);
            let left = KeyEvent {
                key: Key::Named(NamedKey::ArrowLeft),
                ..enter
            };
            assert_eq!(
                value_from_key(&left, 0.02, KEY_STEP),
                Some(0.0),
                "clamped at the start"
            );
        }
    }

    #[test]
    fn focus_is_published_in_semantics_after_tab_and_cleared_after_an_empty_tap() {
        crate::focus_test_support::assert_tab_focuses_and_empty_tap_clears(
            Role::Slider,
            |_: &mut ()| crate::column().child(slider(0.5, |_: &mut (), _| {})),
        );
    }

    #[test]
    fn keyboard_focus_draws_a_ring_that_a_press_does_not() {
        crate::focus_test_support::assert_ring_follows_keyboard_focus(|_: &mut ()| {
            crate::column()
                .child(slider(0.5, |_: &mut (), _| {}))
                .child(crate::text_input("", |_: &mut (), _| {}))
        });
    }
}
