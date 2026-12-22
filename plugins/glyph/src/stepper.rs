//! [`glyph_stepper`]/[`GlyphStepperView`]: the Glyph numeric stepper, a minus
//! button, the value readout and a plus button, for settings such as a font
//! size.
//!
//! The control is **controlled**: it draws the value the app passed in and
//! never changes it itself. A press, an auto-repeat step, an arrow key or an
//! accessibility action *requests* the next value through `on_change`, and the
//! app feeds the confirmed value back on its next rebuild.
//!
//! # Behaviour
//!
//! - A primary press on a button requests one step at once. Holding it for
//!   [`STEPPER_REPEAT_DELAY`] then requests a further step every [`STEPPER_REPEAT_INTERVAL`],
//!   timed on the raw input clock (the one the auto-scroll repeat reads, so an
//!   animation time scale never slows it). The repeat is driven from paint:
//!   while a button is held the widget asks for frames, queues each step, and
//!   delivers it on the `Housekeeping` pass, which is the only place a
//!   state-bearing callback may run.
//! - The repeat stops when the value reaches the bound, on release, when the
//!   pointer leaves the button, on `Cancel`, and on teardown. A resting
//!   stepper requests no frames.
//! - Steps land on the grid `min + n * step` (the grid starts at `0` without a
//!   range). An off-grid value steps to the nearest grid line in the direction
//!   pressed. The result is clamped to the range; a bound that is not on the
//!   grid is still reached exactly.
//! - Minus is disabled at `min` and plus at `max`. A disabled button takes a
//!   press but changes nothing.
//! - With keyboard focus, ArrowUp/ArrowRight increment, ArrowDown/ArrowLeft
//!   decrement, and Home/End jump to `min`/`max` when a range is set.
//!
//! # Look
//!
//! Each button is a square of `button_size` on a raised fill with a hairline
//! outline, its corners rounded to the theme's `shape.medium` unless
//! [`GlyphStepperView::button_radius`] sets them. Its hit target is at least
//! [`STEPPER_MIN_TARGET`] square, centred on the drawn square, so a small button
//! still meets the touch minimum. The value is centred in the value area at
//! [`VALUE_FONT_SIZE`] (or [`GlyphStepperView::value_size`]), and an optional
//! unit follows it dimmed at [`UNIT_FONT_SIZE`].
//!
//! The value area defaults to [`DEFAULT_WIDTH`], widened when the widest of the
//! formatted range bounds needs more room. The width is a monospace estimate
//! (see [`VALUE_ADVANCE`]), not a measured layout. `.width` sets it exactly.
//!
//! # Semantics
//!
//! One `SpinButton` node carrying the formatted value plus unit as its value
//! text, the numeric value, the range and step, and the `Increment`,
//! `Decrement` and `SetValue` actions. A disabled stepper publishes no
//! actions.

use std::rc::Rc;
use std::time::Duration;

use frust::Theme;
use frust::authoring::text::{FontFamily, GenericSlot, TextContext, TextLayout, TextStyle};
use frust::authoring::{
    Action, BoxConstraints, BuildCtx, ChangeFlags, ErasedArgCallback, EventCtx, EventResult,
    InputEvent, Key, KeyEvent, LayoutCtx, Modifiers, NamedKey, PaintCtx, PaintScene, PointerEvent,
    PointerPhase, PointerSource, Role, SemanticsCtx, View, Widget, mark_pending_result_flush,
};
use kurbo::{Point, Rect, RoundedRect, Shape, Size, Vec2};
use peniko::{Brush, Color};

use crate::badge::LayoutGuard;
use crate::press::presses;

/// The value area's width when no wider bound needs it, logical px.
const DEFAULT_WIDTH: f64 = 56.0;
/// The drawn button's edge when none is given, logical px.
const DEFAULT_BUTTON_SIZE: f64 = 40.0;
/// The smallest hit target a button ever gets, logical px.
pub const STEPPER_MIN_TARGET: f64 = 44.0;
/// How long a held button waits before its first auto-repeat step.
pub const STEPPER_REPEAT_DELAY: Duration = Duration::from_millis(400);
/// The steady interval between auto-repeat steps once repeating.
pub const STEPPER_REPEAT_INTERVAL: Duration = Duration::from_millis(80);
/// Button corner radius fallback: the Glyph `--radius-md` token (10 px).
/// Themed sites read `shape.medium` instead.
const BUTTON_RADIUS: f64 = 10.0;
/// The button outline's width, logical px.
const BORDER_W: f64 = 1.0;
/// The minus and plus glyph's bar thickness, logical px.
const BAR_W: f64 = 2.0;
/// A bar's length as a fraction of the drawn button's edge.
const BAR_FRACTION: f64 = 0.4;
/// The value readout's font size, logical px.
const VALUE_FONT_SIZE: f32 = 15.0;
/// The unit suffix's font size, logical px.
const UNIT_FONT_SIZE: f32 = 12.0;
/// Estimated advance of one value character: 0.6 em of a 15 px monospace face.
const VALUE_ADVANCE: f64 = 9.0;
/// Estimated advance of one unit character: 0.6 em of a 12 px monospace face.
const UNIT_ADVANCE: f64 = 7.2;
/// Space between the value and its unit, logical px.
const UNIT_GAP: f64 = 4.0;
/// Horizontal padding the default value width keeps around its text, logical px.
const VALUE_PAD: f64 = 8.0;
/// Alpha a disabled button and its glyph paint at.
const DISABLED_ALPHA: f32 = 0.38;
/// Alpha of the hover wash.
const HOVER_WASH_ALPHA: f32 = 0.06;
/// Alpha of the press wash.
const PRESS_WASH_ALPHA: f32 = 0.12;
/// The focus ring's stroke width, logical px.
const FOCUS_RING_W: f64 = 2.0;
/// Corner-rounding tolerance for stroked outlines.
const PATH_TOLERANCE: f64 = 0.1;
// ---- Unthemed fallback constants (Glyph **dark** values) -------------------

/// Button fill — themed `surface_container_high`.
const STEPPER_FILL: Color = Color::from_rgb8(0x1e, 0x23, 0x30);
/// Button outline — themed `outline_variant`.
const STEPPER_BORDER: Color = Color::from_rgb8(0x2a, 0x2d, 0x33);
/// Value and glyph ink — themed `on_surface`.
const STEPPER_INK: Color = Color::from_rgb8(0xf2, 0xea, 0xd9);
/// Unit ink — themed `on_surface_variant`.
const STEPPER_MUTED: Color = Color::from_rgb8(0xa3, 0x9c, 0x88);
/// Focus ring — themed `primary`.
const STEPPER_ACCENT: Color = Color::from_rgb8(0xff, 0xb6, 0x27);

/// The stepper's resolved colours.
#[derive(Clone, Copy)]
struct StepperColors {
    fill: Color,
    border: Color,
    ink: Color,
    muted: Color,
    accent: Color,
}

/// Resolve the stepper's colours from the theme, falling back to the Glyph
/// **dark** constants with no theme threaded.
fn resolve_colors(theme: Option<&Theme>) -> StepperColors {
    match theme {
        Some(theme) => {
            let s = theme.scheme();
            StepperColors {
                fill: s.surface_container_high,
                border: s.outline_variant,
                ink: s.on_surface,
                muted: s.on_surface_variant,
                accent: s.primary,
            }
        }
        None => StepperColors {
            fill: STEPPER_FILL,
            border: STEPPER_BORDER,
            ink: STEPPER_INK,
            muted: STEPPER_MUTED,
            accent: STEPPER_ACCENT,
        },
    }
}

/// `color` with its alpha channel replaced by `alpha`.
fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

/// Glyph's UI face stack (IBM Plex Mono): the runs' unthemed family.
fn ui_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// Which way a button steps: minus is [`Dir::Minus`], plus is [`Dir::Plus`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dir {
    Minus,
    Plus,
}

/// Where a pointer position lands on the stepper.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Outside,
    Value,
    Button(Dir),
}

/// The most decimal places the grid tidy-up works at. A step finer than
/// `10^-MAX_DECIMALS` still moves the value, but its results are not tidied.
const MAX_DECIMALS: u32 = 12;

/// The largest move, as a part of one step, the grid tidy-up may make. A
/// larger move would change which value the step lands on, so it is float
/// noise only below this.
const TIDY_STEP_FRACTION: f64 = 1e-6;

/// The decimal places `x` needs to be exact, the fewest up to
/// [`MAX_DECIMALS`]. Zero needs none.
fn decimals_of(x: f64) -> u32 {
    if x == 0.0 || !x.is_finite() {
        return 0;
    }
    for d in 0..=MAX_DECIMALS {
        let scaled = x.abs() * 10f64.powi(d as i32);
        let whole = scaled.round();
        if whole >= 1.0 && (scaled - whole).abs() <= 1e-9 * whole {
            return d;
        }
    }
    MAX_DECIMALS
}

/// The decimals the grid `min + n * step` needs: enough for both `min` and
/// `step`.
fn grid_decimals(min: Option<f64>, step: f64) -> u32 {
    decimals_of(step).max(min.map_or(0, decimals_of))
}

/// `value` rounded to `decimals` places, so a grid sum such as `3 * 0.1` reads
/// back as `0.3`. A value too large to scale exactly is returned as is.
fn round_to_decimals(value: f64, decimals: u32) -> f64 {
    let scale = 10f64.powi(decimals as i32);
    let scaled = value * scale;
    if !scaled.is_finite() || scaled.abs() >= 9e15 {
        return value;
    }
    scaled.round() / scale
}

/// The default text for a value on a range-less grid: integer when the step is
/// whole, otherwise the fewest decimals that show the step.
#[cfg(test)]
fn default_format(value: f64, step: f64) -> String {
    format_decimals(value, decimals_of(step))
}

/// `value` with exactly `decimals` places.
fn format_decimals(value: f64, decimals: u32) -> String {
    format!("{:.*}", decimals as usize, value)
}

/// Clamp `value` into `[min, max]`, whichever bounds are set.
fn clamp_to_range(value: f64, min: Option<f64>, max: Option<f64>) -> f64 {
    let mut v = value;
    if let Some(lo) = min {
        v = v.max(lo);
    }
    if let Some(hi) = max {
        v = v.min(hi);
    }
    v
}

/// The grid point at `index`, tidied to the grid's decimals.
///
/// The tidy-up exists only to remove float noise (`3 * 0.1` reads back as
/// `0.3`), so it is kept only when it moves the value by a negligible part of
/// a step. Otherwise the untidied sum is returned: a step finer than the tidy
/// precision, or a bound with more decimals than the tidy-up counted, still
/// lands on its own grid line instead of being rounded onto another one.
fn grid_point(origin: f64, index: f64, step: f64, min: Option<f64>) -> f64 {
    let raw = origin + index * step;
    let tidy = round_to_decimals(raw, grid_decimals(min, step));
    let noise = (step.abs() * TIDY_STEP_FRACTION)
        .max(raw.abs() * 4.0 * f64::EPSILON)
        .min(step.abs() * 0.25);
    if (tidy - raw).abs() <= noise {
        tidy
    } else {
        raw
    }
}

/// How far apart two values must be to count as different grid positions:
/// the float error a value of this size can carry, never less than the move
/// the tidy-up may make ([`TIDY_STEP_FRACTION`] of a step, so a line's raw and
/// tidied forms count as the same position) and never as much as half a step.
fn grid_slack(value: f64, origin: f64, step: f64) -> f64 {
    let magnitude = value.abs().max(origin.abs());
    (step.abs() * TIDY_STEP_FRACTION)
        .max(magnitude * 8.0 * f64::EPSILON)
        .min(step.abs() * 0.25)
}

/// The value one step from `value` in `dir`: the nearest grid line in that
/// direction, tidied, then clamped to the range. Returns `value` unchanged at
/// a bound. A non-finite `value` starts from `min` (else `max`); with neither
/// bound it is returned as is.
///
/// The line is chosen by comparing the grid lines around `value` with it, not
/// by trusting the index `(value - origin) / step` computes: that quotient
/// carries float error that grows with the value's size, and a tidied value
/// sits a little off its exact line, so the index alone can name the line the
/// value is already on.
fn step_value(value: f64, dir: Dir, min: Option<f64>, max: Option<f64>, step: f64) -> f64 {
    if !value.is_finite() {
        return match min.or(max) {
            Some(start) => start,
            None => value,
        };
    }
    let origin = min.unwrap_or(0.0);
    let nearest = ((value - origin) / step).round();
    if !nearest.is_finite() {
        return value;
    }
    let slack = grid_slack(value, origin, step);
    let offsets: [f64; 3] = match dir {
        Dir::Plus => [-1.0, 0.0, 1.0],
        Dir::Minus => [1.0, 0.0, -1.0],
    };
    for offset in offsets {
        let line = grid_point(origin, nearest + offset, step, min);
        let beyond = match dir {
            Dir::Plus => line - value > slack,
            Dir::Minus => value - line > slack,
        };
        if beyond {
            // A value outside the range must not be pulled back across it by
            // a step that points away from the range.
            let next = clamp_to_range(line, min, max);
            let same_way = match dir {
                Dir::Plus => next > value,
                Dir::Minus => next < value,
            };
            return if same_way { next } else { value };
        }
    }
    // No neighbouring line is representably past `value` (the step is below
    // the float spacing here): there is nothing to step to.
    value
}

/// The nearest grid value to `value` (used for `SetValue`), clamped to the
/// range. `NaN` is returned as is.
fn snap_to_grid(value: f64, min: Option<f64>, max: Option<f64>, step: f64) -> f64 {
    if value.is_nan() {
        return value;
    }
    let origin = min.unwrap_or(0.0);
    let index = ((value - origin) / step).round();
    if !index.is_finite() {
        return clamp_to_range(value, min, max);
    }
    clamp_to_range(grid_point(origin, index, step, min), min, max)
}

/// The value a step asks for, or `None` when it would not be a finite value
/// different from `value`. Everything sent to `on_change` goes through here.
fn request_step(
    value: f64,
    dir: Dir,
    min: Option<f64>,
    max: Option<f64>,
    step: f64,
) -> Option<f64> {
    let next = step_value(value, dir, min, max, step);
    (next.is_finite() && next != value).then_some(next)
}

/// The value a `SetValue` asks for, under the same rule as [`request_step`].
/// A target equal to `value` asks for nothing.
fn request_snap(value: f64, min: Option<f64>, max: Option<f64>, step: f64, to: f64) -> Option<f64> {
    if to == value {
        // Asking for the shown value is never a change, even when that value
        // is off the grid (a bound the grid does not reach).
        return None;
    }
    let next = snap_to_grid(to, min, max, step);
    (next.is_finite() && next != value).then_some(next)
}

/// A view-held, typed change callback (erased on build/rebuild).
type OnChange<State> = Rc<dyn Fn(&mut State, f64)>;
/// A value-to-text formatter.
type Formatter = Rc<dyn Fn(f64) -> String>;

/// A declarative Glyph numeric stepper. See the [module docs](self).
pub struct GlyphStepperView<State: 'static> {
    value: f64,
    on_change: Option<OnChange<State>>,
    min: Option<f64>,
    max: Option<f64>,
    step: f64,
    format: Option<Formatter>,
    unit: Option<String>,
    enabled: bool,
    width: Option<f64>,
    button_size: f64,
    button_radius: Option<f64>,
    value_font_size: f32,
}

/// Create a stepper reflecting `value`. It reports requested values through
/// [`GlyphStepperView::on_change`] and never changes its own value.
///
/// A non-finite `value` is shown as given, and `on_change` is never sent a
/// non-finite number. A press, key or action from a non-finite value requests
/// the range's `min` (else its `max`) as the starting point, and requests
/// nothing when no bound is set.
pub fn glyph_stepper<State: 'static>(value: f64) -> GlyphStepperView<State> {
    GlyphStepperView {
        value,
        on_change: None,
        min: None,
        max: None,
        step: 1.0,
        format: None,
        unit: None,
        enabled: true,
        width: None,
        button_size: DEFAULT_BUTTON_SIZE,
        button_radius: None,
        value_font_size: VALUE_FONT_SIZE,
    }
}

impl<State: 'static> GlyphStepperView<State> {
    /// Fire `on_change(state, requested)` when a press, a held repeat, a key or
    /// an accessibility action asks for a new value.
    pub fn on_change(mut self, on_change: impl Fn(&mut State, f64) + 'static) -> Self {
        self.on_change = Some(Rc::new(on_change));
        self
    }

    /// Bound the value to `[min, max]`. Minus is disabled at `min` and plus at
    /// `max`, and Home/End jump to the bounds.
    ///
    /// A non-finite bound is ignored (that side stays unbounded), and
    /// `min > max` is normalised by swapping the two.
    pub fn range(mut self, min: f64, max: f64) -> Self {
        let (min, max) = match (min.is_finite(), max.is_finite()) {
            (true, true) if min > max => (Some(max), Some(min)),
            (true, true) => (Some(min), Some(max)),
            (true, false) => (Some(min), None),
            (false, true) => (None, Some(max)),
            (false, false) => (None, None),
        };
        self.min = min;
        self.max = max;
        self
    }

    /// The step a press moves by. A non-finite or non-positive step falls back
    /// to `1.0`. Steps down to `1e-12` land tidily on the grid; a finer step
    /// still moves the value one grid line at a time but its results are not
    /// rounded.
    pub fn step(mut self, step: f64) -> Self {
        self.step = if step.is_finite() && step > 0.0 {
            step
        } else {
            1.0
        };
        self
    }

    /// Format the value's text. The default shows the fewest decimals that
    /// show the grid: enough for the step and for both range bounds.
    pub fn format(mut self, format: impl Fn(f64) -> String + 'static) -> Self {
        self.format = Some(Rc::new(format));
        self
    }

    /// A dim suffix after the value, such as `"pt"`.
    pub fn unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    /// Whether the stepper responds. A disabled stepper takes no press, key or
    /// action and is not a Tab stop.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// The value area's width, set exactly. Without it the width is
    /// [`DEFAULT_WIDTH`], widened for the widest range bound.
    pub fn width(mut self, width: f64) -> Self {
        self.width = Some(width);
        self
    }

    /// The drawn button's edge. A hit target stays at least [`STEPPER_MIN_TARGET`].
    /// A non-finite or non-positive size falls back to the default of 40.
    pub fn button_size(mut self, button_size: f64) -> Self {
        self.button_size = if button_size.is_finite() && button_size > 0.0 {
            button_size
        } else {
            DEFAULT_BUTTON_SIZE
        };
        self
    }

    /// The button's corner radius, in logical px, in place of the theme's
    /// `shape.medium`. It is clamped to half the drawn button's edge. The focus
    /// ring around the stepper follows it too: the ring's corners take this
    /// radius (not clamped to the button's edge) plus half the ring's width.
    /// A negative or non-finite radius falls back to the theme.
    pub fn button_radius(mut self, radius: f64) -> Self {
        self.button_radius = (radius.is_finite() && radius >= 0.0).then_some(radius);
        self
    }

    /// The value readout's font size, in logical px, in place of
    /// [`VALUE_FONT_SIZE`]. The default value area widens with it. A non-finite
    /// or non-positive size falls back to the default.
    pub fn value_size(mut self, size: f32) -> Self {
        self.value_font_size = if size.is_finite() && size > 0.0 {
            size
        } else {
            VALUE_FONT_SIZE
        };
        self
    }

    /// The text the value shows.
    fn text_for(&self, value: f64) -> String {
        match &self.format {
            Some(format) => format(value),
            None => {
                let decimals =
                    grid_decimals(self.min, self.step).max(self.max.map_or(0, decimals_of));
                format_decimals(value, decimals)
            }
        }
    }

    /// The value area's width: the explicit one, else [`DEFAULT_WIDTH`] widened
    /// for the widest formatted bound plus the unit.
    fn value_width(&self) -> f64 {
        if let Some(width) = self.width {
            return width;
        }
        let widest = match (self.min, self.max) {
            (Some(lo), Some(hi)) => self
                .text_for(lo)
                .chars()
                .count()
                .max(self.text_for(hi).chars().count()),
            _ => 0,
        };
        let unit_room = self
            .unit
            .as_ref()
            .map_or(0.0, |u| UNIT_GAP + u.chars().count() as f64 * UNIT_ADVANCE);
        let advance = VALUE_ADVANCE * f64::from(self.value_font_size) / f64::from(VALUE_FONT_SIZE);
        let needed = widest as f64 * advance + unit_room + VALUE_PAD;
        DEFAULT_WIDTH.max(needed)
    }
}

/// The retained widget for a [`GlyphStepperView`].
pub struct GlyphStepperWidget {
    /// The app-confirmed value (source of truth; adopted on `rebuild`).
    value: f64,
    min: Option<f64>,
    max: Option<f64>,
    step: f64,
    enabled: bool,
    value_label: GlyphLabel,
    unit_label: Option<GlyphLabel>,
    value_width: f64,
    button_size: f64,
    /// The radius override; `None` follows the theme.
    button_radius: Option<f64>,
    /// The value readout's font size.
    value_font_size: f32,
    on_change: Option<ErasedArgCallback<f64>>,

    /// The widget's size from the last layout.
    size: Size,
    /// The value and unit run sizes from the last layout.
    value_size: Size,
    unit_size: Size,
    /// The button the pointer is over, self-corrected from `PaintCtx::is_hovered`.
    hovered: Option<Dir>,
    /// The press that is repeating: which button, when it started, and how many
    /// repeat steps have been queued.
    hold: Option<Hold>,
    /// A repeat step queued in paint, delivered on the `Housekeeping` pass.
    pending: Option<f64>,
}

/// An armed press on a button.
#[derive(Clone, Copy)]
struct Hold {
    dir: Dir,
    started: frust::FrameTime,
    repeats: u32,
}

impl<State: 'static> View<State> for GlyphStepperView<State> {
    type Element = GlyphStepperWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> GlyphStepperWidget {
        GlyphStepperWidget {
            value: self.value,
            min: self.min,
            max: self.max,
            step: self.step,
            enabled: self.enabled,
            value_label: GlyphLabel::new(self.text_for(self.value)),
            unit_label: self.unit.as_ref().map(|u| GlyphLabel::new(u.clone())),
            value_width: self.value_width(),
            button_size: self.button_size,
            button_radius: self.button_radius,
            value_font_size: self.value_font_size,
            on_change: self
                .on_change
                .as_ref()
                .map(frust::authoring::erase_callback_arg),
            size: Size::ZERO,
            value_size: Size::ZERO,
            unit_size: Size::ZERO,
            hovered: None,
            hold: None,
            pending: None,
        }
    }

    fn rebuild(
        &self,
        _prev: &Self,
        element: &mut GlyphStepperWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        // Closures aren't comparable — always reinstall the adapter.
        element.on_change = self
            .on_change
            .as_ref()
            .map(frust::authoring::erase_callback_arg);

        let text = self.text_for(self.value);
        let value_width = self.value_width();
        let text_changed = element.value_label.content != text;
        let unit_changed =
            element.unit_label.as_ref().map(|l| l.content.as_str()) != self.unit.as_deref();
        let width_changed = element.value_width != value_width;
        let button_changed = element.button_size != self.button_size;
        let font_changed = element.value_font_size != self.value_font_size;
        let enabled_changed = element.enabled != self.enabled;

        if text_changed {
            element.value_label.set_content(text);
        }
        if unit_changed {
            element.unit_label = self.unit.as_ref().map(|u| GlyphLabel::new(u.clone()));
        }
        element.value = self.value;
        element.min = self.min;
        element.max = self.max;
        element.step = self.step;
        element.value_width = value_width;
        element.button_size = self.button_size;
        element.button_radius = self.button_radius;
        element.value_font_size = self.value_font_size;
        element.enabled = self.enabled;
        if !self.enabled {
            element.end_hold();
        }

        let mut flags = ChangeFlags::PAINT;
        if text_changed
            || unit_changed
            || width_changed
            || button_changed
            || font_changed
            || enabled_changed
        {
            flags |= ChangeFlags::LAYOUT;
        }
        flags
    }

    fn teardown(&self, element: &mut GlyphStepperWidget, _ctx: &mut BuildCtx<'_>) {
        element.end_hold();
    }
}

impl GlyphStepperWidget {
    /// The hit target edge: the drawn button, but never under [`STEPPER_MIN_TARGET`].
    fn target(&self) -> f64 {
        self.button_size.max(STEPPER_MIN_TARGET)
    }

    /// The whole control's local bounds.
    fn bounds(&self) -> Rect {
        let t = self.target();
        Rect::new(0.0, 0.0, 2.0 * t + self.value_width, t)
    }

    /// The value area, between the two button targets.
    fn value_rect(&self) -> Rect {
        let t = self.target();
        Rect::new(t, 0.0, t + self.value_width, t)
    }

    /// A button's hit target: the square slot at its end of the control.
    fn button_slot(&self, dir: Dir) -> Rect {
        let t = self.target();
        match dir {
            Dir::Minus => Rect::new(0.0, 0.0, t, t),
            Dir::Plus => Rect::new(t + self.value_width, 0.0, 2.0 * t + self.value_width, t),
        }
    }

    /// Whether `dir` is at its bound, so its button is disabled.
    fn at_bound(&self, dir: Dir) -> bool {
        match dir {
            Dir::Minus => self.min.is_some_and(|lo| self.value <= lo),
            Dir::Plus => self.max.is_some_and(|hi| self.value >= hi),
        }
    }

    /// The value a step in `dir` asks for, if it is a finite, different one.
    fn request(&self, dir: Dir) -> Option<f64> {
        request_step(self.value, dir, self.min, self.max, self.step)
    }

    /// Whether a press on `dir` would change the value.
    fn live(&self, dir: Dir) -> bool {
        self.enabled && !self.at_bound(dir) && self.request(dir).is_some()
    }

    fn hit(&self, p: Point) -> Hit {
        if !self.bounds().contains(p) {
            return Hit::Outside;
        }
        for dir in [Dir::Minus, Dir::Plus] {
            if self.button_slot(dir).contains(p) {
                return Hit::Button(dir);
            }
        }
        Hit::Value
    }

    /// Report a requested value through the app's callback.
    fn report(&mut self, ctx: &mut EventCtx, value: f64) {
        if let Some(cb) = self.on_change.as_mut() {
            cb(ctx, value);
        }
    }

    /// Request one step in `dir` from the confirmed value.
    fn step_by(&mut self, ctx: &mut EventCtx, dir: Dir) {
        if let Some(next) = self.request(dir) {
            self.report(ctx, next);
        }
    }

    /// Stop any repeat and drop a step queued for it.
    fn end_hold(&mut self) {
        self.hold = None;
        self.pending = None;
    }

    /// Advance the auto-repeat from paint: queue the next step once its time
    /// comes, and keep asking for frames while a press is held.
    fn advance_hold(&mut self, ctx: &mut PaintCtx) {
        let Some(mut hold) = self.hold else {
            return;
        };
        if !self.live(hold.dir) {
            self.hold = None;
            return;
        }
        ctx.request_frame();
        let elapsed = ctx.input_time().saturating_sub(hold.started);
        let due = STEPPER_REPEAT_DELAY + STEPPER_REPEAT_INTERVAL * hold.repeats;
        if elapsed >= due && self.pending.is_none() {
            self.pending = self.request(hold.dir);
            hold.repeats += 1;
            self.hold = Some(hold);
            mark_pending_result_flush();
        }
    }

    fn take_focus(&self, ctx: &mut EventCtx) {
        // Only a mouse press claims focus; a touch tap leaves a focused field
        // its session (as the rail does).
        if ctx.pointer_id().source == PointerSource::Mouse {
            ctx.request_focus();
        }
    }

    /// A primary-button gesture.
    fn pointer(&mut self, ctx: &mut EventCtx, p: &PointerEvent) -> EventResult {
        if !self.enabled {
            return EventResult::Ignored;
        }
        match p.phase {
            PointerPhase::Down => {
                if !presses(p) {
                    return EventResult::Ignored;
                }
                match self.hit(p.position) {
                    Hit::Outside => EventResult::Ignored,
                    Hit::Value => {
                        self.take_focus(ctx);
                        EventResult::Handled
                    }
                    Hit::Button(dir) => {
                        self.take_focus(ctx);
                        if self.live(dir) {
                            self.step_by(ctx, dir);
                            self.hold = Some(Hold {
                                dir,
                                started: ctx.input_time(),
                                repeats: 0,
                            });
                            ctx.capture_pointer();
                        }
                        ctx.request_redraw();
                        EventResult::Handled
                    }
                }
            }
            PointerPhase::Move => {
                let here = self.hit(p.position);
                if let Some(hold) = self.hold {
                    if here != Hit::Button(hold.dir) {
                        // The pointer left the held button: the repeat stops.
                        self.end_hold();
                        ctx.request_redraw();
                    }
                    return EventResult::Handled;
                }
                let hovered = match here {
                    Hit::Button(dir) if self.live(dir) => Some(dir),
                    _ => None,
                };
                if hovered.is_some() {
                    ctx.claim_hover();
                }
                if hovered != self.hovered {
                    self.hovered = hovered;
                    ctx.request_redraw();
                }
                EventResult::Ignored
            }
            PointerPhase::Up | PointerPhase::Cancel => {
                if self.hold.is_none() {
                    return EventResult::Ignored;
                }
                self.end_hold();
                ctx.request_redraw();
                EventResult::Handled
            }
        }
    }

    /// A key while the stepper holds focus.
    fn key(&mut self, ctx: &mut EventCtx, key: &KeyEvent) -> EventResult {
        if key.modifiers != Modifiers::default() {
            return EventResult::Ignored;
        }
        let Key::Named(named) = &key.key else {
            return EventResult::Ignored;
        };
        let next = match named {
            NamedKey::ArrowUp | NamedKey::ArrowRight => self.request(Dir::Plus),
            NamedKey::ArrowDown | NamedKey::ArrowLeft => self.request(Dir::Minus),
            NamedKey::Home => match self.min {
                Some(lo) => Some(lo).filter(|lo| *lo != self.value),
                None => return EventResult::Ignored,
            },
            NamedKey::End => match self.max {
                Some(hi) => Some(hi).filter(|hi| *hi != self.value),
                None => return EventResult::Ignored,
            },
            _ => return EventResult::Ignored,
        };
        // An arrow at a bound is still answered, so it never scrolls an ancestor.
        if let Some(next) = next {
            self.report(ctx, next);
            ctx.request_redraw();
        }
        EventResult::Handled
    }

    /// An accessibility action routed to the stepper's node.
    fn semantics_action(
        &mut self,
        ctx: &mut EventCtx,
        action: &frust::authoring::SemanticsAction,
    ) -> EventResult {
        if !self.enabled || ctx.semantics_slot() != Some(0) {
            return EventResult::Ignored;
        }
        let next = match action.action {
            Action::Increment => self.request(Dir::Plus),
            Action::Decrement => self.request(Dir::Minus),
            Action::SetValue => match action.numeric_value() {
                Some(v) => request_snap(self.value, self.min, self.max, self.step, v),
                None => return EventResult::Ignored,
            },
            _ => return EventResult::Ignored,
        };
        if let Some(next) = next {
            self.report(ctx, next);
            ctx.request_redraw();
        }
        EventResult::Handled
    }

    /// The text a screen reader announces: the value plus its unit.
    fn accessible_value(&self) -> String {
        let mut text = self.value_label.content.clone();
        if let Some(unit) = &self.unit_label {
            text.push(' ');
            text.push_str(&unit.content);
        }
        text
    }
}

/// A minimal retained text run — see [`crate::badge`]'s `GlyphLabel`
/// (duplicated per file, matching this crate's small-helper convention).
struct GlyphLabel {
    content: String,
    layout: Option<TextLayout>,
    guard: LayoutGuard,
}

impl GlyphLabel {
    fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            layout: None,
            guard: LayoutGuard::default(),
        }
    }

    fn set_content(&mut self, content: impl Into<String>) {
        let content = content.into();
        if self.content != content {
            self.content = content;
            self.layout = None;
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, style: &TextStyle) -> Size {
        if let Some(cached) = &self.layout
            && self.guard.matches(style, None)
        {
            return cached.size();
        }
        let stamp = LayoutGuard::stamp(style);
        let text_ctx = ctx.text_context::<TextContext>();
        let laid = text_ctx.layout(&self.content, style, None);
        let size = laid.size();
        self.layout = Some(laid);
        self.guard.record(style, None, stamp);
        size
    }

    fn paint(&self, origin: Point, scene: &mut dyn PaintScene) {
        if let Some(layout) = &self.layout {
            for run in layout.to_scene_runs(origin) {
                scene.draw_glyph_run(run);
            }
        }
    }
}

impl Widget for GlyphStepperWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Resolve every style up front so the theme borrow ends before the
        // `&mut ctx` shaping calls below.
        let theme = Theme::from_layout_ctx(ctx);
        let colors = resolve_colors(theme);
        let family = theme.map_or_else(ui_face, |t| t.type_scale.body_large.family.clone());
        let (value_ink, unit_ink) = if self.enabled {
            (colors.ink, colors.muted)
        } else {
            (
                with_alpha(colors.ink, DISABLED_ALPHA),
                with_alpha(colors.muted, DISABLED_ALPHA),
            )
        };
        let value_style =
            TextStyle::new(self.value_font_size, value_ink).with_family(family.clone());
        let unit_style = TextStyle::new(UNIT_FONT_SIZE, unit_ink).with_family(family);

        self.value_size = self.value_label.layout(ctx, &value_style);
        self.unit_size = match self.unit_label.as_mut() {
            Some(unit) => unit.layout(ctx, &unit_style),
            None => Size::ZERO,
        };
        let size = bc.constrain(self.bounds().size());
        self.size = size;
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.advance_hold(ctx);
        // The widget the pointer left gets no event: self-correct.
        if !ctx.is_hovered() {
            self.hovered = None;
        }
        let theme = Theme::from_paint_ctx(ctx);
        let colors = resolve_colors(theme);
        let radius = self
            .button_radius
            .unwrap_or_else(|| theme.map_or(BUTTON_RADIUS, |t| t.shape.medium));
        let o = ctx.origin();
        let size = ctx.size();
        let ring = ctx.is_focused_for_ring();
        let side = self.button_size;

        for dir in [Dir::Minus, Dir::Plus] {
            let slot = self.button_slot(dir);
            let c = slot.center();
            let drawn = Rect::from_origin_size(
                Point::new(c.x - side / 2.0, c.y - side / 2.0),
                Size::new(side, side),
            );
            let live = self.live(dir);
            let alpha = if live { 1.0 } else { DISABLED_ALPHA };
            let r = radius.min(side / 2.0);
            let drawn_at = o + drawn.origin().to_vec2();

            scene.fill_rounded_rect(drawn_at, drawn.size(), r, with_alpha(colors.fill, alpha));
            if live {
                let wash = if self.hold.is_some_and(|h| h.dir == dir) {
                    Some(PRESS_WASH_ALPHA)
                } else if self.hovered == Some(dir) {
                    Some(HOVER_WASH_ALPHA)
                } else {
                    None
                };
                if let Some(wash) = wash {
                    scene.fill_rounded_rect(
                        drawn_at,
                        drawn.size(),
                        r,
                        with_alpha(colors.ink, wash),
                    );
                }
            }
            let outline = RoundedRect::from_rect(drawn.inflate(-BORDER_W, -BORDER_W), r);
            scene.stroke_path(
                o,
                &outline.to_path(PATH_TOLERANCE),
                BORDER_W,
                &Brush::Solid(with_alpha(colors.border, alpha)),
            );

            let bar_len = side * BAR_FRACTION;
            let ink = with_alpha(colors.ink, alpha);
            let horizontal = Size::new(bar_len, BAR_W);
            let h_at = o + Vec2::new(c.x - bar_len / 2.0, c.y - BAR_W / 2.0);
            scene.fill_rounded_rect(h_at, horizontal, BAR_W / 2.0, ink);
            if dir == Dir::Plus {
                let v_at = o + Vec2::new(c.x - BAR_W / 2.0, c.y - bar_len / 2.0);
                scene.fill_rounded_rect(v_at, Size::new(BAR_W, bar_len), BAR_W / 2.0, ink);
            }
        }

        // The value readout and unit, centred as one group in the value area.
        let vr = self.value_rect();
        let centre = vr.center();
        let group_w = self.value_size.width
            + self
                .unit_label
                .as_ref()
                .map_or(0.0, |_| UNIT_GAP + self.unit_size.width);
        let left = centre.x - group_w / 2.0;
        let value_at = o + Vec2::new(left, centre.y - self.value_size.height / 2.0);
        self.value_label.paint(value_at, scene);
        if let Some(unit) = &self.unit_label {
            let unit_at = o + Vec2::new(
                left + self.value_size.width + UNIT_GAP,
                centre.y - self.unit_size.height / 2.0,
            );
            unit.paint(unit_at, scene);
        }

        if ring && self.enabled {
            let ring_rect = Rect::from_origin_size(Point::ORIGIN, size)
                .inflate(FOCUS_RING_W / 2.0, FOCUS_RING_W / 2.0);
            let outline = RoundedRect::from_rect(ring_rect, radius + FOCUS_RING_W / 2.0);
            scene.stroke_path(
                o,
                &outline.to_path(PATH_TOLERANCE),
                FOCUS_RING_W,
                &Brush::Solid(colors.accent),
            );
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Housekeeping => {
                // Deliver a repeat step queued by paint; the broadcast itself is never consumed.
                if let Some(next) = self.pending.take()
                    && next != self.value
                {
                    self.report(ctx, next);
                }
                EventResult::Ignored
            }
            InputEvent::Semantics(action) => self.semantics_action(ctx, action),
            InputEvent::Key(key) if ctx.has_focus() && self.enabled => self.key(ctx, key),
            InputEvent::Pointer(p) => self.pointer(ctx, p),
            _ => EventResult::Ignored,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let text = self.accessible_value();
        let id = ctx.push_node(Role::SpinButton, |node| {
            if self.value.is_finite() {
                node.set_numeric_value(self.value);
            }
            if let Some(min) = self.min {
                node.set_min_numeric_value(min);
            }
            if let Some(max) = self.max {
                node.set_max_numeric_value(max);
            }
            node.set_numeric_value_step(self.step);
            node.set_value(text.as_str());
            if self.enabled {
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
                node.add_action(Action::SetValue);
            } else {
                node.set_disabled();
            }
        });
        if ctx.has_focus() {
            ctx.set_focused(id);
        }
    }

    /// One Tab stop while enabled.
    fn is_focusable(&self) -> bool {
        self.enabled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::authoring::{ActionData, PointerButton};
    use frust::{Brightness, FrameTime};
    use frust_core::{DiscardScene, RenderRoot};
    use std::any::Any;

    #[derive(Default)]
    struct Recorder {
        rrects: Vec<(Point, Size, f64, Color)>,
        strokes: Vec<Color>,
        glyph_colors: Vec<Color>,
        /// The font size and paint of each glyph run, in paint order.
        glyph_runs: Vec<(f32, Color)>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, radius: f64, color: Color) {
            self.rrects.push((o, s, radius, color));
        }
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, brush: &Brush) {
            if let Brush::Solid(c) = brush {
                self.strokes.push(*c);
            }
        }
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            if let Brush::Solid(c) = run.brush {
                self.glyph_colors.push(c);
                self.glyph_runs.push((run.font_size, c));
            }
        }
    }

    type Log = Vec<f64>;

    fn ft_ms(ms: f64) -> FrameTime {
        FrameTime::from_nanos((ms * 1_000_000.0) as u64)
    }

    fn stepper(value: f64) -> GlyphStepperView<Log> {
        glyph_stepper(value).on_change(|s: &mut Log, v| s.push(v))
    }

    fn build(view: &GlyphStepperView<Log>) -> GlyphStepperWidget {
        let mut counter = 0u64;
        View::<Log>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn rebuild(
        next: &GlyphStepperView<Log>,
        prev: &GlyphStepperView<Log>,
        w: &mut GlyphStepperWidget,
    ) -> ChangeFlags {
        let mut counter = 0u64;
        View::<Log>::rebuild(next, prev, w, &mut BuildCtx::new(&mut counter))
    }

    fn layout_in(w: &mut GlyphStepperWidget, theme: Option<&Theme>) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        w.layout(&mut lctx, &BoxConstraints::loose(Size::new(400.0, 200.0)))
    }

    fn layout(w: &mut GlyphStepperWidget) -> Size {
        layout_in(w, None)
    }

    /// Paint at frame time `ms` (both clocks), returning the recorder and whether
    /// the widget asked for another frame.
    fn paint_at(w: &mut GlyphStepperWidget, theme: Option<&Theme>, ms: f64) -> (Recorder, bool) {
        let mut rec = Recorder::default();
        let base = PaintCtx::for_test(Point::ZERO, w.size, ft_ms(ms));
        let mut ctx = match theme {
            Some(t) => base.with_theme(t),
            None => base,
        };
        w.paint(&mut ctx, &mut rec);
        let again = ctx.needs_frame();
        (rec, again)
    }

    fn send(w: &mut GlyphStepperWidget, log: &mut Log, event: &InputEvent) -> EventResult {
        let state: &mut dyn Any = log;
        let mut ctx = EventCtx::new(state, Point::ZERO, w.size);
        w.event(&mut ctx, event)
    }

    fn ev(phase: PointerPhase, p: Point) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: p,
            button: PointerButton::Primary,
        })
    }

    fn secondary_ev(phase: PointerPhase, p: Point) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: p,
            button: PointerButton::Secondary,
        })
    }

    /// Centre of the minus, value and plus slots for the default 44 px target
    /// and 56 px value area.
    const MINUS: Point = Point::new(22.0, 22.0);
    const VALUE: Point = Point::new(72.0, 22.0);
    const PLUS: Point = Point::new(122.0, 22.0);

    fn tap(w: &mut GlyphStepperWidget, log: &mut Log, at: Point) {
        send(w, log, &ev(PointerPhase::Down, at));
        send(w, log, &ev(PointerPhase::Up, at));
    }

    #[test]
    fn layout_puts_two_44px_targets_around_the_value_area() {
        let mut w = build(&stepper(5.0));
        assert_eq!(layout(&mut w), Size::new(144.0, 44.0));
    }

    #[test]
    fn a_large_button_grows_its_target_too() {
        let mut w = build(&stepper(5.0).button_size(60.0));
        assert_eq!(layout(&mut w), Size::new(176.0, 60.0));
    }

    #[test]
    fn plus_and_minus_step_by_one_and_never_self_mutate() {
        let mut w = build(&stepper(5.0));
        layout(&mut w);
        let mut log = Log::new();
        tap(&mut w, &mut log, PLUS);
        assert_eq!(log, vec![6.0]);
        // Controlled: without a rebuild the value is still 5, so the same press
        // asks for 6 again.
        tap(&mut w, &mut log, PLUS);
        assert_eq!(log, vec![6.0, 6.0]);
        tap(&mut w, &mut log, MINUS);
        assert_eq!(log, vec![6.0, 6.0, 4.0]);
    }

    #[test]
    fn a_press_on_the_value_area_takes_no_step() {
        let mut w = build(&stepper(5.0));
        layout(&mut w);
        let mut log = Log::new();
        tap(&mut w, &mut log, VALUE);
        assert!(log.is_empty());
    }

    #[test]
    fn a_secondary_press_arms_nothing() {
        let mut w = build(&stepper(5.0));
        layout(&mut w);
        let mut log = Log::new();
        let r = send(&mut w, &mut log, &secondary_ev(PointerPhase::Down, PLUS));
        assert_eq!(r, EventResult::Ignored);
        assert!(log.is_empty());
        assert!(w.hold.is_none());
    }

    #[test]
    fn clamps_at_the_bounds_and_disables_the_button_there() {
        let view = stepper(9.0).range(0.0, 10.0).step(3.0);
        let mut w = build(&view);
        layout(&mut w);
        let mut log = Log::new();
        tap(&mut w, &mut log, PLUS);
        assert_eq!(log, vec![10.0], "12 clamps to the max");

        // Rebuilt at the max, plus is disabled and asks for nothing.
        let next = stepper(10.0).range(0.0, 10.0).step(3.0);
        rebuild(&next, &view, &mut w);
        tap(&mut w, &mut log, PLUS);
        assert_eq!(log, vec![10.0]);

        // Minus at the min is disabled too.
        let floor = stepper(0.0).range(0.0, 10.0).step(3.0);
        rebuild(&floor, &next, &mut w);
        tap(&mut w, &mut log, MINUS);
        assert_eq!(log, vec![10.0]);
    }

    #[test]
    fn step_grid_rounding_snaps_off_grid_values_toward_the_direction() {
        assert_eq!(
            step_value(13.3, Dir::Plus, Some(0.0), Some(100.0), 0.5),
            13.5
        );
        assert_eq!(
            step_value(13.3, Dir::Minus, Some(0.0), Some(100.0), 0.5),
            13.0
        );
        assert_eq!(
            step_value(13.5, Dir::Plus, Some(0.0), Some(100.0), 0.5),
            14.0
        );
        // The grid sum of 3 * 0.1 reads back exactly as 0.3.
        assert_eq!(step_value(0.2, Dir::Plus, None, None, 0.1), 0.3);
        assert_eq!(snap_to_grid(7.3, Some(0.0), Some(100.0), 0.5), 7.5);
    }

    #[test]
    fn formatter_defaults_to_the_fewest_decimals_that_show_the_step() {
        assert_eq!(default_format(16.0, 1.0), "16");
        assert_eq!(default_format(2.0, 0.5), "2.0");
        assert_eq!(default_format(1.5, 0.25), "1.50");
    }

    #[test]
    fn default_width_widens_for_the_widest_bound_only() {
        let narrow = build(&stepper(5.0).range(0.0, 99.0));
        assert_eq!(narrow.value_width, DEFAULT_WIDTH);
        let wide = build(&stepper(5.0).range(0.0, 100_000.0));
        assert_eq!(wide.value_width, 62.0, "6 characters need 62 px");
        let explicit = build(&stepper(5.0).range(0.0, 100_000.0).width(40.0));
        assert_eq!(explicit.value_width, 40.0);
    }

    #[test]
    fn the_repeat_waits_out_its_delay_then_steps_at_its_interval() {
        let mut w = build(&stepper(0.0));
        layout(&mut w);
        let mut log = Log::new();
        send(&mut w, &mut log, &ev(PointerPhase::Down, PLUS));
        assert_eq!(log.len(), 1, "the press steps at once");

        let (_, again) = paint_at(&mut w, None, 0.0);
        assert!(again, "a held press asks for frames");
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log.len(), 1, "nothing queued before the delay");

        paint_at(&mut w, None, 399.0);
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log.len(), 1, "still inside the delay");

        paint_at(&mut w, None, 400.0);
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log.len(), 2, "the first repeat lands at the delay");

        paint_at(&mut w, None, 479.0);
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log.len(), 2, "the interval is 80 ms");

        paint_at(&mut w, None, 480.0);
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log.len(), 3, "then one step per interval");
    }

    #[test]
    fn a_release_stops_the_repeat() {
        let mut w = build(&stepper(0.0));
        layout(&mut w);
        let mut log = Log::new();
        send(&mut w, &mut log, &ev(PointerPhase::Down, PLUS));
        paint_at(&mut w, None, 400.0);
        send(&mut w, &mut log, &ev(PointerPhase::Up, PLUS));
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log.len(), 1, "the queued repeat dies with the release");
        let (_, again) = paint_at(&mut w, None, 1000.0);
        assert!(!again);
    }

    #[test]
    fn leaving_the_button_stops_the_repeat() {
        let mut w = build(&stepper(0.0));
        layout(&mut w);
        let mut log = Log::new();
        send(&mut w, &mut log, &ev(PointerPhase::Down, PLUS));
        send(
            &mut w,
            &mut log,
            &ev(PointerPhase::Move, Point::new(300.0, 22.0)),
        );
        let (_, again) = paint_at(&mut w, None, 1000.0);
        assert!(!again, "no frames once the pointer left");
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log.len(), 1);
    }

    #[test]
    fn cancel_stops_the_repeat() {
        let mut w = build(&stepper(0.0));
        layout(&mut w);
        let mut log = Log::new();
        send(&mut w, &mut log, &ev(PointerPhase::Down, PLUS));
        send(&mut w, &mut log, &ev(PointerPhase::Cancel, PLUS));
        let (_, again) = paint_at(&mut w, None, 1000.0);
        assert!(!again);
    }

    #[test]
    fn reaching_the_bound_stops_the_repeat() {
        let view = stepper(0.0).range(0.0, 2.0);
        let mut w = build(&view);
        layout(&mut w);
        let mut log = Log::new();
        send(&mut w, &mut log, &ev(PointerPhase::Down, PLUS));
        assert_eq!(log, vec![1.0]);
        // The app confirms the step, so the value now sits at 1; press again later.
        let at_one = stepper(1.0).range(0.0, 2.0);
        rebuild(&at_one, &view, &mut w);
        paint_at(&mut w, None, 400.0);
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log, vec![1.0, 2.0]);
        // Rebuilt at the max, the repeat ends and no further frame is asked.
        let at_max = stepper(2.0).range(0.0, 2.0);
        rebuild(&at_max, &at_one, &mut w);
        let (_, again) = paint_at(&mut w, None, 480.0);
        assert!(!again);
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log, vec![1.0, 2.0]);
    }

    #[test]
    fn a_resting_stepper_requests_no_frames() {
        let mut w = build(&stepper(5.0));
        layout(&mut w);
        let (_, again) = paint_at(&mut w, None, 0.0);
        assert!(!again);
    }

    #[test]
    fn teardown_drops_a_held_repeat() {
        let view = stepper(0.0);
        let mut w = build(&view);
        layout(&mut w);
        let mut log = Log::new();
        send(&mut w, &mut log, &ev(PointerPhase::Down, PLUS));
        paint_at(&mut w, None, 400.0);
        let mut counter = 0u64;
        View::<Log>::teardown(&view, &mut w, &mut BuildCtx::new(&mut counter));
        let (_, again) = paint_at(&mut w, None, 1000.0);
        assert!(!again);
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log.len(), 1, "the queued repeat was dropped");
    }

    #[test]
    fn a_disabled_stepper_takes_no_press() {
        let view = stepper(5.0).enabled(false);
        let mut w = build(&view);
        layout(&mut w);
        assert!(!w.is_focusable());
        let mut log = Log::new();
        tap(&mut w, &mut log, PLUS);
        assert!(log.is_empty());
    }

    /// The corner radii of the square button fills, `button_size` on a side.
    fn button_radii(rec: &Recorder, side: f64) -> Vec<f64> {
        rec.rrects
            .iter()
            .filter(|r| r.1 == Size::new(side, side))
            .map(|r| r.2)
            .collect()
    }

    #[test]
    fn a_button_radius_override_reaches_the_button_fill() {
        let mut w = build(&stepper(5.0).button_radius(4.0));
        layout(&mut w);
        let (rec, _) = paint_at(&mut w, None, 0.0);
        let radii = button_radii(&rec, DEFAULT_BUTTON_SIZE);
        assert!(!radii.is_empty());
        assert!(radii.iter().all(|&r| r == 4.0), "{radii:?}");
    }

    #[test]
    fn the_button_radius_defaults_unthemed_and_rejects_bad_values() {
        for view in [
            stepper(5.0),
            stepper(5.0).button_radius(-2.0),
            stepper(5.0).button_radius(f64::NAN),
        ] {
            let mut w = build(&view);
            layout(&mut w);
            let (rec, _) = paint_at(&mut w, None, 0.0);
            let radii = button_radii(&rec, DEFAULT_BUTTON_SIZE);
            assert!(!radii.is_empty());
            assert!(radii.iter().all(|&r| r == BUTTON_RADIUS), "{radii:?}");
        }
    }

    #[test]
    fn a_value_size_override_grows_the_readout_and_the_default_is_unchanged() {
        let mut default = build(&stepper(5.0));
        let default_size = layout(&mut default);
        let mut explicit = build(&stepper(5.0).value_size(VALUE_FONT_SIZE));
        assert_eq!(layout(&mut explicit), default_size);

        let mut big = build(&stepper(5.0).value_size(30.0));
        layout(&mut big);
        assert!(big.value_size.height > default.value_size.height);
    }

    /// The font size and paint of the value run and the unit run, painted in
    /// that order.
    fn value_and_unit_runs(view: GlyphStepperView<Log>, theme: &Theme) -> [(f32, Color); 2] {
        let mut w = build(&view);
        layout_in(&mut w, Some(theme));
        let (rec, _) = paint_at(&mut w, Some(theme), 0.0);
        rec.glyph_runs
            .try_into()
            .expect("one run for the value and one for the unit")
    }

    #[test]
    fn a_value_size_override_reaches_the_value_run_and_not_the_unit_run() {
        let theme = crate::baseline().with_brightness(Brightness::Light);
        let colors = resolve_colors(Some(&theme));

        let plain = value_and_unit_runs(stepper(5.0).unit("kg"), &theme);
        assert_eq!(
            plain,
            [
                (VALUE_FONT_SIZE, colors.ink),
                (UNIT_FONT_SIZE, colors.muted)
            ]
        );

        let big = value_and_unit_runs(stepper(5.0).unit("kg").value_size(30.0), &theme);
        assert_eq!(big, [(30.0, colors.ink), (UNIT_FONT_SIZE, colors.muted)]);
    }

    #[test]
    fn a_non_positive_or_non_finite_value_size_falls_back_to_the_default() {
        let theme = crate::baseline().with_brightness(Brightness::Light);
        for bad in [0.0, -12.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let view = stepper(5.0).unit("kg").value_size(bad);
            let [value, unit] = value_and_unit_runs(view, &theme);
            assert_eq!(value.0, VALUE_FONT_SIZE, "value size {bad}");
            assert_eq!(unit.0, UNIT_FONT_SIZE, "value size {bad}");
        }
    }

    #[test]
    fn rebuild_reacts_to_the_radius_and_value_size_fields() {
        let plain = stepper(5.0);
        let mut w = build(&plain);
        layout(&mut w);

        let radius = rebuild(&stepper(5.0).button_radius(6.0), &plain, &mut w);
        assert!(radius.contains(ChangeFlags::PAINT));
        assert!(!radius.contains(ChangeFlags::LAYOUT));
        assert_eq!(w.button_radius, Some(6.0));

        let font = rebuild(&stepper(5.0).value_size(20.0), &plain, &mut w);
        assert!(font.contains(ChangeFlags::LAYOUT));
        assert_eq!(w.value_font_size, 20.0);
    }

    #[test]
    fn paints_from_the_theme_tokens_and_falls_back_unthemed() {
        let light = crate::baseline().with_brightness(Brightness::Light);
        let light_fill = light.scheme().surface_container_high;
        let mut w = build(&stepper(5.0));
        layout_in(&mut w, Some(&light));
        let (rec, _) = paint_at(&mut w, Some(&light), 0.0);
        assert!(rec.rrects.iter().any(|r| r.3 == light_fill), "themed fill");

        let mut u = build(&stepper(5.0));
        layout(&mut u);
        let (rec, _) = paint_at(&mut u, None, 0.0);
        assert!(
            rec.rrects.iter().any(|r| r.3 == STEPPER_FILL),
            "unthemed fill"
        );
    }

    /// A stepper inside a real render root, for focus, keys and actions.
    fn root_with(
        logic: fn(&mut Log) -> GlyphStepperView<Log>,
    ) -> (RenderRoot<Log, GlyphStepperView<Log>>, Log) {
        let mut root: RenderRoot<Log, GlyphStepperView<Log>> = RenderRoot::new();
        let mut state = Log::new();
        let mut logic = logic;
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(200.0, 60.0), &mut tcx as &mut dyn Any);
        root.paint(&mut DiscardScene, FrameTime::ZERO);
        (root, state)
    }

    fn key(named: NamedKey) -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: Key::Named(named),
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    fn five(_: &mut Log) -> GlyphStepperView<Log> {
        stepper(5.0).range(0.0, 10.0)
    }

    #[test]
    fn keys_step_with_focus_and_home_end_go_to_the_bounds() {
        let (mut root, mut state) = root_with(five);
        root.event(&mut state, &key(NamedKey::Tab));
        root.event(&mut state, &key(NamedKey::ArrowUp));
        root.event(&mut state, &key(NamedKey::ArrowRight));
        root.event(&mut state, &key(NamedKey::ArrowDown));
        root.event(&mut state, &key(NamedKey::ArrowLeft));
        assert_eq!(state, vec![6.0, 6.0, 4.0, 4.0]);
        root.event(&mut state, &key(NamedKey::Home));
        root.event(&mut state, &key(NamedKey::End));
        assert_eq!(state, vec![6.0, 6.0, 4.0, 4.0, 0.0, 10.0]);
    }

    #[test]
    fn keys_do_nothing_without_focus() {
        let (mut root, mut state) = root_with(five);
        root.event(&mut state, &key(NamedKey::ArrowUp));
        assert!(state.is_empty());
    }

    /// The published `SpinButton` node.
    fn spin_node(
        root: &mut RenderRoot<Log, GlyphStepperView<Log>>,
    ) -> (frust::authoring::NodeId, frust::authoring::Node) {
        root.semantics()
            .nodes
            .into_iter()
            .find(|(_, n)| n.role() == Role::SpinButton)
            .expect("the stepper publishes a SpinButton")
    }

    #[test]
    fn the_spin_button_advertises_its_range_and_three_actions() {
        let (mut root, _) = root_with(five);
        let (_, node) = spin_node(&mut root);
        assert_eq!(node.numeric_value(), Some(5.0));
        assert_eq!(node.min_numeric_value(), Some(0.0));
        assert_eq!(node.max_numeric_value(), Some(10.0));
        for a in [Action::Increment, Action::Decrement, Action::SetValue] {
            assert!(node.supports_action(a), "{a:?}");
        }
    }

    #[test]
    fn the_value_text_carries_the_formatter_and_the_unit() {
        fn logic(_: &mut Log) -> GlyphStepperView<Log> {
            stepper(16.0).format(|v| format!("{v:.0}")).unit("pt")
        }
        let (mut root, _) = root_with(logic);
        let (_, node) = spin_node(&mut root);
        assert_eq!(node.value(), Some("16 pt"));
    }

    #[test]
    fn accessibility_increment_decrement_and_set_value_request_changes() {
        let (mut root, mut state) = root_with(five);
        let (id, _) = spin_node(&mut root);
        root.perform_accessibility_action(&mut state, id, Action::Increment);
        root.perform_accessibility_action(&mut state, id, Action::Decrement);
        assert_eq!(state, vec![6.0, 4.0]);
        root.perform_accessibility_action_with_data(
            &mut state,
            id,
            Action::SetValue,
            Some(ActionData::NumericValue(7.0)),
        );
        assert_eq!(state, vec![6.0, 4.0, 7.0]);
    }

    fn frac_min(_: &mut Log) -> GlyphStepperView<Log> {
        stepper(2.0).range(0.5, 10.5).step(1.0)
    }

    fn frac_min_off(_: &mut Log) -> GlyphStepperView<Log> {
        stepper(0.5).range(0.5, 10.5).step(1.0)
    }

    #[test]
    fn a_fractional_min_with_a_coarser_step_stays_on_the_grid() {
        let (min, max) = (Some(0.5), Some(10.5));
        assert_eq!(step_value(0.5, Dir::Plus, min, max, 1.0), 1.5);
        assert_eq!(step_value(2.0, Dir::Minus, min, max, 1.0), 1.5);
        assert_eq!(step_value(2.0, Dir::Plus, min, max, 1.0), 2.5);
        assert_eq!(snap_to_grid(2.2, min, max, 1.0), 2.5);
        assert_eq!(default_format(0.5, 1.0), "0");
        let view = stepper(0.5).range(0.5, 10.5).step(1.0);
        assert_eq!(view.text_for(0.5), "0.5");
        assert_eq!(view.text_for(1.5), "1.5");
    }

    #[test]
    fn fractional_min_presses_request_a_different_grid_value() {
        let view = stepper(2.0).range(0.5, 10.5).step(1.0);
        let mut w = build(&view);
        layout(&mut w);
        let mut log = Log::new();
        tap(&mut w, &mut log, MINUS);
        assert_eq!(log, vec![1.5], "minus from 2.0 is not stuck");
        let from_min = stepper(0.5).range(0.5, 10.5).step(1.0);
        rebuild(&from_min, &view, &mut w);
        tap(&mut w, &mut log, PLUS);
        assert_eq!(log, vec![1.5, 1.5]);
    }

    #[test]
    fn fractional_min_keys_and_actions_request_a_different_grid_value() {
        let (mut root, mut state) = root_with(frac_min);
        root.event(&mut state, &key(NamedKey::Tab));
        root.event(&mut state, &key(NamedKey::ArrowDown));
        root.event(&mut state, &key(NamedKey::ArrowUp));
        assert_eq!(state, vec![1.5, 2.5]);
        let (id, _) = spin_node(&mut root);
        root.perform_accessibility_action(&mut state, id, Action::Decrement);
        root.perform_accessibility_action(&mut state, id, Action::Increment);
        assert_eq!(state, vec![1.5, 2.5, 1.5, 2.5]);
        let (mut root, mut state) = root_with(frac_min_off);
        let (id, _) = spin_node(&mut root);
        root.perform_accessibility_action(&mut state, id, Action::Increment);
        assert_eq!(state, vec![1.5]);
    }

    #[test]
    fn a_held_fractional_min_decrement_does_not_stick() {
        let view = stepper(2.0).range(0.5, 10.5).step(1.0);
        let mut w = build(&view);
        layout(&mut w);
        let mut log = Log::new();
        send(&mut w, &mut log, &ev(PointerPhase::Down, MINUS));
        assert_eq!(log, vec![1.5]);
        paint_at(&mut w, None, 400.0);
        send(&mut w, &mut log, &InputEvent::Housekeeping);
        assert_eq!(log, vec![1.5, 1.5], "a repeat steps again, from 2.0");
    }

    #[test]
    fn a_step_finer_than_the_min_still_lands_on_the_grid() {
        let (min, max) = (Some(0.05), Some(1.0));
        assert_eq!(step_value(0.05, Dir::Plus, min, max, 0.1), 0.15);
        assert_eq!(step_value(0.15, Dir::Plus, min, max, 0.1), 0.25);
        assert_eq!(step_value(0.25, Dir::Minus, min, max, 0.1), 0.15);
        assert_eq!(step_value(0.95, Dir::Plus, min, max, 0.1), 1.0, "clamped");
        assert_eq!(step_value(0.15, Dir::Minus, min, max, 0.1), 0.05);
        let view = stepper(0.15).range(0.05, 1.0).step(0.1);
        assert_eq!(view.text_for(0.15), "0.15");
        assert_eq!(view.text_for(0.05), "0.05");
    }

    #[test]
    fn a_bound_with_more_decimals_widens_the_default_text() {
        let view = stepper(1.0).range(0.0, 10.25).step(1.0);
        assert_eq!(view.text_for(10.25), "10.25");
        assert_eq!(view.text_for(3.0), "3.00");
    }

    #[test]
    fn range_ignores_a_non_finite_bound_and_swaps_a_reversed_one() {
        let v = stepper(5.0).range(f64::NAN, 10.0);
        assert_eq!((v.min, v.max), (None, Some(10.0)));
        let v = stepper(5.0).range(2.0, f64::INFINITY);
        assert_eq!((v.min, v.max), (Some(2.0), None));
        let v = stepper(5.0).range(f64::NEG_INFINITY, f64::NAN);
        assert_eq!((v.min, v.max), (None, None));
        let v = stepper(5.0).range(10.0, 2.0);
        assert_eq!((v.min, v.max), (Some(2.0), Some(10.0)));
        let mut w = build(&v);
        layout(&mut w);
        let mut log = Log::new();
        tap(&mut w, &mut log, PLUS);
        tap(&mut w, &mut log, MINUS);
        assert_eq!(log, vec![6.0, 4.0]);
    }

    #[test]
    fn a_non_finite_value_never_reaches_on_change() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut w = build(&stepper(bad));
            layout(&mut w);
            let mut log = Log::new();
            tap(&mut w, &mut log, PLUS);
            tap(&mut w, &mut log, MINUS);
            send(&mut w, &mut log, &ev(PointerPhase::Down, PLUS));
            paint_at(&mut w, None, 400.0);
            send(&mut w, &mut log, &InputEvent::Housekeeping);
            let (_, again) = paint_at(&mut w, None, 500.0);
            assert!(log.is_empty(), "{bad}: {log:?}");
            assert!(!again, "{bad}: no held frames");
        }
        assert!(step_value(f64::NAN, Dir::Plus, None, None, 1.0).is_nan());
        assert!(snap_to_grid(f64::NAN, Some(0.0), Some(1.0), 1.0).is_nan());
        assert_eq!(request_snap(5.0, None, None, 1.0, f64::NAN), None);
        assert_eq!(request_snap(5.0, None, None, 1.0, f64::INFINITY), None);
    }

    #[test]
    fn a_non_finite_value_starts_from_a_finite_bound() {
        let mut w = build(&stepper(f64::NAN).range(2.0, 8.0));
        layout(&mut w);
        let mut log = Log::new();
        tap(&mut w, &mut log, PLUS);
        tap(&mut w, &mut log, MINUS);
        assert_eq!(log, vec![2.0, 2.0], "the lower bound is the start");
        let only_max = step_value(f64::NAN, Dir::Minus, None, Some(8.0), 1.0);
        assert_eq!(only_max, 8.0);
        let view = stepper(f64::NAN);
        assert_eq!(view.text_for(f64::NAN), "NaN", "shown as given");
    }

    #[test]
    fn a_non_finite_value_publishes_no_numeric_value() {
        fn nan(_: &mut Log) -> GlyphStepperView<Log> {
            stepper(f64::NAN)
        }
        let (mut root, mut state) = root_with(nan);
        let (id, node) = spin_node(&mut root);
        assert_eq!(node.numeric_value(), None);
        root.perform_accessibility_action(&mut state, id, Action::Increment);
        root.perform_accessibility_action_with_data(
            &mut state,
            id,
            Action::SetValue,
            Some(ActionData::NumericValue(f64::NAN)),
        );
        assert!(state.is_empty());
    }

    #[test]
    fn a_very_fine_step_still_moves_the_value() {
        assert_eq!(decimals_of(1e-12), 12);
        assert_eq!(step_value(0.0, Dir::Plus, None, None, 1e-12), 1e-12);
        let tiny = 1e-15;
        let next = step_value(1.0, Dir::Plus, None, None, 1e-3);
        assert_eq!(next, 1.001);
        let moved = step_value(0.0, Dir::Plus, None, None, tiny);
        assert!(moved > 0.0, "an untidied step still moves: {moved}");
        let down = step_value(0.0, Dir::Minus, None, None, tiny);
        assert!(down < 0.0);
        assert_eq!(step_value(0.0, Dir::Plus, None, None, 1e-7), 1e-7);
        assert_eq!(step_value(1e-7, Dir::Plus, None, None, 1e-7), 2e-7);
    }

    fn tenths_at_point_three(_: &mut Log) -> GlyphStepperView<Log> {
        stepper(0.3).step(0.1)
    }

    #[test]
    fn a_snap_onto_a_fractional_grid_line_returns_the_tidy_value() {
        assert_eq!(snap_to_grid(0.3, None, None, 0.1), 0.3);
        assert_eq!(snap_to_grid(0.7, None, None, 0.1), 0.7);
        assert_eq!(snap_to_grid(0.31, None, None, 0.1), 0.3);
        assert_eq!(snap_to_grid(0.15, Some(0.05), Some(1.0), 0.1), 0.15);
        assert_eq!(request_snap(0.3, None, None, 0.1, 0.3), None, "no-op");
        assert_eq!(request_snap(0.3, None, None, 0.1, 0.7), Some(0.7));
    }

    #[test]
    fn set_value_to_the_shown_fractional_value_requests_nothing() {
        let (mut root, mut state) = root_with(tenths_at_point_three);
        let (id, _) = spin_node(&mut root);
        root.perform_accessibility_action_with_data(
            &mut state,
            id,
            Action::SetValue,
            Some(ActionData::NumericValue(0.3)),
        );
        assert!(
            state.is_empty(),
            "the shown value is not a change: {state:?}"
        );
        root.perform_accessibility_action_with_data(
            &mut state,
            id,
            Action::SetValue,
            Some(ActionData::NumericValue(0.7)),
        );
        assert_eq!(state, vec![0.7], "a tidy grid value, no float noise");
    }

    #[test]
    fn steps_finer_than_the_tidy_precision_keep_moving_one_way() {
        let step = 1e-13;
        let mut value = 0.0;
        for n in 1..=5 {
            let next = step_value(value, Dir::Plus, None, None, step);
            assert!(next > value, "step {n} went {value} -> {next}");
            value = next;
        }
        assert!(
            (value - 5.0 * step).abs() < step * 1e-3,
            "landed at {value}"
        );
        for n in 1..=5 {
            let next = step_value(value, Dir::Minus, None, None, step);
            assert!(next < value, "step back {n} went {value} -> {next}");
            value = next;
        }
        assert!(value.abs() < step * 1e-3, "returned to {value}");
    }

    #[test]
    fn a_large_fractional_min_keeps_its_own_grid() {
        let (min, max) = (Some(1_234_567.891), Some(2e6));
        let first = step_value(1_234_567.891, Dir::Plus, min, max, 1.0);
        assert!((first - 1_234_568.891).abs() < 1e-6, "first step: {first}");
        let second = step_value(first, Dir::Plus, min, max, 1.0);
        assert!(
            (second - 1_234_569.891).abs() < 1e-6,
            "second step: {second}"
        );
        let back = step_value(second, Dir::Minus, min, max, 1.0);
        assert!((back - first).abs() < 1e-6, "step back: {back}");
    }

    /// Walk `presses` steps up then the same number down from `start`, checking
    /// every press lands one grid line on and the walk back retraces it.
    fn walk(start: f64, min: Option<f64>, max: Option<f64>, step: f64, presses: usize) {
        let near = |a: f64, b: f64| (a - b).abs() <= step * 1e-3;
        let mut up = vec![start];
        for n in 1..=presses {
            let from = *up.last().expect("the walk starts with one value");
            let next = request_step(from, Dir::Plus, min, max, step)
                .unwrap_or_else(|| panic!("plus {n} from {from} (step {step}) is dead"));
            assert!(near(next - from, step), "plus {n}: {from} -> {next}");
            up.push(next);
        }
        for n in (1..=presses).rev() {
            let from = up[n];
            let back = request_step(from, Dir::Minus, min, max, step)
                .unwrap_or_else(|| panic!("minus from {from} (step {step}) is dead"));
            assert_eq!(back, up[n - 1], "minus from {from} retraces the walk");
            assert_eq!(
                request_snap(from, min, max, step, from),
                None,
                "set-value to the shown {from} is no change"
            );
            assert_eq!(
                snap_to_grid(from, min, max, step),
                from,
                "{from} is on its grid"
            );
        }
    }

    #[test]
    fn every_press_reaches_the_next_grid_line() {
        // A step with no finite decimal form: the tidied value sits a little
        // off its exact line.
        walk(-3.3, Some(-3.3), None, 1.0 / 3.0, 200);
        walk(0.0, None, None, 1.0 / 3.0, 200);
        walk(0.0, None, None, 1.0 / 9.0, 200);
        walk(0.0, None, None, 10.0 / 3.0, 200);
        // A large fractional origin with fine steps: the quotient that would
        // recover the index carries more error than a fixed slack allows.
        walk(1_234_567.891, Some(1_234_567.891), Some(2e6), 0.01, 300);
        walk(1_234_567.891, Some(1_234_567.891), Some(2e6), 0.1, 300);
        walk(1_234_567.891, Some(1_234_567.891), Some(2e6), 1.0, 300);
        // Decimal steps at magnitudes where a one-ulp error matters.
        walk(467_224.5, None, None, 0.01, 300);
        walk(608_257.5, None, None, 0.01, 300);
        walk(99_999.5, None, None, 0.001, 600);
        walk(999_999.0, None, None, 0.1, 300);
        // Ordinary cases, negative values and a fractional origin.
        walk(-5.0, None, None, 0.1, 100);
        walk(0.05, Some(0.05), None, 0.1, 100);
        walk(-0.15, Some(-0.15), None, 0.25, 100);
        walk(0.5, Some(0.5), Some(1000.5), 1.0, 100);
        // Steps finer than the tidy precision.
        walk(0.0, None, None, 1e-13, 50);
        walk(2e-14, Some(2e-14), None, 1e-13, 50);
    }

    #[test]
    fn an_app_computed_value_on_a_repeating_grid_counts_as_on_its_line() {
        // `49.0 / 3.0` is the raw form of line 49; the stepper's own form is
        // the tidied one. A press must reach the next line, not the tidy copy.
        for (k, step) in [
            (49.0, 1.0 / 3.0),
            (-191.0, 1.0 / 3.0),
            (10.0, 1.0 / 9.0),
            (77.0, 1.0 / 30.0),
        ] {
            let value: f64 = k * step;
            for dir in [Dir::Plus, Dir::Minus] {
                let next = request_step(value, dir, None, None, step).expect("a neighbour");
                let moved = (next - value).abs();
                assert!(
                    (moved - step).abs() <= step * 1e-3,
                    "{value} {dir:?} -> {next}"
                );
            }
            assert_eq!(request_snap(value, None, None, step, value), None);
        }
    }

    #[test]
    fn a_step_never_moves_a_value_outside_the_range_the_wrong_way() {
        let (min, max) = (Some(0.0), Some(1.04));
        assert_eq!(
            request_step(5.0, Dir::Plus, min, max, 0.1),
            None,
            "above max"
        );
        assert_eq!(request_step(5.0, Dir::Minus, min, max, 0.1), Some(1.04));
        assert_eq!(
            request_step(-1.0, Dir::Minus, min, max, 0.1),
            None,
            "below min"
        );
        assert_eq!(request_step(-1.0, Dir::Plus, min, max, 0.1), Some(0.0));
    }

    #[test]
    fn set_value_to_a_shown_off_grid_bound_requests_nothing() {
        let (min, max) = (Some(0.0), Some(1.04));
        let top = step_value(1.0, Dir::Plus, min, max, 0.1);
        assert_eq!(top, 1.04, "the last step clamps to the bound");
        assert_eq!(request_snap(top, min, max, 0.1, top), None);
        assert_eq!(
            request_step(top, Dir::Plus, min, max, 0.1),
            None,
            "at the bound"
        );
        assert_eq!(request_step(top, Dir::Minus, min, max, 0.1), Some(1.0));
    }

    #[test]
    fn a_step_lost_to_float_precision_is_not_offered() {
        assert_eq!(request_step(1e16, Dir::Plus, None, None, 1.0), None);
        let mut w = build(&stepper(1e16));
        layout(&mut w);
        assert!(!w.live(Dir::Plus));
    }
}
