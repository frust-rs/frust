//! [`avatar`]/[`AvatarView`]: an initials box — a small rounded square with a
//! faint accent wash, an accent hairline border, and centered accent-colored
//! initials (the Glyph design system's `.avatar` rule). Purely a leaf
//! display widget (no interaction), so — like [`super::badge`] — it shapes and
//! paints its own glyph run rather than nesting a [`frust::TextView`],
//! and its `View` impl is generic over any `State`.
//!
//! # Color resolution
//!
//! By default the box is the Glyph **accent** family: background =
//! `primary` at [`AVATAR_WASH_ALPHA`] (a true alpha wash, matching the
//! source's faint-amber fill — see [`super::badge`]'s Accent variant for the
//! same "no opaque faint-container role exists" reasoning), border + initials =
//! `primary`. With no theme threaded, every value falls back to the literal
//! Glyph **dark** accent constants — never a panic.
//!
//! The initials' family is read at layout from the live theme's `labelLarge`
//! type-scale role (IBM Plex Mono under Glyph's own scale), falling back to
//! Glyph's IBM Plex Mono stack unthemed; the size stays a fraction of the box.
//! A theme swap reshapes the run (see [`super::badge`]'s Typeface section).
//!
//! The [`AvatarView::accent`] builder recolors the whole box to a caller
//! hue (background becomes that hue's faint wash, border + text become the hue
//! itself); [`AvatarView::background`]/[`AvatarView::foreground`]/
//! [`AvatarView::border_color`] override any single channel outright (they win
//! over `accent`).
//!
//! Two further opt-in builders: [`AvatarView::shape_full`] resolves the corner
//! radius against [`ShapeScale::full`] instead of `shape.small`, painting a
//! true circle rather than a rounded square; [`AvatarView::decorative`] marks a
//! purely visual instance so it contributes no semantics node instead of the
//! default `Role::Image` initials label.
//!
//! # Status dot and corner badge
//!
//! [`AvatarView::status`] draws a filled dot at the bottom-trailing corner,
//! toned by a [`BadgeVariant`] (or [`AvatarView::status_color`]) and ringed in
//! the surface colour so it reads over the tile; [`AvatarView::corner_badge`]
//! draws a tiny label pill at the top-trailing corner (an empty string draws
//! nothing). Both scale with the avatar edge `s`: the dot is `s * 0.2` across
//! (8 px at the default 40 px) with a ring of `max(1, s * 0.05)`; the badge
//! pill is `s * 0.4` tall (16 px at 40 px), its text `0.65` of that, widening
//! with its text but never narrower than it is tall. Each overhangs the tile
//! by a quarter of its own size.
//!
//! The marks are **paint overflow only**: the avatar's layout size is always
//! the plain `s x s` box, so a mark never shifts its neighbours. A plain
//! widget is not clipped to its bounds (only the explicit `clip(child)` widget
//! clips), so the overhang shows unless an ancestor clips. Status changes
//! repaint without relayout; a badge text change reshapes its run, so it
//! relayouts (to the same size).

use crate::badge::{BadgeVariant, LayoutGuard};
use frust::authoring::Role;
use frust::authoring::text::{
    FontFamily, FontWeight, GenericSlot, TextContext, TextLayout, TextStyle,
};
use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, LayoutCtx, PaintCtx, PaintScene, SemanticsCtx, View,
    Widget,
};
use frust::{ShapeScale, StatusPalette, Theme};
use kurbo::{Point, Rect, RoundedRect, Shape, Size, Vec2};
use peniko::{Brush, Color};

/// Corner-rounding tolerance for the hairline border (matches
/// [`super::badge`]'s constant of the same name).
const PATH_TOLERANCE: f64 = 0.1;

/// Default box edge length, in logical px (the Glyph design system's `.avatar`
/// square).
const AVATAR_DEFAULT_SIZE: f64 = 40.0;
/// The initials font size as a fraction of the box edge.
const AVATAR_FONT_FRACTION: f32 = 0.4;
/// Border width, in logical px (`.avatar{border:1px solid}`).
const AVATAR_BORDER_WIDTH: f64 = 1.0;
/// The accent-wash alpha over the accent color (matches [`super::badge`]'s
/// `--amber-faint` alpha exactly).
const AVATAR_WASH_ALPHA: f32 = 0.12;
/// Unthemed corner-radius fallback — Glyph's canonical `--radius-sm` (6px).
const AVATAR_RADIUS_FALLBACK: f64 = 6.0;

// ---- Unthemed fallback constants (Glyph **dark** accent; see module docs) --

/// Unthemed accent (Glyph dark `--amber` `#ffb627`).
const AVATAR_ACCENT: Color = Color::from_rgb8(0xff, 0xb6, 0x27);

/// Unthemed ring colour around the marks (a Glyph dark surface).
const AVATAR_SURFACE: Color = Color::from_rgb8(0x12, 0x14, 0x1a);
/// Unthemed corner-badge text colour (dark, on the accent pill).
const AVATAR_BADGE_TEXT: Color = Color::from_rgb8(0x1a, 0x14, 0x05);
/// Unthemed status tones (Glyph dark; the badge variants' foregrounds).
const AVATAR_SUCCESS: Color = Color::from_rgb8(0x5f, 0xd8, 0x8f);
const AVATAR_WARNING: Color = Color::from_rgb8(0xf5, 0xc8, 0x60);
const AVATAR_ERROR: Color = Color::from_rgb8(0xff, 0x6b, 0x6b);
const AVATAR_INFO: Color = Color::from_rgb8(0x5e, 0xc8, 0xd8);
const AVATAR_NEUTRAL: Color = Color::from_rgb8(0xa3, 0x9c, 0x88);

/// Status dot diameter as a fraction of the avatar edge (8 px at 40 px).
const DOT_FRACTION: f64 = 0.2;
/// Ring width as a fraction of the avatar edge, floored at 1 px.
const RING_FRACTION: f64 = 0.05;
/// Corner-badge pill height as a fraction of the avatar edge.
const BADGE_FRACTION: f64 = 0.4;
/// Corner-badge text size as a fraction of the pill height.
const BADGE_TEXT_FRACTION: f64 = 0.65;
/// Corner-badge horizontal padding as a fraction of the pill height.
const BADGE_PAD_FRACTION: f64 = 0.3;
/// How far a mark overhangs the tile, as a fraction of its own size.
const OVERHANG_FRACTION: f64 = 0.25;

/// Return `color` with its alpha channel replaced by `alpha` (mirrors
/// [`super::badge`]'s helper of the same shape).
fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

/// A declarative initials avatar. See the [module docs](self).
pub struct AvatarView {
    initials: String,
    size: f64,
    accent: Option<Color>,
    background: Option<Color>,
    foreground: Option<Color>,
    border_color: Option<Color>,
    full_circle: bool,
    decorative: bool,
    status: Option<BadgeVariant>,
    status_color: Option<Color>,
    badge_text: String,
}

/// Create an avatar showing `initials` (rendered uppercase, per the source's
/// `text-transform:uppercase`) at the default [`AVATAR_DEFAULT_SIZE`] edge.
pub fn avatar(initials: impl Into<String>) -> AvatarView {
    AvatarView {
        initials: initials.into(),
        size: AVATAR_DEFAULT_SIZE,
        accent: None,
        background: None,
        foreground: None,
        border_color: None,
        full_circle: false,
        decorative: false,
        status: None,
        status_color: None,
        badge_text: String::new(),
    }
}

impl AvatarView {
    /// Override the box edge length (logical px).
    pub fn size(mut self, size: f64) -> Self {
        self.size = size.max(0.0);
        self
    }

    /// Recolor the whole box to `accent`: background becomes its faint wash,
    /// border + initials become the hue itself. Individual channel overrides
    /// ([`AvatarView::background`]/[`AvatarView::foreground`]/
    /// [`AvatarView::border_color`]) still win over this.
    pub fn accent(mut self, accent: Color) -> Self {
        self.accent = Some(accent);
        self
    }

    /// Override the background fill outright.
    pub fn background(mut self, background: Color) -> Self {
        self.background = Some(background);
        self
    }

    /// Override the initials color outright.
    pub fn foreground(mut self, foreground: Color) -> Self {
        self.foreground = Some(foreground);
        self
    }

    /// Override the border color outright.
    pub fn border_color(mut self, border_color: Color) -> Self {
        self.border_color = Some(border_color);
        self
    }

    /// Resolve the corner radius against [`ShapeScale::full`] instead of the
    /// default `shape.small` (a small rounded-square corner) — a fully round
    /// box (`min(width, height) / 2`, [`ShapeScale::resolve`]'s pill
    /// clamp), regardless of theming. For a square box (the common case —
    /// `size` sets both edges) that pill clamp is a true circle. Opt-in;
    /// existing callers keep the initials-box corner-radius look unchanged.
    pub fn shape_full(mut self) -> Self {
        self.full_circle = true;
        self
    }

    /// Mark this avatar decorative: it contributes **no** semantics node.
    /// For a purely visual instance — no initials worth announcing, e.g. a
    /// status/progress ring reusing the box-paint primitive — pushing an
    /// empty-label `Role::Image` node would add a contentless entry to the
    /// accessibility tree (`docs/CODE_STANDARDS.md`'s Semantics Conventions:
    /// nothing worth reporting ⇒ no semantics node). Opt-in; existing
    /// callers keep reporting `Role::Image` with their initials unchanged.
    pub fn decorative(mut self) -> Self {
        self.decorative = true;
        self
    }

    /// Show a status dot at the bottom-trailing corner, toned by `variant`
    /// (the same tones as [`crate::badge`]) and ringed in the surface colour.
    /// Paint overflow only: the layout size is unchanged. See the module docs
    /// for the size ratio. Unless [`AvatarView::decorative`], the tone's name
    /// (`success`, `warning`, `error`, `info`, `neutral`, `accent`) is
    /// appended to the semantics label.
    pub fn status(mut self, variant: BadgeVariant) -> Self {
        self.status = Some(variant);
        self
    }

    /// Override the status dot's colour. Has no effect without
    /// [`AvatarView::status`], which still names the tone in semantics.
    pub fn status_color(mut self, color: Color) -> Self {
        self.status_color = Some(color);
        self
    }

    /// Show a tiny count/label pill at the top-trailing corner; an empty
    /// string draws nothing. Paint overflow only: the layout size is
    /// unchanged. Unless [`AvatarView::decorative`], the text is appended to
    /// the semantics label.
    pub fn corner_badge(mut self, text: impl Into<String>) -> Self {
        self.badge_text = text.into();
        self
    }
}

/// A minimal retained text run — see [`super::badge`]'s `GlyphLabel` for the
/// full shape/rationale (duplicated per this crate's small-helper convention).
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

/// The retained widget for an [`AvatarView`].
pub struct AvatarWidget {
    initials: GlyphLabel,
    initials_text: String,
    initials_size: Size,
    size: f64,
    accent: Option<Color>,
    background: Option<Color>,
    foreground: Option<Color>,
    border_color: Option<Color>,
    full_circle: bool,
    decorative: bool,
    status: Option<BadgeVariant>,
    status_color: Option<Color>,
    badge: GlyphLabel,
    badge_text: String,
    badge_size: Size,
}

impl<State: 'static> View<State> for AvatarView {
    type Element = AvatarWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> AvatarWidget {
        AvatarWidget {
            initials: GlyphLabel::new(self.initials.to_uppercase()),
            initials_text: self.initials.clone(),
            initials_size: Size::ZERO,
            size: self.size,
            accent: self.accent,
            background: self.background,
            foreground: self.foreground,
            border_color: self.border_color,
            full_circle: self.full_circle,
            decorative: self.decorative,
            status: self.status,
            status_color: self.status_color,
            badge: GlyphLabel::new(self.badge_text.clone()),
            badge_text: self.badge_text.clone(),
            badge_size: Size::ZERO,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut AvatarWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.initials != self.initials {
            element.initials.set_content(self.initials.to_uppercase());
            element.initials_text = self.initials.clone();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.size != self.size {
            element.size = self.size;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.accent != self.accent
            || prev.background != self.background
            || prev.foreground != self.foreground
            || prev.border_color != self.border_color
            || prev.full_circle != self.full_circle
        {
            element.accent = self.accent;
            element.background = self.background;
            element.foreground = self.foreground;
            element.border_color = self.border_color;
            element.full_circle = self.full_circle;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.decorative != self.decorative {
            element.decorative = self.decorative;
            // Semantics-only, but `PAINT` is what bumps the root's semantics
            // dirty gate, and there is no narrower flag.
            flags |= ChangeFlags::PAINT;
        }
        // The dot is paint-only; the label rides `PAINT` for semantics too.
        if prev.status != self.status || prev.status_color != self.status_color {
            element.status = self.status;
            element.status_color = self.status_color;
            flags |= ChangeFlags::PAINT;
        }
        // The badge run is shaped at layout, so a text change reshapes (the
        // layout size stays the same).
        if prev.badge_text != self.badge_text {
            element.badge.set_content(self.badge_text.clone());
            element.badge_text = self.badge_text.clone();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags
    }
}

/// Glyph's UI face stack (IBM Plex Mono): the initials' unthemed family.
fn ui_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// The initials' style for a `size`-px box; family from the theme's
/// `labelLarge` role.
fn initials_style(theme: Option<&Theme>, size: f64, color: Color) -> TextStyle {
    TextStyle::new((size as f32 * AVATAR_FONT_FRACTION).max(1.0), color)
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.label_large.family.clone()))
        .with_weight(FontWeight::MEDIUM)
}

/// The corner-badge text style for a `size`-px avatar.
fn badge_style(theme: Option<&Theme>, size: f64, color: Color) -> TextStyle {
    TextStyle::new(
        ((size * BADGE_FRACTION * BADGE_TEXT_FRACTION) as f32).max(1.0),
        color,
    )
    .with_family(theme.map_or_else(ui_face, |t| t.type_scale.label_small.family.clone()))
    .with_weight(FontWeight::MEDIUM)
}

/// The tone of a status `variant`: the badge variants' foreground colours.
fn status_tone(theme: Option<&Theme>, variant: BadgeVariant) -> Color {
    let Some(theme) = theme else {
        return match variant {
            BadgeVariant::Success => AVATAR_SUCCESS,
            BadgeVariant::Warning => AVATAR_WARNING,
            BadgeVariant::Error => AVATAR_ERROR,
            BadgeVariant::Info => AVATAR_INFO,
            BadgeVariant::Neutral => AVATAR_NEUTRAL,
            BadgeVariant::Accent => AVATAR_ACCENT,
        };
    };
    let scheme = theme.scheme();
    let palette = theme
        .extension::<StatusPalette>()
        .map(|s| s.colors(theme.brightness));
    match variant {
        BadgeVariant::Success => palette.map_or(scheme.primary, |c| c.success),
        BadgeVariant::Warning => palette.map_or(scheme.primary, |c| c.warning),
        BadgeVariant::Info => palette.map_or(scheme.primary, |c| c.info),
        BadgeVariant::Error => scheme.error,
        BadgeVariant::Neutral => scheme.on_surface_variant,
        BadgeVariant::Accent => scheme.primary,
    }
}

fn variant_name(variant: BadgeVariant) -> &'static str {
    match variant {
        BadgeVariant::Success => "success",
        BadgeVariant::Warning => "warning",
        BadgeVariant::Error => "error",
        BadgeVariant::Info => "info",
        BadgeVariant::Neutral => "neutral",
        BadgeVariant::Accent => "accent",
    }
}

/// The ring width around a mark on a `size`-px avatar.
fn ring_width(size: f64) -> f64 {
    (size * RING_FRACTION).max(1.0)
}

/// The status dot's rect, in tile-local coordinates (bottom-trailing).
fn dot_rect(size: f64) -> Rect {
    let d = size * DOT_FRACTION;
    let x = size - d + d * OVERHANG_FRACTION;
    Rect::new(x, x, x + d, x + d)
}

/// The corner badge's pill rect for a text of `text_width`, in tile-local
/// coordinates (top-trailing; widens leftward).
fn badge_rect(size: f64, text_width: f64) -> Rect {
    let h = size * BADGE_FRACTION;
    let w = (text_width + 2.0 * h * BADGE_PAD_FRACTION).max(h);
    let right = size + h * OVERHANG_FRACTION;
    let top = -h * OVERHANG_FRACTION;
    Rect::new(right - w, top, right, top + h)
}

impl AvatarWidget {
    /// Resolve `(background, foreground, border)`. Precedence: an explicit
    /// per-channel override wins; else the `accent` builder's hue (or the
    /// themed `primary`, or [`AVATAR_ACCENT`] unthemed) drives all three.
    fn resolve_colors(&self, theme: Option<&Theme>) -> (Color, Color, Color) {
        let accent = self
            .accent
            .or_else(|| theme.map(|t| t.scheme().primary))
            .unwrap_or(AVATAR_ACCENT);
        let background = self
            .background
            .unwrap_or_else(|| with_alpha(accent, AVATAR_WASH_ALPHA));
        let foreground = self.foreground.unwrap_or(accent);
        let border = self.border_color.unwrap_or(accent);
        (background, foreground, border)
    }

    fn resolve_radius(&self, theme: Option<&Theme>) -> f64 {
        if self.full_circle {
            // `full` resolves against the box's own edges regardless of
            // theming (unthemed falls back to the token's own INFINITY, still
            // clamped to the pill radius below) — see `shape_full`'s doc.
            let full = theme.map_or(f64::INFINITY, |t| t.shape.full);
            return ShapeScale::resolve(full, self.size, self.size);
        }
        match theme {
            Some(theme) => ShapeScale::resolve(theme.shape.small, self.size, self.size),
            None => AVATAR_RADIUS_FALLBACK,
        }
    }
}

impl Widget for AvatarWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let theme = Theme::from_layout_ctx(ctx);
        let (_, fg, _) = self.resolve_colors(theme);
        let style = initials_style(theme, self.size, fg);
        let badge_fg = theme.map_or(AVATAR_BADGE_TEXT, |t| t.scheme().on_primary);
        let badge_style = badge_style(theme, self.size, badge_fg);
        self.initials_size = self.initials.layout(ctx, &style, None);
        self.badge_size = if self.badge_text.is_empty() {
            Size::ZERO
        } else {
            self.badge.layout(ctx, &badge_style, None)
        };
        bc.constrain(Size::new(self.size, self.size))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (bg, _fg, border) = self.resolve_colors(theme);
        let radius = self.resolve_radius(theme);
        let size = ctx.size();
        let o = ctx.origin();

        scene.fill_rounded_rect(o, size, radius, bg);
        let rr = RoundedRect::from_rect(Rect::from_origin_size(Point::ORIGIN, size), radius);
        let path = rr.to_path(PATH_TOLERANCE);
        scene.stroke_path(o, &path, AVATAR_BORDER_WIDTH, &Brush::Solid(border));

        // `fg` was baked into the run at layout time; center it in the box.
        let text_origin = o + Vec2::new(
            (size.width - self.initials_size.width) / 2.0,
            (size.height - self.initials_size.height) / 2.0,
        );
        self.initials.paint(text_origin, scene);

        // Marks: paint overflow past the tile, never part of layout.
        let ring_color = theme.map_or(AVATAR_SURFACE, |t| t.scheme().surface);
        if let Some(variant) = self.status {
            let dot = dot_rect(self.size);
            if dot.width() > 0.0 {
                let ring = ring_width(self.size);
                let tone = self
                    .status_color
                    .unwrap_or_else(|| status_tone(theme, variant));
                let outer = dot.inflate(ring, ring);
                scene.fill_rounded_rect(
                    o + outer.origin().to_vec2(),
                    outer.size(),
                    outer.width() / 2.0,
                    ring_color,
                );
                scene.fill_rounded_rect(
                    o + dot.origin().to_vec2(),
                    dot.size(),
                    dot.width() / 2.0,
                    tone,
                );
            }
        }
        if !self.badge_text.is_empty() && self.size > 0.0 {
            let pill = badge_rect(self.size, self.badge_size.width);
            let ring = ring_width(self.size);
            let (pill_bg, _) = theme.map_or((AVATAR_ACCENT, AVATAR_BADGE_TEXT), |t| {
                (t.scheme().primary, t.scheme().on_primary)
            });
            let outer = pill.inflate(ring, ring);
            scene.fill_rounded_rect(
                o + outer.origin().to_vec2(),
                outer.size(),
                outer.height() / 2.0,
                ring_color,
            );
            scene.fill_rounded_rect(
                o + pill.origin().to_vec2(),
                pill.size(),
                pill.height() / 2.0,
                pill_bg,
            );
            let text_origin = o
                + pill.origin().to_vec2()
                + Vec2::new(
                    (pill.width() - self.badge_size.width) / 2.0,
                    (pill.height() - self.badge_size.height) / 2.0,
                );
            self.badge.paint(text_origin, scene);
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // A `decorative` instance (see `AvatarView::decorative`) has nothing
        // worth reporting — no node at all, per `docs/CODE_STANDARDS.md`'s
        // Semantics Conventions.
        if self.decorative {
            return;
        }
        // An image-like decorative label carrying the (natural-cased) initials.
        let mut label = self.initials_text.clone();
        let extras = self
            .status
            .map(variant_name)
            .into_iter()
            .chain((!self.badge_text.is_empty()).then_some(self.badge_text.as_str()));
        for extra in extras {
            if !label.is_empty() {
                label.push_str(", ");
            }
            label.push_str(extra);
        }
        ctx.push_node(Role::Image, |node| {
            node.set_label(label.as_str());
        });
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

    fn build(view: &AvatarView) -> AvatarWidget {
        let mut counter = 0u64;
        View::<()>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn layout_and_paint(widget: &mut AvatarWidget, theme: Option<&Theme>) -> Recorder {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        let size = widget.layout(&mut lctx, &BoxConstraints::loose(Size::new(200.0, 200.0)));
        let mut rec = Recorder::default();
        let mut pctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        widget.paint(&mut pctx, &mut rec);
        rec
    }

    #[test]
    fn unthemed_uses_accent_wash_border_and_text() {
        let mut w = build(&avatar("ed"));
        let rec = layout_and_paint(&mut w, None);
        assert_eq!(
            rec.rrects[0].3,
            with_alpha(AVATAR_ACCENT, AVATAR_WASH_ALPHA)
        );
        assert_eq!(rec.strokes[0], AVATAR_ACCENT);
        assert_eq!(rec.glyph_colors[0], AVATAR_ACCENT);
    }

    #[test]
    fn initials_render_uppercase_but_semantics_keep_casing() {
        let w = build(&avatar("ed"));
        assert_eq!(w.initials.content, "ED");
        assert_eq!(w.initials_text, "ed");
    }

    #[test]
    fn glyph_dark_and_light_resolve_primary_accent() {
        let dark = crate::baseline();
        let light = dark.clone().with_brightness(Brightness::Light);

        let mut wd = build(&avatar("ab"));
        let rec_d = layout_and_paint(&mut wd, Some(&dark));
        assert_eq!(rec_d.strokes[0], dark.scheme().primary);
        assert_eq!(
            rec_d.rrects[0].3,
            with_alpha(dark.scheme().primary, AVATAR_WASH_ALPHA)
        );

        let mut wl = build(&avatar("ab"));
        let rec_l = layout_and_paint(&mut wl, Some(&light));
        assert_eq!(rec_l.strokes[0], light.scheme().primary);
        assert_ne!(dark.scheme().primary, light.scheme().primary);
    }

    #[test]
    fn accent_override_recolors_all_three_channels() {
        let custom = Color::from_rgb8(0x10, 0x20, 0x30);
        let mut w = build(&avatar("zz").accent(custom));
        let rec = layout_and_paint(&mut w, Some(&crate::baseline()));
        assert_eq!(rec.rrects[0].3, with_alpha(custom, AVATAR_WASH_ALPHA));
        assert_eq!(rec.strokes[0], custom);
        assert_eq!(rec.glyph_colors[0], custom);
    }

    #[test]
    fn per_channel_overrides_win_over_accent() {
        let bg = Color::from_rgb8(1, 2, 3);
        let fg = Color::from_rgb8(4, 5, 6);
        let border = Color::from_rgb8(7, 8, 9);
        let mut w = build(
            &avatar("qq")
                .accent(Color::from_rgb8(0xff, 0x00, 0x00))
                .background(bg)
                .foreground(fg)
                .border_color(border),
        );
        let rec = layout_and_paint(&mut w, None);
        assert_eq!(rec.rrects[0].3, bg);
        assert_eq!(rec.strokes[0], border);
        assert_eq!(rec.glyph_colors[0], fg);
    }

    #[test]
    fn size_builder_sets_box_edge() {
        let mut w = build(&avatar("x").size(64.0));
        let rec = layout_and_paint(&mut w, None);
        assert_eq!(rec.rrects[0].1, Size::new(64.0, 64.0));
    }

    #[test]
    fn semantics_reports_image_role_and_initials() {
        fn logic(_s: &mut ()) -> AvatarView {
            avatar("ed")
        }
        let mut root: frust_core::RenderRoot<(), AvatarView> = frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(100.0, 100.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Image)
            .expect("avatar contributes a Role::Image node");
        assert_eq!(node.label(), Some("ed"));
    }

    #[test]
    fn shape_full_resolves_a_true_circle_radius_themed_and_unthemed() {
        // A square box (size sets both edges): `ShapeScale::resolve`'s pill
        // clamp on an infinite radius is `min(w, h) / 2` — half the edge,
        // i.e. a true circle, not `shape.small`'s corner-rounded square.
        let mut w_themed = build(&avatar("").size(18.0).shape_full());
        let rec_themed = layout_and_paint(&mut w_themed, Some(&crate::baseline()));
        assert_eq!(rec_themed.rrects[0].2, 9.0);

        let mut w_unthemed = build(&avatar("").size(18.0).shape_full());
        let rec_unthemed = layout_and_paint(&mut w_unthemed, None);
        assert_eq!(rec_unthemed.rrects[0].2, 9.0);
    }

    #[test]
    fn plain_avatar_shape_still_resolves_the_small_token_radius() {
        // Negative guard: `shape_full` is opt-in — an ordinary avatar keeps
        // resolving `shape.small`'s corner-rounded-square radius, not a circle.
        let mut w = build(&avatar("ed").size(18.0));
        let rec = layout_and_paint(&mut w, Some(&crate::baseline()));
        assert_ne!(rec.rrects[0].2, 9.0);
    }

    #[test]
    fn a_decorative_change_alone_is_a_republish() {
        let prev = avatar("ed");
        let mut w = build(&prev);
        assert!(!w.decorative);
        let next = avatar("ed").decorative();
        let mut counter = 0u64;
        let flags = View::<()>::rebuild(&next, &prev, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(w.decorative);
        assert!(!flags.is_empty(), "the semantics dirty gate rides `PAINT`");
    }

    #[test]
    fn decorative_avatar_contributes_no_semantics_node() {
        fn logic(_s: &mut ()) -> AvatarView {
            avatar("").decorative()
        }
        let mut root: frust_core::RenderRoot<(), AvatarView> = frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(100.0, 100.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        assert!(
            update.nodes.iter().all(|(_, n)| n.role() != Role::Image),
            "a decorative avatar must contribute zero semantics nodes, found: {:?}",
            update
                .nodes
                .iter()
                .map(|(_, n)| n.role())
                .collect::<Vec<_>>()
        );
    }

    // ---- Status dot and corner badge --------------------------------------

    fn layout_size(widget: &mut AvatarWidget) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        widget.layout(&mut lctx, &BoxConstraints::loose(Size::new(200.0, 200.0)))
    }

    fn rect_of(r: &(Point, Size, f64, Color)) -> Rect {
        Rect::from_origin_size(r.0, r.1)
    }

    #[test]
    fn marks_do_not_change_the_layout_size() {
        let mut plain = build(&avatar("ed").size(40.0));
        let mut marked = build(
            &avatar("ed")
                .size(40.0)
                .status(BadgeVariant::Success)
                .corner_badge("12"),
        );
        assert_eq!(layout_size(&mut plain), Size::new(40.0, 40.0));
        assert_eq!(layout_size(&mut marked), layout_size(&mut plain));
    }

    #[test]
    fn dot_sits_bottom_trailing_scaled_with_the_avatar() {
        for size in [40.0, 80.0] {
            let mut w = build(&avatar("ed").size(size).status(BadgeVariant::Success));
            let rec = layout_and_paint(&mut w, None);
            // tile, ring, dot
            assert_eq!(rec.rrects.len(), 3);
            let dot = rect_of(&rec.rrects[2]);
            assert_eq!(dot.width(), size * 0.2);
            assert_eq!(dot.height(), size * 0.2);
            assert_eq!(dot.x1, size + dot.width() * 0.25);
            assert_eq!(dot.y1, size + dot.height() * 0.25);
            assert_eq!(rec.rrects[1].3, AVATAR_SURFACE);
        }
        let mut w = build(&avatar("ed").status(BadgeVariant::Info));
        let rec = layout_and_paint(&mut w, None);
        assert_eq!(rect_of(&rec.rrects[2]).width(), 8.0);
    }

    #[test]
    fn badge_sits_top_trailing_scaled_with_the_avatar() {
        for size in [40.0, 80.0] {
            let mut w = build(&avatar("ed").size(size).corner_badge("3"));
            let rec = layout_and_paint(&mut w, None);
            assert_eq!(rec.rrects.len(), 3);
            let pill = rect_of(&rec.rrects[2]);
            let h = size * 0.4;
            assert_eq!(pill.height(), h);
            assert!(pill.width() >= h);
            assert_eq!(pill.x1, size + h * 0.25);
            assert_eq!(pill.y0, -h * 0.25);
            assert_eq!(rec.rrects[2].3, AVATAR_ACCENT);
        }
    }

    #[test]
    fn marks_paint_outside_the_tile_and_are_not_clipped() {
        let mut w = build(
            &avatar("ed")
                .size(40.0)
                .status(BadgeVariant::Error)
                .corner_badge("9"),
        );
        let rec = layout_and_paint(&mut w, None);
        let tile = Rect::new(0.0, 0.0, 40.0, 40.0);
        // tile, dot ring, dot, badge ring, badge pill: all recorded.
        assert_eq!(rec.rrects.len(), 5);
        for mark in &rec.rrects[1..] {
            let r = rect_of(mark);
            assert!(r.x1 > tile.x1 || r.y0 < tile.y0, "overflows the tile");
            assert!(tile.union(r).area() > tile.area());
        }
        // The badge text is painted too (initials + badge).
        assert_eq!(rec.glyph_colors.len(), 2);
    }

    #[test]
    fn empty_corner_badge_draws_nothing() {
        let mut w = build(&avatar("ed").corner_badge(""));
        let rec = layout_and_paint(&mut w, None);
        assert_eq!(rec.rrects.len(), 1);
        assert_eq!(rec.glyph_colors.len(), 1);
    }

    #[test]
    fn status_color_overrides_the_tone() {
        let custom = Color::from_rgb8(1, 2, 3);
        let mut w = build(
            &avatar("ed")
                .status(BadgeVariant::Success)
                .status_color(custom),
        );
        let rec = layout_and_paint(&mut w, None);
        assert_eq!(rec.rrects[2].3, custom);
        let mut w = build(&avatar("ed").status(BadgeVariant::Success));
        let rec = layout_and_paint(&mut w, None);
        assert_eq!(rec.rrects[2].3, AVATAR_SUCCESS);
    }

    #[test]
    fn semantics_label_appends_status_and_badge() {
        fn logic(_s: &mut ()) -> AvatarView {
            avatar("ed").status(BadgeVariant::Warning).corner_badge("7")
        }
        let mut root: frust_core::RenderRoot<(), AvatarView> = frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(100.0, 100.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Image)
            .expect("image node");
        assert_eq!(node.label(), Some("ed, warning, 7"));
    }

    #[test]
    fn decorative_avatar_with_marks_has_no_semantics_node() {
        fn logic(_s: &mut ()) -> AvatarView {
            avatar("ed").decorative().status(BadgeVariant::Error)
        }
        let mut root: frust_core::RenderRoot<(), AvatarView> = frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(100.0, 100.0), &mut tcx as &mut dyn Any);
        assert!(
            root.semantics()
                .nodes
                .iter()
                .all(|(_, n)| n.role() != Role::Image)
        );
    }

    #[test]
    fn a_non_baseline_theme_changes_the_mark_colours() {
        let dark = crate::baseline();
        let light = dark.clone().with_brightness(Brightness::Light);
        let paint = |theme: &Theme| {
            let mut w = build(&avatar("ed").status(BadgeVariant::Neutral).corner_badge("2"));
            layout_and_paint(&mut w, Some(theme))
        };
        let (d, l) = (paint(&dark), paint(&light));
        assert_eq!(d.rrects[1].3, dark.scheme().surface);
        assert_eq!(d.rrects[4].3, dark.scheme().primary);
        assert_ne!(d.rrects[1].3, l.rrects[1].3, "ring follows the surface");
        assert_ne!(d.rrects[2].3, l.rrects[2].3, "tone follows the palette");
        assert_eq!(d.rrects[2].3, dark.scheme().on_surface_variant);
        assert_eq!(l.rrects[2].3, light.scheme().on_surface_variant);
        assert_ne!(d.rrects[4].3, l.rrects[4].3, "badge follows primary");
    }

    #[test]
    fn changing_a_status_is_paint_only() {
        let prev = avatar("ed").status(BadgeVariant::Success);
        let mut w = build(&prev);
        let next = avatar("ed").status(BadgeVariant::Error);
        let mut counter = 0u64;
        let flags = View::<()>::rebuild(&next, &prev, &mut w, &mut BuildCtx::new(&mut counter));
        assert_eq!(flags, ChangeFlags::PAINT);
        let next2 = avatar("ed")
            .status(BadgeVariant::Error)
            .status_color(Color::from_rgb8(9, 9, 9));
        let flags = View::<()>::rebuild(&next2, &next, &mut w, &mut BuildCtx::new(&mut counter));
        assert_eq!(flags, ChangeFlags::PAINT);
    }

    // ---- Typeface: the initials' family follows its type-scale role -------

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn the_initials_paint_in_their_role_face_under_the_glyph_theme() {
        use crate::badge::typeface_probe::{Face, painted_faces};
        let faces = painted_faces(
            |_: &mut ()| avatar("EK"),
            crate::baseline(),
            Size::new(100.0, 100.0),
        );
        assert_eq!(faces, [Face::PlexMono]);
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn the_initials_follow_a_live_theme_family_swap() {
        use crate::badge::typeface_probe::{Face, faces_across_a_live_swap};
        let (before, after) =
            faces_across_a_live_swap(|_: &mut ()| avatar("EK"), Size::new(100.0, 100.0));
        assert_eq!(before, [Face::PlexMono]);
        assert_eq!(after, [Face::SpaceMono]);
    }
}
