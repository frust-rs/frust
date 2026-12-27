//! [`segmented_control`]/[`SegmentedControlView`]: a pill container of
//! mutually-exclusive segments — the active one gets a raised surface fill and
//! accent text (the Glyph design system's `.segmented`/`.segmented
//! button`/`.segmented button.active` rules, retrieved 2026-07-21).
//!
//! # Controlled selection
//!
//! Like [`crate::tabs`] and `crate::material::navigation_bar`, this is
//! a **controlled** component: it reports the requested index through
//! `on_select(index)` and never mutates its own `selected`.
//!
//! # Shape and size options
//!
//! Each is per control; leaving it unset keeps the default geometry.
//!
//! - [`SegmentedControlView::container_radius`] /
//!   [`SegmentedControlView::segment_radius`] replace the theme's
//!   `shape.small` / `shape.extra_small` (unthemed: 6 / 4). Like the theme
//!   tokens they are capped at a pill (half the shorter side), so
//!   `f64::INFINITY` asks for a capsule.
//! - [`SegmentedControlView::height`] sets the total control height, with the
//!   labels vertically centred. The segments' vertical padding gives way first;
//!   the height is clamped so it is never less than the tallest label or count
//!   pill plus the 3px container padding above and below.
//! - [`SegmentedControlView::stretch`] makes the control take the whole
//!   incoming max width, adding an equal share of the spare width to every
//!   segment (segments with equally wide content therefore come out equal).
//!   With an unbounded max width, or one narrower than the content, segments
//!   keep their natural widths.
//!
//! The incoming constraints still bound the final size.
//!
//! # Tone and disabled state
//!
//! - [`SegmentedControlView::selection_tone`] picks the active label's colour
//!   role: `primary` ([`SelectionTone::Accent`], the default) or `on_surface`
//!   ([`SelectionTone::Neutral`]). Fills, border, inactive labels and count
//!   pills are the same under both.
//! - [`SegmentedControlView::active_label_color`] replaces the active label's
//!   colour outright, whatever the tone.
//! - [`SegmentedControlView::disabled`] paints the whole control, the selected
//!   segment included, at 0.38 of its alpha. It ignores input and reports every
//!   segment as disabled to assistive technology.
//!
//! # Per-brightness active treatment (the source's dark/light split)
//!
//! The source deliberately treats the active segment differently per
//! brightness ("segmented-control
//! fill gets a subtle shadow instead of a glow on light surfaces — glow reads
//! as haze on white, a shadow reads as lift"):
//!
//! - **Dark**: the active fill is `bg-overlay` (`surface_container_highest`),
//!   no shadow.
//! - **Light**: the active fill is `bg-surface` (`surface_container_lowest`,
//!   the lightest slot on the light baseline — the per-brightness structural
//!   inversion documented in [`crate::tokens`]), plus a subtle
//!   `0 1px 2px rgba(34,29,18,0.08)` ink drop shadow (`SEG_LIGHT_SHADOW_*`,
//!   an inline source token since no clean `Elevation` level matches this
//!   1px/2px micro-shadow — the shadow color resolves from the theme's warm-ink
//!   `shadow` role at [`SEG_LIGHT_SHADOW_ALPHA`]).
//!
//! Because the two brightnesses draw from *different* surface roles (and only
//! light carries a shadow), the active treatment branches on `theme.brightness`
//! rather than resolving one role for both — the one place a Glyph widget reads
//! brightness directly, mirroring the source.
//!
//! # Why this widget doesn't nest `Text` children
//!
//! See [`crate::badge`]'s module docs — the per-segment dynamic color
//! (accent vs muted) isn't one of `TextView`'s four fixed roles, so this widget
//! shapes/paints its own label glyph runs directly via `frust_text`.
//!
//! Each label reads its family at layout from the live theme's `labelLarge`
//! type-scale role (IBM Plex Mono under Glyph's own scale), falling back to
//! Glyph's IBM Plex Mono stack unthemed, so a theme swap reshapes the labels
//! (see [`crate::badge`]'s Typeface section).

use crate::SelectionTone;
use crate::badge::{BadgeVariant, LayoutGuard};
use crate::pill::{PillLayout, measure_count_pill, paint_count_pill};
use std::rc::Rc;

use frust::authoring::Role;
use frust::authoring::text::{
    FontFamily, FontWeight, GenericSlot, TextContext, TextLayout, TextStyle,
};
use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, InputEvent, LayoutCtx, PaintCtx,
    PaintScene, PointerPhase, SemanticsCtx, View, Widget,
};
use frust::{Brightness, ShapeScale, Theme};
use kurbo::{Point, Rect, Size, Vec2};
use peniko::Color;

use crate::press::presses;

/// Container inner padding, logical px (`.segmented{padding:3px}`).
const SEG_PAD: f64 = 3.0;
/// Gap between segments, logical px (`.segmented{gap:2px}`).
const SEG_GAP: f64 = 2.0;
/// Segment horizontal padding, logical px (`.segmented button{padding:7px 14px}`).
const SEG_BTN_PAD_X: f64 = 14.0;
/// Segment vertical padding, logical px.
const SEG_BTN_PAD_Y: f64 = 7.0;
/// Label font size, logical px (`.segmented button{font-size:11px}`).
const SEG_FONT_SIZE: f32 = 11.0;
/// Container border width, logical px (`.segmented{border:1px}`).
const SEG_BORDER_W: f64 = 1.0;
/// Gap between a segment's label and its count pill, logical px.
const SEG_COUNT_GAP: f64 = 6.0;

/// The light-mode active-segment ink shadow (`box-shadow:0 1px 2px
/// rgba(34,29,18,0.08)`): a `blur_std_dev` of 2 (the CSS blur radius stored
/// directly, matching `frust_theme::elevation`'s v1 treatment) and an alpha of
/// 0.08 over the theme's warm-ink `shadow` role. Inline rather than an
/// `Elevation` level: no level matches this 1px/2px micro-shadow.
const SEG_LIGHT_SHADOW_BLUR: f64 = 2.0;
/// See [`SEG_LIGHT_SHADOW_BLUR`]. The unthemed fallback is the Glyph **dark**
/// baseline, which carries no active-segment shadow at all, so there is no
/// unthemed shadow color constant — the light ink shadow only ever appears via
/// a threaded light theme's warm-ink `shadow` role.
const SEG_LIGHT_SHADOW_ALPHA: f32 = 0.08;

// ---- Unthemed fallback constants (Glyph **dark** values) -------------------

const SEG_CONTAINER_BG: Color = Color::from_rgb8(0x1e, 0x23, 0x30); // bg-raised
const SEG_CONTAINER_BORDER: Color = Color::from_rgb8(0x3e, 0x3f, 0x44); // border-bright
const SEG_ACTIVE_FILL_DARK: Color = Color::from_rgb8(0x27, 0x2d, 0x3d); // bg-overlay
const SEG_ACTIVE_TEXT: Color = Color::from_rgb8(0xff, 0xb6, 0x27); // amber
const SEG_INACTIVE_TEXT: Color = Color::from_rgb8(0x6b, 0x65, 0x56); // fg-dim
const SEG_NEUTRAL_ACTIVE_TEXT: Color = Color::from_rgb8(0xf2, 0xea, 0xd9); // fg

/// Alpha multiplier for every colour of a disabled control, the same as the
/// baseline button's.
const SEG_DISABLED_ALPHA: f32 = 0.38;

/// Return `color` with its alpha channel replaced (mirrors the same helper in
/// the sibling Glyph widgets).
fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

/// Return `color` with its alpha channel multiplied by [`SEG_DISABLED_ALPHA`].
fn disabled_alpha(color: Color) -> Color {
    with_alpha(color, color.components[3] * SEG_DISABLED_ALPHA)
}

/// The per-control settings that decide the palette.
#[derive(Clone, Copy, Default, PartialEq)]
struct SegStyle {
    tone: SelectionTone,
    active_label: Option<Color>,
    disabled: bool,
}

/// The resolved segmented-control palette.
struct SegColors {
    container_bg: Color,
    container_border: Color,
    active_fill: Color,
    active_text: Color,
    inactive_text: Color,
    /// `Some` only on the light baseline — the per-brightness ink lift shadow.
    active_shadow: Option<Color>,
}

/// Resolve the full palette — see the module docs for the per-brightness
/// active-segment split, the tone and the disabled dimming.
fn resolve_seg_colors(theme: Option<&Theme>, style: SegStyle) -> SegColors {
    let mut colors = match theme {
        Some(theme) => {
            let scheme = theme.scheme();
            let (active_fill, active_shadow) = match theme.brightness {
                Brightness::Light => (
                    scheme.surface_container_lowest,
                    Some(with_alpha(scheme.shadow, SEG_LIGHT_SHADOW_ALPHA)),
                ),
                Brightness::Dark => (scheme.surface_container_highest, None),
            };
            SegColors {
                container_bg: scheme.surface_container_high,
                container_border: scheme.outline,
                active_fill,
                active_text: match style.tone {
                    SelectionTone::Accent => scheme.primary,
                    SelectionTone::Neutral => scheme.on_surface,
                },
                inactive_text: scheme.on_surface_variant,
                active_shadow,
            }
        }
        None => SegColors {
            container_bg: SEG_CONTAINER_BG,
            container_border: SEG_CONTAINER_BORDER,
            active_fill: SEG_ACTIVE_FILL_DARK,
            active_text: match style.tone {
                SelectionTone::Accent => SEG_ACTIVE_TEXT,
                SelectionTone::Neutral => SEG_NEUTRAL_ACTIVE_TEXT,
            },
            inactive_text: SEG_INACTIVE_TEXT,
            active_shadow: None,
        },
    };
    if let Some(color) = style.active_label {
        colors.active_text = color;
    }
    if style.disabled {
        colors.container_bg = disabled_alpha(colors.container_bg);
        colors.container_border = disabled_alpha(colors.container_border);
        colors.active_fill = disabled_alpha(colors.active_fill);
        colors.active_text = disabled_alpha(colors.active_text);
        colors.inactive_text = disabled_alpha(colors.inactive_text);
        colors.active_shadow = colors.active_shadow.map(disabled_alpha);
    }
    colors
}

/// Container radius (`--radius-sm`, 6px) — the per-control override, else
/// themed `shape.small`, else the literal fallback.
fn container_radius(radius: Option<f64>, theme: Option<&Theme>, size: Size) -> f64 {
    match radius.or_else(|| theme.map(|t| t.shape.small)) {
        Some(radius) => ShapeScale::resolve(radius, size.width, size.height),
        None => 6.0,
    }
}

/// Active-segment radius (`.segmented button{border-radius:4px}`) — the
/// per-control override, else themed `shape.extra_small`, else the literal
/// fallback.
fn segment_radius(radius: Option<f64>, theme: Option<&Theme>, size: Size) -> f64 {
    match radius.or_else(|| theme.map(|t| t.shape.extra_small)) {
        Some(radius) => ShapeScale::resolve(radius, size.width, size.height),
        None => 4.0,
    }
}

/// A view-held, typed selection callback.
type OnSelect<State> = Rc<dyn Fn(&mut State, usize)>;

/// A declarative segmented control. See the [module docs](self).
pub struct SegmentedControlView<State: 'static> {
    labels: Vec<String>,
    counts: Vec<Option<u32>>,
    selected: usize,
    on_select: OnSelect<State>,
    container_radius: Option<f64>,
    segment_radius: Option<f64>,
    height: Option<f64>,
    stretch: bool,
    style: SegStyle,
}

/// Create a segmented control over `labels`, with `selected` the current
/// (app-confirmed) index. Fires `on_select(state, index)` on a release inside a
/// segment — a **controlled** component.
pub fn segmented_control<State: 'static, F: Fn(&mut State, usize) + 'static>(
    labels: Vec<String>,
    selected: usize,
    on_select: F,
) -> SegmentedControlView<State> {
    SegmentedControlView {
        labels,
        counts: Vec::new(),
        selected,
        on_select: Rc::new(on_select),
        container_radius: None,
        segment_radius: None,
        height: None,
        stretch: false,
        style: SegStyle::default(),
    }
}

impl<State: 'static> SegmentedControlView<State> {
    /// Show a count pill after each segment's label: entry `i` applies to
    /// segment `i`; a missing entry or `None` shows no pill. Default: none.
    pub fn counts(mut self, counts: Vec<Option<u32>>) -> Self {
        self.counts = counts;
        self
    }

    /// Corner radius of the outer container, logical px, capped at a pill;
    /// negative values count as 0. Default: the theme's `shape.small`
    /// (unthemed: 6).
    pub fn container_radius(mut self, radius: f64) -> Self {
        self.container_radius = Some(radius.max(0.0));
        self
    }

    /// Corner radius of the active segment's fill, logical px, capped at a
    /// pill; negative values count as 0. Default: the theme's
    /// `shape.extra_small` (unthemed: 4).
    pub fn segment_radius(mut self, radius: f64) -> Self {
        self.segment_radius = Some(radius.max(0.0));
        self
    }

    /// Total control height, logical px, with labels vertically centred.
    /// Clamped to at least the tallest label or count pill plus the container
    /// padding; a non-finite value is ignored. Default: sized from the labels.
    pub fn height(mut self, height: f64) -> Self {
        self.height = Some(height).filter(|h| h.is_finite());
        self
    }

    /// Fill a finite max width, sharing the spare width equally between the
    /// segments. Default: `false`.
    pub fn stretch(mut self, stretch: bool) -> Self {
        self.stretch = stretch;
        self
    }

    /// The colour role of the active segment's label:
    /// [`SelectionTone::Neutral`] uses `on_surface` instead of `primary`.
    /// Nothing else changes. Default: [`SelectionTone::Accent`].
    pub fn selection_tone(mut self, tone: SelectionTone) -> Self {
        self.style.tone = tone;
        self
    }

    /// Colour the active segment's label with `color`, overriding
    /// [`selection_tone`](Self::selection_tone). A disabled control still dims
    /// it. Default: `None`, the tone's role.
    pub fn active_label_color(mut self, color: impl Into<Option<Color>>) -> Self {
        self.style.active_label = color.into();
        self
    }

    /// Make the control inert while `disabled` is `true`: dimmed, no selection,
    /// and every segment reported as disabled. The selected segment stays
    /// shown. Default: `false`.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.style.disabled = disabled;
        self
    }

    /// The count for segment `i`, if any.
    fn count_at(&self, i: usize) -> Option<u32> {
        self.counts.get(i).copied().flatten()
    }

    fn new_segment(&self, i: usize) -> Segment {
        Segment {
            label: GlyphLabel::new(self.labels[i].clone()),
            text: self.labels[i].clone(),
            count: self.count_at(i),
            pill: None,
            x: 0.0,
            width: 0.0,
            label_size: Size::ZERO,
        }
    }
}

/// A minimal retained text run — see [`crate::badge`]'s `GlyphLabel`.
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

    fn layout(&mut self, ctx: &mut LayoutCtx, style: &TextStyle, max_width: Option<f32>) -> Size {
        if let Some(cached) = &self.layout
            && self.guard.matches(style, max_width)
        {
            return cached.size();
        }
        let stamp = LayoutGuard::stamp(style);
        let text_ctx = ctx.text_context::<TextContext>();
        let laid = text_ctx.layout(&self.content, style, max_width);
        let size = laid.size();
        self.layout = Some(laid);
        self.guard.record(style, max_width, stamp);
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

/// One retained segment.
struct Segment {
    label: GlyphLabel,
    text: String,
    /// The count shown in a pill after the label, if any.
    count: Option<u32>,
    /// The shaped pill for `count`, measured on every layout pass (layout
    /// output, not a cache: paint reads it from the same pass).
    pill: Option<PillLayout>,
    /// Local x/width of the segment's fill rect (filled at layout).
    x: f64,
    width: f64,
    label_size: Size,
}

/// Glyph's UI face stack (IBM Plex Mono): the labels' unthemed family.
fn ui_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// A label's style: fixed size/weight, family from the theme's `labelLarge`
/// role.
fn seg_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    TextStyle::new(SEG_FONT_SIZE, color)
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.label_large.family.clone()))
        .with_weight(FontWeight::MEDIUM)
}

/// The retained widget for a [`SegmentedControlView`].
pub struct SegmentedControlWidget {
    segments: Vec<Segment>,
    selected: usize,
    on_select: frust::authoring::ErasedArgCallback<usize>,
    /// The laid-out control height (layout output, read by hit testing).
    height: f64,
    container_radius: Option<f64>,
    segment_radius: Option<f64>,
    /// The requested height, before the content clamp.
    fixed_height: Option<f64>,
    stretch: bool,
    style: SegStyle,
    pressed: Option<usize>,
    captured: Option<usize>,
}

impl<State: 'static> View<State> for SegmentedControlView<State> {
    type Element = SegmentedControlWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> SegmentedControlWidget {
        let segments = (0..self.labels.len())
            .map(|i| self.new_segment(i))
            .collect();
        SegmentedControlWidget {
            segments,
            selected: self.selected,
            on_select: frust::authoring::erase_callback_arg(&self.on_select),
            height: 0.0,
            container_radius: self.container_radius,
            segment_radius: self.segment_radius,
            fixed_height: self.height,
            stretch: self.stretch,
            style: self.style,
            pressed: None,
            captured: None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut SegmentedControlWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.on_select = frust::authoring::erase_callback_arg(&self.on_select);
        let mut flags = ChangeFlags::NONE;
        if prev.labels.len() != self.labels.len() {
            element.segments = (0..self.labels.len())
                .map(|i| self.new_segment(i))
                .collect();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        } else {
            for (i, (seg, label)) in element
                .segments
                .iter_mut()
                .zip(self.labels.iter())
                .enumerate()
            {
                if &seg.text != label {
                    seg.label.set_content(label.clone());
                    seg.text = label.clone();
                    flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
                }
                let count = self.count_at(i);
                if seg.count != count {
                    seg.count = count;
                    flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
                }
            }
        }
        if prev.selected != self.selected {
            element.selected = self.selected;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if element.container_radius != self.container_radius
            || element.segment_radius != self.segment_radius
        {
            element.container_radius = self.container_radius;
            element.segment_radius = self.segment_radius;
            flags |= ChangeFlags::PAINT;
        }
        if element.fixed_height != self.height || element.stretch != self.stretch {
            element.fixed_height = self.height;
            element.stretch = self.stretch;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if element.style != self.style {
            element.style = self.style;
            if self.style.disabled {
                element.pressed = None;
                element.captured = None;
            }
            // Label and pill colours are baked at layout.
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags
    }
}

impl SegmentedControlWidget {
    /// The segment index under a widget-local pointer position, if any.
    fn hit_index(&self, pos: Point) -> Option<usize> {
        self.segments.iter().position(|s| {
            Rect::from_origin_size(Point::new(s.x, 0.0), Size::new(s.width, self.height))
                .contains(pos)
        })
    }
}

impl Widget for SegmentedControlWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Resolve both styles up front so the immutable theme borrow ends
        // before the `&mut ctx` shaping calls below.
        let theme = Theme::from_layout_ctx(ctx);
        let colors = resolve_seg_colors(theme, self.style);
        let active_style = seg_style(theme, colors.active_text);
        let inactive_style = seg_style(theme, colors.inactive_text);
        // The pill needs the theme and the text context at once, so keep an
        // owned copy — only when a count is actually shown.
        let pill_theme = if self.segments.iter().any(|s| s.count.is_some()) {
            theme.cloned()
        } else {
            None
        };

        let mut x = SEG_PAD;
        let mut content_height = 0.0_f64;
        // The tallest label or pill, without the segment padding.
        let mut min_content_height = 0.0_f64;
        for (i, seg) in self.segments.iter_mut().enumerate() {
            let style = if i == self.selected {
                &active_style
            } else {
                &inactive_style
            };
            let label_size = seg.label.layout(ctx, style, None);
            seg.label_size = label_size;
            seg.x = x;
            seg.pill = seg.count.map(|n| {
                measure_count_pill(
                    ctx.text_context::<TextContext>(),
                    pill_theme.as_ref(),
                    &n.to_string(),
                    BadgeVariant::Neutral,
                    false,
                )
            });
            let pill_extra = seg
                .pill
                .as_ref()
                .map_or(0.0, |p| p.size.width + SEG_COUNT_GAP);
            seg.width = label_size.width + pill_extra + SEG_BTN_PAD_X * 2.0;
            let seg_height = label_size.height + SEG_BTN_PAD_Y * 2.0;
            content_height = content_height.max(seg_height);
            let pill_height = seg.pill.as_ref().map_or(0.0, |p| p.size.height);
            min_content_height = min_content_height.max(label_size.height.max(pill_height));
            x += seg.width + SEG_GAP;
        }
        let inner_width = if self.segments.is_empty() {
            0.0
        } else {
            x - SEG_GAP - SEG_PAD
        };
        let mut width = inner_width + SEG_PAD * 2.0;
        let max_width = bc.max().width;
        if self.stretch && max_width.is_finite() {
            let spare = (max_width - width).max(0.0);
            if !self.segments.is_empty() {
                let share = spare / self.segments.len() as f64;
                let mut shift = 0.0;
                for seg in &mut self.segments {
                    seg.x += shift;
                    seg.width += share;
                    shift += share;
                }
            }
            width += spare;
        }
        let height = match self.fixed_height {
            Some(h) => h.max(min_content_height + SEG_PAD * 2.0),
            None => content_height + SEG_PAD * 2.0,
        };
        let size = bc.constrain(Size::new(width, height));
        self.height = size.height;
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let colors = resolve_seg_colors(theme, self.style);
        let origin = ctx.origin();
        let size = ctx.size();

        // Container: raised fill + hairline border.
        let radius = container_radius(self.container_radius, theme, size);
        scene.fill_rounded_rect(origin, size, radius, colors.container_bg);
        let rr = kurbo::RoundedRect::from_rect(Rect::from_origin_size(Point::ORIGIN, size), radius);
        scene.stroke_path(
            origin,
            &kurbo::Shape::to_path(&rr, 0.1),
            SEG_BORDER_W,
            &peniko::Brush::Solid(colors.container_border),
        );

        // Active segment fill (+ light-mode ink lift shadow beneath it).
        if let Some(seg) = self.segments.get(self.selected) {
            let seg_origin = origin + Vec2::new(seg.x, SEG_PAD);
            let seg_size = Size::new(seg.width, size.height - SEG_PAD * 2.0);
            let seg_radius = segment_radius(self.segment_radius, theme, seg_size);
            if let Some(shadow) = colors.active_shadow {
                scene.draw_shadow(
                    seg_origin + Vec2::new(0.0, 1.0),
                    seg_size,
                    seg_radius,
                    SEG_LIGHT_SHADOW_BLUR,
                    shadow,
                );
            }
            scene.fill_rounded_rect(seg_origin, seg_size, seg_radius, colors.active_fill);
        }

        // Labels (layout-baked color).
        for seg in &self.segments {
            let label_y = origin.y + (size.height - seg.label_size.height) / 2.0;
            let pill_extra = seg
                .pill
                .as_ref()
                .map_or(0.0, |p| p.size.width + SEG_COUNT_GAP);
            let group_w = seg.label_size.width + pill_extra;
            let label_x = origin.x + seg.x + (seg.width - group_w) / 2.0;
            seg.label.paint(Point::new(label_x, label_y), scene);
            if let Some(pill) = &seg.pill {
                let pill_x = label_x + seg.label_size.width + SEG_COUNT_GAP;
                let pill_y = origin.y + (size.height - pill.size.height) / 2.0;
                let at = Point::new(pill_x, pill_y);
                // A measured pill carries its own colours, so it is dimmed
                // as a layer.
                if self.style.disabled {
                    scene.push_layer(at, pill.size, SEG_DISABLED_ALPHA);
                    paint_count_pill(scene, at, pill);
                    scene.pop_layer();
                } else {
                    paint_count_pill(scene, at, pill);
                }
            }
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if self.style.disabled {
            return EventResult::Ignored;
        }
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        match p.phase {
            PointerPhase::Down if !presses(p) => EventResult::Ignored,
            PointerPhase::Down => match self.hit_index(p.position) {
                Some(i) => {
                    self.pressed = Some(i);
                    self.captured = Some(i);
                    ctx.capture_pointer();
                    ctx.request_redraw();
                    EventResult::Handled
                }
                None => EventResult::Ignored,
            },
            PointerPhase::Move => {
                let Some(cap) = self.captured else {
                    return EventResult::Ignored;
                };
                self.pressed = (self.hit_index(p.position) == Some(cap)).then_some(cap);
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Up => {
                let Some(cap) = self.captured else {
                    return EventResult::Ignored;
                };
                if self.hit_index(p.position) == Some(cap) {
                    (self.on_select)(ctx, cap);
                }
                self.pressed = None;
                self.captured = None;
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                if self.captured.is_none() {
                    return EventResult::Ignored;
                }
                self.pressed = None;
                self.captured = None;
                ctx.request_redraw();
                EventResult::Handled
            }
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        ctx.push_container(
            Role::TabList,
            |_| {},
            |ctx| {
                for (i, seg) in self.segments.iter().enumerate() {
                    ctx.push_node(Role::Tab, |node| {
                        match seg.count {
                            Some(n) => node.set_label(format!("{}, {n}", seg.text)),
                            None => node.set_label(seg.text.as_str()),
                        }
                        node.set_selected(i == self.selected);
                        if self.style.disabled {
                            node.set_disabled();
                        }
                    });
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::authoring::PointerButton;
    use std::any::Any;

    #[derive(Default)]
    struct Recorder {
        rrects: Vec<(Point, Size, f64, Color)>,
        shadows: Vec<(Point, Size, f64, f64, Color)>,
        strokes: Vec<Color>,
        glyph_colors: Vec<Color>,
        layers: Vec<f32>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, radius: f64, color: Color) {
            self.rrects.push((o, s, radius, color));
        }
        fn draw_shadow(&mut self, o: Point, s: Size, radius: f64, std_dev: f64, color: Color) {
            self.shadows.push((o, s, radius, std_dev, color));
        }
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, brush: &peniko::Brush) {
            if let peniko::Brush::Solid(c) = brush {
                self.strokes.push(*c);
            }
        }
        fn push_layer(&mut self, _o: Point, _s: Size, alpha: f32) {
            self.layers.push(alpha);
        }
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            if let peniko::Brush::Solid(c) = run.brush {
                self.glyph_colors.push(c);
            }
        }
    }

    fn build(view: &SegmentedControlView<Vec<usize>>) -> SegmentedControlWidget {
        let mut counter = 0u64;
        View::<Vec<usize>>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn labels() -> Vec<String> {
        vec!["grid".into(), "stack".into(), "zoom".into()]
    }

    fn layout(w: &mut SegmentedControlWidget, theme: Option<&Theme>) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        w.layout(&mut lctx, &BoxConstraints::loose(Size::new(800.0, 100.0)))
    }

    /// Lay out with a caller-owned text context, so several controls measured
    /// in one test share one font state.
    fn layout_in(w: &mut SegmentedControlWidget, tcx: &mut TextContext) -> Size {
        let mut lctx = LayoutCtx::with_text_context(tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::loose(Size::new(800.0, 100.0)))
    }

    fn paint(w: &mut SegmentedControlWidget, size: Size, theme: Option<&Theme>) -> Recorder {
        let mut rec = Recorder::default();
        let mut pctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        w.paint(&mut pctx, &mut rec);
        rec
    }

    fn ev(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: Point::new(x, y),
            button: PointerButton::Primary,
        })
    }

    #[test]
    fn unthemed_paint_uses_dark_active_fill_and_no_shadow() {
        let view: SegmentedControlView<Vec<usize>> = segmented_control(labels(), 0, |_s, _i| {});
        let mut w = build(&view);
        let size = layout(&mut w, None);
        let rec = paint(&mut w, size, None);
        // rrects[0] container, rrects[1] active fill.
        assert_eq!(rec.rrects[0].3, SEG_CONTAINER_BG);
        assert_eq!(rec.rrects[1].3, SEG_ACTIVE_FILL_DARK);
        assert_eq!(rec.strokes[0], SEG_CONTAINER_BORDER);
        assert!(rec.shadows.is_empty(), "no shadow in dark/unthemed");
        // Active label accent, others muted.
        assert_eq!(rec.glyph_colors[0], SEG_ACTIVE_TEXT);
        assert_eq!(rec.glyph_colors[1], SEG_INACTIVE_TEXT);
    }

    #[test]
    fn glyph_dark_theme_resolves_roles_without_shadow() {
        let theme = crate::baseline();
        let view: SegmentedControlView<Vec<usize>> = segmented_control(labels(), 1, |_s, _i| {});
        let mut w = build(&view);
        let size = layout(&mut w, Some(&theme));
        let rec = paint(&mut w, size, Some(&theme));
        let scheme = theme.scheme();
        assert_eq!(rec.rrects[0].3, scheme.surface_container_high);
        assert_eq!(rec.rrects[1].3, scheme.surface_container_highest);
        assert_eq!(rec.strokes[0], scheme.outline);
        assert!(rec.shadows.is_empty());
        // Segment 1 is active → accent.
        assert_eq!(rec.glyph_colors[1], scheme.primary);
    }

    #[test]
    fn glyph_light_theme_adds_an_ink_lift_shadow_under_the_active_segment() {
        let theme = crate::baseline().with_brightness(Brightness::Light);
        let view: SegmentedControlView<Vec<usize>> = segmented_control(labels(), 0, |_s, _i| {});
        let mut w = build(&view);
        let size = layout(&mut w, Some(&theme));
        let rec = paint(&mut w, size, Some(&theme));
        let scheme = theme.scheme();
        // Light active fill is the lightest surface slot, not the highest.
        assert_eq!(rec.rrects[1].3, scheme.surface_container_lowest);
        // Exactly one ink shadow, colored from the warm-ink `shadow` role.
        assert_eq!(rec.shadows.len(), 1);
        let (_, _, _, blur, color) = rec.shadows[0];
        assert_eq!(blur, SEG_LIGHT_SHADOW_BLUR);
        assert_eq!(color, with_alpha(scheme.shadow, SEG_LIGHT_SHADOW_ALPHA));
    }

    #[test]
    fn selection_is_controlled() {
        let view: SegmentedControlView<Vec<usize>> =
            segmented_control(labels(), 0, |s: &mut Vec<usize>, i| s.push(i));
        let mut counter = 0u64;
        let mut w = View::<Vec<usize>>::build(&view, &mut BuildCtx::new(&mut counter));
        layout(&mut w, None);
        let mut log: Vec<usize> = Vec::new();
        let state_any: &mut dyn Any = &mut log;
        let mut ctx = EventCtx::new(state_any, Point::ZERO, Size::new(400.0, w.height));
        let cx = w.segments[2].x + w.segments[2].width / 2.0;
        w.event(&mut ctx, &ev(PointerPhase::Down, cx, w.height / 2.0));
        w.event(&mut ctx, &ev(PointerPhase::Up, cx, w.height / 2.0));
        assert_eq!(log, vec![2]);
        assert_eq!(w.selected, 0);
    }

    #[test]
    fn semantics_yields_a_tablist_of_tabs_with_selection() {
        fn logic(_s: &mut ()) -> SegmentedControlView<()> {
            segmented_control(
                vec!["grid".into(), "stack".into(), "zoom".into()],
                2,
                |_s: &mut (), _i| {},
            )
        }
        let mut root: frust_core::RenderRoot<(), SegmentedControlView<()>> =
            frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 60.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let selected = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Tab && n.label() == Some("zoom"))
            .expect("the selected segment");
        assert_eq!(selected.1.is_selected(), Some(true));
    }

    // ---- Count pills ------------------------------------------------------

    fn seg_widths(w: &SegmentedControlWidget) -> Vec<f64> {
        w.segments.iter().map(|s| s.width).collect()
    }

    fn counted(counts: Vec<Option<u32>>) -> SegmentedControlView<Vec<usize>> {
        segmented_control(labels(), 0, |_s, _i| {}).counts(counts)
    }

    #[test]
    fn a_count_widens_only_its_segment() {
        let mut tcx = TextContext::new();
        let mut plain = build(&segmented_control(
            labels(),
            0,
            |_s: &mut Vec<usize>, _i| {},
        ));
        layout_in(&mut plain, &mut tcx); // warm the font state
        let plain_size = layout_in(&mut plain, &mut tcx);
        let mut with = build(&counted(vec![None, Some(12)]));
        let size = layout_in(&mut with, &mut tcx);
        let (a, b) = (seg_widths(&plain), seg_widths(&with));
        assert_eq!(a[0], b[0]);
        assert_eq!(a[2], b[2]);
        let pill_w = with.segments[1].pill.as_ref().expect("pill").size.width;
        assert!((b[1] - a[1] - (pill_w + SEG_COUNT_GAP)).abs() < 1e-9);
        assert_eq!(size.height, plain_size.height);
    }

    #[test]
    fn a_control_without_counts_has_no_pills() {
        let mut tcx = TextContext::new();
        let mut w = build(&counted(vec![None, None]));
        layout_in(&mut w, &mut tcx); // warm the font state
        layout_in(&mut w, &mut tcx);
        assert!(w.segments.iter().all(|s| s.pill.is_none()));
        let mut plain = build(&segmented_control(
            labels(),
            0,
            |_s: &mut Vec<usize>, _i| {},
        ));
        layout_in(&mut plain, &mut tcx);
        assert_eq!(seg_widths(&w), seg_widths(&plain));
    }

    #[test]
    fn changing_or_removing_a_count_relayouts_and_restores_width() {
        let mut tcx = TextContext::new();
        let v0 = counted(vec![None, None, None]);
        let mut w = build(&v0);
        layout_in(&mut w, &mut tcx);
        let base = seg_widths(&w);

        let v1 = counted(vec![None, Some(7), None]);
        let mut counter = 0u64;
        let flags = View::<Vec<usize>>::rebuild(&v1, &v0, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(flags.contains(ChangeFlags::LAYOUT | ChangeFlags::PAINT));
        layout_in(&mut w, &mut tcx);
        assert!(w.segments[1].width > base[1]);

        let v2 = counted(vec![None, None, None]);
        let flags = View::<Vec<usize>>::rebuild(&v2, &v1, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(flags.contains(ChangeFlags::LAYOUT | ChangeFlags::PAINT));
        layout_in(&mut w, &mut tcx);
        assert_eq!(seg_widths(&w), base);
    }

    #[test]
    fn a_count_pill_paints_after_the_label() {
        let mut tcx = TextContext::new();
        let mut w = build(&counted(vec![Some(3)]));
        let size = layout_in(&mut w, &mut tcx);
        let rec = paint(&mut w, size, None);
        // container, active fill, pill; label and pill digit glyph runs.
        assert_eq!(rec.rrects.len(), 3);
        assert!(rec.glyph_colors.len() >= 2);
        let (pill_o, pill_s, ..) = rec.rrects[2];
        assert!(pill_o.x > w.segments[0].x + w.segments[0].label_size.width);
        assert!(pill_o.y >= 0.0 && pill_o.y + pill_s.height <= size.height);
    }

    #[test]
    fn semantics_label_carries_the_count() {
        fn logic(_s: &mut ()) -> SegmentedControlView<()> {
            segmented_control(
                vec!["sessions".into(), "agents".into()],
                0,
                |_s: &mut (), _i| {},
            )
            .counts(vec![Some(12)])
        }
        let mut root: frust_core::RenderRoot<(), SegmentedControlView<()>> =
            frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 60.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let tabs: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Tab)
            .map(|(_, n)| n.label().map(str::to_owned))
            .collect();
        assert!(tabs.contains(&Some("sessions, 12".to_owned())), "{tabs:?}");
        assert!(tabs.contains(&Some("agents".to_owned())), "{tabs:?}");
    }

    // ---- Shape and size options -------------------------------------------

    /// Three labels of equal length, so their natural widths match under the
    /// monospace face.
    fn even() -> SegmentedControlView<Vec<usize>> {
        segmented_control(
            vec!["grid".into(), "list".into(), "zoom".into()],
            0,
            |s: &mut Vec<usize>, i| s.push(i),
        )
    }

    fn layout_with(
        w: &mut SegmentedControlWidget,
        tcx: &mut TextContext,
        bc: BoxConstraints,
    ) -> Size {
        let mut lctx = LayoutCtx::with_text_context(tcx as &mut dyn Any);
        w.layout(&mut lctx, &bc)
    }

    fn loose(width: f64) -> BoxConstraints {
        BoxConstraints::loose(Size::new(width, 100.0))
    }

    /// Press and release at `(x, y)`; returns the reported indices.
    fn tap(w: &mut SegmentedControlWidget, size: Size, x: f64, y: f64) -> Vec<usize> {
        let mut log: Vec<usize> = Vec::new();
        let state: &mut dyn Any = &mut log;
        let mut ctx = EventCtx::new(state, Point::ZERO, size);
        w.event(&mut ctx, &ev(PointerPhase::Down, x, y));
        w.event(&mut ctx, &ev(PointerPhase::Up, x, y));
        log
    }

    #[test]
    fn default_geometry_and_radii_are_pinned() {
        let mut tcx = TextContext::new();
        let mut w = build(&even());
        layout_with(&mut w, &mut tcx, loose(800.0)); // warm the font state
        let size = layout_with(&mut w, &mut tcx, loose(800.0));
        let mut x = SEG_PAD;
        for seg in &w.segments {
            assert_eq!(seg.x, x);
            assert_eq!(seg.width, seg.label_size.width + SEG_BTN_PAD_X * 2.0);
            x += seg.width + SEG_GAP;
        }
        assert_eq!(size.width, x - SEG_GAP + SEG_PAD);
        let label_h = w.segments[0].label_size.height;
        assert_eq!(size.height, label_h + SEG_BTN_PAD_Y * 2.0 + SEG_PAD * 2.0);

        let rec = paint(&mut w, size, None);
        assert_eq!((rec.rrects[0].1, rec.rrects[0].2), (size, 6.0));
        let (origin, seg_size, radius, _) = rec.rrects[1];
        assert_eq!(origin, Point::new(SEG_PAD, SEG_PAD));
        assert_eq!(
            seg_size,
            Size::new(w.segments[0].width, size.height - SEG_PAD * 2.0)
        );
        assert_eq!(radius, 4.0);

        let theme = crate::baseline();
        let rec = paint(&mut w, size, Some(&theme));
        let shape = &theme.shape;
        assert_eq!(
            rec.rrects[0].2,
            ShapeScale::resolve(shape.small, size.width, size.height)
        );
        assert_eq!(
            rec.rrects[1].2,
            ShapeScale::resolve(shape.extra_small, seg_size.width, seg_size.height)
        );
    }

    #[test]
    fn radius_overrides_reach_the_paint_calls() {
        let theme = crate::baseline().with_brightness(Brightness::Light);
        let view = even().container_radius(11.0).segment_radius(9.0);
        let mut w = build(&view);
        let size = layout(&mut w, Some(&theme));
        for theme in [Some(&theme), None] {
            let rec = paint(&mut w, size, theme);
            assert_eq!(rec.rrects[0].2, 11.0);
            assert_eq!(rec.rrects[1].2, 9.0);
            if theme.is_some() {
                assert_eq!(rec.shadows[0].2, 9.0);
            }
        }
    }

    #[test]
    fn radius_overrides_are_capped_at_a_pill_and_at_zero() {
        let mut w = build(&even().container_radius(f64::INFINITY).segment_radius(-3.0));
        let size = layout(&mut w, None);
        let rec = paint(&mut w, size, None);
        assert_eq!(rec.rrects[0].2, size.height / 2.0);
        assert_eq!(rec.rrects[1].2, 0.0);
    }

    #[test]
    fn a_fixed_height_sizes_the_control_and_centres_the_labels() {
        let mut tcx = TextContext::new();
        for height in [28.0, 60.0] {
            let mut w = build(&even().height(height));
            let size = layout_with(&mut w, &mut tcx, loose(800.0));
            assert_eq!(size.height, height);
            let rec = paint(&mut w, size, None);
            assert_eq!(rec.rrects[1].1.height, height - SEG_PAD * 2.0);
            let cx = w.segments[1].x + w.segments[1].width / 2.0;
            assert_eq!(tap(&mut w, size, cx, height - 1.0), vec![1]);
        }
    }

    #[test]
    fn a_fixed_height_is_clamped_to_the_content() {
        let mut tcx = TextContext::new();
        let mut w = build(&even().height(1.0));
        let size = layout_with(&mut w, &mut tcx, loose(800.0));
        let label_h = w.segments[0].label_size.height;
        assert_eq!(size.height, label_h + SEG_PAD * 2.0);

        let mut w = build(&even().counts(vec![Some(3)]).height(1.0));
        let size = layout_with(&mut w, &mut tcx, loose(800.0));
        let pill_h = w.segments[0].pill.as_ref().expect("pill").size.height;
        let label_h = w.segments[0].label_size.height;
        assert_eq!(size.height, label_h.max(pill_h) + SEG_PAD * 2.0);
    }

    #[test]
    fn a_non_finite_height_is_ignored() {
        let mut tcx = TextContext::new();
        let mut plain = build(&even());
        layout_with(&mut plain, &mut tcx, loose(800.0)); // warm the font state
        let expected = layout_with(&mut plain, &mut tcx, loose(800.0));
        for height in [f64::NAN, f64::INFINITY] {
            let mut w = build(&even().height(height));
            assert_eq!(layout_with(&mut w, &mut tcx, loose(800.0)), expected);
        }
    }

    #[test]
    fn stretch_fills_the_max_width_with_equal_segments() {
        let mut tcx = TextContext::new();
        let mut w = build(&even().stretch(true));
        let size = layout_with(&mut w, &mut tcx, loose(360.0));
        assert_eq!(size.width, 360.0);
        let each = (360.0 - SEG_PAD * 2.0 - SEG_GAP * 2.0) / 3.0;
        for (i, seg) in w.segments.iter().enumerate() {
            assert!((seg.width - each).abs() < 1e-9, "{}", seg.width);
            assert!((seg.x - (SEG_PAD + i as f64 * (each + SEG_GAP))).abs() < 1e-9);
        }

        // Taps just inside both edges of every stretched segment.
        let spans: Vec<(f64, f64)> = w.segments.iter().map(|s| (s.x, s.width)).collect();
        for (i, (x, width)) in spans.into_iter().enumerate() {
            for px in [x + 0.5, x + width - 0.5] {
                assert_eq!(tap(&mut w, size, px, size.height / 2.0), vec![i]);
            }
        }

        // The highlight and the label follow the stretched segment.
        w.selected = 2;
        let rec = paint(&mut w, size, None);
        assert_eq!(rec.rrects[1].0.x, w.segments[2].x);
        assert_eq!(rec.rrects[1].1.width, w.segments[2].width);
    }

    #[test]
    fn stretch_shares_the_spare_width_equally_between_uneven_segments() {
        let mut tcx = TextContext::new();
        let view = counted(vec![None, Some(12), None]);
        let mut plain = build(&view);
        layout_with(&mut plain, &mut tcx, loose(800.0)); // warm the font state
        let natural = layout_with(&mut plain, &mut tcx, loose(800.0));
        let mut w = build(&view.stretch(true));
        let size = layout_with(&mut w, &mut tcx, loose(360.0));
        assert_eq!(size.width, 360.0);
        let share = (360.0 - natural.width) / 3.0;
        for (a, b) in seg_widths(&plain).iter().zip(seg_widths(&w)) {
            assert!((b - a - share).abs() < 1e-9);
        }
        let last = &w.segments[2];
        assert!((last.x + last.width + SEG_PAD - 360.0).abs() < 1e-9);
    }

    #[test]
    fn stretch_with_an_unbounded_width_stays_natural() {
        let mut tcx = TextContext::new();
        let mut plain = build(&even());
        layout_with(&mut plain, &mut tcx, loose(800.0)); // warm the font state
        let natural = layout_with(&mut plain, &mut tcx, loose(f64::INFINITY));
        let mut w = build(&even().stretch(true));
        let size = layout_with(&mut w, &mut tcx, loose(f64::INFINITY));
        assert_eq!(size, natural);
        assert_eq!(seg_widths(&w), seg_widths(&plain));
    }

    #[test]
    fn a_tight_width_constraint_bounds_the_control() {
        let mut tcx = TextContext::new();
        let mut plain = build(&even());
        layout_with(&mut plain, &mut tcx, loose(800.0)); // warm the font state
        let natural = layout_with(&mut plain, &mut tcx, loose(800.0));
        let tight = |w: f64| BoxConstraints::tight(Size::new(w, natural.height));

        // Wider than the content: stretched segments fill it, unstretched ones
        // keep their natural widths.
        let mut w = build(&even().stretch(true));
        assert_eq!(layout_with(&mut w, &mut tcx, tight(360.0)).width, 360.0);
        assert!(w.segments[0].width > plain.segments[0].width);
        assert_eq!(layout_with(&mut plain, &mut tcx, tight(360.0)).width, 360.0);
        assert!(plain.segments[2].x + plain.segments[2].width < natural.width);

        // Narrower than the content: the box follows the constraint and the
        // segments are not squeezed.
        assert_eq!(layout_with(&mut w, &mut tcx, tight(80.0)).width, 80.0);
        assert_eq!(seg_widths(&w), seg_widths(&plain));
    }

    #[test]
    fn rebuild_reacts_to_each_shape_and_size_option() {
        let paint_only = ChangeFlags::PAINT;
        let relayout = ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        let cases = [
            (even().container_radius(2.0), paint_only),
            (even().segment_radius(2.0), paint_only),
            (even().height(40.0), relayout),
            (even().stretch(true), relayout),
        ];
        let mut counter = 0u64;
        let mut cx = BuildCtx::new(&mut counter);
        for (next, expected) in cases {
            let base = even();
            let mut w = build(&base);
            // Setting the option, keeping it, then clearing it.
            for (new, old, want) in [
                (&next, &base, expected),
                (&next, &next, ChangeFlags::NONE),
                (&base, &next, expected),
            ] {
                let flags = View::<Vec<usize>>::rebuild(new, old, &mut w, &mut cx);
                assert_eq!(flags, want);
                assert_eq!(w.container_radius, new.container_radius);
                assert_eq!(w.segment_radius, new.segment_radius);
                assert_eq!(w.fixed_height, new.height);
                assert_eq!(w.stretch, new.stretch);
            }
        }
    }

    // ---- Tone and disabled state -------------------------------------------

    /// The Glyph theme with foreground and accent roles no baseline carries.
    fn recoloured() -> Theme {
        let mut theme = crate::baseline();
        theme.dark.on_surface = Color::from_rgb8(0x01, 0xfe, 0x02);
        theme.dark.primary = Color::from_rgb8(0x03, 0xfd, 0x04);
        theme
    }

    fn painted(view: &SegmentedControlView<Vec<usize>>, theme: Option<&Theme>) -> Recorder {
        let mut w = build(view);
        let size = layout(&mut w, theme);
        paint(&mut w, size, theme)
    }

    /// Press and release on the middle of segment `i`.
    fn tap_segment(w: &mut SegmentedControlWidget, size: Size, i: usize) -> Vec<usize> {
        let x = w.segments[i].x + w.segments[i].width / 2.0;
        tap(w, size, x, size.height / 2.0)
    }

    #[test]
    fn a_neutral_tone_recolours_only_the_active_label() {
        let theme = recoloured();
        let accent = painted(&even(), Some(&theme));
        let neutral = painted(&even().selection_tone(SelectionTone::Neutral), Some(&theme));
        assert_eq!(accent.glyph_colors[0], theme.scheme().primary);
        assert_eq!(neutral.glyph_colors[0], theme.scheme().on_surface);
        assert_eq!(neutral.glyph_colors[1..], accent.glyph_colors[1..]);
        assert_eq!(neutral.rrects, accent.rrects);
        assert_eq!(neutral.strokes, accent.strokes);

        let unthemed = painted(&even().selection_tone(SelectionTone::Neutral), None);
        assert_eq!(unthemed.glyph_colors[0], SEG_NEUTRAL_ACTIVE_TEXT);
    }

    #[test]
    fn an_active_label_color_wins_over_the_tone() {
        let theme = recoloured();
        let own = Color::from_rgb8(0x05, 0xfc, 0x06);
        for tone in [SelectionTone::Accent, SelectionTone::Neutral] {
            let view = even().selection_tone(tone).active_label_color(own);
            for theme in [Some(&theme), None] {
                let rec = painted(&view, theme);
                assert_eq!(rec.glyph_colors[0], own);
                assert_ne!(rec.glyph_colors[1], own);
            }
        }
        let cleared = even().active_label_color(own).active_label_color(None);
        let rec = painted(&cleared, Some(&theme));
        assert_eq!(rec.glyph_colors[0], theme.scheme().primary);
    }

    #[test]
    fn a_disabled_control_dims_every_colour_and_keeps_the_selection() {
        let light = crate::baseline().with_brightness(Brightness::Light);
        for theme in [Some(&light), None] {
            let on = painted(&even(), theme);
            let off = painted(&even().disabled(true), theme);
            assert_eq!(off.rrects.len(), on.rrects.len());
            for (a, b) in on.rrects.iter().zip(&off.rrects) {
                assert_eq!((b.0, b.1, b.2), (a.0, a.1, a.2));
                assert_eq!(b.3, disabled_alpha(a.3));
            }
            assert_eq!(off.shadows.len(), on.shadows.len());
            for (a, b) in on.shadows.iter().zip(&off.shadows) {
                assert_eq!(b.4, disabled_alpha(a.4));
            }
            assert_eq!(off.strokes, [disabled_alpha(on.strokes[0])]);
            let dimmed: Vec<Color> = on
                .glyph_colors
                .iter()
                .copied()
                .map(disabled_alpha)
                .collect();
            assert_eq!(off.glyph_colors, dimmed);
        }
    }

    #[test]
    fn a_disabled_control_dims_its_count_pills() {
        let view = counted(vec![Some(3), None, Some(4)]);
        assert!(painted(&view, None).layers.is_empty());
        let rec = painted(&view.disabled(true), None);
        assert_eq!(rec.layers, [SEG_DISABLED_ALPHA; 2]);
    }

    #[test]
    fn a_disabled_control_ignores_presses_until_re_enabled() {
        let on = even();
        let off = even().disabled(true);
        let mut w = build(&off);
        let size = layout(&mut w, None);
        assert!(tap_segment(&mut w, size, 2).is_empty());
        assert_eq!((w.pressed, w.captured), (None, None));

        let mut counter = 0u64;
        let mut cx = BuildCtx::new(&mut counter);
        View::<Vec<usize>>::rebuild(&on, &off, &mut w, &mut cx);
        assert_eq!(tap_segment(&mut w, size, 2), vec![2]);
    }

    #[test]
    fn disabling_during_a_press_drops_it() {
        let on = even();
        let off = even().disabled(true);
        let mut w = build(&on);
        let size = layout(&mut w, None);
        let x = w.segments[1].x + w.segments[1].width / 2.0;
        let mut log: Vec<usize> = Vec::new();
        {
            let state: &mut dyn Any = &mut log;
            let mut ctx = EventCtx::new(state, Point::ZERO, size);
            w.event(&mut ctx, &ev(PointerPhase::Down, x, size.height / 2.0));
        }
        let mut counter = 0u64;
        let mut cx = BuildCtx::new(&mut counter);
        View::<Vec<usize>>::rebuild(&off, &on, &mut w, &mut cx);
        assert_eq!((w.pressed, w.captured), (None, None));
        // Re-enabled before the release: the dropped press does not fire.
        View::<Vec<usize>>::rebuild(&on, &off, &mut w, &mut cx);
        let state: &mut dyn Any = &mut log;
        let mut ctx = EventCtx::new(state, Point::ZERO, size);
        w.event(&mut ctx, &ev(PointerPhase::Up, x, size.height / 2.0));
        assert!(log.is_empty());
    }

    #[test]
    fn a_disabled_control_reports_disabled_tabs_without_a_click() {
        fn logic(_s: &mut ()) -> SegmentedControlView<()> {
            segmented_control(vec!["grid".into(), "stack".into()], 1, |_s: &mut (), _i| {})
                .disabled(true)
        }
        let mut root: frust_core::RenderRoot<(), SegmentedControlView<()>> =
            frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 60.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let tabs: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Tab)
            .map(|(_, n)| n)
            .collect();
        assert_eq!(tabs.len(), 2);
        for tab in &tabs {
            assert!(tab.is_disabled());
            assert!(!tab.supports_action(frust::authoring::Action::Click));
        }
        assert_eq!(
            tabs.iter()
                .filter(|t| t.is_selected() == Some(true))
                .count(),
            1
        );
    }

    #[test]
    fn rebuild_reacts_to_tone_colour_and_disabled() {
        let own = Color::from_rgb8(0x05, 0xfc, 0x06);
        let cases = [
            even().selection_tone(SelectionTone::Neutral),
            even().active_label_color(own),
            even().disabled(true),
        ];
        let mut counter = 0u64;
        let mut cx = BuildCtx::new(&mut counter);
        for next in cases {
            let base = even();
            let mut w = build(&base);
            for (new, old, want) in [
                (&next, &base, ChangeFlags::LAYOUT | ChangeFlags::PAINT),
                (&next, &next, ChangeFlags::NONE),
                (&base, &next, ChangeFlags::LAYOUT | ChangeFlags::PAINT),
            ] {
                let flags = View::<Vec<usize>>::rebuild(new, old, &mut w, &mut cx);
                assert_eq!(flags, want);
                assert!(w.style == new.style);
            }
        }
    }

    // ---- Typeface: labels follow their type-scale role --------------------

    #[cfg(feature = "bundled-fonts")]
    fn three_segments(_: &mut ()) -> SegmentedControlView<()> {
        segmented_control(
            vec!["grid".into(), "stack".into(), "zoom".into()],
            2,
            |_s: &mut (), _i| {},
        )
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn labels_paint_in_their_role_face_under_the_glyph_theme() {
        use crate::badge::typeface_probe::{Face, painted_faces};
        let faces = painted_faces(three_segments, crate::baseline(), Size::new(400.0, 60.0));
        assert_eq!(faces, [Face::PlexMono; 3]);
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn labels_follow_a_live_theme_family_swap() {
        use crate::badge::typeface_probe::{Face, faces_across_a_live_swap};
        let (before, after) = faces_across_a_live_swap(three_segments, Size::new(400.0, 60.0));
        assert_eq!(before, [Face::PlexMono; 3]);
        assert_eq!(after, [Face::SpaceMono; 3]);
    }
}
