//! [`stat_card`]/[`StatCardView`]: a compact metric readout — an uppercase dim
//! **label**, a large display-family **value**, an optional dim **sub** line
//! and an optional semantic **delta** (a signed change badge) — inside the same
//! surface/bright-border/radius-lg chrome as [`super::card`] (the Glyph design
//! system's `.stat-card`). Like [`super::badge`], it shapes and paints its own
//! glyph runs rather than nesting [`frust::TextView`] children.
//!
//! # Trailing edge
//!
//! [`StatCardView::trailing`] hosts one caller view at the trailing edge and
//! [`StatCardView::chevron`] draws the list row's chevron after it. Both centre
//! on the value line; a view too tall for that is kept inside the content box.
//! The view is offered at most half the card's inner width and the height of
//! the text. The text column keeps the rest and each line that does not fit
//! ends in an ellipsis. A card with neither lays its text out at its natural
//! width.
//!
//! # Press
//!
//! [`StatCardView::on_press`] makes the whole card one press target: it fires
//! on a primary release inside the card and on a fresh Enter or Space while the
//! card has keyboard focus. The trailing view sees every pointer event first,
//! so a press its interactive child takes never arms the card.
//!
//! # Semantics
//!
//! Both forms speak the same text: the label, value, delta (its direction and
//! text) and sub together. A display card is one `Label` node carrying that
//! text as its value, which is what the platform bridges read on a `Label`
//! node, with the trailing view's nodes beside it. That node has no label and
//! no description, so the text is carried once. A pressable card is one
//! `Button` node with a click action, labelled by the text, with the trailing
//! view's nodes as its children.
//!
//! # Color resolution
//!
//! - **label** resolves `on_surface_variant` (Glyph `fg-muted`), rendered
//!   uppercase with the micro tracking; **sub** and the chevron resolve the
//!   same role.
//! - **value** resolves `on_surface` (Glyph `fg`) in the Space Mono display
//!   face at `700`.
//! - **delta** resolves a semantic hue by [`StatDelta`] direction.
//!   [`StatDelta::Up`] takes three cases, in this order: a theme with a
//!   `StatusPalette` extension uses the palette's success green; a theme
//!   without one uses its scheme's `primary`; no theme at all uses the
//!   literal Glyph-dark success constant. [`StatDelta::Down`] is the
//!   `ColorScheme::error` red for any theme (M3's baseline already carries an
//!   error role, so no extension is needed for it — the same split
//!   [`super::badge`]'s Error/Success variants use), and the literal Glyph-dark
//!   constant with no theme.
//! - **background/border/radius** mirror [`super::card`] exactly
//!   (`surface_container` / `outline` / `shape.large`).
//! - the **pressed wash** is the list row's (`on_surface` at a low alpha) and
//!   the **focus ring** resolves `primary`.
//!
//! # Typeface
//!
//! Each run reads its family at layout from the live type scale — the value
//! from `headlineLarge` (Space Mono under Glyph's own scale), the label and sub
//! from `labelSmall` and the delta from `labelMedium` (both IBM Plex Mono) — so a
//! theme swap reshapes every run (see [`super::badge`]'s Typeface section).
//!
//! With no theme at all, every value falls back to a literal Glyph **dark**
//! constant, and every family to the matching Glyph stack. A theme without a
//! `StatusPalette` is not "unthemed": its status delta derives from the scheme
//! (see the delta bullet above).

use std::rc::Rc;

use crate::badge::LayoutGuard;
use crate::list::{
    CHEVRON_GAP, INTRINSIC_WIDTH, PRESS_WASH_ALPHA, marks_width, paint_marks, resolve_colors,
    resolve_press_base, with_alpha,
};
use crate::press::presses;
use crate::slot::reconcile_view_slot;
use frust::authoring::text::{
    FontFamily, FontWeight, GenericSlot, TextContext, TextLayout, TextOverflow, TextStyle,
};
use frust::authoring::{
    Action, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, ErasedCallback, EventCtx,
    EventResult, InputEvent, LayoutCtx, PaintCtx, PaintScene, PointerEvent, PointerPhase,
    PointerSource, Role, SemanticsCtx, View, Widget,
};
use frust::{ShapeScale, StatusPalette, Theme};
use kurbo::{Point, Rect, RoundedRect, Shape, Size, Vec2};
use peniko::{Brush, Color};

/// Corner-rounding tolerance for the border stroke.
const PATH_TOLERANCE: f64 = 0.1;

/// Content padding on all four edges, in logical px.
const STAT_PADDING: f64 = 16.0;
/// Gap between the label and the value, in logical px.
const STAT_LABEL_GAP: f64 = 6.0;
/// Gap between the value and the sub line, in logical px.
const STAT_SUB_GAP: f64 = 6.0;
/// Gap above the delta, in logical px.
const STAT_DELTA_GAP: f64 = 6.0;
/// Border width, in logical px.
const STAT_BORDER_WIDTH: f64 = 1.0;
/// Stroke of the keyboard-focus ring, drawn just inside the card's edge so a
/// scroll view's clip never cuts it.
const FOCUS_RING_W: f64 = 2.0;
/// How far, in logical px, a line may overrun its column before it is
/// ellipsized: absorbs the `f32`/`f64` rounding of a card laid out again at
/// exactly its own natural width.
const FIT_TOLERANCE: f64 = 0.01;

/// Label font size, in logical px (`.stat-label{font-size:10.5px}`).
const STAT_LABEL_SIZE: f32 = 10.5;
/// Label letter-spacing (`0.08em` uppercase tracking == `0.08 * 10.5`).
const STAT_LABEL_TRACKING: f32 = STAT_LABEL_SIZE * 0.08;
/// Value font size, in logical px (`.stat-value{font-size:24px;font-weight:700}`).
const STAT_VALUE_SIZE: f32 = 24.0;
/// Delta font size, in logical px.
const STAT_DELTA_SIZE: f32 = 11.5;

/// Unthemed corner-radius fallback — Glyph `--radius-lg` (16px).
const STAT_RADIUS_FALLBACK: f64 = 16.0;

// ---- Unthemed fallback constants (Glyph **dark** values) ---------------

const STAT_BG: Color = Color::from_rgb8(0x16, 0x1a, 0x23); // bg-surface
const STAT_BORDER: Color = Color::from_rgb8(0x3e, 0x3f, 0x44); // outline / border-bright
const STAT_LABEL_FG: Color = Color::from_rgb8(0xa3, 0x9c, 0x88); // fg-muted
const STAT_VALUE_FG: Color = Color::from_rgb8(0xf2, 0xea, 0xd9); // fg
const STAT_UP_FG: Color = Color::from_rgb8(0x5f, 0xd8, 0x8f); // success
const STAT_DOWN_FG: Color = Color::from_rgb8(0xff, 0x6b, 0x6b); // error

/// The direction a [`StatCardView`]'s delta represents. Drives its semantic
/// color (up = success green, down = error red) and its leading arrow glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatDelta {
    /// A positive change (success-hued, `↑` prefix).
    Up,
    /// A negative change (error-hued, `↓` prefix).
    Down,
}

impl StatDelta {
    /// The word a screen reader hears for this direction.
    fn word(self) -> &'static str {
        match self {
            StatDelta::Up => "up",
            StatDelta::Down => "down",
        }
    }

    /// The leading arrow glyph for this direction.
    fn arrow(self) -> &'static str {
        match self {
            StatDelta::Up => "\u{2191}",   // ↑
            StatDelta::Down => "\u{2193}", // ↓
        }
    }
}

/// A view-held, typed press callback (erased on build).
type OnPress<State> = Rc<dyn Fn(&mut State)>;

/// A declarative statistic card. See the [module docs](self).
pub struct StatCardView<State: 'static = ()> {
    label: String,
    value: String,
    delta: Option<(StatDelta, String)>,
    value_size: Option<f32>,
    padding: Option<f32>,
    label_color: Option<Color>,
    value_color: Option<Color>,
    background: Option<Color>,
    sub: Option<String>,
    sub_color: Option<Color>,
    trailing: Option<AnyView<State>>,
    chevron: bool,
    on_press: Option<OnPress<State>>,
}

/// Create a stat card with an uppercase `label` and a display `value`. Chain
/// [`StatCardView::delta`] to add a signed change badge, and
/// [`StatCardView::on_press`] to make the card a button.
pub fn stat_card<State: 'static>(
    label: impl Into<String>,
    value: impl Into<String>,
) -> StatCardView<State> {
    StatCardView {
        label: label.into(),
        value: value.into(),
        delta: None,
        value_size: None,
        padding: None,
        label_color: None,
        value_color: None,
        background: None,
        sub: None,
        sub_color: None,
        trailing: None,
        chevron: false,
        on_press: None,
    }
}

/// Keep a non-negative finite logical-px input; anything else (NaN, infinite,
/// negative) yields `None`, so the card keeps its default.
fn valid_px(px: f32) -> Option<f32> {
    (px.is_finite() && px >= 0.0).then_some(px)
}

impl<State: 'static> StatCardView<State> {
    /// Add a semantic delta badge (`direction` colors it; `text` is rendered
    /// after the direction's arrow glyph, e.g. `delta(StatDelta::Up, "12%")`
    /// → "↑ 12%").
    pub fn delta(mut self, direction: StatDelta, text: impl Into<String>) -> Self {
        self.delta = Some((direction, text.into()));
        self
    }

    /// Override the value's font size, in logical px. The rest of the value
    /// style (family, weight) still comes from the theme. A non-finite or
    /// negative size falls back to the default (24 px).
    pub fn value_size(mut self, px: f32) -> Self {
        self.value_size = valid_px(px);
        self
    }

    /// Override the uniform inner padding, in logical px. A non-finite or
    /// negative value falls back to the default (16 px). Height follows
    /// content and padding, so a changed padding relayouts.
    pub fn padding(mut self, px: f32) -> Self {
        self.padding = valid_px(px);
        self
    }

    /// Override the label's color. Unset, it follows the theme.
    pub fn label_color(mut self, color: Color) -> Self {
        self.label_color = Some(color);
        self
    }

    /// Override the value's color. Unset, it follows the theme.
    pub fn value_color(mut self, color: Color) -> Self {
        self.value_color = Some(color);
        self
    }

    /// Override the card's background fill. Unset, it follows the theme.
    pub fn background(mut self, color: Color) -> Self {
        self.background = Some(color);
        self
    }

    /// Add a dim line under the value, at the label's size and as written (not
    /// uppercased). A line too wide for the card ends in an ellipsis.
    #[allow(clippy::should_implement_trait)] // `.sub(..)` is a builder, not arithmetic
    pub fn sub(mut self, sub: impl Into<String>) -> Self {
        self.sub = Some(sub.into());
        self
    }

    /// Override the sub line's color. `None`, or unset, follows the theme.
    pub fn sub_color(mut self, color: impl Into<Option<Color>>) -> Self {
        self.sub_color = color.into();
        self
    }

    /// Put `view` (a sparkline, a small bar) at the trailing edge, centred on
    /// the value line. It is offered at most half the card's inner width and
    /// the height of the card's text; the text keeps the rest of the width.
    pub fn trailing(mut self, view: impl View<State>) -> Self {
        self.trailing = Some(AnyView::new(view));
        self
    }

    /// Show (or hide) a chevron at the trailing edge, after the trailing view.
    /// Default `false`.
    pub fn chevron(mut self, chevron: bool) -> Self {
        self.chevron = chevron;
        self
    }

    /// Make the whole card a button: fire `on_press(state)` on a release inside
    /// the card that the trailing view did not take, and on Enter or Space
    /// while the card has keyboard focus.
    pub fn on_press<F: Fn(&mut State) + 'static>(mut self, on_press: F) -> Self {
        self.on_press = Some(Rc::new(on_press));
        self
    }
}

/// A minimal retained text run — see [`super::badge`]'s `GlyphLabel`.
struct GlyphLabel {
    content: String,
    /// The run at its natural width.
    layout: Option<TextLayout>,
    guard: LayoutGuard,
    /// The one-line, ellipsized run and the width it was cut to, while the
    /// natural run does not fit its column. Painted instead of `layout`.
    cut: Option<(f32, TextLayout)>,
}

impl GlyphLabel {
    fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            layout: None,
            guard: LayoutGuard::default(),
            cut: None,
        }
    }

    fn set_content(&mut self, content: impl Into<String>) {
        let content = content.into();
        if self.content != content {
            self.content = content;
            self.layout = None;
        }
    }

    /// Shape (or reuse) the run at its natural width.
    fn natural(&mut self, ctx: &mut LayoutCtx, style: &TextStyle) -> Size {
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
        self.cut = None;
        size
    }

    /// The run's size in a column `max_width` wide (`None`: unlimited): its
    /// natural run where that fits, else one line ending in an ellipsis.
    fn fit(&mut self, ctx: &mut LayoutCtx, style: &TextStyle, max_width: Option<f64>) -> Size {
        let natural = self.natural(ctx, style);
        let Some(max) = max_width.filter(|max| natural.width > max + FIT_TOLERANCE) else {
            self.cut = None;
            return natural;
        };
        let max = max as f32;
        if let Some((width, cut)) = &self.cut
            && *width == max
        {
            return cut.size();
        }
        let cut = ctx.text_context::<TextContext>().layout_bounded(
            &self.content,
            style,
            Some(max),
            Some(1),
            TextOverflow::Ellipsis,
        );
        let size = cut.size();
        self.cut = Some((max, cut));
        size
    }

    /// Paint the run; `color`, when set, replaces the layout-baked brush so a
    /// colour override changes without reshaping.
    fn paint(&self, origin: Point, scene: &mut dyn PaintScene, color: Option<Color>) {
        let cut = self.cut.as_ref().map(|(_, cut)| cut);
        if let Some(layout) = cut.or(self.layout.as_ref()) {
            for mut run in layout.to_scene_runs(origin) {
                if let Some(color) = color {
                    run.brush = Brush::Solid(color);
                }
                scene.draw_glyph_run(run);
            }
        }
    }
}

/// The retained widget for a [`StatCardView`].
pub struct StatCardWidget {
    label: GlyphLabel,
    label_text: String,
    label_size: Size,
    value: GlyphLabel,
    value_text: String,
    value_size: Size,
    delta_dir: Option<StatDelta>,
    delta: Option<GlyphLabel>,
    /// The delta's text without its arrow, as given.
    delta_text: String,
    delta_size: Size,
    /// Value font size in logical px (default [`STAT_VALUE_SIZE`]).
    value_px: f32,
    /// Uniform inner padding in logical px (default [`STAT_PADDING`]).
    padding: f64,
    label_color: Option<Color>,
    value_color: Option<Color>,
    background: Option<Color>,
    sub: Option<GlyphLabel>,
    sub_size: Size,
    sub_color: Option<Color>,
    trailing: Option<ChildPod>,
    chevron: bool,
    on_press: Option<ErasedCallback>,
    /// Whether the wash shows (armed and the pointer still inside).
    pressed: bool,
    /// Whether the card holds the active gesture.
    captured: bool,
}

/// The delta run's painted content.
fn delta_content(dir: StatDelta, text: &str) -> String {
    format!("{} {}", dir.arrow(), text)
}

impl<State: 'static> View<State> for StatCardView<State> {
    type Element = StatCardWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> StatCardWidget {
        let (delta_dir, delta, delta_text) = match &self.delta {
            Some((dir, text)) => (
                Some(*dir),
                Some(GlyphLabel::new(delta_content(*dir, text))),
                text.clone(),
            ),
            None => (None, None, String::new()),
        };
        StatCardWidget {
            label: GlyphLabel::new(self.label.to_uppercase()),
            label_text: self.label.clone(),
            label_size: Size::ZERO,
            value: GlyphLabel::new(self.value.clone()),
            value_text: self.value.clone(),
            value_size: Size::ZERO,
            delta_dir,
            delta,
            delta_text,
            delta_size: Size::ZERO,
            value_px: self.value_size.unwrap_or(STAT_VALUE_SIZE),
            padding: self.padding.map_or(STAT_PADDING, f64::from),
            label_color: self.label_color,
            value_color: self.value_color,
            background: self.background,
            sub: self.sub.as_ref().map(GlyphLabel::new),
            sub_size: Size::ZERO,
            sub_color: self.sub_color,
            trailing: self
                .trailing
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            chevron: self.chevron,
            on_press: self.on_press.as_ref().map(frust::authoring::erase_callback),
            pressed: false,
            captured: false,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut StatCardWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.label != self.label {
            element.label.set_content(self.label.to_uppercase());
            element.label_text = self.label.clone();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.value != self.value {
            element.value.set_content(self.value.clone());
            element.value_text = self.value.clone();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        let value_px = self.value_size.unwrap_or(STAT_VALUE_SIZE);
        if element.value_px != value_px {
            element.value_px = value_px;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        let padding = self.padding.map_or(STAT_PADDING, f64::from);
        if element.padding != padding {
            element.padding = padding;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        // Colour overrides are paint-only: layout always shapes with the
        // theme colour, and paint substitutes the override when one is set,
        // so unsetting one also needs no reshape.
        if element.label_color != self.label_color {
            element.label_color = self.label_color;
            flags |= ChangeFlags::PAINT;
        }
        if element.value_color != self.value_color {
            element.value_color = self.value_color;
            flags |= ChangeFlags::PAINT;
        }
        if element.background != self.background {
            element.background = self.background;
            flags |= ChangeFlags::PAINT;
        }
        if prev.delta != self.delta {
            match &self.delta {
                Some((dir, text)) => {
                    let content = delta_content(*dir, text);
                    element.delta_text = text.clone();
                    element.delta_dir = Some(*dir);
                    match &mut element.delta {
                        Some(label) => label.set_content(content),
                        None => element.delta = Some(GlyphLabel::new(content)),
                    }
                }
                None => {
                    element.delta_dir = None;
                    element.delta = None;
                    element.delta_text = String::new();
                }
            }
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.sub != self.sub {
            element.sub = self.sub.as_ref().map(GlyphLabel::new);
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if element.sub_color != self.sub_color {
            element.sub_color = self.sub_color;
            flags |= ChangeFlags::PAINT;
        }
        if element.chevron != self.chevron {
            element.chevron = self.chevron;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags |= reconcile_view_slot(
            prev.trailing.as_ref(),
            self.trailing.as_ref(),
            &mut element.trailing,
            ctx,
        );
        // Gaining or losing the press changes the node's role and the ring;
        // losing it mid-gesture drops the armed press with it.
        if element.on_press.is_some() != self.on_press.is_some() {
            element.pressed = false;
            element.captured = false;
            flags |= ChangeFlags::PAINT;
        }
        // A cheap closure swap, so the newest app state is captured.
        element.on_press = self.on_press.as_ref().map(frust::authoring::erase_callback);
        flags
    }

    fn teardown(&self, element: &mut StatCardWidget, ctx: &mut BuildCtx<'_>) {
        if let (Some(v), Some(p)) = (&self.trailing, element.trailing.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
    }
}

/// Glyph's UI face stack (IBM Plex Mono): the label's and delta's unthemed
/// family.
fn ui_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// Glyph's display face stack (Space Mono): the value's unthemed family.
fn display_face() -> FontFamily {
    FontFamily::stack_with_generic(["Space Mono"], GenericSlot::Monospace)
}

/// The label's style; family from the theme's `labelSmall` role.
fn label_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    TextStyle::new(STAT_LABEL_SIZE, color)
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.label_small.family.clone()))
        .with_weight(FontWeight::MEDIUM)
        .with_letter_spacing(STAT_LABEL_TRACKING)
}

/// The sub line's style: the label's size and family, untracked and regular.
fn sub_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    TextStyle::new(STAT_LABEL_SIZE, color)
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.label_small.family.clone()))
}

/// The value's style; family from the theme's `headlineLarge` role.
fn value_style(theme: Option<&Theme>, color: Color, size: f32) -> TextStyle {
    TextStyle::new(size, color)
        .with_family(
            theme.map_or_else(display_face, |t| t.type_scale.headline_large.family.clone()),
        )
        .with_weight(FontWeight::BOLD)
}

/// The delta's style; family from the theme's `labelMedium` role.
fn delta_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    TextStyle::new(STAT_DELTA_SIZE, color)
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.label_medium.family.clone()))
        .with_weight(FontWeight::MEDIUM)
}

/// Resolve `(bg, border, label, value)` chrome/text colors.
fn resolve_chrome(theme: Option<&Theme>) -> (Color, Color, Color, Color) {
    match theme {
        Some(theme) => {
            let s = theme.scheme();
            (
                s.surface_container,
                s.outline,
                s.on_surface_variant,
                s.on_surface,
            )
        }
        None => (STAT_BG, STAT_BORDER, STAT_LABEL_FG, STAT_VALUE_FG),
    }
}

/// Resolve a delta's semantic color for `direction`.
fn resolve_delta_color(theme: Option<&Theme>, direction: StatDelta) -> Color {
    match theme {
        Some(theme) => match direction {
            StatDelta::Up => match theme.extension::<StatusPalette>() {
                Some(status) => status.colors(theme.brightness).success,
                None => theme.scheme().primary,
            },
            StatDelta::Down => theme.scheme().error,
        },
        None => match direction {
            StatDelta::Up => STAT_UP_FG,
            StatDelta::Down => STAT_DOWN_FG,
        },
    }
}

fn resolve_radius(theme: Option<&Theme>, size: Size) -> f64 {
    match theme {
        Some(theme) => ShapeScale::resolve(theme.shape.large, size.width, size.height),
        None => STAT_RADIUS_FALLBACK,
    }
}

/// Every run's resolved style, copied out of the theme so shaping can borrow
/// the layout context mutably.
struct RunStyles {
    label: TextStyle,
    value: TextStyle,
    sub: Option<TextStyle>,
    delta: Option<TextStyle>,
}

impl StatCardWidget {
    /// Lay every run out in a column `max_width` wide (`None`: unlimited), the
    /// sub line in one `sub_width` wide.
    fn fit_text(
        &mut self,
        ctx: &mut LayoutCtx,
        styles: &RunStyles,
        max_width: Option<f64>,
        sub_width: Option<f64>,
    ) {
        self.label_size = self.label.fit(ctx, &styles.label, max_width);
        self.value_size = self.value.fit(ctx, &styles.value, max_width);
        self.sub_size = match (&styles.sub, self.sub.as_mut()) {
            (Some(style), Some(sub)) => sub.fit(ctx, style, sub_width),
            _ => Size::ZERO,
        };
        self.delta_size = match (&styles.delta, self.delta.as_mut()) {
            (Some(style), Some(delta)) => delta.fit(ctx, style, max_width),
            _ => Size::ZERO,
        };
    }

    /// The text column's size, from the runs' last sizes.
    fn text_size(&self) -> Size {
        let mut height = self.label_size.height + STAT_LABEL_GAP + self.value_size.height;
        let mut width = self.label_size.width.max(self.value_size.width);
        if self.sub.is_some() {
            height += STAT_SUB_GAP + self.sub_size.height;
            width = width.max(self.sub_size.width);
        }
        if self.delta.is_some() {
            height += STAT_DELTA_GAP + self.delta_size.height;
            width = width.max(self.delta_size.width);
        }
        Size::new(width, height)
    }

    /// The value line's local top.
    fn value_top(&self) -> f64 {
        self.padding + self.label_size.height + STAT_LABEL_GAP
    }

    /// Layout of a card with something at its trailing edge: the trailing view
    /// is measured against the text's natural height, and the text then takes
    /// the width the view and the chevron leave.
    fn layout_with_edge(
        &mut self,
        ctx: &mut LayoutCtx,
        bc: &BoxConstraints,
        styles: &RunStyles,
    ) -> Size {
        self.label_size = self.label.natural(ctx, &styles.label);
        self.value_size = self.value.natural(ctx, &styles.value);
        if let (Some(style), Some(sub)) = (&styles.sub, self.sub.as_mut()) {
            self.sub_size = sub.natural(ctx, style);
        }
        if let (Some(style), Some(delta)) = (&styles.delta, self.delta.as_mut()) {
            self.delta_size = delta.natural(ctx, style);
        }

        let pad = self.padding;
        let bounded = bc.max().width.is_finite();
        let outer_w = if bounded {
            bc.max().width
        } else {
            INTRINSIC_WIDTH
        };
        let inner_w = (outer_w - pad * 2.0).max(0.0);
        let trailing_bc = BoxConstraints::loose(Size::new(inner_w / 2.0, self.text_size().height));
        let trailing = self
            .trailing
            .as_mut()
            .map(|p| p.layout_child(ctx, &trailing_bc));
        let marks_w = marks_width(self.chevron, None);
        let edge_w = trailing.map_or(0.0, |s| s.width + CHEVRON_GAP) + marks_w;

        let column = bounded.then(|| (inner_w - edge_w).max(0.0));
        self.fit_text(ctx, styles, column, column);
        let text = self.text_size();
        let content_h = text.height.max(trailing.map_or(0.0, |s| s.height));
        let size = bc.constrain(Size::new(
            text.width + edge_w + pad * 2.0,
            content_h + pad * 2.0,
        ));

        let value_mid = self.value_top() + self.value_size.height / 2.0;
        if let (Some(p), Some(s)) = (self.trailing.as_mut(), trailing) {
            // Centred on the value line, kept inside the content box.
            let y = (value_mid - s.height / 2.0)
                .min(pad + content_h - s.height)
                .max(pad);
            p.set_origin(Point::new(size.width - pad - marks_w - s.width, y));
        }
        size
    }

    /// Whether the trailing view (or a view in it) is the live focus holder,
    /// rather than the card itself.
    fn child_holds_focus(&self) -> bool {
        self.trailing
            .as_ref()
            .is_some_and(ChildPod::holds_live_focus)
    }

    /// Run the press callback, if there is one.
    fn fire(&mut self, ctx: &mut EventCtx) {
        if let Some(cb) = self.on_press.as_mut() {
            cb(ctx);
            ctx.request_redraw();
        }
    }

    /// The card's own press, once the trailing view has passed on `p`.
    fn pointer(&mut self, ctx: &mut EventCtx, p: &PointerEvent) -> EventResult {
        let inside = Rect::from_origin_size(Point::ORIGIN, ctx.size()).contains(p.position);
        if !self.captured {
            if p.phase != PointerPhase::Down || !presses(p) || !inside || self.on_press.is_none() {
                return EventResult::Ignored;
            }
            // A mouse press takes focus; a touch tap leaves a focused field
            // its session.
            if ctx.pointer_id().source == PointerSource::Mouse {
                ctx.request_focus();
            }
            self.pressed = true;
            self.captured = true;
            ctx.capture_pointer();
            ctx.request_redraw();
            return EventResult::Handled;
        }
        let phase = match p.phase {
            // Another button going down leaves the press held.
            PointerPhase::Down if !presses(p) => return EventResult::Ignored,
            // Its release ends the press without firing: the framework releases
            // the pointer capture on any button's `Up`, so the press's own
            // release may never arrive.
            PointerPhase::Up if !presses(p) => PointerPhase::Cancel,
            phase => phase,
        };
        match phase {
            PointerPhase::Down => {}
            PointerPhase::Move => {
                // The wash follows the pointer in and out of the card.
                if inside != self.pressed {
                    self.pressed = inside;
                    ctx.request_redraw();
                }
            }
            PointerPhase::Up => {
                self.captured = false;
                self.pressed = false;
                ctx.request_redraw();
                if inside {
                    self.fire(ctx);
                }
            }
            PointerPhase::Cancel => {
                self.captured = false;
                self.pressed = false;
                ctx.request_redraw();
            }
        }
        EventResult::Handled
    }

    /// Everything the card says, pressable or not: label, value, delta and sub.
    fn spoken_text(&self) -> String {
        let mut text = format!("{}, {}", self.label_text, self.value_text);
        if let Some(dir) = self.delta_dir {
            text.push_str(&format!(", {} {}", dir.word(), self.delta_text));
        }
        if let Some(sub) = &self.sub {
            text.push_str(", ");
            text.push_str(&sub.content);
        }
        text
    }
}

impl Widget for StatCardWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Resolve every style up front (copying out of the borrowed theme)
        // before any `.layout` call needs `ctx` mutably. Text is shaped with
        // the theme colour; a colour override is applied at paint time.
        let theme = Theme::from_layout_ctx(ctx);
        let (_, _, label_fg, value_fg) = resolve_chrome(theme);
        let styles = RunStyles {
            label: label_style(theme, label_fg),
            value: value_style(theme, value_fg, self.value_px),
            sub: self.sub.as_ref().map(|_| sub_style(theme, label_fg)),
            delta: self
                .delta_dir
                .map(|dir| delta_style(theme, resolve_delta_color(theme, dir))),
        };

        if self.trailing.is_some() || self.chevron {
            return self.layout_with_edge(ctx, bc, &styles);
        }

        // Only the sub line, which is prose, gives way to a narrow card.
        let inner_w = (bc.max().width - self.padding * 2.0).max(0.0);
        self.fit_text(ctx, &styles, None, Some(inner_w));
        let text = self.text_size();
        let width = text.width + self.padding * 2.0;
        let height = text.height + self.padding * 2.0;
        bc.constrain(Size::new(width, height))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (theme_bg, border, muted, _) = resolve_chrome(theme);
        let bg = self.background.unwrap_or(theme_bg);
        let radius = resolve_radius(theme, ctx.size());
        let wash = self
            .pressed
            .then(|| with_alpha(resolve_press_base(theme), PRESS_WASH_ALPHA));
        let ring =
            (self.on_press.is_some() && ctx.is_focused_for_ring() && !self.child_holds_focus())
                .then(|| resolve_colors(theme).4);
        let o = ctx.origin();
        let size = ctx.size();
        let pad = self.padding;

        scene.fill_rounded_rect(o, size, radius, bg);
        if let Some(wash) = wash {
            scene.fill_rounded_rect(o, size, radius, wash);
        }
        let rr = RoundedRect::from_rect(Rect::from_origin_size(Point::ORIGIN, size), radius);
        let path = rr.to_path(PATH_TOLERANCE);
        scene.stroke_path(o, &path, STAT_BORDER_WIDTH, &Brush::Solid(border));

        let mut y = pad;
        self.label
            .paint(o + Vec2::new(pad, y), scene, self.label_color);
        y = self.value_top();
        self.value
            .paint(o + Vec2::new(pad, y), scene, self.value_color);
        y += self.value_size.height;
        if let Some(sub) = &self.sub {
            y += STAT_SUB_GAP;
            sub.paint(o + Vec2::new(pad, y), scene, self.sub_color);
            y += self.sub_size.height;
        }
        if let Some(delta) = &self.delta {
            y += STAT_DELTA_GAP;
            delta.paint(o + Vec2::new(pad, y), scene, None);
        }

        if let Some(p) = self.trailing.as_mut() {
            p.paint_child(ctx, scene);
        }
        if self.chevron {
            // No selected mark, so its accent is never painted.
            paint_marks(
                scene,
                o,
                self.value_top(),
                self.value_size.height,
                size.width - pad,
                true,
                None,
                muted,
                muted,
            );
        }
        if let Some(color) = ring {
            let inset = FOCUS_RING_W / 2.0;
            let rect = Rect::from_origin_size(Point::ORIGIN, size).inset(-inset);
            let outline = RoundedRect::from_rect(rect, (radius - inset).max(0.0));
            scene.stroke_path(
                o,
                &outline.to_path(PATH_TOLERANCE),
                FOCUS_RING_W,
                &Brush::Solid(color),
            );
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            if let Some(pod) = self.trailing.as_mut() {
                frust::authoring::route_event_single(pod, ctx, event);
            }
            // The card's own node is its first (slot 0).
            if let InputEvent::Semantics(routed) = event
                && routed.action == Action::Click
                && ctx.semantics_slot() == Some(0)
                && self.on_press.is_some()
            {
                self.fire(ctx);
                return EventResult::Handled;
            }
            return EventResult::Ignored;
        }
        // The card's own gesture never re-hit-tests the trailing view.
        if !self.captured
            && let Some(pod) = self.trailing.as_mut()
        {
            // A gesture or a focus session the view holds is its alone.
            let owned = if event.is_focus_routed() {
                pod.holds_live_focus()
            } else {
                pod.is_active()
            };
            let result = frust::authoring::route_event_single(pod, ctx, event);
            if owned || result == EventResult::Handled {
                return result;
            }
        }
        match event {
            InputEvent::Pointer(p) => self.pointer(ctx, p),
            InputEvent::Key(key)
                if self.on_press.is_some() && ctx.has_focus() && key.is_activation() =>
            {
                self.fire(ctx);
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if self.on_press.is_some() {
            let own_focus = ctx.has_focus() && !self.child_holds_focus();
            let id = ctx.push_container(
                Role::Button,
                |node| {
                    node.set_label(self.spoken_text());
                    node.add_action(Action::Click);
                },
                |ctx| {
                    if let Some(p) = &self.trailing {
                        p.semantics_child(ctx);
                    }
                },
            );
            if own_focus {
                ctx.set_focused(id);
            }
            return;
        }
        // A single readout. A `Label` node is read from its value.
        ctx.push_node(Role::Label, |node| {
            node.set_value(self.spoken_text());
        });
        // Beside the readout, which stays a leaf.
        if let Some(p) = &self.trailing {
            p.semantics_child(ctx);
        }
    }

    /// A Tab stop only while there is a press to activate.
    fn is_focusable(&self) -> bool {
        self.on_press.is_some()
    }

    frust::authoring::visit_children!(trailing);
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::Brightness;
    use std::any::Any;

    #[derive(Default)]
    struct Recorder {
        rrects: Vec<(Point, Size, f64, Color)>,
        strokes: Vec<Color>,
        glyph_colors: Vec<Color>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, radius: f64, color: Color) {
            self.rrects.push((o, s, radius, color));
        }
        fn stroke_path(&mut self, _o: Point, _path: &kurbo::BezPath, _width: f64, brush: &Brush) {
            if let Brush::Solid(c) = brush {
                self.strokes.push(*c);
            }
        }
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            if let Brush::Solid(c) = run.brush {
                self.glyph_colors.push(c);
            }
        }
    }

    fn build(view: &StatCardView) -> StatCardWidget {
        let mut counter = 0u64;
        View::<()>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn layout_and_paint(widget: &mut StatCardWidget, theme: Option<&Theme>) -> Recorder {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        let size = widget.layout(&mut lctx, &BoxConstraints::loose(Size::new(400.0, 400.0)));
        let mut rec = Recorder::default();
        let mut pctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        widget.paint(&mut pctx, &mut rec);
        rec
    }

    #[test]
    fn unthemed_chrome_and_text_use_fallback_constants() {
        let mut w = build(&stat_card("Sessions", "1,284"));
        let rec = layout_and_paint(&mut w, None);
        assert_eq!(rec.rrects[0].3, STAT_BG);
        assert_eq!(rec.strokes[0], STAT_BORDER);
        assert_eq!(rec.glyph_colors[0], STAT_LABEL_FG); // label
        assert_eq!(rec.glyph_colors[1], STAT_VALUE_FG); // value
    }

    #[test]
    fn label_rendered_uppercase_but_semantics_keep_casing() {
        let w = build(&stat_card("Sessions", "1,284"));
        assert_eq!(w.label.content, "SESSIONS");
        assert_eq!(w.label_text, "Sessions");
    }

    #[test]
    fn delta_up_is_success_hued_dark_and_light() {
        let dark = crate::baseline();
        let light = dark.clone().with_brightness(Brightness::Light);

        let mut wd = build(&stat_card("Uptime", "99.9%").delta(StatDelta::Up, "0.2%"));
        let rec_d = layout_and_paint(&mut wd, Some(&dark));
        let success_d = dark
            .extension::<StatusPalette>()
            .unwrap()
            .colors(Brightness::Dark)
            .success;
        assert_eq!(*rec_d.glyph_colors.last().unwrap(), success_d);

        let mut wl = build(&stat_card("Uptime", "99.9%").delta(StatDelta::Up, "0.2%"));
        let rec_l = layout_and_paint(&mut wl, Some(&light));
        let success_l = light
            .extension::<StatusPalette>()
            .unwrap()
            .colors(Brightness::Light)
            .success;
        assert_eq!(*rec_l.glyph_colors.last().unwrap(), success_l);
        assert_ne!(success_d, success_l);
    }

    #[test]
    fn paletteless_theme_up_delta_is_scheme_primary() {
        let mut theme = crate::baseline().with_brightness(Brightness::Light);
        theme.extensions = frust::ThemeExtensions::new();
        assert!(theme.extension::<StatusPalette>().is_none());
        assert_eq!(
            resolve_delta_color(Some(&theme), StatDelta::Up),
            theme.scheme().primary
        );
        assert_ne!(resolve_delta_color(Some(&theme), StatDelta::Up), STAT_UP_FG);
        assert_eq!(resolve_delta_color(None, StatDelta::Up), STAT_UP_FG);
    }

    #[test]
    fn delta_down_is_error_hued() {
        let theme = crate::baseline();
        let mut w = build(&stat_card("Errors", "12").delta(StatDelta::Down, "3"));
        let rec = layout_and_paint(&mut w, Some(&theme));
        assert_eq!(*rec.glyph_colors.last().unwrap(), theme.scheme().error);
    }

    #[test]
    fn delta_glyph_runs_carry_arrow_prefix() {
        let w = build(&stat_card("x", "y").delta(StatDelta::Up, "5%"));
        assert_eq!(w.delta.as_ref().unwrap().content, "\u{2191} 5%");
    }

    #[test]
    fn no_delta_paints_only_label_and_value_runs() {
        let mut w = build(&stat_card("x", "y"));
        let rec = layout_and_paint(&mut w, None);
        assert_eq!(rec.glyph_colors.len(), 2);
        assert!(w.delta.is_none());
    }

    #[test]
    fn removing_delta_on_rebuild_clears_it() {
        let mut w = build(&stat_card("x", "y").delta(StatDelta::Up, "5%"));
        assert!(w.delta.is_some());
        let mut counter = 0u64;
        <StatCardView as View<()>>::rebuild(
            &stat_card("x", "y"),
            &stat_card("x", "y").delta(StatDelta::Up, "5%"),
            &mut w,
            &mut BuildCtx::new(&mut counter),
        );
        assert!(w.delta.is_none());
        assert!(w.delta_dir.is_none());
    }

    #[test]
    fn glyph_light_chrome_differs_from_dark() {
        let dark = crate::baseline();
        let light = dark.clone().with_brightness(Brightness::Light);
        let mut wd = build(&stat_card("x", "y"));
        let mut wl = build(&stat_card("x", "y"));
        let rec_d = layout_and_paint(&mut wd, Some(&dark));
        let rec_l = layout_and_paint(&mut wl, Some(&light));
        assert_eq!(rec_d.rrects[0].3, dark.scheme().surface_container);
        assert_eq!(rec_l.rrects[0].3, light.scheme().surface_container);
        assert_ne!(rec_d.rrects[0].3, rec_l.rrects[0].3);
    }

    #[test]
    fn semantics_reports_label_and_value_description() {
        fn logic(_s: &mut ()) -> StatCardView {
            stat_card("Sessions", "1,284").delta(StatDelta::Up, "12%")
        }
        let mut root: frust_core::RenderRoot<(), StatCardView> = frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(300.0, 300.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Label)
            .expect("stat card contributes a Role::Label node");
        assert_eq!(node.value(), Some("Sessions, 1,284, up 12%"));
        assert_eq!(node.label(), None);
        assert_eq!(node.description(), None);
    }

    fn layout_only(
        tcx: &mut TextContext,
        widget: &mut StatCardWidget,
        theme: Option<&Theme>,
    ) -> Size {
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut *tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut *tcx as &mut dyn Any),
        };
        widget.layout(&mut lctx, &BoxConstraints::loose(Size::new(400.0, 400.0)))
    }

    fn paint_only(widget: &mut StatCardWidget, theme: Option<&Theme>, size: Size) -> Recorder {
        let mut rec = Recorder::default();
        let mut pctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        widget.paint(&mut pctx, &mut rec);
        rec
    }

    fn rebuild_flags(
        prev: &StatCardView,
        next: &StatCardView,
        w: &mut StatCardWidget,
    ) -> ChangeFlags {
        let mut counter = 0u64;
        <StatCardView as View<()>>::rebuild(next, prev, w, &mut BuildCtx::new(&mut counter))
    }

    #[test]
    fn default_size_and_colours_match_explicit_defaults() {
        let theme = crate::baseline();
        let mut tcx = TextContext::new();
        let mut plain = build(&stat_card("Sessions", "1,284"));
        let plain_size = layout_only(&mut tcx, &mut plain, Some(&theme));
        assert_eq!(plain.value_px, 24.0);
        assert_eq!(plain.padding, 16.0);

        let mut explicit = build(
            &stat_card("Sessions", "1,284")
                .value_size(24.0)
                .padding(16.0),
        );
        assert_eq!(
            layout_only(&mut tcx, &mut explicit, Some(&theme)),
            plain_size
        );

        let rec = layout_and_paint(&mut plain, Some(&theme));
        assert_eq!(rec.rrects[0].3, theme.scheme().surface_container);
        assert_eq!(rec.glyph_colors[0], theme.scheme().on_surface_variant);
        assert_eq!(rec.glyph_colors[1], theme.scheme().on_surface);
    }

    #[test]
    fn value_size_and_padding_shrink_the_card() {
        let theme = crate::baseline();
        let mut tcx = TextContext::new();
        let mut default = build(&stat_card("Sessions", "1,284"));
        let default_size = layout_only(&mut tcx, &mut default, Some(&theme));

        let mut small = build(&stat_card("Sessions", "1,284").value_size(18.0).padding(8.0));
        let small_size = layout_only(&mut tcx, &mut small, Some(&theme));
        assert_eq!(small.value_px, 18.0);
        assert_eq!(small.padding, 8.0);
        assert!(small.value_size.height < default.value_size.height);
        assert_eq!(
            small_size.height,
            small.label_size.height + STAT_LABEL_GAP + small.value_size.height + 16.0
        );
        assert!(small_size.height < default_size.height);
        assert!(small_size.width < default_size.width);
    }

    #[test]
    fn invalid_size_and_padding_fall_back_to_defaults() {
        let theme = crate::baseline();
        let mut tcx = TextContext::new();
        let mut w = build(
            &stat_card("Sessions", "1,284")
                .value_size(f32::NAN)
                .padding(-1.0),
        );
        layout_only(&mut tcx, &mut w, Some(&theme));
        assert_eq!(w.value_px, STAT_VALUE_SIZE);
        assert_eq!(w.padding, STAT_PADDING);

        let mut inf = build(&stat_card("Sessions", "1,284").value_size(f32::INFINITY));
        layout_only(&mut tcx, &mut inf, Some(&theme));
        assert_eq!(inf.value_px, STAT_VALUE_SIZE);
    }

    #[test]
    fn each_colour_setter_changes_only_its_part() {
        let theme = crate::baseline();
        let red = Color::from_rgb8(0xff, 0x00, 0x00);
        let mut base = build(&stat_card("Sessions", "1,284"));
        let base_rec = layout_and_paint(&mut base, Some(&theme));

        let mut label = build(&stat_card("Sessions", "1,284").label_color(red));
        let rec = layout_and_paint(&mut label, Some(&theme));
        assert_eq!(rec.glyph_colors[0], red);
        assert_eq!(rec.glyph_colors[1], base_rec.glyph_colors[1]);
        assert_eq!(rec.rrects[0].3, base_rec.rrects[0].3);
        assert_eq!(rec.strokes, base_rec.strokes);

        let mut value = build(&stat_card("Sessions", "1,284").value_color(red));
        let rec = layout_and_paint(&mut value, Some(&theme));
        assert_eq!(rec.glyph_colors[0], base_rec.glyph_colors[0]);
        assert_eq!(rec.glyph_colors[1], red);
        assert_eq!(rec.rrects[0].3, base_rec.rrects[0].3);

        let mut bg = build(&stat_card("Sessions", "1,284").background(red));
        let rec = layout_and_paint(&mut bg, Some(&theme));
        assert_eq!(rec.rrects[0].3, red);
        assert_eq!(rec.glyph_colors, base_rec.glyph_colors);
        assert_eq!(rec.strokes, base_rec.strokes);
    }

    #[test]
    fn theme_change_updates_parts_without_overrides() {
        let dark = crate::baseline();
        let light = dark.clone().with_brightness(Brightness::Light);
        let red = Color::from_rgb8(0xff, 0x00, 0x00);
        let mut w = build(&stat_card("Sessions", "1,284").value_color(red));
        layout_and_paint(&mut w, Some(&dark));
        let rec = layout_and_paint(&mut w, Some(&light));
        assert_eq!(rec.glyph_colors[0], light.scheme().on_surface_variant);
        assert_eq!(rec.glyph_colors[1], red);
        assert_eq!(rec.rrects[0].3, light.scheme().surface_container);
    }

    #[test]
    fn colour_change_is_paint_only() {
        let theme = crate::baseline();
        let mut tcx = TextContext::new();
        let red = Color::from_rgb8(0xff, 0x00, 0x00);
        let blue = Color::from_rgb8(0x00, 0x00, 0xff);
        let prev = stat_card("Sessions", "1,284").value_color(red);
        let next = stat_card("Sessions", "1,284").value_color(blue);
        let mut w = build(&prev);
        let size = layout_only(&mut tcx, &mut w, Some(&theme));

        let flags = rebuild_flags(&prev, &next, &mut w);
        assert_eq!(flags, ChangeFlags::PAINT);
        let rec = paint_only(&mut w, Some(&theme), size);
        assert_eq!(rec.glyph_colors[1], blue);
    }

    #[test]
    fn size_and_padding_change_relayouts() {
        let prev = stat_card("Sessions", "1,284");
        let mut w = build(&prev);
        let flags = rebuild_flags(
            &prev,
            &stat_card("Sessions", "1,284").value_size(18.0),
            &mut w,
        );
        assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
        assert_eq!(w.value_px, 18.0);

        let flags = rebuild_flags(
            &stat_card("Sessions", "1,284").value_size(18.0),
            &stat_card("Sessions", "1,284").value_size(18.0).padding(8.0),
            &mut w,
        );
        assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
        assert_eq!(w.padding, 8.0);
    }

    // ---- Typeface: every run's family follows its type-scale role ---------

    #[cfg(feature = "bundled-fonts")]
    fn sessions(_: &mut ()) -> StatCardView {
        stat_card("Sessions", "1284").delta(StatDelta::Up, "12%")
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn runs_paint_in_their_role_faces_under_the_glyph_theme() {
        use crate::badge::typeface_probe::{Face, painted_faces};
        let faces = painted_faces(sessions, crate::baseline(), Size::new(300.0, 300.0));
        // Label, value, delta.
        assert_eq!(faces, [Face::PlexMono, Face::SpaceMono, Face::PlexMono]);
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn runs_follow_a_live_theme_family_swap() {
        use crate::badge::typeface_probe::{Face, faces_across_a_live_swap};
        let (before, after) = faces_across_a_live_swap(sessions, Size::new(300.0, 300.0));
        assert_eq!(before, [Face::PlexMono, Face::SpaceMono, Face::PlexMono]);
        assert_eq!(after, [Face::SpaceMono, Face::PlexMono, Face::SpaceMono]);
    }

    // ---- Sub line, trailing edge and press ---------------------------------

    use crate::test_support::{ProbeHits, probe};
    use frust::SizedBox;
    use frust_core::{Key, KeyEvent, Modifiers, NamedKey, PointerButton, RenderRoot};

    /// A light theme whose roles are none of the Glyph-dark constants.
    fn non_baseline() -> Theme {
        let theme = crate::baseline().with_brightness(Brightness::Light);
        assert_ne!(theme.scheme().on_surface_variant, STAT_LABEL_FG);
        theme
    }

    fn trailing_origin(w: &StatCardWidget) -> Point {
        w.trailing.as_ref().expect("a trailing pod").origin()
    }

    #[test]
    fn a_sub_line_adds_its_height_and_paints_in_the_muted_role() {
        let theme = non_baseline();
        let mut tcx = TextContext::new();
        let mut plain = build(&stat_card("Sessions", "1,284"));
        let plain_size = layout_only(&mut tcx, &mut plain, Some(&theme));

        let mut w = build(&stat_card("Sessions", "1,284").sub("3 live"));
        let size = layout_only(&mut tcx, &mut w, Some(&theme));
        assert!(w.sub_size.height > 0.0);
        assert_eq!(
            size.height,
            plain_size.height + STAT_SUB_GAP + w.sub_size.height
        );
        let rec = paint_only(&mut w, Some(&theme), size);
        assert_eq!(rec.glyph_colors.len(), 3);
        assert_eq!(rec.glyph_colors[2], theme.scheme().on_surface_variant);

        let red = Color::from_rgb8(0xff, 0x00, 0x00);
        let mut inked = build(&stat_card("Sessions", "1,284").sub("3 live").sub_color(red));
        let size = layout_only(&mut tcx, &mut inked, Some(&theme));
        let rec = paint_only(&mut inked, Some(&theme), size);
        assert_eq!(rec.glyph_colors[2], red);
        assert_eq!(rec.glyph_colors[0], theme.scheme().on_surface_variant);
    }

    #[test]
    fn a_long_sub_line_stays_inside_the_card() {
        let mut w = build(&stat_card("Sessions", "1,284").sub("a very long line ".repeat(20)));
        let size = layout_only(&mut TextContext::new(), &mut w, None);
        assert!(w.sub_size.width <= 400.0 - STAT_PADDING * 2.0 + 0.1);
        assert!(size.width <= 400.0);
    }

    #[test]
    fn a_trailing_view_sits_at_the_edge_centred_on_the_value_line() {
        let mut w = build(
            &stat_card("Sessions", "1,284")
                .sub("3 live")
                .trailing(SizedBox::<()>(Some(60.0), Some(20.0))),
        );
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        // A tight width, so the edge is the card's rather than the text's.
        let bc = BoxConstraints::new(Size::new(300.0, 0.0), Size::new(300.0, 400.0));
        let size = w.layout(&mut lctx, &bc);
        let origin = trailing_origin(&w);
        assert_eq!(origin.x + 60.0, size.width - STAT_PADDING);
        let value_mid = w.value_top() + w.value_size.height / 2.0;
        assert!((origin.y + 10.0 - value_mid).abs() < 1e-9);
    }

    #[test]
    fn a_trailing_view_is_offered_half_the_inner_width_and_the_text_height() {
        let mut w = build(
            &stat_card("Sessions", "1,284").trailing(SizedBox::<()>(Some(900.0), Some(900.0))),
        );
        let size = layout_only(&mut TextContext::new(), &mut w, None);
        let pod = w.trailing.as_ref().unwrap();
        assert_eq!(pod.size().width, (400.0 - STAT_PADDING * 2.0) / 2.0);
        assert_eq!(pod.size().height, w.text_size().height);
        // Too tall to centre on the value line: kept in the content box.
        assert_eq!(pod.origin().y, STAT_PADDING);
        assert_eq!(size.height, w.text_size().height + STAT_PADDING * 2.0);
    }

    #[test]
    fn a_long_value_truncates_before_the_trailing_view() {
        let mut tcx = TextContext::new();
        let mut short = build(&stat_card("Sessions", "1,284"));
        layout_only(&mut tcx, &mut short, None);

        let mut w = build(
            &stat_card("Sessions", "1,284,000 ".repeat(12))
                .trailing(SizedBox::<()>(Some(60.0), Some(20.0))),
        );
        let size = layout_only(&mut tcx, &mut w, None);
        assert!(size.width <= 400.0);
        assert!(w.value.cut.is_some(), "ellipsized");
        assert_eq!(w.value_size.height, short.value_size.height, "one line");
        let right = STAT_PADDING + w.value_size.width;
        assert!(right <= trailing_origin(&w).x - CHEVRON_GAP + 0.1);

        // Dropping the view gives the value its natural run back.
        let next = stat_card("Sessions", "1,284,000 ".repeat(12));
        let prev = stat_card("Sessions", "1,284,000 ".repeat(12))
            .trailing(SizedBox::<()>(Some(60.0), Some(20.0)));
        assert_eq!(
            rebuild_flags(&prev, &next, &mut w),
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        );
        layout_only(&mut tcx, &mut w, None);
        assert!(w.trailing.is_none() && w.value.cut.is_none());
    }

    #[test]
    fn a_card_relaid_at_its_own_width_keeps_its_text_whole() {
        let mut w = build(
            &stat_card("Sessions", "1,284")
                .trailing(SizedBox::<()>(Some(30.0), Some(20.0)))
                .chevron(true),
        );
        let mut tcx = TextContext::new();
        let size = layout_only(&mut tcx, &mut w, None);
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        assert_eq!(w.layout(&mut lctx, &BoxConstraints::tight(size)), size);
        assert!(w.value.cut.is_none() && w.label.cut.is_none());
    }

    /// Every stroked line, as `(p0, p1, color)`.
    #[derive(Default)]
    struct Lines(Vec<(Point, Point, Color)>);

    impl PaintScene for Lines {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn draw_glyph_run(&mut self, _run: frust::authoring::scene::GlyphRun) {}
        fn stroke_line(&mut self, p0: Point, p1: Point, _w: f64, c: Color) {
            self.0.push((p0, p1, c));
        }
    }

    #[test]
    fn the_chevron_sits_after_the_trailing_view_in_the_muted_role() {
        let theme = non_baseline();
        let mut w = build(
            &stat_card("Sessions", "1,284")
                .trailing(SizedBox::<()>(Some(60.0), Some(20.0)))
                .chevron(true),
        );
        let size = layout_only(&mut TextContext::new(), &mut w, Some(&theme));
        let mut lines = Lines::default();
        let mut pctx = PaintCtx::new(Point::ZERO, size).with_theme(&theme);
        w.paint(&mut pctx, &mut lines);
        assert_eq!(lines.0.len(), 2, "the chevron's two arms");
        let after = trailing_origin(&w).x + 60.0;
        for (p0, p1, color) in &lines.0 {
            assert!(p0.x > after && p1.x > after);
            assert!(p0.x.max(p1.x) <= size.width - STAT_PADDING + 1e-9);
            assert_eq!(*color, theme.scheme().on_surface_variant);
        }
    }

    #[test]
    fn new_values_take_part_in_the_rebuild_comparison() {
        let base = || stat_card::<()>("Sessions", "1,284").sub("a");
        let red = Color::from_rgb8(0xff, 0x00, 0x00);
        let both = ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        let cases = [
            (base(), ChangeFlags::NONE),
            (base().sub("b"), both),
            (base().sub_color(red), ChangeFlags::PAINT),
            (base().sub_color(None), ChangeFlags::NONE),
            (base().chevron(true), both),
            (base().trailing(SizedBox::<()>(Some(1.0), Some(1.0))), both),
            (base().on_press(|_| {}), ChangeFlags::PAINT),
        ];
        for (i, (next, flags)) in cases.iter().enumerate() {
            let mut w = build(&base());
            assert_eq!(rebuild_flags(&base(), next, &mut w), *flags, "case {i}");
        }
    }

    // ---- Press, driven through a real root ---------------------------------

    type Root = RenderRoot<u32, AnyView<u32>>;
    const WINDOW: Size = Size::new(300.0, 300.0);

    fn mount(theme: Option<Theme>, card: impl Fn() -> StatCardView<u32> + 'static) -> Root {
        let mut root: Root = RenderRoot::new();
        if let Some(theme) = theme {
            root.set_theme(Box::new(theme));
        }
        // In a column: a focused pod is what sets `has_focus`.
        let mut logic = move |_: &mut u32| AnyView::new(frust::column().child(card()));
        root.rebuild(&mut logic, &mut 0);
        let mut tcx = TextContext::new();
        root.layout_with_text(WINDOW, &mut tcx as &mut dyn Any);
        root
    }

    fn pressable() -> StatCardView<u32> {
        stat_card("Sessions", "1,284").on_press(|n: &mut u32| *n += 1)
    }

    fn card_bounds(root: &Root) -> Rect {
        root.inspect()
            .into_iter()
            .find(|n| n.type_name.contains("StatCardWidget"))
            .expect("the card is mounted")
            .bounds
    }

    fn ptr(phase: PointerPhase, position: Point) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase,
            position,
            button: PointerButton::Primary,
        })
    }

    fn key(key: Key, repeat: bool) -> InputEvent {
        InputEvent::Key(KeyEvent {
            key,
            modifiers: Modifiers::default(),
            repeat,
        })
    }

    #[test]
    fn on_press_fires_on_a_release_inside_and_not_when_the_press_leaves() {
        let mut root = mount(None, pressable);
        let mut n = 0;
        let card = card_bounds(&root);
        let (inside, outside) = (card.center(), Point::new(card.x0 + 4.0, card.y1 + 60.0));

        root.event(&mut n, &ptr(PointerPhase::Down, inside));
        assert_eq!(n, 0, "not on the way down");
        root.event(&mut n, &ptr(PointerPhase::Up, inside));
        assert_eq!(n, 1);

        root.event(&mut n, &ptr(PointerPhase::Down, inside));
        root.event(&mut n, &ptr(PointerPhase::Move, outside));
        root.event(&mut n, &ptr(PointerPhase::Up, outside));
        assert_eq!(n, 1, "released outside");

        root.event(&mut n, &ptr(PointerPhase::Down, inside));
        root.event(&mut n, &ptr(PointerPhase::Cancel, inside));
        root.event(&mut n, &ptr(PointerPhase::Up, inside));
        assert_eq!(n, 1, "cancelled");
    }

    #[test]
    fn another_buttons_release_ends_a_held_press_without_firing() {
        for button in [PointerButton::Secondary, PointerButton::Middle] {
            let mut root = mount(Some(non_baseline()), pressable);
            let fills = |root: &mut Root| {
                let mut rec = Recorder::default();
                root.paint(&mut rec, frust::FrameTime::ZERO);
                rec.rrects.len()
            };
            let mut n = 0;
            let card = card_bounds(&root);
            let (at, outside) = (card.center(), Point::new(card.x0 + 4.0, card.y1 + 60.0));
            let other = |phase| {
                InputEvent::Pointer(PointerEvent {
                    phase,
                    position: at,
                    button,
                })
            };
            root.event(&mut n, &ptr(PointerPhase::Down, at));
            root.event(&mut n, &other(PointerPhase::Down));
            assert_eq!(fills(&mut root), 2, "held, with its wash");
            root.event(&mut n, &other(PointerPhase::Up));
            assert_eq!(fills(&mut root), 1, "ended by {button:?}");
            // Released outside: the card never sees it.
            root.event(&mut n, &ptr(PointerPhase::Move, outside));
            root.event(&mut n, &ptr(PointerPhase::Up, outside));
            root.event(&mut n, &ptr(PointerPhase::Move, at));
            assert_eq!(fills(&mut root), 1, "a hover lights nothing");
            assert_eq!(n, 0);

            root.event(&mut n, &ptr(PointerPhase::Down, at));
            root.event(&mut n, &ptr(PointerPhase::Up, at));
            assert_eq!(n, 1, "the next press fires");
        }
    }

    #[test]
    fn the_pressed_wash_shows_while_the_press_is_inside() {
        let theme = non_baseline();
        let mut root = mount(Some(theme.clone()), pressable);
        let fills = |root: &mut Root| {
            let mut rec = Recorder::default();
            root.paint(&mut rec, frust::FrameTime::ZERO);
            rec.rrects
        };
        let mut n = 0;
        let card = card_bounds(&root);
        assert_eq!(fills(&mut root).len(), 1);
        root.event(&mut n, &ptr(PointerPhase::Down, card.center()));
        let pressed = fills(&mut root);
        assert_eq!(pressed.len(), 2);
        assert_eq!(
            pressed[1].3,
            with_alpha(theme.scheme().on_surface, PRESS_WASH_ALPHA)
        );
        let outside = Point::new(card.x0 + 4.0, card.y1 + 60.0);
        root.event(&mut n, &ptr(PointerPhase::Move, outside));
        assert_eq!(fills(&mut root).len(), 1);
    }

    #[test]
    fn enter_and_space_press_a_focused_card() {
        let theme = non_baseline();
        let primary = theme.scheme().primary;
        let mut root = mount(Some(theme), pressable);
        let mut n = 0;
        let enter = || Key::Named(NamedKey::Enter);
        root.event(&mut n, &key(enter(), false));
        assert_eq!(n, 0, "nothing without focus");
        root.event(&mut n, &key(Key::Named(NamedKey::Tab), false));
        assert!(root.is_focus_active(), "the card is a Tab stop");
        root.event(&mut n, &key(enter(), false));
        assert_eq!(n, 1);
        root.event(&mut n, &key(Key::Character(" ".into()), false));
        assert_eq!(n, 2);
        root.event(&mut n, &key(enter(), true));
        assert_eq!(n, 2, "an auto-repeat is not a fresh press");

        let mut rec = Recorder::default();
        root.paint(&mut rec, frust::FrameTime::ZERO);
        assert_eq!(rec.strokes.last(), Some(&primary), "the focus ring");
        let update = root.semantics();
        let (id, _) = button_node(&update);
        assert_eq!(update.focus, Some(id));
    }

    #[test]
    fn a_card_without_a_press_is_no_tab_stop_and_ignores_presses() {
        let mut root = mount(None, || stat_card("Sessions", "1,284").chevron(true));
        let mut n = 0;
        root.event(&mut n, &key(Key::Named(NamedKey::Tab), false));
        assert!(!root.is_focus_active());
        let at = card_bounds(&root).center();
        let down = root.event(&mut n, &ptr(PointerPhase::Down, at));
        assert!(!down.handled);
    }

    fn button_node(
        update: &frust_core::SemanticsUpdate,
    ) -> (frust::accesskit::NodeId, &frust::accesskit::Node) {
        update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button)
            .map(|(id, n)| (*id, n))
            .expect("a Button node")
    }

    #[test]
    fn a_pressable_card_is_a_button_named_by_all_its_text() {
        let mut root = mount(None, || {
            pressable()
                .delta(StatDelta::Up, "12%")
                .sub("3 live")
                .trailing(frust::text("trend"))
        });
        let update = root.semantics();
        let (id, node) = button_node(&update);
        assert_eq!(node.label(), Some("Sessions, 1,284, up 12%, 3 live"));
        assert!(node.supports_action(Action::Click));
        assert_eq!(node.children().len(), 1, "the trailing view's node");

        let mut n = 0;
        root.event(
            &mut n,
            &InputEvent::Semantics(frust_core::SemanticsAction {
                target: id,
                action: Action::Click,
                data: None,
            }),
        );
        assert_eq!(n, 1, "an accessibility click presses the card");
    }

    #[test]
    fn a_display_card_keeps_its_label_node_and_adds_the_sub_to_it() {
        let root = mount(None, || {
            stat_card("Sessions", "1,284")
                .sub("3 live")
                .trailing(frust::button("more", |_: &mut u32| {}))
        });
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Label && n.value() == Some("Sessions, 1,284, 3 live"))
            .expect("the readout");
        assert!(node.value().is_some_and(|v| v.contains("3 live")));
        assert!(node.children().is_empty());
        assert_eq!(button_node(&update).1.label(), Some("more"));
    }

    #[test]
    fn a_display_card_and_a_pressable_card_speak_the_same_text() {
        fn card() -> StatCardView<u32> {
            stat_card("Sessions", "1,284")
                .delta(StatDelta::Down, "3%")
                .sub("3 live")
        }
        let spoken = "Sessions, 1,284, down 3%, 3 live";

        let update = mount(None, card).semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Label)
            .expect("the readout");
        assert_eq!(node.value(), Some(spoken));

        let update = mount(None, || card().on_press(|_| {})).semantics();
        assert_eq!(button_node(&update).1.label(), Some(spoken));
    }

    #[test]
    fn a_press_on_an_interactive_trailing_view_goes_to_that_view() {
        let hits = Rc::new(ProbeHits::default());
        let seen = hits.clone();
        let mut root = mount(None, move || pressable().trailing(probe(40.0, 20.0, &seen)));
        let probe_at = root
            .inspect()
            .into_iter()
            .find(|n| n.type_name.contains("ProbeWidget"))
            .expect("the trailing probe")
            .bounds
            .center();
        let card = card_bounds(&root);
        let on_label = Point::new(card.x0 + STAT_PADDING + 2.0, card.y0 + STAT_PADDING + 2.0);
        let mut n = 0;

        root.event(&mut n, &ptr(PointerPhase::Down, probe_at));
        root.event(&mut n, &ptr(PointerPhase::Up, probe_at));
        assert_eq!((hits.taps.get(), n), (1, 0));

        // Its gesture stays its own when it is released over the card.
        root.event(&mut n, &ptr(PointerPhase::Down, probe_at));
        root.event(&mut n, &ptr(PointerPhase::Up, on_label));
        assert_eq!((hits.taps.get(), n), (2, 0));

        // And the card's own press, released over the view, stays the card's.
        root.event(&mut n, &ptr(PointerPhase::Down, on_label));
        root.event(&mut n, &ptr(PointerPhase::Up, probe_at));
        assert_eq!((hits.downs.get(), n), (2, 1));
    }
}
