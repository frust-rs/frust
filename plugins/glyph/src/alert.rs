//! [`alert`]/[`AlertView`]: an icon + title + body inline banner with four
//! semantic variants (the Glyph design system's `.alert*` rules, retrieved
//! 2026-07-21) — "Layout refresh is every 3 seconds" (info),
//! "Session synced" (success), "Certificate expires in 6 days" (warning),
//! "Connection lost" (error) in the design system's demo section.
//!
//! # Color resolution
//!
//! The source cascades one `color` (the variant's accent hue) onto both
//! `.alert-icon` and `.alert-title` (neither sets its own `color`), while
//! `.alert-body` explicitly overrides to `--fg-muted`. This widget mirrors
//! that exactly:
//!
//! - **icon + title** resolve the variant's accent. Info/Success/Warning take
//!   three cases, in this order: a theme with a `StatusPalette` extension
//!   (present on every built-in baseline) uses the palette's role; a theme
//!   without one uses its scheme's `primary` (Info: `tertiary`); no theme at
//!   all uses a literal Glyph-dark constant. Error resolves `ColorScheme::error` directly for any
//!   theme (M3's baseline already carries an error role, no extension
//!   needed), with the literal constant only when no theme is threaded.
//! - **body** resolves `on_surface_variant` (`fg-muted`), themed or the
//!   literal fallback.
//! - **background** is the matching `*_container`/`error_container` faint
//!   wash (the opaque, pre-flattened container roles — see
//!   [`crate::tokens::color`]'s "Alpha pre-flattening").
//! - **border** is the *same* accent color as the icon/title at a true alpha
//!   (`ALERT_BORDER_ALPHA` = `0.3`, matching the source's `border-color:
//!   rgba(<hue>, 0.3)` exactly for both Glyph brightnesses — the light source
//!   spells out the light-scheme hue at the same alpha).
//!
//! # Why this widget doesn't nest `Text` children
//!
//! See `crate::badge`'s module docs — the same reasoning applies to
//! all three runs here (icon/title/body each need a per-variant or
//! `on_surface_variant` color the four fixed `ThemeTextColor` roles don't
//! cover), so `AlertWidget` shapes and paints its own runs directly via
//! `frust_text`.
//!
//! # Action and dismiss
//!
//! [`alert`] is a leaf with no callback. [`alert_with`] builds the same
//! visuals as an [`AlertActionView<State>`] that can also hold an action view
//! (a Retry button, a link) and a close affordance. Both share one painting
//! core, so a theme or colour change lands in both.
//!
//! - **Action:** at the trailing edge, vertically centred, while the alert is
//!   at least [`ALERT_WRAP_WIDTH`] (400 px) wide; beneath the body, aligned
//!   with the text column, when narrower. The body wraps in the width the
//!   action leaves.
//! - **Dismiss:** two strokes in a 28 px hit target at the top-trailing
//!   corner; the action sits to its left. It fires on an up-inside after a
//!   primary-button press.
//! - **One-line band:** with only a title or only a body, the action alert
//!   drops the other row and its gap and lays out about 32 px high (a taller
//!   action grows it).
//! - **Semantics:** a `Role::Alert` container (title label, body
//!   description) holding the action's own node and a `Role::Button` labelled
//!   "Dismiss", with a click action and the close target's bounds.
//!
//! # Typeface
//!
//! Each run reads its family at layout from a live type-scale role, the one
//! whose Glyph family is the face that run has always painted: the icon from
//! `headlineSmall` (Space Mono), the title from `titleSmall` and the body from
//! `bodyMedium` (both IBM Plex Mono). Size, weight and line height stay this
//! module's own; unthemed, each falls back to the matching Glyph stack. The
//! family is part of each run's cached style, so a theme swap reshapes it
//! (see `crate::badge`'s Typeface section).

use crate::badge::LayoutGuard;
use crate::press::presses;
use crate::slot::reconcile_view_slot;
use frust::authoring::Role;
use frust::authoring::text::{
    FontFamily, FontWeight, GenericSlot, LineHeight, TextContext, TextLayout, TextStyle,
};
use frust::authoring::{
    Action, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, ErasedCallback, EventCtx,
    EventResult, InputEvent, LayoutCtx, PaintCtx, PaintScene, PointerPhase, SemanticsCtx, View,
    Widget, erase_callback,
};
use frust::{ShapeScale, StatusPalette, Theme};
use kurbo::{Point, Rect, RoundedRect, Shape, Size, Vec2};
use peniko::{Brush, Color};
use std::rc::Rc;

/// Corner-rounding tolerance for the border stroke (matches
/// `crate::badge`'s constant of the same name).
const PATH_TOLERANCE: f64 = 0.1;

/// Outer padding, in logical px (`.alert{padding:14px 16px}`).
const ALERT_PAD_X: f64 = 16.0;
const ALERT_PAD_Y: f64 = 14.0;
/// Gap between the icon column and the title/body column, in logical px
/// (`.alert{gap:12px}`).
const ALERT_ICON_GAP: f64 = 12.0;
/// Gap between the title and body rows, in logical px
/// (`.alert-title{margin-bottom:2px}`).
const ALERT_TITLE_GAP: f64 = 2.0;
/// Shared font size for icon/title/body, in logical px
/// (`.alert{font-size:12.5px}` — none of the three roles override it).
const ALERT_FONT_SIZE: f32 = 12.5;
/// Prose line height (`.alert{line-height:1.6}`).
const ALERT_LINE_HEIGHT: f32 = 1.6;
/// Border width, in logical px (`.alert{border:1px solid}`).
const ALERT_BORDER_WIDTH: f64 = 1.0;
/// The border's alpha over its accent color (`rgba(<hue>,0.3)`, both
/// brightnesses — see the module docs).
const ALERT_BORDER_ALPHA: f32 = 0.3;

// ---- `alert_with` metrics (additive; the plain alert never reads these) ---

/// Below this alert width, in logical px, an action wraps beneath the body
/// instead of sitting at the trailing edge: 400 leaves a phone-width alert
/// (360) wrapped and a tablet-pane alert beside its text.
pub const ALERT_WRAP_WIDTH: f64 = 400.0;
/// Vertical padding of a one-line action alert: `20 px` line plus this twice
/// is the 32 px band.
const ALERT_COMPACT_PAD_Y: f64 = 6.0;
/// Gap between the body and a trailing action.
const ALERT_ACTION_GAP: f64 = 12.0;
/// Gap above a wrapped action.
const ALERT_ACTION_WRAP_GAP: f64 = 8.0;
/// The tallest an action may lay out (a touch target).
const ALERT_ACTION_MAX_HEIGHT: f64 = 48.0;
/// The close affordance's hit target edge (the 28 px minimum).
const ALERT_DISMISS_SIZE: f64 = 28.0;
/// Its inset from the top and trailing edges.
const ALERT_DISMISS_INSET: f64 = 2.0;
/// Gap between the close affordance and the content before it.
const ALERT_DISMISS_GAP: f64 = 8.0;
/// Half-span of the close glyph's arms.
const ALERT_DISMISS_ARM: f64 = 5.0;
/// Stroke width of the close glyph.
const ALERT_DISMISS_STROKE: f64 = 1.5;

// ---- Unthemed fallback constants (Glyph **dark** values; see module docs) --

const ALERT_INFO_ACCENT: Color = Color::from_rgb8(0x5e, 0xc8, 0xd8); // cyan
const ALERT_INFO_BG: Color = Color::from_rgb8(0x20, 0x32, 0x3c);
const ALERT_SUCCESS_ACCENT: Color = Color::from_rgb8(0x5f, 0xd8, 0x8f);
const ALERT_SUCCESS_BG: Color = Color::from_rgb8(0x1f, 0x31, 0x30);
const ALERT_WARNING_ACCENT: Color = Color::from_rgb8(0xf5, 0xc8, 0x60);
const ALERT_WARNING_BG: Color = Color::from_rgb8(0x31, 0x2f, 0x2a);
const ALERT_ERROR_ACCENT: Color = Color::from_rgb8(0xff, 0x6b, 0x6b);
const ALERT_ERROR_BG: Color = Color::from_rgb8(0x32, 0x24, 0x2c);
const ALERT_BODY_FG: Color = Color::from_rgb8(0xa3, 0x9c, 0x88); // fg-muted
const ALERT_RADIUS_FALLBACK: f64 = 10.0; // --radius-md

/// Return `color` with its alpha channel replaced by `alpha` (mirrors
/// `crate::badge`'s helper of the same shape).
fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

/// Which semantic variant an [`AlertView`] renders as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertVariant {
    /// A cyan-accented informational banner.
    Info,
    /// A success-accented banner.
    Success,
    /// A warning-accented banner.
    Warning,
    /// An error-accented banner.
    Error,
}

/// The Glyph design system's default icon glyph per variant ("i"/"✓"/"!"/"×").
fn default_icon(variant: AlertVariant) -> &'static str {
    match variant {
        AlertVariant::Info => "i",
        AlertVariant::Success => "\u{2713}", // ✓
        AlertVariant::Warning => "!",
        AlertVariant::Error => "\u{d7}", // ×
    }
}

/// The text content both alert views carry: variant, icon glyph, title, body.
#[derive(Clone, PartialEq, Eq)]
struct AlertText {
    variant: AlertVariant,
    icon: String,
    title: String,
    body: String,
}

impl AlertText {
    fn new(variant: AlertVariant, title: String, body: String) -> Self {
        Self {
            variant,
            icon: default_icon(variant).to_string(),
            title,
            body,
        }
    }
}

/// A declarative alert banner. See the [module docs](self).
pub struct AlertView {
    text: AlertText,
}

/// Create an alert of `variant` with `title`/`body` text, defaulting to the
/// Glyph design system's icon glyph for that variant (override with
/// [`AlertView::icon`]).
///
/// An alert that must carry a Retry button, a link or a close affordance is
/// [`alert_with`] instead.
pub fn alert(
    variant: AlertVariant,
    title: impl Into<String>,
    body: impl Into<String>,
) -> AlertView {
    AlertView {
        text: AlertText::new(variant, title.into(), body.into()),
    }
}

impl AlertView {
    /// Override the default per-variant icon glyph.
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.text.icon = icon.into();
        self
    }
}

/// An alert that can hold an interactive child and a close affordance. See
/// [`alert_with`] and the [module docs](self)'s "Action and dismiss" section.
pub struct AlertActionView<State: 'static> {
    text: AlertText,
    action: Option<AnyView<State>>,
    on_dismiss: Option<OnDismiss<State>>,
}

/// A view-held dismiss callback (`Fn(&mut State)`).
type OnDismiss<State> = Rc<dyn Fn(&mut State)>;

/// Create an alert with the same visuals as [`alert`] that can also carry an
/// action ([`AlertActionView::action`]) and a close affordance
/// ([`AlertActionView::on_dismiss`]).
///
/// Unlike [`alert`], a title-only or body-only alert (the other text left
/// empty) lays out as one compact band, about 32 px high.
pub fn alert_with<State: 'static>(
    variant: AlertVariant,
    title: impl Into<String>,
    body: impl Into<String>,
) -> AlertActionView<State> {
    AlertActionView {
        text: AlertText::new(variant, title.into(), body.into()),
        action: None,
        on_dismiss: None,
    }
}

impl<State: 'static> AlertActionView<State> {
    /// Override the default per-variant icon glyph.
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.text.icon = icon.into();
        self
    }

    /// Set the action view (a Retry button, a link): at the trailing edge,
    /// vertically centred, while the alert is at least [`ALERT_WRAP_WIDTH`]
    /// (400) logical px wide; below the body, aligned with the text column,
    /// when it is narrower. An unbounded-width alert is always the wide form.
    /// Its press handling is the supplied view's own.
    pub fn action(mut self, action: impl View<State>) -> Self {
        self.action = Some(AnyView::new(action));
        self
    }

    /// Add a close affordance at the top-trailing corner (a 28 px hit target),
    /// firing `on_dismiss` once per completed press. The alert does not
    /// remove itself; the app stops building it.
    pub fn on_dismiss(mut self, on_dismiss: impl Fn(&mut State) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(on_dismiss));
        self
    }
}

/// A minimal retained text run — see `crate::badge`'s `GlyphLabel` for
/// the full shape/rationale (duplicated per this crate's existing
/// small-helper convention).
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

/// The state both alert widgets share: the three text runs, their cached
/// sizes, and the chrome/text painting.
struct AlertCore {
    variant: AlertVariant,
    icon: GlyphLabel,
    icon_size: Size,
    title: GlyphLabel,
    title_text: String,
    title_size: Size,
    body: GlyphLabel,
    body_text: String,
    body_size: Size,
    /// Whether an empty title/body row is dropped from the layout (the
    /// action alert's compact one-line form). The plain alert keeps both.
    skip_empty: bool,
}

impl AlertCore {
    fn new(text: &AlertText, skip_empty: bool) -> Self {
        Self {
            variant: text.variant,
            icon: GlyphLabel::new(text.icon.clone()),
            icon_size: Size::ZERO,
            title: GlyphLabel::new(text.title.clone()),
            title_text: text.title.clone(),
            title_size: Size::ZERO,
            body: GlyphLabel::new(text.body.clone()),
            body_text: text.body.clone(),
            body_size: Size::ZERO,
            skip_empty,
        }
    }

    /// Fold the difference between two content snapshots into the widget.
    fn sync(&mut self, prev: &AlertText, next: &AlertText) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.variant != next.variant {
            self.variant = next.variant;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.icon != next.icon {
            self.icon.set_content(next.icon.clone());
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.title != next.title {
            self.title.set_content(next.title.clone());
            self.title_text = next.title.clone();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.body != next.body {
            self.body.set_content(next.body.clone());
            self.body_text = next.body.clone();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags
    }

    /// The icon/title/body styles for the live theme (owned, so the theme
    /// borrow ends before the `&mut ctx` shaping calls).
    fn styles(&self, ctx: &LayoutCtx) -> (TextStyle, TextStyle, TextStyle) {
        let theme = Theme::from_layout_ctx(ctx);
        let (accent, _) = resolve_alert_colors(theme, self.variant);
        let muted = resolve_body_color(theme);
        (
            icon_style(theme, accent),
            title_style(theme, accent),
            body_style(theme, muted),
        )
    }

    fn layout_icon(&mut self, ctx: &mut LayoutCtx) -> Size {
        let (icon_style, _, _) = self.styles(ctx);
        self.icon_size = self.icon.layout(ctx, &icon_style, None);
        self.icon_size
    }

    /// Shape the title and body at `max_width` (the text column's width).
    fn layout_rows(&mut self, ctx: &mut LayoutCtx, max_width: Option<f32>) {
        let (_, title_style, body_style) = self.styles(ctx);
        self.title_size = if self.skip_empty && self.title_text.is_empty() {
            Size::ZERO
        } else {
            self.title.layout(ctx, &title_style, max_width)
        };
        self.body_size = if self.skip_empty && self.body_text.is_empty() {
            Size::ZERO
        } else {
            self.body.layout(ctx, &body_style, max_width)
        };
    }

    /// Whether the text column is a single row (one of title/body is absent).
    fn single_row(&self) -> bool {
        self.skip_empty && (self.title_text.is_empty() != self.body_text.is_empty())
    }

    fn text_col_height(&self) -> f64 {
        let gap =
            if self.skip_empty && (self.title_size.height == 0.0 || self.body_size.height == 0.0) {
                0.0
            } else {
                ALERT_TITLE_GAP
            };
        self.title_size.height + gap + self.body_size.height
    }

    fn text_width(&self) -> f64 {
        self.title_size.width.max(self.body_size.width)
    }

    /// The tinted fill and the accent border.
    fn paint_chrome(&self, ctx: &PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (accent, bg) = resolve_alert_colors(theme, self.variant);
        let radius = resolve_alert_radius(theme, ctx.size());

        scene.fill_rounded_rect(ctx.origin(), ctx.size(), radius, bg);
        let rr = RoundedRect::from_rect(Rect::from_origin_size(Point::ORIGIN, ctx.size()), radius);
        let path = rr.to_path(PATH_TOLERANCE);
        let border = with_alpha(accent, ALERT_BORDER_ALPHA);
        scene.stroke_path(
            ctx.origin(),
            &path,
            ALERT_BORDER_WIDTH,
            &Brush::Solid(border),
        );
    }

    /// The icon at `left` and the title/body column after it, the column's
    /// top at `top` (both relative to `origin`).
    fn paint_content(&self, origin: Point, left: f64, top: f64, scene: &mut dyn PaintScene) {
        let col_h = self.text_col_height();
        let icon_y = top + (col_h - self.icon_size.height).max(0.0) / 2.0;
        self.icon.paint(origin + Vec2::new(left, icon_y), scene);

        let text_x = left + self.icon_size.width + ALERT_ICON_GAP;
        self.title.paint(origin + Vec2::new(text_x, top), scene);
        let gap = col_h - self.title_size.height - self.body_size.height;
        let body_y = top + self.title_size.height + gap;
        self.body.paint(origin + Vec2::new(text_x, body_y), scene);
    }
}

/// The retained widget for an [`AlertView`].
pub struct AlertWidget {
    core: AlertCore,
}

/// `alert` is a leaf display widget with no callback, so — like
/// `frust::IconView` — this impl is generic over any `State` rather
/// than tied to one concrete app-state type.
impl<State: 'static> View<State> for AlertView {
    type Element = AlertWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> AlertWidget {
        AlertWidget {
            core: AlertCore::new(&self.text, false),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut AlertWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.core.sync(&prev.text, &self.text)
    }
}

/// Glyph's display face stack (Space Mono): the icon's unthemed family.
fn display_face() -> FontFamily {
    FontFamily::stack_with_generic(["Space Mono"], GenericSlot::Monospace)
}

/// Glyph's UI face stack (IBM Plex Mono): the title's and body's unthemed
/// family.
fn ui_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// The icon's style; family from the theme's `headlineSmall` role.
fn icon_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    TextStyle::new(ALERT_FONT_SIZE, color)
        .with_family(
            theme.map_or_else(display_face, |t| t.type_scale.headline_small.family.clone()),
        )
        .with_weight(FontWeight::BOLD)
        .with_line_height(LineHeight::FontSizeRelative(ALERT_LINE_HEIGHT))
}

/// The title's style; family from the theme's `titleSmall` role.
fn title_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    TextStyle::new(ALERT_FONT_SIZE, color)
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.title_small.family.clone()))
        .with_weight(FontWeight::SEMI_BOLD)
        .with_line_height(LineHeight::FontSizeRelative(ALERT_LINE_HEIGHT))
}

/// The body's style; family from the theme's `bodyMedium` role.
fn body_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    TextStyle::new(ALERT_FONT_SIZE, color)
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.body_medium.family.clone()))
        .with_weight(FontWeight::REGULAR)
        .with_line_height(LineHeight::FontSizeRelative(ALERT_LINE_HEIGHT))
}

/// Resolve `(accent, container-bg)` for `variant` — see the module docs.
fn resolve_alert_colors(theme: Option<&Theme>, variant: AlertVariant) -> (Color, Color) {
    let Some(theme) = theme else {
        return unthemed_alert_colors(variant);
    };
    let scheme = theme.scheme();
    let status = theme.extension::<StatusPalette>();
    match variant {
        AlertVariant::Info => match status {
            Some(status) => {
                let c = status.colors(theme.brightness);
                (c.info, c.info_container)
            }
            None => (scheme.tertiary, scheme.tertiary_container),
        },
        AlertVariant::Success => match status {
            Some(status) => {
                let c = status.colors(theme.brightness);
                (c.success, c.success_container)
            }
            None => (scheme.primary, scheme.primary_container),
        },
        AlertVariant::Warning => match status {
            Some(status) => {
                let c = status.colors(theme.brightness);
                (c.warning, c.warning_container)
            }
            None => (scheme.primary, scheme.primary_container),
        },
        AlertVariant::Error => (scheme.error, scheme.error_container),
    }
}

fn unthemed_alert_colors(variant: AlertVariant) -> (Color, Color) {
    match variant {
        AlertVariant::Info => (ALERT_INFO_ACCENT, ALERT_INFO_BG),
        AlertVariant::Success => (ALERT_SUCCESS_ACCENT, ALERT_SUCCESS_BG),
        AlertVariant::Warning => (ALERT_WARNING_ACCENT, ALERT_WARNING_BG),
        AlertVariant::Error => (ALERT_ERROR_ACCENT, ALERT_ERROR_BG),
    }
}

fn resolve_body_color(theme: Option<&Theme>) -> Color {
    match theme {
        Some(theme) => theme.scheme().on_surface_variant,
        None => ALERT_BODY_FG,
    }
}

fn resolve_alert_radius(theme: Option<&Theme>, size: Size) -> f64 {
    match theme {
        Some(theme) => ShapeScale::resolve(theme.shape.medium, size.width, size.height),
        None => ALERT_RADIUS_FALLBACK,
    }
}

impl Widget for AlertWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let core = &mut self.core;
        let icon_size = core.layout_icon(ctx);

        let max_width = bc.max().width;
        let text_col_max_width = if max_width.is_finite() {
            Some((max_width - ALERT_PAD_X * 2.0 - icon_size.width - ALERT_ICON_GAP).max(0.0) as f32)
        } else {
            None
        };
        core.layout_rows(ctx, text_col_max_width);

        let content_height = core.text_col_height().max(icon_size.height);
        let height = content_height + ALERT_PAD_Y * 2.0;

        let width = if max_width.is_finite() {
            max_width
        } else {
            ALERT_PAD_X * 2.0 + icon_size.width + ALERT_ICON_GAP + core.text_width()
        };
        bc.constrain(Size::new(width, height))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.core.paint_chrome(ctx, scene);
        self.core
            .paint_content(ctx.origin(), ALERT_PAD_X, ALERT_PAD_Y, scene);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // A non-modal inline banner: `Role::Alert` (distinct from
        // `Role::AlertDialog`, which the catalog's modal dialogs use).
        ctx.push_node(Role::Alert, |node| {
            node.set_label(self.core.title_text.as_str());
            node.set_description(self.core.body_text.as_str());
        });
    }
}

/// The retained widget for an [`AlertActionView`].
pub struct AlertActionWidget {
    core: AlertCore,
    action: Option<ChildPod>,
    on_dismiss: Option<ErasedCallback>,
    /// The close affordance's hit box, in widget-local coordinates (zero
    /// without a dismiss callback).
    dismiss_rect: Rect,
    dismiss_pressed: bool,
    dismiss_captured: bool,
    /// Top of the title/body column, set by layout.
    text_top: f64,
}

impl<State: 'static> View<State> for AlertActionView<State> {
    type Element = AlertActionWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> AlertActionWidget {
        AlertActionWidget {
            core: AlertCore::new(&self.text, true),
            action: self
                .action
                .as_ref()
                .map(|a| frust::authoring::build_child(a, ctx)),
            on_dismiss: self.on_dismiss.as_ref().map(erase_callback),
            dismiss_rect: Rect::ZERO,
            dismiss_pressed: false,
            dismiss_captured: false,
            text_top: ALERT_PAD_Y,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut AlertActionWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = element.core.sync(&prev.text, &self.text);
        flags |= reconcile_view_slot(
            prev.action.as_ref(),
            self.action.as_ref(),
            &mut element.action,
            ctx,
        );
        // The close affordance reserves trailing width: its presence is
        // layout state; the callback itself is only refreshed.
        if prev.on_dismiss.is_some() != self.on_dismiss.is_some() {
            element.dismiss_pressed = false;
            element.dismiss_captured = false;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        element.on_dismiss = self.on_dismiss.as_ref().map(erase_callback);
        flags
    }

    fn teardown(&self, element: &mut AlertActionWidget, ctx: &mut BuildCtx<'_>) {
        if let (Some(view), Some(pod)) = (&self.action, element.action.as_mut()) {
            frust::authoring::teardown_child(view, pod, ctx);
        }
    }
}

impl Widget for AlertActionWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let has_dismiss = self.on_dismiss.is_some();
        let max_width = bc.max().width;
        let finite = max_width.is_finite();
        let icon_size = self.core.layout_icon(ctx);

        // Trailing margin: the page padding, or the close affordance's
        // corner box plus a gap.
        let right_margin = if has_dismiss {
            ALERT_DISMISS_INSET + ALERT_DISMISS_SIZE + ALERT_DISMISS_GAP
        } else {
            ALERT_PAD_X
        };
        let text_x = ALERT_PAD_X + icon_size.width + ALERT_ICON_GAP;
        let wrapped = finite && self.action.is_some() && max_width < ALERT_WRAP_WIDTH;
        // Width from the text column's left edge to the trailing margin.
        let avail = finite.then(|| (max_width - right_margin - text_x).max(0.0));

        let action_size = match self.action.as_mut() {
            Some(pod) => {
                let w = avail.unwrap_or(f64::INFINITY);
                pod.layout_child(
                    ctx,
                    &BoxConstraints::loose(Size::new(w, ALERT_ACTION_MAX_HEIGHT)),
                )
            }
            None => Size::ZERO,
        };
        let beside = self.action.is_some() && !wrapped;
        let text_max = avail.map(|a| {
            if beside {
                (a - action_size.width - ALERT_ACTION_GAP).max(0.0) as f32
            } else {
                a as f32
            }
        });
        self.core.layout_rows(ctx, text_max);

        let pad_y = if self.core.single_row() && !wrapped {
            ALERT_COMPACT_PAD_Y
        } else {
            ALERT_PAD_Y
        };
        let col_h = self.core.text_col_height();
        let mut content_h = col_h.max(icon_size.height);
        if beside {
            content_h = content_h.max(action_size.height);
        }
        let mut height = content_h + pad_y * 2.0;
        if wrapped {
            height += ALERT_ACTION_WRAP_GAP + action_size.height;
        }
        if has_dismiss {
            height = height.max(ALERT_DISMISS_SIZE + ALERT_DISMISS_INSET * 2.0);
        }

        let width = if finite {
            max_width
        } else {
            let mut w = text_x + self.core.text_width();
            if beside {
                w += ALERT_ACTION_GAP + action_size.width;
            }
            w + right_margin
        };
        let size = bc.constrain(Size::new(width, height));

        if let Some(pod) = self.action.as_mut() {
            if wrapped {
                pod.set_origin(Point::new(
                    text_x,
                    pad_y + content_h + ALERT_ACTION_WRAP_GAP,
                ));
            } else {
                pod.set_origin(Point::new(
                    size.width - right_margin - action_size.width,
                    (size.height - action_size.height) / 2.0,
                ));
            }
        }
        self.text_top = if wrapped {
            pad_y
        } else {
            (size.height - col_h).max(0.0) / 2.0
        };
        self.dismiss_rect = if has_dismiss {
            Rect::from_origin_size(
                Point::new(
                    size.width - ALERT_DISMISS_INSET - ALERT_DISMISS_SIZE,
                    ALERT_DISMISS_INSET,
                ),
                Size::new(ALERT_DISMISS_SIZE, ALERT_DISMISS_SIZE),
            )
        } else {
            Rect::ZERO
        };
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.core.paint_chrome(ctx, scene);
        self.core
            .paint_content(ctx.origin(), ALERT_PAD_X, self.text_top, scene);

        if self.on_dismiss.is_some() {
            let theme = Theme::from_paint_ctx(ctx);
            let (accent, _) = resolve_alert_colors(theme, self.core.variant);
            let ink = if self.dismiss_pressed {
                accent
            } else {
                resolve_body_color(theme)
            };
            let c = self.dismiss_rect.center();
            let mut a = kurbo::BezPath::new();
            a.move_to((c.x - ALERT_DISMISS_ARM, c.y - ALERT_DISMISS_ARM));
            a.line_to((c.x + ALERT_DISMISS_ARM, c.y + ALERT_DISMISS_ARM));
            let mut b = kurbo::BezPath::new();
            b.move_to((c.x + ALERT_DISMISS_ARM, c.y - ALERT_DISMISS_ARM));
            b.line_to((c.x - ALERT_DISMISS_ARM, c.y + ALERT_DISMISS_ARM));
            let brush = Brush::Solid(ink);
            scene.stroke_path(ctx.origin(), &a, ALERT_DISMISS_STROKE, &brush);
            scene.stroke_path(ctx.origin(), &b, ALERT_DISMISS_STROKE, &brush);
        }
        if let Some(pod) = self.action.as_mut() {
            pod.paint_child(ctx, scene);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if self.on_dismiss.is_some()
            && let InputEvent::Pointer(p) = event
        {
            if self.dismiss_captured {
                match p.phase {
                    PointerPhase::Move => {
                        self.dismiss_pressed = self.dismiss_rect.contains(p.position);
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                    PointerPhase::Up => {
                        if self.dismiss_rect.contains(p.position)
                            && let Some(on_dismiss) = &mut self.on_dismiss
                        {
                            on_dismiss(ctx);
                        }
                        self.dismiss_pressed = false;
                        self.dismiss_captured = false;
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                    PointerPhase::Cancel => {
                        self.dismiss_pressed = false;
                        self.dismiss_captured = false;
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                    PointerPhase::Down => {}
                }
            } else if p.phase == PointerPhase::Down
                && presses(p)
                && self.dismiss_rect.contains(p.position)
            {
                self.dismiss_pressed = true;
                self.dismiss_captured = true;
                ctx.capture_pointer();
                ctx.request_redraw();
                return EventResult::Handled;
            }
        }
        match self.action.as_mut() {
            Some(pod) => frust::authoring::route_event_single(pod, ctx, event),
            None => EventResult::Ignored,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let has_dismiss = self.on_dismiss.is_some();
        let action = self.action.as_ref();
        ctx.push_container(
            Role::Alert,
            |node| {
                node.set_label(self.core.title_text.as_str());
                node.set_description(self.core.body_text.as_str());
            },
            |ctx| {
                if let Some(pod) = action {
                    pod.semantics_child(ctx);
                }
                if has_dismiss {
                    // Bounds on the hit box, so an accessibility Click taps
                    // the close target and not the alert's centre.
                    let (o, r) = (ctx.origin(), self.dismiss_rect);
                    ctx.push_node(Role::Button, |node| {
                        node.set_label("Dismiss");
                        node.add_action(Action::Click);
                        node.set_bounds(frust::accesskit::Rect {
                            x0: o.x + r.x0,
                            y0: o.y + r.y0,
                            x1: o.x + r.x1,
                            y1: o.y + r.y1,
                        });
                    });
                }
            },
        );
    }

    frust::authoring::visit_children!(action);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ProbeHits, probe};
    use frust::authoring::{PointerButton, PointerEvent};
    use std::any::Any;
    use std::cell::Cell;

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

    fn build(variant: AlertVariant) -> AlertWidget {
        let view: AlertView = alert(variant, "Title", "Body text");
        let mut counter = 0u64;
        View::<()>::build(&view, &mut BuildCtx::new(&mut counter))
    }

    fn layout_and_paint(widget: &mut AlertWidget, theme: Option<&Theme>) -> Recorder {
        layout_and_paint_in(widget, theme, Size::new(400.0, 200.0)).1
    }

    /// Lay out `widget` loose in `max`, then paint it: its size and the paint
    /// record.
    fn layout_and_paint_in<W: Widget>(
        widget: &mut W,
        theme: Option<&Theme>,
        max: Size,
    ) -> (Size, Recorder) {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        let size = widget.layout(&mut lctx, &BoxConstraints::loose(max));
        let mut rec = Recorder::default();
        let mut pctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        widget.paint(&mut pctx, &mut rec);
        (size, rec)
    }

    #[test]
    fn unthemed_info_uses_fallback_constants() {
        let mut w = build(AlertVariant::Info);
        let rec = layout_and_paint(&mut w, None);
        assert_eq!(rec.rrects[0].3, ALERT_INFO_BG);
        assert_eq!(rec.glyph_colors[0], ALERT_INFO_ACCENT); // icon
        assert_eq!(rec.glyph_colors[1], ALERT_INFO_ACCENT); // title
        assert_eq!(rec.glyph_colors[2], ALERT_BODY_FG); // body
        assert_eq!(
            rec.strokes[0],
            with_alpha(ALERT_INFO_ACCENT, ALERT_BORDER_ALPHA)
        );
    }

    #[test]
    fn paletteless_light_theme_derives_success_and_warning_from_the_scheme() {
        let mut theme = crate::baseline().with_brightness(frust::Brightness::Light);
        theme.extensions = frust::ThemeExtensions::new();
        assert!(theme.extension::<StatusPalette>().is_none());
        let sc = theme.scheme();
        for variant in [AlertVariant::Success, AlertVariant::Warning] {
            let (accent, bg) = resolve_alert_colors(Some(&theme), variant);
            assert_eq!((accent, bg), (sc.primary, sc.primary_container));
            assert_ne!((accent, bg), unthemed_alert_colors(variant));
        }
        assert_eq!(
            resolve_alert_colors(None, AlertVariant::Success),
            (ALERT_SUCCESS_ACCENT, ALERT_SUCCESS_BG)
        );
    }

    #[test]
    fn glyph_dark_theme_resolves_success_from_status_palette() {
        let theme = crate::baseline();
        let mut w = build(AlertVariant::Success);
        let rec = layout_and_paint(&mut w, Some(&theme));
        let status = theme.extension::<StatusPalette>().unwrap();
        let colors = status.colors(theme.brightness);
        assert_eq!(rec.rrects[0].3, colors.success_container);
        assert_eq!(rec.glyph_colors[1], colors.success); // title
        assert_eq!(
            rec.strokes[0],
            with_alpha(colors.success, ALERT_BORDER_ALPHA)
        );
    }

    #[test]
    fn glyph_light_theme_resolves_warning_border_alpha() {
        let theme = crate::baseline().with_brightness(frust::Brightness::Light);
        let mut w = build(AlertVariant::Warning);
        let rec = layout_and_paint(&mut w, Some(&theme));
        let status = theme.extension::<StatusPalette>().unwrap();
        let colors = status.colors(theme.brightness);
        assert_eq!(
            rec.strokes[0],
            with_alpha(colors.warning, ALERT_BORDER_ALPHA)
        );
    }

    #[test]
    fn glyph_theme_resolves_error_from_color_scheme_directly() {
        let theme = crate::baseline();
        let mut w = build(AlertVariant::Error);
        let rec = layout_and_paint(&mut w, Some(&theme));
        assert_eq!(rec.rrects[0].3, theme.scheme().error_container);
        assert_eq!(rec.glyph_colors[1], theme.scheme().error);
    }

    #[test]
    fn default_icon_glyphs_match_source_per_variant() {
        assert_eq!(default_icon(AlertVariant::Info), "i");
        assert_eq!(default_icon(AlertVariant::Success), "\u{2713}");
        assert_eq!(default_icon(AlertVariant::Warning), "!");
        assert_eq!(default_icon(AlertVariant::Error), "\u{d7}");
    }

    #[test]
    fn semantics_reports_alert_role_title_and_body() {
        fn logic(_s: &mut ()) -> AlertView {
            alert(AlertVariant::Info, "Title", "Body text")
        }
        let mut root: frust_core::RenderRoot<(), AlertView> = frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(300.0, 300.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Alert)
            .expect("alert contributes a Role::Alert node");
        assert_eq!(node.label(), Some("Title"));
        assert_eq!(node.description(), Some("Body text"));
    }

    // ---- alert_with: action slot and dismiss -------------------------------

    fn build_with(view: &AlertActionView<()>) -> AlertActionWidget {
        let mut counter = 0u64;
        View::<()>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn rebuild_with(
        prev: &AlertActionView<()>,
        next: &AlertActionView<()>,
        w: &mut AlertActionWidget,
    ) -> ChangeFlags {
        let mut counter = 0u64;
        View::<()>::rebuild(next, prev, w, &mut BuildCtx::new(&mut counter))
    }

    fn lay(w: &mut AlertActionWidget, width: f64) -> Size {
        layout_and_paint_in(w, None, Size::new(width, 400.0)).0
    }

    fn ptr(phase: PointerPhase, p: Point, button: PointerButton) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: p,
            button,
        })
    }

    /// Deliver `events` to `w` through one `EventCtx` over a unit state.
    fn deliver(w: &mut AlertActionWidget, size: Size, events: &[InputEvent]) {
        let mut state = ();
        let state: &mut dyn Any = &mut state;
        let mut ctx = EventCtx::new(state, Point::ZERO, size);
        for e in events {
            w.event(&mut ctx, e);
        }
    }

    #[test]
    fn a_plain_alert_keeps_its_size() {
        let mut w = build(AlertVariant::Info);
        let size = layout_and_paint_in(&mut w, None, Size::new(400.0, 200.0)).0;
        let core = &w.core;
        assert_eq!(size.width, 400.0);
        assert_eq!(
            size.height,
            core.title_size.height + 2.0 + core.body_size.height + 28.0,
            "title + 2 px gap + body, 14 px padding top and bottom"
        );
        // The action alert with both rows and no extras is the same box.
        let view: AlertActionView<()> = alert_with(AlertVariant::Info, "Title", "Body text");
        let mut aw = build_with(&view);
        assert_eq!(lay(&mut aw, 400.0), size);
    }

    #[test]
    fn a_one_line_action_alert_is_a_single_band_about_32_px() {
        for (title, body) in [("Connection lost", ""), ("", "Retrying in 3s")] {
            let view: AlertActionView<()> = alert_with(AlertVariant::Error, title, body);
            let mut w = build_with(&view);
            let size = lay(&mut w, 400.0);
            assert!(
                (size.height - 32.0).abs() < 1.5,
                "{title:?}/{body:?} laid out {} high",
                size.height
            );
        }
    }

    #[test]
    fn the_action_sits_trailing_when_wide_and_wraps_below_when_narrow() {
        let hits = Rc::new(ProbeHits::default());
        let view: AlertActionView<()> = alert_with(AlertVariant::Warning, "Title", "Body text")
            .action(probe(80.0, 28.0, &hits));
        let mut w = build_with(&view);

        let wide = lay(&mut w, 480.0);
        let pod = w.action.as_ref().expect("action pod");
        assert_eq!(pod.size(), Size::new(80.0, 28.0));
        assert_eq!(pod.origin().x, 480.0 - ALERT_PAD_X - 80.0, "trailing edge");
        assert!(
            (pod.origin().y - (wide.height - 28.0) / 2.0).abs() < 1e-6,
            "vertically centred"
        );
        let text_x = ALERT_PAD_X + w.core.icon_size.width + ALERT_ICON_GAP;
        assert!(
            text_x + w.core.text_width() + ALERT_ACTION_GAP <= pod.origin().x,
            "the text column ends before the action"
        );

        let narrow = lay(&mut w, 300.0);
        let pod = w.action.as_ref().expect("action pod");
        assert_eq!(pod.origin().x, text_x, "aligned with the text column");
        assert!(
            pod.origin().y >= ALERT_PAD_Y + w.core.text_col_height(),
            "below the body"
        );
        assert!(narrow.height > wide.height, "wrapping adds a row");
        assert_eq!(narrow.height, pod.origin().y + 28.0 + ALERT_PAD_Y);
    }

    #[test]
    fn an_action_tap_reaches_its_handler() {
        let hits = Rc::new(ProbeHits::default());
        let view: AlertActionView<()> =
            alert_with(AlertVariant::Info, "Title", "Body").action(probe(80.0, 28.0, &hits));
        let mut w = build_with(&view);
        let size = lay(&mut w, 480.0);
        let pod = w.action.as_ref().unwrap();
        let c = Point::new(pod.origin().x + 40.0, pod.origin().y + 14.0);
        deliver(
            &mut w,
            size,
            &[
                ptr(PointerPhase::Down, c, PointerButton::Primary),
                ptr(PointerPhase::Up, c, PointerButton::Primary),
            ],
        );
        assert_eq!((hits.downs.get(), hits.taps.get()), (1, 1));
    }

    #[test]
    fn dismiss_fires_once_on_an_up_inside_a_primary_press() {
        let fired = Rc::new(Cell::new(0u32));
        let f = fired.clone();
        let view: AlertActionView<()> = alert_with(AlertVariant::Info, "Title", "Body")
            .on_dismiss(move |_: &mut ()| f.set(f.get() + 1));
        let mut w = build_with(&view);
        let size = lay(&mut w, 400.0);
        let r = w.dismiss_rect;
        assert!(r.width() >= 28.0 && r.height() >= 28.0, "28 px hit target");
        assert_eq!(r.x1, 400.0 - ALERT_DISMISS_INSET, "trailing corner");
        assert_eq!(r.y0, ALERT_DISMISS_INSET, "top corner");
        let (inside, outside) = (r.center(), Point::new(10.0, 10.0));

        // A secondary press starts nothing.
        deliver(
            &mut w,
            size,
            &[
                ptr(PointerPhase::Down, inside, PointerButton::Secondary),
                ptr(PointerPhase::Up, inside, PointerButton::Secondary),
            ],
        );
        assert_eq!(fired.get(), 0);
        // Up outside the target does not fire.
        deliver(
            &mut w,
            size,
            &[
                ptr(PointerPhase::Down, inside, PointerButton::Primary),
                ptr(PointerPhase::Up, outside, PointerButton::Primary),
            ],
        );
        assert_eq!(fired.get(), 0);
        // A completed press fires once; the trailing Up does not repeat it.
        deliver(
            &mut w,
            size,
            &[
                ptr(PointerPhase::Down, inside, PointerButton::Primary),
                ptr(PointerPhase::Up, inside, PointerButton::Primary),
                ptr(PointerPhase::Up, inside, PointerButton::Primary),
            ],
        );
        assert_eq!(fired.get(), 1);
    }

    #[test]
    fn the_action_leaves_room_for_the_dismiss_corner() {
        let hits = Rc::new(ProbeHits::default());
        let view: AlertActionView<()> = alert_with(AlertVariant::Info, "Title", "Body")
            .action(probe(80.0, 28.0, &hits))
            .on_dismiss(|_: &mut ()| {});
        let mut w = build_with(&view);
        lay(&mut w, 480.0);
        let pod = w.action.as_ref().unwrap();
        assert!(
            pod.origin().x + 80.0 <= w.dismiss_rect.x0,
            "the action ends before the close target"
        );
    }

    #[test]
    fn rebuild_reconciles_the_action_and_the_dismiss_slot() {
        let hits = Rc::new(ProbeHits::default());
        let plain: AlertActionView<()> = alert_with(AlertVariant::Info, "Title", "Body");
        let full: AlertActionView<()> = alert_with(AlertVariant::Info, "Title", "Body")
            .action(probe(80.0, 28.0, &hits))
            .on_dismiss(|_: &mut ()| {});
        let mut w = build_with(&plain);
        assert!(w.action.is_none() && w.on_dismiss.is_none());

        let flags = rebuild_with(&plain, &full, &mut w);
        assert!(flags.needs_layout(), "a new action and close change layout");
        assert!(w.action.is_some() && w.on_dismiss.is_some());

        let flags = rebuild_with(&full, &plain, &mut w);
        assert!(flags.needs_layout());
        assert!(w.action.is_none() && w.on_dismiss.is_none());

        let same = rebuild_with(&plain, &plain, &mut w);
        assert!(!same.needs_layout(), "an unchanged alert stays clean");
    }

    #[test]
    fn action_alert_semantics_keep_the_alert_role_and_add_a_dismiss_button() {
        fn logic(_s: &mut ()) -> AlertActionView<()> {
            alert_with(AlertVariant::Info, "Title", "Body text").on_dismiss(|_: &mut ()| {})
        }
        let mut root: frust_core::RenderRoot<(), AlertActionView<()>> =
            frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(300.0, 300.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Alert)
            .expect("a Role::Alert node");
        assert_eq!(node.label(), Some("Title"));
        assert_eq!(node.description(), Some("Body text"));
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, n)| n.role() == Role::Button && n.label() == Some("Dismiss")),
            "the close affordance is a Dismiss button"
        );
    }

    #[derive(Default)]
    struct Presses {
        dismissed: u32,
        action: u32,
    }

    #[test]
    fn an_accessibility_click_on_dismiss_fires_it_once_and_presses_nothing_else() {
        // Narrow, so the action wraps beneath the text.
        fn logic(_s: &mut Presses) -> AlertActionView<Presses> {
            alert_with(AlertVariant::Info, "Title", "Body text")
                .action(frust::button("Retry", |s: &mut Presses| s.action += 1))
                .on_dismiss(|s: &mut Presses| s.dismissed += 1)
        }
        let mut root: frust_core::RenderRoot<Presses, AlertActionView<Presses>> =
            frust_core::RenderRoot::new();
        let mut state = Presses::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(300.0, 300.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (id, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Dismiss"))
            .map(|(id, n)| (*id, n.clone()))
            .expect("a Dismiss node");
        assert!(node.supports_action(Action::Click));
        let b = node.bounds().expect("the node has bounds");
        assert_eq!(
            (b.x1 - b.x0, b.y1 - b.y0),
            (ALERT_DISMISS_SIZE, ALERT_DISMISS_SIZE),
            "bounded by the close target, not the whole alert"
        );

        root.perform_accessibility_action(&mut state, id, Action::Click);
        assert_eq!(state.dismissed, 1, "the Click dismisses once");
        assert_eq!(state.action, 0, "and presses no action");
    }

    #[test]
    fn a_non_baseline_theme_changes_the_action_alert_colors() {
        let hits = Rc::new(ProbeHits::default());
        let paint = |theme: &Theme| {
            let view: AlertActionView<()> = alert_with(AlertVariant::Error, "Title", "Body")
                .action(probe(80.0, 28.0, &hits))
                .on_dismiss(|_: &mut ()| {});
            let mut w = build_with(&view);
            layout_and_paint_in(&mut w, Some(theme), Size::new(480.0, 200.0)).1
        };
        let dark = crate::baseline();
        let light = crate::baseline().with_brightness(frust::Brightness::Light);
        let (d, l) = (paint(&dark), paint(&light));
        assert_eq!(d.rrects[0].3, dark.scheme().error_container);
        assert_eq!(l.rrects[0].3, light.scheme().error_container);
        assert_ne!(d.rrects[0].3, l.rrects[0].3, "the wash follows the theme");
        assert_ne!(d.strokes, l.strokes, "border and close glyph follow it too");
        assert_eq!(d.strokes.len(), 3, "border plus the two close strokes");
        // The shared core paints the plain alert's chrome identically.
        let mut plain = build(AlertVariant::Error);
        let rec = layout_and_paint(&mut plain, Some(&dark));
        assert_eq!(rec.rrects[0].3, d.rrects[0].3);
        assert_eq!(rec.strokes[0], d.strokes[0]);
    }

    // ---- Typeface: each run's family follows its type-scale role ----------

    #[cfg(feature = "bundled-fonts")]
    fn info_alert(_: &mut ()) -> AlertView {
        alert(AlertVariant::Info, "Title", "Body text")
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn runs_paint_in_their_role_faces_under_the_glyph_theme() {
        use crate::badge::typeface_probe::{Face, painted_faces};
        let faces = painted_faces(info_alert, crate::baseline(), Size::new(400.0, 200.0));
        // Icon, title, body.
        assert_eq!(faces, [Face::SpaceMono, Face::PlexMono, Face::PlexMono]);
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn runs_follow_a_live_theme_family_swap() {
        use crate::badge::typeface_probe::{Face, faces_across_a_live_swap};
        let (before, after) = faces_across_a_live_swap(info_alert, Size::new(400.0, 200.0));
        assert_eq!(before, [Face::SpaceMono, Face::PlexMono, Face::PlexMono]);
        assert_eq!(after, [Face::PlexMono, Face::SpaceMono, Face::SpaceMono]);
    }
}
