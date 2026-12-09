//! Glyph count pill and standalone status dot.
//!
//! Two small marks that [`crate::badge`] does not cover: a compact numeric
//! [`count_pill`] (a rounded pill sized to its text, never narrower than it
//! is tall, so a single digit is a circle) and a standalone [`status_dot`]
//! (a filled circle, optionally haloed, hollow or pulsing).
//!
//! # Colour
//!
//! Both marks draw their tone from a [`BadgeVariant`]. Themed, the tone
//! resolves from the live theme (`StatusPalette` for success/warning/info,
//! falling back to the scheme's `primary` when a theme carries none;
//! `error`, `on_surface_variant` and `primary` for error/neutral/accent);
//! unthemed, from Glyph-dark constants. A pill's colour and type are baked
//! at layout time (the crate's theming contract), a dot's are resolved at
//! paint.
//!
//! # Layout
//!
//! A pill's height is the theme's `labelSmall` line height plus a small
//! vertical pad; its width is the text plus a horizontal pad, with a
//! minimum of its height. A dot's layout size is exactly its size: the halo
//! is paint overflow only.
//!
//! # Painters
//!
//! [`measure_count_pill`]/[`paint_count_pill`] and
//! [`measure_status_dot`]/[`paint_status_dot`] are `pub(crate)` so rail
//! badges, tab chips and list rows can draw these marks into a
//! [`PaintScene`] without mounting a widget.

use std::time::Duration;

use frust::authoring::Role;
use frust::authoring::text::{
    FontFamily, FontWeight, GenericSlot, TextContext, TextLayout, TextStyle,
};
use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, LayoutCtx, PaintCtx, PaintScene, SemanticsCtx, View,
    Widget,
};
use frust::{AnimationController, Curve, StatusPalette, Theme};
use kurbo::{Circle, Point, Shape, Size, Vec2};
use peniko::{Brush, Color};

use crate::badge::{BadgeVariant, LayoutGuard};

/// Path flattening tolerance for the hollow ring.
const PATH_TOLERANCE: f64 = 0.1;

/// Horizontal pill padding, in logical px.
const PILL_PAD_X: f64 = 4.0;
/// Vertical pill padding, in logical px.
const PILL_PAD_Y: f64 = 2.0;
/// Unthemed pill font size (matches the badge label).
const PILL_FONT_SIZE: f32 = 10.5;
/// Alpha of a muted pill's wash.
const MUTED_WASH_ALPHA: f32 = 0.16;
/// Default cap for [`count_pill_n`].
const DEFAULT_MAX: u32 = 99;

/// Default dot diameter, in logical px.
const DOT_DEFAULT_SIZE: f64 = 8.0;
/// How far the halo extends past the dot, as a fraction of the dot's size.
const HALO_SPREAD: f64 = 0.5;
/// Halo alpha.
const HALO_ALPHA: f32 = 0.25;
/// Hollow ring stroke width as a fraction of the dot's size (min 1px).
const RING_WIDTH_FRACTION: f64 = 0.2;
/// Pulse period.
const PULSE_PERIOD: Duration = Duration::from_millis(2000);
/// The pulse's opacity floor.
const PULSE_MIN_OPACITY: f64 = 0.35;

// ---- Unthemed fallback constants (Glyph dark values) ----------------------

const SUCCESS: Color = Color::from_rgb8(0x5f, 0xd8, 0x8f);
const WARNING: Color = Color::from_rgb8(0xf5, 0xc8, 0x60);
const ERROR: Color = Color::from_rgb8(0xff, 0x6b, 0x6b);
const INFO: Color = Color::from_rgb8(0x5e, 0xc8, 0xd8);
const NEUTRAL: Color = Color::from_rgb8(0xa3, 0x9c, 0x88);
const ACCENT: Color = Color::from_rgb8(0xff, 0xb6, 0x27);
/// Text on a solid pill, unthemed.
const ON_TONE: Color = Color::from_rgb8(0x14, 0x16, 0x1c);

fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

/// The variant's tone and the colour of text set on a solid fill of it.
fn resolve_tone(theme: Option<&Theme>, variant: BadgeVariant) -> (Color, Color) {
    let Some(theme) = theme else {
        let tone = match variant {
            BadgeVariant::Success => SUCCESS,
            BadgeVariant::Warning => WARNING,
            BadgeVariant::Error => ERROR,
            BadgeVariant::Info => INFO,
            BadgeVariant::Neutral => NEUTRAL,
            BadgeVariant::Accent => ACCENT,
        };
        return (tone, ON_TONE);
    };
    let scheme = theme.scheme();
    let status = |pick: fn(&frust::StatusColors) -> Color| match theme.extension::<StatusPalette>()
    {
        Some(p) => pick(p.colors(theme.brightness)),
        None => scheme.primary,
    };
    match variant {
        BadgeVariant::Success => (status(|c| c.success), scheme.surface),
        BadgeVariant::Warning => (status(|c| c.warning), scheme.surface),
        BadgeVariant::Info => (status(|c| c.info), scheme.surface),
        BadgeVariant::Error => (scheme.error, scheme.on_error),
        BadgeVariant::Neutral => (scheme.on_surface_variant, scheme.surface),
        BadgeVariant::Accent => (scheme.primary, scheme.on_primary),
    }
}

fn ui_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// The pill's text style: the theme's `labelSmall` metrics, or Glyph's mono
/// face unthemed.
fn pill_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    match theme {
        Some(t) => {
            let mut style = t.type_scale.label_small.clone();
            style.color = color;
            style
        }
        None => TextStyle::new(PILL_FONT_SIZE, color)
            .with_family(ui_face())
            .with_weight(FontWeight::MEDIUM),
    }
}

/// `(fill, text colour)` for a pill.
fn pill_colors(theme: Option<&Theme>, variant: BadgeVariant, muted: bool) -> (Color, Color) {
    let (tone, on_tone) = resolve_tone(theme, variant);
    if muted {
        (with_alpha(tone, MUTED_WASH_ALPHA), tone)
    } else {
        (tone, on_tone)
    }
}

/// A pill's outer size for text of `text_size`.
fn pill_size(text_size: Size) -> Size {
    let height = text_size.height + PILL_PAD_Y * 2.0;
    let width = (text_size.width + PILL_PAD_X * 2.0).max(height);
    Size::new(width, height)
}

/// Draw a pill of `size` at `origin` with its `layout` centred inside.
fn draw_pill(
    scene: &mut dyn PaintScene,
    origin: Point,
    size: Size,
    fill: Color,
    layout: &TextLayout,
) {
    scene.fill_rounded_rect(origin, size, size.height / 2.0, fill);
    let text = layout.size();
    let at = origin
        + Vec2::new(
            (size.width - text.width) / 2.0,
            (size.height - text.height) / 2.0,
        );
    for run in layout.to_scene_runs(at) {
        scene.draw_glyph_run(run);
    }
}

/// A count pill shaped for painting without a widget.
#[allow(dead_code)] // consumed by sibling Glyph components
pub(crate) struct PillLayout {
    /// Outer size of the pill.
    pub(crate) size: Size,
    fill: Color,
    layout: TextLayout,
}

/// Shape `text` as a count pill under `theme`, returning its size and what
/// [`paint_count_pill`] needs.
#[allow(dead_code)] // consumed by sibling Glyph components
pub(crate) fn measure_count_pill(
    tcx: &mut TextContext,
    theme: Option<&Theme>,
    text: &str,
    variant: BadgeVariant,
    muted: bool,
) -> PillLayout {
    let (fill, text_color) = pill_colors(theme, variant, muted);
    let layout = tcx.layout(text, &pill_style(theme, text_color), None);
    PillLayout {
        size: pill_size(layout.size()),
        fill,
        layout,
    }
}

/// Paint a measured pill with its top-left at `origin`.
#[allow(dead_code)] // consumed by sibling Glyph components
pub(crate) fn paint_count_pill(scene: &mut dyn PaintScene, origin: Point, pill: &PillLayout) {
    draw_pill(scene, origin, pill.size, pill.fill, &pill.layout);
}

// ---- Count pill view ------------------------------------------------------

#[derive(Clone, PartialEq)]
enum PillSource {
    Text(String),
    Count { n: u32, max: u32 },
}

impl PillSource {
    fn text(&self) -> String {
        match self {
            PillSource::Text(t) => t.clone(),
            PillSource::Count { n, max } if n > max => format!("{max}+"),
            PillSource::Count { n, .. } => n.to_string(),
        }
    }
}

/// A compact count pill. See the [module docs](self).
pub struct CountPillView {
    source: PillSource,
    variant: BadgeVariant,
    muted: bool,
}

/// A pill showing `count` verbatim.
pub fn count_pill(count: impl Into<String>) -> CountPillView {
    CountPillView {
        source: PillSource::Text(count.into()),
        variant: BadgeVariant::Neutral,
        muted: false,
    }
}

/// A pill showing `n`, or `max+` beyond the cap (see [`CountPillView::max`],
/// default 99).
pub fn count_pill_n(n: u32) -> CountPillView {
    CountPillView {
        source: PillSource::Count {
            n,
            max: DEFAULT_MAX,
        },
        variant: BadgeVariant::Neutral,
        muted: false,
    }
}

impl CountPillView {
    /// The tone (default [`BadgeVariant::Neutral`]).
    pub fn variant(mut self, variant: BadgeVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Paint a faint wash with tone-coloured text instead of a solid fill.
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    /// The cap of a [`count_pill_n`] pill (default 99). No effect on a pill
    /// made by [`count_pill`].
    pub fn max(mut self, max: u32) -> Self {
        if let PillSource::Count { max: m, .. } = &mut self.source {
            *m = max;
        }
        self
    }
}

/// The retained widget for a [`CountPillView`].
pub struct CountPillWidget {
    text: String,
    variant: BadgeVariant,
    muted: bool,
    layout: Option<TextLayout>,
    guard: LayoutGuard,
    fill: Color,
}

impl<State: 'static> View<State> for CountPillView {
    type Element = CountPillWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> CountPillWidget {
        CountPillWidget {
            text: self.source.text(),
            variant: self.variant,
            muted: self.muted,
            layout: None,
            guard: LayoutGuard::default(),
            fill: Color::TRANSPARENT,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut CountPillWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.source != self.source {
            element.text = self.source.text();
            element.layout = None;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.variant != self.variant || prev.muted != self.muted {
            element.variant = self.variant;
            element.muted = self.muted;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags
    }
}

impl Widget for CountPillWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let theme = Theme::from_layout_ctx(ctx);
        let (fill, text_color) = pill_colors(theme, self.variant, self.muted);
        let style = pill_style(theme, text_color);
        self.fill = fill;
        let text_size = match &self.layout {
            Some(cached) if self.guard.matches(&style, None) => cached.size(),
            _ => {
                let stamp = LayoutGuard::stamp(&style);
                let laid = ctx
                    .text_context::<TextContext>()
                    .layout(&self.text, &style, None);
                let size = laid.size();
                self.layout = Some(laid);
                self.guard.record(&style, None, stamp);
                size
            }
        };
        bc.constrain(pill_size(text_size))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        if let Some(layout) = &self.layout {
            draw_pill(scene, ctx.origin(), ctx.size(), self.fill, layout);
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        ctx.push_node(Role::Status, |node| {
            node.set_label(self.text.as_str());
        });
    }
}

// ---- Status dot -----------------------------------------------------------

/// What a dot looks like, shared by the widget and the painter.
#[derive(Clone, Copy, PartialEq)]
#[allow(dead_code)] // consumed by sibling Glyph components
pub(crate) struct DotStyle {
    pub(crate) variant: BadgeVariant,
    pub(crate) size: f64,
    pub(crate) color: Option<Color>,
    pub(crate) halo: bool,
    pub(crate) ring: bool,
}

/// The dot's layout size: its diameter, halo excluded.
#[allow(dead_code)] // consumed by sibling Glyph components
pub(crate) fn measure_status_dot(style: &DotStyle) -> Size {
    Size::new(style.size, style.size)
}

/// Paint a dot with its top-left at `origin` at `opacity` (`1.0` is solid;
/// the pulse lowers it). The halo overflows the dot's layout box.
#[allow(dead_code)] // consumed by sibling Glyph components
pub(crate) fn paint_status_dot(
    scene: &mut dyn PaintScene,
    origin: Point,
    theme: Option<&Theme>,
    style: &DotStyle,
    opacity: f32,
) {
    let tone = style
        .color
        .unwrap_or_else(|| resolve_tone(theme, style.variant).0);
    let s = style.size;
    if style.halo {
        let spread = s * HALO_SPREAD;
        scene.fill_rounded_rect(
            origin - Vec2::new(spread, spread),
            Size::new(s + spread * 2.0, s + spread * 2.0),
            s / 2.0 + spread,
            with_alpha(tone, HALO_ALPHA * opacity),
        );
    }
    if style.ring {
        let width = (s * RING_WIDTH_FRACTION).max(1.0);
        let path =
            Circle::new(Point::new(s / 2.0, s / 2.0), (s - width) / 2.0).to_path(PATH_TOLERANCE);
        scene.stroke_path(
            origin,
            &path,
            width,
            &Brush::Solid(with_alpha(tone, opacity)),
        );
    } else {
        scene.fill_rounded_rect(origin, Size::new(s, s), s / 2.0, with_alpha(tone, opacity));
    }
}

/// A standalone status dot. See the [module docs](self).
pub struct StatusDotView {
    style: DotStyle,
    pulse: bool,
    label: Option<String>,
}

/// A filled circle toned by `variant`.
pub fn status_dot(variant: BadgeVariant) -> StatusDotView {
    StatusDotView {
        style: DotStyle {
            variant,
            size: DOT_DEFAULT_SIZE,
            color: None,
            halo: false,
            ring: false,
        },
        pulse: false,
        label: None,
    }
}

impl StatusDotView {
    /// Diameter in logical px (default 8).
    pub fn size(mut self, size: f64) -> Self {
        self.style.size = size.max(0.0);
        self
    }

    /// Override the tone with an explicit colour.
    pub fn color(mut self, color: Color) -> Self {
        self.style.color = Some(color);
        self
    }

    /// A soft outer glow ring in the same tone ("needs attention"). Paint
    /// overflow only: the layout size is unchanged.
    pub fn halo(mut self, halo: bool) -> Self {
        self.style.halo = halo;
        self
    }

    /// Hollow, outline only ("idle").
    pub fn ring(mut self, ring: bool) -> Self {
        self.style.ring = ring;
        self
    }

    /// A slow opacity pulse; static under reduce motion, and frames are
    /// requested only while pulsing.
    pub fn pulse(mut self, pulse: bool) -> Self {
        self.pulse = pulse;
        self
    }

    /// An accessible label. Without one the dot is decorative.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// The retained widget for a [`StatusDotView`].
pub struct StatusDotWidget {
    style: DotStyle,
    pulse: bool,
    label: Option<String>,
    clock: AnimationController,
}

impl StatusDotWidget {
    fn sync_clock(&mut self) {
        if self.pulse {
            self.clock.repeat();
        } else {
            self.clock.stop();
        }
    }
}

impl<State: 'static> View<State> for StatusDotView {
    type Element = StatusDotWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> StatusDotWidget {
        let mut w = StatusDotWidget {
            style: self.style,
            pulse: self.pulse,
            label: self.label.clone(),
            clock: AnimationController::new(PULSE_PERIOD).with_curve(Curve::Linear),
        };
        w.sync_clock();
        w
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut StatusDotWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.style.size != self.style.size {
            element.style.size = self.style.size;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.style != self.style {
            element.style = self.style;
            flags |= ChangeFlags::PAINT;
        }
        if prev.pulse != self.pulse {
            element.pulse = self.pulse;
            element.sync_clock();
            flags |= ChangeFlags::PAINT;
        }
        if prev.label != self.label {
            element.label = self.label.clone();
            // The semantics dirty gate rides `PAINT`.
            flags |= ChangeFlags::PAINT;
        }
        flags
    }
}

impl Widget for StatusDotWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(measure_status_dot(&self.style))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let reduce_motion = theme.map(|t| t.motion.reduce_motion).unwrap_or(false);
        let pulsing = self.pulse && !reduce_motion;
        let mut opacity = 1.0;
        if pulsing {
            self.clock.advance(ctx.frame_time());
            let wave = 0.5 + 0.5 * (self.clock.value_clamped() * std::f64::consts::TAU).cos();
            opacity = PULSE_MIN_OPACITY + (1.0 - PULSE_MIN_OPACITY) * wave;
        }
        paint_status_dot(scene, ctx.origin(), theme, &self.style, opacity as f32);
        if pulsing {
            ctx.request_frame_paced();
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if let Some(label) = &self.label {
            ctx.push_node(Role::Status, |node| {
                node.set_label(label.as_str());
            });
        }
    }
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
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, brush: &Brush) {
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

    fn build_pill(view: &CountPillView) -> CountPillWidget {
        let mut counter = 0u64;
        View::<()>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn build_dot(view: &StatusDotView) -> StatusDotWidget {
        let mut counter = 0u64;
        View::<()>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn lctx<'a>(tcx: &'a mut TextContext, theme: Option<&'a Theme>) -> LayoutCtx<'a> {
        match theme {
            Some(t) => LayoutCtx::with_resources(Some(tcx as &mut dyn Any), Some(t as &dyn Any)),
            None => LayoutCtx::with_text_context(tcx as &mut dyn Any),
        }
    }

    fn pill_layout_size(view: &CountPillView, theme: Option<&Theme>) -> Size {
        let mut w = build_pill(view);
        let mut tcx = TextContext::new();
        w.layout(
            &mut lctx(&mut tcx, theme),
            &BoxConstraints::loose(Size::new(400.0, 100.0)),
        )
    }

    fn pill_paint(view: &CountPillView, theme: Option<&Theme>) -> Recorder {
        let mut w = build_pill(view);
        let mut tcx = TextContext::new();
        let size = w.layout(
            &mut lctx(&mut tcx, theme),
            &BoxConstraints::loose(Size::new(400.0, 100.0)),
        );
        let mut rec = Recorder::default();
        let mut pctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        w.paint(&mut pctx, &mut rec);
        rec
    }

    fn dot_paint(w: &mut StatusDotWidget, theme: Option<&Theme>) -> (Recorder, bool) {
        let size = measure_status_dot(&w.style);
        let mut rec = Recorder::default();
        let mut pctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        w.paint(&mut pctx, &mut rec);
        (rec, pctx.needs_frame())
    }

    #[test]
    fn pill_sizes_follow_their_text() {
        let one = pill_layout_size(&count_pill("1"), None);
        let two = pill_layout_size(&count_pill("12"), None);
        assert!(one.height > 0.0);
        assert_eq!(one.width, one.height, "one digit is a circle");
        assert!(two.width >= two.height);
        assert_eq!(two.height, one.height);

        let capped = pill_layout_size(&count_pill_n(100), None);
        let literal = pill_layout_size(&count_pill("99+"), None);
        assert_eq!(capped, literal);
        assert_eq!(count_pill_n(100).source.text(), "99+");
        assert_eq!(count_pill_n(99).source.text(), "99");
        assert_eq!(count_pill_n(10).max(9).source.text(), "9+");
        assert_eq!(count_pill("100").max(9).source.text(), "100");
    }

    #[test]
    fn pill_height_follows_the_theme_label_metrics() {
        let theme = crate::baseline();
        let themed = pill_layout_size(&count_pill("1"), Some(&theme));
        let expected = theme.type_scale.label_small.size as f64;
        assert!(themed.height >= expected, "{themed:?}");
    }

    #[test]
    fn pill_paints_a_fill_and_text() {
        let rec = pill_paint(&count_pill("3").variant(BadgeVariant::Error), None);
        assert_eq!(rec.rrects.len(), 1);
        assert_eq!(rec.rrects[0].3, ERROR);
        assert_eq!(rec.rrects[0].2, rec.rrects[0].1.height / 2.0);
        assert_eq!(rec.glyph_colors[0], ON_TONE);

        let muted = pill_paint(
            &count_pill("3").variant(BadgeVariant::Error).muted(true),
            None,
        );
        assert_eq!(muted.rrects[0].3, with_alpha(ERROR, MUTED_WASH_ALPHA));
        assert_eq!(muted.glyph_colors[0], ERROR);
    }

    #[test]
    fn pill_measure_painter_matches_the_widget() {
        let mut tcx = TextContext::new();
        let m = measure_count_pill(&mut tcx, None, "12", BadgeVariant::Info, false);
        assert_eq!(m.size, pill_layout_size(&count_pill("12"), None));
        let mut rec = Recorder::default();
        paint_count_pill(&mut rec, Point::new(5.0, 6.0), &m);
        assert_eq!(rec.rrects[0].0, Point::new(5.0, 6.0));
        assert_eq!(rec.rrects[0].3, INFO);
    }

    #[test]
    fn non_baseline_theme_resolves_from_the_scheme() {
        let mut theme = crate::baseline().with_brightness(Brightness::Light);
        theme.extensions = frust::ThemeExtensions::new();
        let sc = theme.scheme();
        let rec = pill_paint(
            &count_pill("2").variant(BadgeVariant::Success),
            Some(&theme),
        );
        assert_eq!(rec.rrects[0].3, sc.primary);
        assert_ne!(rec.rrects[0].3, SUCCESS);
        let rec = pill_paint(&count_pill("2").variant(BadgeVariant::Error), Some(&theme));
        assert_eq!(rec.rrects[0].3, sc.error);
        assert_eq!(rec.glyph_colors[0], sc.on_error);

        let mut w = build_dot(&status_dot(BadgeVariant::Accent));
        let (rec, _) = dot_paint(&mut w, Some(&theme));
        assert_eq!(rec.rrects[0].3, sc.primary);
    }

    #[test]
    fn dot_sizes() {
        let mut tcx = TextContext::new();
        let mut w = build_dot(&status_dot(BadgeVariant::Success));
        let bc = BoxConstraints::loose(Size::new(100.0, 100.0));
        assert_eq!(
            w.layout(&mut lctx(&mut tcx, None), &bc),
            Size::new(8.0, 8.0)
        );
        let mut w = build_dot(&status_dot(BadgeVariant::Success).size(12.0));
        assert_eq!(
            w.layout(&mut lctx(&mut tcx, None), &bc),
            Size::new(12.0, 12.0)
        );
        let (rec, needs) = dot_paint(&mut w, None);
        assert_eq!(rec.rrects.len(), 1);
        assert_eq!(rec.rrects[0].3, SUCCESS);
        assert_eq!(rec.rrects[0].2, 6.0);
        assert!(!needs);

        let custom = Color::from_rgb8(1, 2, 3);
        let mut w = build_dot(&status_dot(BadgeVariant::Success).color(custom));
        assert_eq!(dot_paint(&mut w, None).0.rrects[0].3, custom);
    }

    #[test]
    fn halo_does_not_change_layout() {
        let mut tcx = TextContext::new();
        let bc = BoxConstraints::loose(Size::new(100.0, 100.0));
        let mut plain = build_dot(&status_dot(BadgeVariant::Warning));
        let mut haloed = build_dot(&status_dot(BadgeVariant::Warning).halo(true));
        assert_eq!(
            plain.layout(&mut lctx(&mut tcx, None), &bc),
            haloed.layout(&mut lctx(&mut tcx, None), &bc)
        );
        let (rec, _) = dot_paint(&mut haloed, None);
        assert_eq!(rec.rrects.len(), 2);
        let (halo, core) = (&rec.rrects[0], &rec.rrects[1]);
        assert!(halo.0.x < 0.0 && halo.1.width > core.1.width, "overflows");
        assert_eq!(core.1, Size::new(8.0, 8.0));
    }

    #[test]
    fn ring_paints_an_outline_only() {
        let mut w = build_dot(&status_dot(BadgeVariant::Neutral).ring(true));
        let (rec, _) = dot_paint(&mut w, None);
        assert!(rec.rrects.is_empty());
        assert_eq!(rec.strokes, vec![NEUTRAL]);
    }

    #[test]
    fn pulse_requests_frames_and_stops_under_reduce_motion() {
        let mut w = build_dot(&status_dot(BadgeVariant::Info).pulse(true));
        let size = measure_status_dot(&w.style);
        let mut rec = Recorder::default();
        let mut ctx = PaintCtx::new(Point::ZERO, size);
        w.paint(&mut ctx, &mut rec);
        assert!(ctx.needs_frame());
        assert!(ctx.needs_frame_paced_only());

        let mut theme = crate::baseline();
        theme.motion.reduce_motion = true;
        let mut w = build_dot(&status_dot(BadgeVariant::Info).pulse(true));
        let (rec, needs) = dot_paint(&mut w, Some(&theme));
        assert!(!needs);
        assert_eq!(rec.rrects[0].3.components[3], 1.0);

        let mut w = build_dot(&status_dot(BadgeVariant::Info));
        assert!(!dot_paint(&mut w, None).1);
    }

    fn semantic_roles<V>(view: V) -> Vec<(Role, Option<String>)>
    where
        V: View<(), Element: Widget> + 'static,
    {
        let view = std::cell::RefCell::new(Some(view));
        let mut logic = move |_s: &mut ()| view.borrow_mut().take().expect("built once");
        let mut root: frust_core::RenderRoot<(), V> = frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(100.0, 100.0), &mut tcx as &mut dyn Any);
        root.semantics()
            .nodes
            .iter()
            .map(|(_, n)| (n.role(), n.label().map(str::to_owned)))
            .collect()
    }

    #[test]
    fn dot_semantics_need_a_label() {
        let labelled = semantic_roles(status_dot(BadgeVariant::Error).label("offline"));
        assert!(labelled.contains(&(Role::Status, Some("offline".into()))));
        let bare = semantic_roles(status_dot(BadgeVariant::Error));
        assert!(bare.iter().all(|(r, _)| *r != Role::Status));
    }

    #[test]
    fn pill_semantics_carry_the_count() {
        let roles = semantic_roles(count_pill_n(120));
        assert!(roles.contains(&(Role::Status, Some("99+".into()))));
    }
}
