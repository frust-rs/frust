//! Glyph top AppBar — core: the compact
//! terminal-native top bar per the Glyph design system's sections 01/03/05,
//! retrieved 2026-07-22.
//!
//! # Anatomy
//!
//! A `52px` content bar of three zones — **leading** (a back arrow / brand mark
//! / nothing, an app-supplied [`AnyView`]), **title** (a title string plus an
//! optional 10px subtitle row, ellipsized), and **trailing** (0–2 app-supplied
//! action [`AnyView`]s). Icon hit targets are `40px`, `6px` horizontal edge
//! padding, `2px` slot gaps (the HTML's `.appbar`/`.ab-icon` rules).
//!
//! # Top-inset consumption (the Flutter parity point)
//!
//! Layout adds [`WindowInsets::padding().top`](frust::authoring::WindowInsets::padding)
//! to its own height and offsets its content **below** the inset; the background
//! paints the full extended height, so the bar surface runs under the status
//! bar. Content beneath a Glyph AppBar therefore never needs a top `SafeArea`
//! edge — exactly Flutter's `AppBar` behavior.
//!
//! The same read takes `padding().left` and `padding().right` as `side_left` and
//! `side_right`: every slot (leading, title, actions, the selection face, the
//! large variant's big title and meta row, the banner text) is laid inside
//! `[side_left, width - side_right]`, while the fill, border and banner fill
//! still span the full width. This is what keeps the bar clear of a landscape
//! notch or the folding iPhone's closed-pose status column. Each edge is
//! consumed once, in the bar's own layout: a parent `safe_area` that already
//! consumed a side leaves it reading `0` here. The bar always consumes the side
//! insets (there is no opt-out), so a bar that does not span the window's side
//! edges should sit under a `safe_area` that consumes them.
//!
//! # Window-control corners (iPadOS 26+)
//!
//! A windowed iPadOS 26+ app has a window control (traffic-light cluster) that
//! protrudes into the bar's top corners. Layout reads
//! `ctx.window_insets().corner_insets` (physical corners, never consumed): a
//! corner whose `height > 0.0` shifts that side's slot edge inward by the
//! corner's `width` — the leading edge starts at `PAD_X + corner_left` and the
//! trailing edge ends at `width - PAD_X - corner_right`. The shift is
//! **additive** with the side inset above, measured from the safe-area
//! rectangle's edge (the leading edge becomes
//! `side_left + PAD_X + corner_left`). The bar's height never changes, and the
//! title anchoring rules are unchanged (they simply see the shifted edges). A
//! corner with zero height (full screen, every other platform) shifts nothing.
//!
//! The shift assumes the bar spans the window's top edge (its content band
//! starts at the safe-area top and its left/right edges are the window's). A bar
//! placed elsewhere (detail pane, sheet, dialog) opts out with
//! [`AppBarView::corner_shift`]`(false)`; no automatic detection exists (corners
//! are never consumed; see the `CornerInsets` rustdoc).
//!
//! # Elevation
//!
//! [`AppBarView::elevated`] is an app-fed flag (the app toggles it off its own
//! `on_scroll`, the same way the HTML flips `.elevated` at `y > 4`): a
//! transparent bottom border animates to `outline` + a drop shadow over
//! `~250ms`, collapsing instantly under `reduce_motion`.
//!
//! # Title crossfade
//!
//! When the title string changes across rebuilds, the bar stages the old and
//! new runs with a directional shift (`±14px` x-offset + fade over `~220ms`),
//! driven from `PaintCtx::frame_time` (the dialog/toast staging precedent — the
//! bar shapes its own runs like [`super::navbar`] rather than nesting a
//! `PatternSwitcher`). Direction is forward (new slides in from the right) by
//! default; [`AppBarView::title_direction`] flips it to back-nav.
//!
//! # Title position
//!
//! The compact title (+subtitle) anchors leading-aligned by default —
//! [`AppBarView::title_position`]`(`[`TitlePosition::Center`]`)` optically
//! centers it over the safe span `[side_left, width - side_right]` (the full
//! width when the side insets are zero) instead, clamped to the free span
//! between the leading/trailing slots on collision (see
//! [`AppBarWidget::resolve_title_x`] for the exact rule). The crossfade above
//! keeps working under either position — its shift is relative to wherever
//! the run currently sits, not to a fixed leading edge.
//!
//! # Pressable title
//!
//! [`AppBarView::on_title_press`] turns the title area into one button: the
//! title text, the mark set with [`AppBarView::title_trailing`] and the subtitle
//! share a press target, a Tab stop and a `Role::Button` node. The target is at
//! least `44px` tall where the bar has the room and never changes the bar's
//! layout. It covers whichever title the bar shows, so the large variant's big
//! title takes the press there; the selection face shows a count instead of a
//! title, and the title button, its mark and its label are absent from it. A
//! mouse press on the target also takes keyboard focus; a touch press does not.
//!
//! The bar does not mirror for a right-to-left title: title and subtitle start
//! at the same left edge as a left-to-right one (or are centred), and the mark
//! stays on the right of the text. The target covers the text where it paints.
//!
//! # Selection mode
//!
//! [`AppBarView::selection`]`(Some(`[`SelectionBar`]`))` morphs the bar into a
//! selection face: the surface tints with a `primary_container`-family wash, the
//! leading slot becomes a widget-owned `×`-close (firing `on_close` on
//! up-inside), the title becomes `"N selected"`, and the trailing swaps to the
//! caller-supplied bulk-action views. The title↔count face crosses over
//! vertically (`±6px` y + fade); the trailing action set swaps structurally on
//! the rebuild that toggled selection (a full dual-face child crossfade is out
//! of scope — the animated cues are the tint, the title↔count morph, and the
//! leading↔close swap).
//!
//! # Typeface
//!
//! Every run reads its family at layout from a live type-scale role — the one
//! whose Glyph family is the face that run has always painted: the compact
//! title and the selection count from `titleMedium`, the subtitle and the
//! connection banner from `bodySmall` (all IBM Plex Mono), and the large
//! variant's big title from `headlineSmall` (Space Mono). Sizes and weights
//! stay this module's own. Unthemed, each falls back to the matching Glyph
//! stack. The family is part of each run's cached style, so a theme swap
//! reshapes the bar (see [`super::badge`]'s Typeface section).
//!
//! # Colors (accent-role split)
//!
//! Every color resolves from [`Theme::scheme`] with a Glyph **dark** constant
//! fallback (the [`super::navbar`] `resolve_nav_colors` precedent). The one
//! exception is the connection banner's warning and success inks, which read
//! `StatusPalette` first (see `resolve_banner_colors`). The selection wash is `primary_container` (the bright
//! *fill* role) while the count/close ink is `primary` (the accent *ink* role);
//! conflating the two is the catalog's most common accent bug
//! (`docs/CODE_STANDARDS.md`'s Glyph accent-role split).
//!
//! # Controlled component
//!
//! All state — title, subtitle, elevation, selection, actions — flows in from
//! the view every rebuild; the widget never self-mutates app-visible state.

use std::rc::Rc;
use std::time::Duration;

use crate::badge::LayoutGuard;
use frust::Theme;
use frust::authoring::Role;
use frust::authoring::text::{
    FontFamily, FontWeight, GenericSlot, TextContext, TextLayout, TextOverflow, TextStyle,
};
use frust::authoring::{
    Action, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, ErasedCallback, EventCtx,
    EventResult, InputEvent, LayoutCtx, PaintCtx, PaintScene, PointerEvent, PointerPhase,
    PointerSource, SemanticsCtx, View, ViewSeq, Widget, erase_callback,
};
use frust::{Curve, FrameTime, IconData};
use kurbo::{Affine, BezPath, Point, Rect, RoundedRect, Shape, Size};
use peniko::{Brush, Color};

use frust::Timing;
use frust::{TransitionDriver, make_driver};

use crate::press::presses;

// ---- Metrics (compact bar, retrieved 2026-07-22) ---------------------------

/// Compact content-bar height, logical px (`.appbar{height:52px}`). The top
/// inset is added on top of this (see the [module docs](self)).
const BAR_HEIGHT: f64 = 52.0;
/// Horizontal edge padding, logical px (`.appbar{padding:0 6px}`).
const PAD_X: f64 = 6.0;
/// Gap between adjacent slots, logical px (`.appbar{gap:2px}`).
const SLOT_GAP: f64 = 2.0;
/// Icon hit-target size, logical px (`.ab-icon{width:40px;height:40px}`). Also
/// the widget-owned selection close button's box.
const ICON_SIZE: f64 = 40.0;
/// Title font size, logical px (`.ab-title{font-size:13px}`).
const TITLE_SIZE: f32 = 13.0;
/// Subtitle font size, logical px (`.ab-subtitle{font-size:10px}`).
const SUBTITLE_SIZE: f32 = 10.0;
/// Selection count font size, logical px (`.sel-count{font-size:13px}`).
const COUNT_SIZE: f32 = 13.0;
/// Vertical gap between the title and subtitle rows, logical px (an
/// original, hand-picked value — a tight 1px separation matching the
/// design system's stacked rows).
const SUBTITLE_GAP: f64 = 1.0;

/// Edge of the title's trailing mark beside the compact title, logical px. It
/// scales with the font size beside the large variant's big title.
const TITLE_MARK_SIZE: f64 = 14.0;
/// Gap between the title text and its trailing mark, logical px.
const TITLE_MARK_GAP: f64 = 4.0;
/// Horizontal growth of the title's press target around its content, logical
/// px, where the neighbouring slots leave the room.
const TITLE_HIT_PAD: f64 = 8.0;
/// Least height of the title's press target, logical px, where the bar's own
/// height allows it.
const TITLE_MIN_HIT: f64 = 44.0;
/// Pressed wash alpha over the title ink (the banner action's).
const TITLE_PRESSED_ALPHA: f32 = 0.18;
/// Corner radius of the title's pressed wash and focus ring with no theme.
const TITLE_RADIUS: f64 = 6.0;
/// Title focus-ring stroke width, logical px.
const FOCUS_RING_W: f64 = 2.0;
/// Bezier flattening tolerance for the focus ring's path.
const PATH_TOLERANCE: f64 = 0.1;
/// The title button's node index among the nodes this widget publishes: the
/// `TitleBar` container is `0` and the title button, when there is one, is the
/// first node pushed inside it.
const TITLE_SEMANTICS_SLOT: u16 = 1;

/// Title-crossfade x-shift, logical px (`.bn-title-a{translateX(-14px)}`).
const TITLE_SHIFT: f64 = 14.0;
/// Selection-morph y-shift, logical px (`.sel-normal{translateY(-6px)}`).
const SELECTION_SHIFT: f64 = 6.0;
/// Selection wash alpha over the surface (`--amber-faint` = accent at 12%; here
/// sourced from the `primary_container` fill role per the accent-role split).
const SELECTION_WASH_ALPHA: f32 = 0.12;

/// Elevation animation duration (`.appbar{transition:...box-shadow .25s}`).
const ELEVATION_DURATION: Duration = Duration::from_millis(250);
/// Selection-morph animation duration (`durations.base` — the same 220ms the
/// toast/dialog enter uses).
const SELECTION_DURATION: Duration = Duration::from_millis(220);
/// Title-crossfade duration (the design system's "small directional shift", `durations.base`).
const TITLE_DURATION: Duration = Duration::from_millis(220);
/// Title-crossfade easing (the HTML's `--ease-out` cubic).
const TITLE_CURVE: Curve = Curve::Cubic(0.16, 1.0, 0.3, 1.0);
/// `reduce_motion`'s collapsed crossfade duration (mirrors the toast/dialog
/// constant of the same name).
const REDUCE_MOTION_DURATION: Duration = Duration::from_millis(120);

/// Elevated drop-shadow recipe (`.appbar.elevated{box-shadow:0 6px 16px
/// rgba(0,0,0,0.28)}`).
const SHADOW_Y: f64 = 6.0;
const SHADOW_BLUR: f64 = 16.0;
const SHADOW_ALPHA: f32 = 0.28;

// ---- Large-variant metrics (retrieved 2026-07-22) --------------------------

/// Large-bar top padding at rest, logical px (`.appbar-large{padding-top:6px}`),
/// interpolated `6→0` by collapse progress (`paddingTop = 6 - 6*progress`).
const LARGE_PAD_TOP: f64 = 6.0;
/// Large-bar bottom padding at rest, logical px
/// (`.appbar-large{padding-bottom:10px}`), interpolated `10→0`
/// (`paddingBottom = 10 - 10*progress`).
const LARGE_PAD_BOTTOM: f64 = 10.0;
/// Big-title font size at rest, logical px (`.ab-big-title{font-size:19px}`).
const BIG_TITLE_SIZE_MAX: f32 = 19.0;
/// Big-title font-size collapse span (`fontSize = 19 - 6*progress`), so the
/// fully-collapsed size is `BIG_TITLE_SIZE_MAX - BIG_TITLE_SIZE_SPAN = 13px`,
/// exactly the compact [`TITLE_SIZE`].
const BIG_TITLE_SIZE_SPAN: f32 = 6.0;
/// Big-title horizontal padding, logical px (`.ab-big-title{padding:8px 12px}`).
const BIG_TITLE_PAD_X: f64 = 12.0;
/// Big-title top padding, logical px (the `8px` of `padding:8px 12px 2px`).
const BIG_TITLE_PAD_TOP: f64 = 8.0;
/// Big-title bottom padding at rest, logical px (the `2px` of
/// `padding:8px 12px 2px`), interpolated `2→0` (`paddingBottom = 2*(1-progress)`).
const BIG_TITLE_PAD_BOTTOM: f64 = 2.0;
/// Meta-row height at rest, logical px (`.ab-meta-row` shown at `max-height:20px`
/// in the HTML), interpolated `20→0` by collapse progress + a `1-progress` fade.
const META_HEIGHT: f64 = 20.0;
/// Meta-row horizontal padding, logical px (`.ab-meta-row{padding:0 12px}`).
const META_PAD_X: f64 = 12.0;

// ---- Connection-banner metrics ------------------------------------------

/// Banner strip height when fully open, logical px
/// (`.conn-banner.show{max-height:40px}`).
const BANNER_HEIGHT: f64 = 40.0;
/// Banner horizontal padding, logical px (`.conn-banner.show{padding:10px 16px}`).
const BANNER_PAD_X: f64 = 16.0;
/// Banner text size, logical px (`.conn-banner{font-size:11px}`).
const BANNER_FONT_SIZE: f32 = 11.0;
/// Banner warning-tint background alpha (`--warning-faint:rgba(...,0.15)`).
const BANNER_WARNING_BG_ALPHA: f32 = 0.15;
/// Banner success-tint background alpha (`--success-faint:rgba(...,0.12)`).
const BANNER_SUCCESS_BG_ALPHA: f32 = 0.12;
/// Banner info-tint background alpha (the success tint's, `0.12`).
const BANNER_INFO_BG_ALPHA: f32 = 0.12;
/// Gap between the banner text and its trailing action, logical px.
const BANNER_ACTION_GAP: f64 = 12.0;
/// Horizontal hit-box growth around the banner action's label, logical px.
const BANNER_ACTION_HIT_PAD: f64 = 8.0;
/// Banner action pressed wash alpha over the banner ink.
const BANNER_ACTION_PRESSED_ALPHA: f32 = 0.18;
/// Banner bottom-border alpha, both variants (`--warning-border`/the
/// `rgba(95,216,143,0.35)` success border-color).
const BANNER_BORDER_ALPHA: f32 = 0.35;
/// Banner open/close animation duration (`max-height .32s` spring;
/// `--ease-spring` collapses to linear under `reduce_motion`).
const BANNER_DURATION: Duration = Duration::from_millis(320);
/// The HTML's `--ease-spring` (`cubic-bezier(0.34,1.4,0.55,1)`), the banner's
/// open/close curve.
const BANNER_CURVE: Curve = Curve::Cubic(0.34, 1.4, 0.55, 1.0);

// ---- Unthemed fallback constants (Glyph **dark** values) -------------------

/// Bar surface — `--bg-surface` / themed `surface_container`.
const FALLBACK_SURFACE: Color = Color::from_rgb8(0x16, 0x1a, 0x23);
/// Title ink — `--fg` / themed `on_surface`.
const FALLBACK_TITLE_INK: Color = Color::from_rgb8(0xf2, 0xea, 0xd9);
/// Subtitle ink — `--fg-muted` / themed `on_surface_variant`.
const FALLBACK_SUBTITLE_INK: Color = Color::from_rgb8(0xa3, 0x9c, 0x88);
/// Elevated border — `--border-bright` / themed `outline`.
const FALLBACK_BORDER: Color = Color::from_rgb8(0x3e, 0x3f, 0x44);
/// Accent ink (count / close) — `--amber` / themed `primary`.
const FALLBACK_ACCENT: Color = Color::from_rgb8(0xff, 0xb6, 0x27);
/// Selection wash fill — `--amber` fill / themed `primary_container`.
const FALLBACK_WASH: Color = Color::from_rgb8(0xff, 0xb6, 0x27);
/// Elevated shadow color base — black (themed `scheme.shadow`).
const FALLBACK_SHADOW: Color = Color::from_rgb8(0x00, 0x00, 0x00);
/// Banner warning ink — `--warning` / themed `StatusPalette::warning`.
const FALLBACK_BANNER_WARNING: Color = Color::from_rgb8(0xf5, 0xc8, 0x60);
/// Banner info ink — `--info` / themed `StatusPalette::info`.
const FALLBACK_BANNER_INFO: Color = Color::from_rgb8(0x5e, 0xc8, 0xd8);
/// Banner success ink — `--success` / themed `StatusPalette::success`.
const FALLBACK_BANNER_SUCCESS: Color = Color::from_rgb8(0x5f, 0xd8, 0x8f);

/// The resolved bar color set.
struct BarColors {
    surface: Color,
    title_ink: Color,
    subtitle_ink: Color,
    border: Color,
    accent: Color,
    wash: Color,
    shadow: Color,
}

/// Resolve every bar color from the theme, falling back to the literal Glyph
/// **dark** constants with no theme threaded (the [`super::navbar`]
/// `resolve_nav_colors` precedent).
fn resolve_colors(theme: Option<&Theme>) -> BarColors {
    match theme {
        Some(theme) => {
            let scheme = theme.scheme();
            BarColors {
                surface: scheme.surface_container,
                title_ink: scheme.on_surface,
                subtitle_ink: scheme.on_surface_variant,
                border: scheme.outline,
                accent: scheme.primary,
                wash: scheme.primary_container,
                shadow: scheme.shadow,
            }
        }
        None => BarColors {
            surface: FALLBACK_SURFACE,
            title_ink: FALLBACK_TITLE_INK,
            subtitle_ink: FALLBACK_SUBTITLE_INK,
            border: FALLBACK_BORDER,
            accent: FALLBACK_ACCENT,
            wash: FALLBACK_WASH,
            shadow: FALLBACK_SHADOW,
        },
    }
}

/// The resolved `(background, border, ink)` triple for a connection banner
/// variant. Warning, success and info take three cases, in this order: a theme
/// with a `StatusPalette` extension uses the palette's warning/success/info
/// role; a theme without one uses its scheme's `primary` role (`tertiary` for
/// info, matching the alert); no theme at all uses the
/// literal Glyph-dark constants. The tint/border are the ink at
/// [`BANNER_WARNING_BG_ALPHA`]/[`BANNER_SUCCESS_BG_ALPHA`] and
/// [`BANNER_BORDER_ALPHA`] respectively.
fn resolve_banner_colors(theme: Option<&Theme>, variant: BannerVariant) -> (Color, Color, Color) {
    let ink = match theme {
        Some(theme) => match theme.extension::<frust::StatusPalette>() {
            Some(status) => {
                let c = status.colors(theme.brightness);
                match variant {
                    BannerVariant::Warning => c.warning,
                    BannerVariant::Success => c.success,
                    BannerVariant::Info => c.info,
                }
            }
            None => match variant {
                BannerVariant::Info => theme.scheme().tertiary,
                BannerVariant::Warning | BannerVariant::Success => theme.scheme().primary,
            },
        },
        None => match variant {
            BannerVariant::Warning => FALLBACK_BANNER_WARNING,
            BannerVariant::Success => FALLBACK_BANNER_SUCCESS,
            BannerVariant::Info => FALLBACK_BANNER_INFO,
        },
    };
    let bg_alpha = match variant {
        BannerVariant::Warning => BANNER_WARNING_BG_ALPHA,
        BannerVariant::Success => BANNER_SUCCESS_BG_ALPHA,
        BannerVariant::Info => BANNER_INFO_BG_ALPHA,
    };
    (
        with_alpha(ink, bg_alpha),
        with_alpha(ink, BANNER_BORDER_ALPHA),
        ink,
    )
}

/// Replace `color`'s alpha channel with `alpha` (the per-module helper shape
/// used across `frust-widgets`).
fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

/// The Glyph `body` (IBM Plex Mono) font stack: the unthemed family of every
/// run in this bar but the big title.
fn mono_family() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// The Glyph `display` (Space Mono) font stack: the large-variant big title's
/// unthemed family (`.ab-big-title{font-family:var(--font-display)}`).
fn display_family() -> FontFamily {
    FontFamily::stack_with_generic(["Space Mono"], GenericSlot::Monospace)
}

/// Every run's family, resolved from the live type scale at layout (see the
/// [module docs](self)' Typeface section).
struct BarFamilies {
    /// The compact title: `titleMedium`.
    title: FontFamily,
    /// The subtitle: `bodySmall`.
    subtitle: FontFamily,
    /// The selection count, which replaces the title: `titleMedium`.
    count: FontFamily,
    /// The large variant's big title: `headlineSmall`.
    big_title: FontFamily,
    /// The connection banner: `bodySmall`.
    banner: FontFamily,
}

/// Resolve [`BarFamilies`] from the theme, falling back to the Glyph stacks
/// with no theme threaded.
fn resolve_families(theme: Option<&Theme>) -> BarFamilies {
    match theme {
        Some(theme) => {
            let scale = &theme.type_scale;
            BarFamilies {
                title: scale.title_medium.family.clone(),
                subtitle: scale.body_small.family.clone(),
                count: scale.title_medium.family.clone(),
                big_title: scale.headline_small.family.clone(),
                banner: scale.body_small.family.clone(),
            }
        }
        None => BarFamilies {
            title: mono_family(),
            subtitle: mono_family(),
            count: mono_family(),
            big_title: display_family(),
            banner: mono_family(),
        },
    }
}

/// The big-title style at the collapse-interpolated `size` (bold).
fn big_title_style(family: &FontFamily, size: f32, color: Color) -> TextStyle {
    TextStyle::new(size, color)
        .with_family(family.clone())
        .with_weight(FontWeight::BOLD)
}

/// The connection-banner text style (11px).
fn banner_style(family: &FontFamily, color: Color) -> TextStyle {
    TextStyle::new(BANNER_FONT_SIZE, color)
        .with_family(family.clone())
        .with_weight(FontWeight::REGULAR)
}

fn title_style(family: &FontFamily, color: Color) -> TextStyle {
    TextStyle::new(TITLE_SIZE, color)
        .with_family(family.clone())
        .with_weight(FontWeight::MEDIUM)
}

fn subtitle_style(family: &FontFamily, color: Color) -> TextStyle {
    TextStyle::new(SUBTITLE_SIZE, color)
        .with_family(family.clone())
        .with_weight(FontWeight::REGULAR)
}

fn count_style(family: &FontFamily, color: Color) -> TextStyle {
    TextStyle::new(COUNT_SIZE, color)
        .with_family(family.clone())
        .with_weight(FontWeight::SEMI_BOLD)
}

/// The `(enter, _)` [`Timing`] for the title crossfade, honoring
/// `reduce_motion` (a short linear crossfade) — mirrors the toast/dialog
/// `resolve_timings` shape.
fn title_timing(reduce_motion: bool) -> Timing {
    if reduce_motion {
        Timing::Duration(REDUCE_MOTION_DURATION, Curve::Linear)
    } else {
        Timing::Duration(TITLE_DURATION, TITLE_CURVE)
    }
}

/// Direction the title crossfade shifts on a title change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TitleDirection {
    /// The new title slides in from the right (default, forward navigation).
    #[default]
    Forward,
    /// The new title slides in from the left (back navigation).
    Back,
}

/// Horizontal anchor for the compact bar's title (+ subtitle, which always
/// shares the title's anchor — they move together) within the bar's
/// leading/title/trailing three-zone anatomy (see the [module docs](self)).
/// Set via [`AppBarView::title_position`]. Applies to the **compact title
/// face only** — selection mode's `"N selected"` count always anchors
/// leading-aligned regardless of this setting (its own face, not covered by
/// this knob), and the large scroll-collapse variant's big title has no
/// anchor knob of its own either.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TitlePosition {
    /// Flush against the leading zone (the pre-existing, only-ever behavior
    /// — the default, so every existing consumer's layout is byte-identical).
    #[default]
    Leading,
    /// Optically centered over the bar's full width (leading edge to
    /// trailing edge — the standard mobile convention), **clamped to never
    /// overlap the leading or trailing slot's own box**: if centering over
    /// the full width would collide with either slot, the title instead
    /// centers within the free span between them. See
    /// [`AppBarWidget::resolve_title_x`] for the exact rule.
    Center,
}

/// A minimal retained shaped text run — see [`super::navbar`]'s `GlyphLabel`.
struct ShapedRun {
    content: String,
    layout: Option<TextLayout>,
    guard: LayoutGuard,
    /// Whether the cached layout is the one-line ellipsized form.
    ellipsized: bool,
}

impl ShapedRun {
    fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            layout: None,
            guard: LayoutGuard::default(),
            ellipsized: false,
        }
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, style: &TextStyle, max_width: Option<f32>) -> Size {
        self.layout_with(ctx, style, max_width, false)
    }

    /// [`layout`](Self::layout), optionally as one line cut with an ellipsis
    /// at `max_width`.
    fn layout_with(
        &mut self,
        ctx: &mut LayoutCtx,
        style: &TextStyle,
        max_width: Option<f32>,
        ellipsize: bool,
    ) -> Size {
        if let Some(cached) = &self.layout
            && self.ellipsized == ellipsize
            && self.guard.matches(style, max_width)
        {
            return cached.size();
        }
        let stamp = LayoutGuard::stamp(style);
        let text_ctx = ctx.text_context::<TextContext>();
        let laid = if ellipsize {
            text_ctx.layout_bounded(
                &self.content,
                style,
                max_width,
                Some(1),
                TextOverflow::Ellipsis,
            )
        } else {
            text_ctx.layout(&self.content, style, max_width)
        };
        let size = laid.size();
        self.layout = Some(laid);
        self.ellipsized = ellipsize;
        self.guard.record(style, max_width, stamp);
        size
    }

    /// [`layout_with`](Self::layout_with), aligned to the run's own width: its
    /// text then spans `size().width` from the paint origin in either paragraph
    /// direction. A bounded right-to-left run would start past the room it
    /// leaves over.
    fn layout_hugged(
        &mut self,
        ctx: &mut LayoutCtx,
        style: &TextStyle,
        max_width: Option<f32>,
        ellipsize: bool,
    ) -> Size {
        let size = self.layout_with(ctx, style, max_width, ellipsize);
        if let Some(laid) = &mut self.layout {
            *laid = laid.aligned_to(size.width as f32);
        }
        size
    }

    fn size(&self) -> Size {
        self.layout.as_ref().map(|l| l.size()).unwrap_or(Size::ZERO)
    }

    fn paint(&self, origin: Point, scene: &mut dyn PaintScene) {
        if let Some(layout) = &self.layout {
            for run in layout.to_scene_runs(origin) {
                scene.draw_glyph_run(run);
            }
        }
    }
}

/// The title's trailing mark: a vector icon drawn after the title text.
struct TitleMark {
    /// Retained for `rebuild`'s cheap same-icon check.
    icon: IconData,
    /// The icon's outline, resolved once per icon.
    path: BezPath,
    /// The side of the square box `path` was authored against.
    design: f64,
}

impl TitleMark {
    fn new(icon: &IconData) -> Self {
        let (path, design) = icon.resolve();
        TitleMark {
            icon: icon.clone(),
            path,
            design,
        }
    }

    /// Fill the mark in an `edge`-sided box at `origin`.
    fn paint(&self, origin: Point, edge: f64, ink: Color, scene: &mut dyn PaintScene) {
        let scale = if self.design > 0.0 {
            edge / self.design
        } else {
            1.0
        };
        let scaled = Affine::scale(scale) * &self.path;
        scene.fill_path(origin, &scaled, &Brush::Solid(ink));
    }
}

/// The title's press target around its painted `content` box: grown sideways by
/// [`TITLE_HIT_PAD`] and to at least [`TITLE_MIN_HIT`] tall, kept inside `free`
/// (the space the neighbouring slots leave).
fn title_target(content: Rect, free: Rect) -> Rect {
    let h = content.height().max(TITLE_MIN_HIT).min(free.height());
    let y0 = (content.center().y - h / 2.0).min(free.y1 - h).max(free.y0);
    let x0 = (content.x0 - TITLE_HIT_PAD).max(free.x0);
    let x1 = (content.x1 + TITLE_HIT_PAD).min(free.x1).max(x0);
    Rect::new(x0, y0, x1, y0 + h)
}

/// The phase `p` has for a held press. Another button's `Down` has none. Its
/// `Up` is a `Cancel`: the framework releases the pointer capture on any
/// button's `Up`, so the press's own release may never arrive.
fn held_phase(p: &PointerEvent) -> Option<PointerPhase> {
    match p.phase {
        PointerPhase::Down if !presses(p) => None,
        PointerPhase::Up if !presses(p) => Some(PointerPhase::Cancel),
        phase => Some(phase),
    }
}

/// A staged title crossfade: the outgoing run plus its progress driver.
struct TitleStage {
    old: ShapedRun,
    driver: Option<TransitionDriver>,
    /// The last-advanced `0.0..=1.0` progress (`0.0` = old fully shown).
    progress: f64,
}

/// A view-held selection callback (`Fn(&mut State)`).
type OnClose<State> = Rc<dyn Fn(&mut State)>;

/// A view-held title press callback (`Fn(&mut State)`).
type OnTitlePress<State> = Rc<dyn Fn(&mut State)>;

/// The selection-mode configuration: a count, a close callback, and the
/// bulk-action views that replace the normal trailing actions.
pub struct SelectionBar<State: 'static> {
    count: usize,
    on_close: OnClose<State>,
    actions: Vec<AnyView<State>>,
}

/// Enter selection mode with `count` selected items and an `on_close` callback
/// (fired when the `×`-close is tapped). Attach bulk actions with
/// [`SelectionBar::actions`].
pub fn selection_bar<State: 'static, F: Fn(&mut State) + 'static>(
    count: usize,
    on_close: F,
) -> SelectionBar<State> {
    SelectionBar {
        count,
        on_close: Rc::new(on_close),
        actions: Vec::new(),
    }
}

impl<State: 'static> SelectionBar<State> {
    /// Set the trailing bulk-action views (in reading order — the last sits
    /// closest to the trailing edge).
    pub fn actions<M>(mut self, actions: impl ViewSeq<State, M>) -> Self {
        self.actions.clear();
        actions.extend_views(&mut self.actions);
        self
    }
}

/// The `"N selected"` count string for a selection face.
fn count_text(count: usize) -> String {
    format!("{count} selected")
}

/// Which tint a [`BannerSpec`] paints: the connection-loss warning strip
/// or the `recovered` success flash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerVariant {
    /// The connection-loss warning strip (`--warning` tint).
    Warning,
    /// The reconnect-success flash (`--success` tint, the HTML's `recovered`
    /// state).
    Success,
    /// A neutral notice (the theme's info tone: `StatusPalette::info`, else
    /// the scheme's `tertiary`, else the Glyph cyan).
    Info,
}

/// A connection-loss banner strip: a caller-supplied `text` line under a
/// `variant` tint. The countdown/text content is app-driven (re-rendered per
/// rebuild); auto-dismiss timing is app-side, never baked in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BannerSpec {
    text: String,
    variant: BannerVariant,
}

/// Create a [`BannerSpec`] with `text` under the given `variant` tint.
pub fn banner_spec(text: impl Into<String>, variant: BannerVariant) -> BannerSpec {
    BannerSpec {
        text: text.into(),
        variant,
    }
}

/// The banner's trailing action: a compact text button. It lives on the app
/// bar (not on [`BannerSpec`], which is not generic over `State`).
struct BannerAction<State: 'static> {
    label: String,
    on_press: Rc<dyn Fn(&mut State)>,
}

/// The large scroll-collapse configuration: a `big_title` shown at 19px
/// display font over a caller-supplied `meta` row (heartbeat/latency
/// compositions come from the app). Collapse is driven by
/// [`AppBarView::collapse_progress`], not this struct.
pub struct LargeConfig<State: 'static> {
    big_title: String,
    meta: AnyView<State>,
}

/// Create a [`LargeConfig`] with `big_title` over the app-supplied `meta` row.
pub fn large_config<State: 'static>(
    big_title: impl Into<String>,
    meta: impl View<State>,
) -> LargeConfig<State> {
    LargeConfig {
        big_title: big_title.into(),
        meta: AnyView::new(meta),
    }
}

/// A declarative Glyph top AppBar. See the [module docs](self).
pub struct AppBarView<State: 'static> {
    title: String,
    subtitle: Option<String>,
    leading: Option<AnyView<State>>,
    actions: Vec<AnyView<State>>,
    elevated: bool,
    /// The base fill override (see [`AppBarView::fill`]).
    fill: Option<Color>,
    corner_shift: bool,
    title_direction: TitleDirection,
    title_position: TitlePosition,
    on_title_press: Option<OnTitlePress<State>>,
    title_semantics_label: Option<String>,
    title_trailing: Option<IconData>,
    selection: Option<SelectionBar<State>>,
    large: Option<LargeConfig<State>>,
    collapse_progress: f64,
    banner: Option<BannerSpec>,
    banner_action: Option<BannerAction<State>>,
}

/// Create a Glyph AppBar titled `title`, with no leading slot, actions,
/// subtitle, elevation, or selection (attach them with the builder methods).
pub fn app_bar<State: 'static>(title: impl Into<String>) -> AppBarView<State> {
    AppBarView {
        title: title.into(),
        subtitle: None,
        leading: None,
        actions: Vec::new(),
        elevated: false,
        fill: None,
        corner_shift: true,
        title_direction: TitleDirection::Forward,
        title_position: TitlePosition::Leading,
        on_title_press: None,
        title_semantics_label: None,
        title_trailing: None,
        selection: None,
        large: None,
        collapse_progress: 0.0,
        banner: None,
        banner_action: None,
    }
}

/// PascalCase alias for [`app_bar`], matching the widget-fn vocabulary.
#[allow(non_snake_case)]
pub fn AppBar<State: 'static>(title: impl Into<String>) -> AppBarView<State> {
    app_bar(title)
}

impl<State: 'static> AppBarView<State> {
    /// Set the optional subtitle row (10px, `on_surface_variant`), shown beneath
    /// the title in the normal (non-selection) face.
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Set the leading slot (a back arrow, brand mark, or any app composition),
    /// erased as an [`AnyView`]. Its tint is the supplied view's responsibility.
    pub fn leading(mut self, leading: impl View<State>) -> Self {
        self.leading = Some(AnyView::new(leading));
        self
    }

    /// Set the trailing action slots (0–2, in reading order — the last sits
    /// closest to the trailing edge).
    pub fn actions<M>(mut self, actions: impl ViewSeq<State, M>) -> Self {
        self.actions.clear();
        actions.extend_views(&mut self.actions);
        self
    }

    /// Set the scrolled-elevation flag (the app feeds this off its own
    /// `on_scroll`; see the [module docs](self)).
    pub fn elevated(mut self, elevated: bool) -> Self {
        self.elevated = elevated;
        self
    }

    /// Replace the bar's base fill, including the status-bar inset the bar
    /// paints through; the default is the theme's `surface_container`. Use it
    /// for a bar that blends with a page drawn on another surface role,
    /// without restyling the cards and lists that share `surface_container`.
    ///
    /// The selection wash and the elevated shadow composite over whichever
    /// fill is set, exactly as they do over the default. The banner strip
    /// sits below the bar's own height and keeps its variant tint.
    ///
    /// ```
    /// use frust::Color;
    /// use frust_glyph::app_bar;
    ///
    /// let page_surface = frust_glyph::baseline().scheme().surface;
    /// let bar = app_bar::<()>("Inbox").fill(page_surface);
    ///
    /// // Or any literal colour.
    /// let ink = app_bar::<()>("Inbox").fill(Color::from_rgb8(0x10, 0x12, 0x18));
    /// ```
    #[must_use]
    pub fn fill(mut self, fill: Color) -> Self {
        self.fill = Some(fill);
        self
    }

    /// Whether the bar moves its leading/trailing slots out from under the
    /// iPadOS 26+ window control (`WindowInsets::corner_insets`). Default on;
    /// pass `false` for a bar that does NOT span the window's top edge (a bar in
    /// a detail pane of a split view, in a sheet, a dialog or below other
    /// content): layout cannot see the bar's window-space position and the
    /// corner value is never consumed, so such a bar would otherwise shift for a
    /// control it does not sit under.
    #[must_use]
    pub fn corner_shift(mut self, enabled: bool) -> Self {
        self.corner_shift = enabled;
        self
    }

    /// Set the title-crossfade direction for the next title change.
    pub fn title_direction(mut self, direction: TitleDirection) -> Self {
        self.title_direction = direction;
        self
    }

    /// Set the compact title's horizontal anchor — leading-aligned (the
    /// default) or optically centered over the bar's full width. See
    /// [`TitlePosition`] for the collision-clamp rule and its
    /// selection-mode/large-variant carve-outs.
    pub fn title_position(mut self, position: TitlePosition) -> Self {
        self.title_position = position;
        self
    }

    /// Make the title area a button firing `on_press`. The title text, its
    /// trailing mark (see [`title_trailing`](Self::title_trailing)) and the
    /// subtitle are one target: a primary press released inside it, Enter or
    /// Space while it holds keyboard focus, and an accessibility Click each
    /// fire once. A mouse press also takes keyboard focus; a touch press does
    /// not. The target is at least 44 px tall where the bar's height allows and
    /// never moves the bar's content.
    ///
    /// With [`large`](Self::large) the big title takes the press. Inert in
    /// [selection mode](Self::selection), whose face shows a count, not the
    /// title.
    #[must_use]
    pub fn on_title_press(mut self, on_press: impl Fn(&mut State) + 'static) -> Self {
        self.on_title_press = Some(Rc::new(on_press));
        self
    }

    /// Name the title for assistive technology only, in place of its visible
    /// text (`"Current host, edge-1"` over a bare `edge-1`): the accessible
    /// name of the bar and, with [`on_title_press`](Self::on_title_press), of
    /// the title button. With [`large`](Self::large) it stands in for the big
    /// title. Not used in [selection mode](Self::selection), which is named by
    /// its count.
    #[must_use]
    pub fn title_semantics_label(mut self, label: impl Into<String>) -> Self {
        self.title_semantics_label = Some(label.into());
        self
    }

    /// Draw a small mark (a chevron, say) after the title text, in the title's
    /// ink: on the right of the text, for a right-to-left title too. It is part
    /// of the title: [`title_position`](Self::title_position) places text and
    /// mark as one group, and a press on it is a press on the title (see
    /// [`on_title_press`](Self::on_title_press)). Its width comes out of the
    /// title's, which is then one line cut with an ellipsis, so both fit
    /// between the leading and action slots; a bar with no room for the mark
    /// leaves it out.
    ///
    /// With [`large`](Self::large) the mark follows the big title and scales
    /// with it. Not drawn in [selection mode](Self::selection).
    ///
    /// Keep the [`IconData`] of an [`IconData::from_path`] mark and clone it
    /// into each build: a fresh one counts as a changed icon.
    #[must_use]
    pub fn title_trailing(mut self, icon: impl Into<IconData>) -> Self {
        self.title_trailing = Some(icon.into());
        self
    }

    /// Enter/leave selection mode. `Some` morphs the bar into its
    /// selection face; `None` (the default) is the normal face.
    pub fn selection(mut self, selection: Option<SelectionBar<State>>) -> Self {
        self.selection = selection;
        self
    }

    /// Enable the large scroll-collapse variant: a big display-font title
    /// over an app-supplied meta row. Drive its collapse with
    /// [`Self::collapse_progress`]. Selection mode takes precedence — a
    /// bar that is both `large` and in `selection` renders the compact
    /// selection face.
    pub fn large(mut self, config: LargeConfig<State>) -> Self {
        self.large = Some(config);
        self
    }

    /// Set the large variant's collapse progress `0.0..=1.0`. The app
    /// computes this from its own scroll offset (`min(1, offset/60)` in the
    /// research HTML); the bar interpolates its padding, big-title size, and
    /// meta-row height/fade from it. No-op unless [`Self::large`] is set.
    pub fn collapse_progress(mut self, progress: f64) -> Self {
        self.collapse_progress = progress.clamp(0.0, 1.0);
        self
    }

    /// Attach (or clear) the connection-loss banner strip beneath the bar.
    /// `Some` animates the strip open across rebuilds; `None` animates it
    /// closed. The countdown/text content is app-driven; auto-dismiss timing is
    /// app-side, never baked in.
    pub fn banner(mut self, banner: Option<BannerSpec>) -> Self {
        self.banner = banner;
        self
    }

    /// Add a compact text action (`Retry`, `Details`) at the banner's trailing
    /// edge, drawn in the banner's foreground colour and firing `on_press` on
    /// a completed primary press. It exists only while a banner is set (see
    /// [`banner`](Self::banner)); with none it is ignored. The banner text is
    /// cut to one ellipsized line before it. Without this call a banner is
    /// laid out exactly as before.
    pub fn banner_action(
        mut self,
        label: impl Into<String>,
        on_press: impl Fn(&mut State) + 'static,
    ) -> Self {
        self.banner_action = Some(BannerAction {
            label: label.into(),
            on_press: Rc::new(on_press),
        });
        self
    }

    /// The action in effect: set, and a banner is set to carry it.
    fn live_banner_action(&self) -> Option<&BannerAction<State>> {
        self.banner.as_ref().and(self.banner_action.as_ref())
    }
}

/// Collect the current face's interactive child views into one ordered slice —
/// the normal face's `leading? ++ actions`, or the selection face's bulk
/// actions (its close button is widget-owned, not a child view).
fn face_views<State: 'static>(view: &AppBarView<State>) -> Vec<&AnyView<State>> {
    match &view.selection {
        Some(sel) => sel.actions.iter().collect(),
        None => {
            let mut views = Vec::with_capacity(1 + view.actions.len());
            if let Some(leading) = &view.leading {
                views.push(leading);
            }
            views.extend(view.actions.iter());
            views
        }
    }
}

/// The retained widget for an [`AppBarView`]. See the [module docs](self).
pub struct AppBarWidget {
    title: ShapedRun,
    title_text: String,
    subtitle: Option<ShapedRun>,
    subtitle_text: Option<String>,
    count: ShapedRun,
    count_value: usize,
    /// The current face's interactive children (normal: `leading? ++ actions`;
    /// selection: bulk actions). Reconciled per-face — a face swap rebuilds it.
    interactive: Vec<ChildPod>,
    /// Whether `interactive[0]` is the normal-face leading slot.
    has_leading: bool,
    selection_present: bool,
    on_close: Option<frust::authoring::ErasedCallback>,
    title_direction: TitleDirection,
    /// Compact-face title/subtitle horizontal anchor — see
    /// [`AppBarWidget::resolve_title_x`]. Ignored by the selection face
    /// (`count_pos` always anchors leading) and the large variant (no
    /// compact title zone).
    title_position: TitlePosition,
    /// Present while the view carries a title press; live only outside
    /// selection mode (see [`AppBarWidget::title_pressable`]).
    on_title_press: Option<ErasedCallback>,
    title_semantics_label: Option<String>,
    title_mark: Option<TitleMark>,
    title_pressed: bool,
    title_captured: bool,
    elevated_target: bool,
    /// The base fill override; `None` paints the theme's surface.
    fill: Option<Color>,
    // --- large variant ---
    /// Whether the current view carries a [`LargeConfig`] (its layout is only
    /// *active* when not also in selection mode — see `large_active`).
    large_present: bool,
    big_title: ShapedRun,
    big_title_text: String,
    /// The app-supplied meta row (heartbeat/latency), present iff `large_present`.
    meta: Option<ChildPod>,
    /// Input-driven collapse progress `0.0..=1.0` (not animated internally).
    collapse_progress: f64,
    // --- connection banner ---
    banner_present: bool,
    banner_run: ShapedRun,
    banner_text: Option<String>,
    banner_variant: BannerVariant,
    /// The banner action's label run. Kept while the banner closes so the
    /// action fades with it; dropped when the banner stays and the action goes.
    banner_action_run: Option<ShapedRun>,
    /// Present only while the action is live (a banner is set).
    banner_action_cb: Option<ErasedCallback>,
    banner_action_pressed: bool,
    banner_action_captured: bool,
    // --- animation state (advanced from `PaintCtx::frame_time`) ---
    elev_progress: f64,
    sel_progress: f64,
    /// Banner open/close progress (`0.0` = closed, `1.0` = fully open).
    banner_progress: f64,
    /// Whether the banner's open/close animation was still in flight at the last
    /// `advance` (drives `request_layout`, since banner height is layout-bound).
    banner_animating: bool,
    title_stage: Option<TitleStage>,
    last_time: Option<FrameTime>,
    // --- layout-cached geometry (local coordinates) ---
    top_inset: f64,
    /// Leading/trailing slot shifts from the window-control corners (zero when
    /// a corner has no height); set each layout pass.
    corner_shift: (f64, f64),
    /// Left/right window-inset padding the slots are laid inside (zero when a
    /// parent consumed it); set each layout pass.
    side_insets: (f64, f64),
    /// Whether the corner shift is applied (`AppBarView::corner_shift`).
    corner_shift_enabled: bool,
    total_size: Size,
    /// The bar's own height (inset + content, excluding any banner strip). The
    /// surface/shadow/elevation border paint to this, so the banner area below
    /// stays uncovered.
    bar_height: f64,
    title_pos: Point,
    subtitle_pos: Point,
    count_pos: Point,
    /// The title area's press target, whichever title the face shows.
    title_rect: Rect,
    /// The trailing mark's edge length; zero when it is absent or has no room.
    title_mark_edge: f64,
    /// Big-title origin + interpolated font size, large variant (local coords).
    big_title_pos: Point,
    big_title_size_px: f32,
    /// Meta-row origin + fade alpha, large variant (local coords).
    meta_pos: Point,
    meta_alpha: f32,
    /// The banner strip's box, in widget-local coordinates (height reflects the
    /// last-laid `banner_progress`).
    banner_rect: Rect,
    banner_text_pos: Point,
    /// The banner action's label origin and hit box (local coordinates).
    banner_action_pos: Point,
    banner_action_rect: Rect,
    /// The selection close button's hit box, in widget-local coordinates.
    close_rect: Rect,
    close_pressed: bool,
    close_captured: bool,
}

impl<State: 'static> View<State> for AppBarView<State> {
    type Element = AppBarWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> AppBarWidget {
        let interactive = face_views(self)
            .iter()
            .map(|v| frust::authoring::build_child(*v, ctx))
            .collect();
        let selection_present = self.selection.is_some();
        let large_present = self.large.is_some();
        let meta = self
            .large
            .as_ref()
            .map(|l| frust::authoring::build_child(&l.meta, ctx));
        let banner_present = self.banner.is_some();
        AppBarWidget {
            title: ShapedRun::new(self.title.clone()),
            title_text: self.title.clone(),
            subtitle: self.subtitle.as_ref().map(ShapedRun::new),
            subtitle_text: self.subtitle.clone(),
            count: ShapedRun::new(count_text(self.selection.as_ref().map_or(0, |s| s.count))),
            count_value: self.selection.as_ref().map_or(0, |s| s.count),
            interactive,
            has_leading: !selection_present && self.leading.is_some(),
            selection_present,
            on_close: self
                .selection
                .as_ref()
                .map(|s| frust::authoring::erase_callback(&s.on_close)),
            title_direction: self.title_direction,
            title_position: self.title_position,
            on_title_press: self.on_title_press.as_ref().map(erase_callback),
            title_semantics_label: self.title_semantics_label.clone(),
            title_mark: self.title_trailing.as_ref().map(TitleMark::new),
            title_pressed: false,
            title_captured: false,
            elevated_target: self.elevated,
            fill: self.fill,
            large_present,
            big_title: ShapedRun::new(
                self.large
                    .as_ref()
                    .map_or(String::new(), |l| l.big_title.clone()),
            ),
            big_title_text: self
                .large
                .as_ref()
                .map_or(String::new(), |l| l.big_title.clone()),
            meta,
            collapse_progress: self.collapse_progress,
            banner_present,
            banner_run: ShapedRun::new(
                self.banner
                    .as_ref()
                    .map_or(String::new(), |b| b.text.clone()),
            ),
            banner_text: self.banner.as_ref().map(|b| b.text.clone()),
            banner_variant: self
                .banner
                .as_ref()
                .map_or(BannerVariant::Warning, |b| b.variant),
            banner_action_run: self
                .live_banner_action()
                .map(|a| ShapedRun::new(a.label.clone())),
            banner_action_cb: self
                .live_banner_action()
                .map(|a| erase_callback(&a.on_press)),
            banner_action_pressed: false,
            banner_action_captured: false,
            elev_progress: if self.elevated { 1.0 } else { 0.0 },
            sel_progress: if selection_present { 1.0 } else { 0.0 },
            banner_progress: if banner_present { 1.0 } else { 0.0 },
            banner_animating: false,
            title_stage: None,
            last_time: None,
            top_inset: 0.0,
            corner_shift: (0.0, 0.0),
            side_insets: (0.0, 0.0),
            corner_shift_enabled: self.corner_shift,
            total_size: Size::ZERO,
            bar_height: 0.0,
            title_pos: Point::ZERO,
            subtitle_pos: Point::ZERO,
            count_pos: Point::ZERO,
            title_rect: Rect::ZERO,
            title_mark_edge: 0.0,
            big_title_pos: Point::ZERO,
            big_title_size_px: BIG_TITLE_SIZE_MAX,
            meta_pos: Point::ZERO,
            meta_alpha: 1.0,
            banner_rect: Rect::ZERO,
            banner_text_pos: Point::ZERO,
            banner_action_pos: Point::ZERO,
            banner_action_rect: Rect::ZERO,
            close_rect: Rect::ZERO,
            close_pressed: false,
            close_captured: false,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut AppBarWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        element.title_direction = self.title_direction;
        if prev.title_position != self.title_position {
            element.title_position = self.title_position;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }

        // Title change → stage a directional crossfade.
        if prev.title != self.title {
            element.title_stage = Some(TitleStage {
                old: ShapedRun::new(prev.title.clone()),
                driver: None,
                progress: 0.0,
            });
            element.title = ShapedRun::new(self.title.clone());
            element.title_text = self.title.clone();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }

        // Title button: the callback is refreshed every rebuild. Losing it, or
        // the title itself to the selection face, drops a press in flight.
        if prev.on_title_press.is_some() != self.on_title_press.is_some() {
            flags |= ChangeFlags::PAINT;
        }
        element.on_title_press = self.on_title_press.as_ref().map(erase_callback);
        if self.on_title_press.is_none() || self.selection.is_some() {
            element.title_pressed = false;
            element.title_captured = false;
        }
        if prev.title_semantics_label != self.title_semantics_label {
            element.title_semantics_label = self.title_semantics_label.clone();
            flags |= ChangeFlags::PAINT;
        }

        // Trailing mark: one icon swapped for another keeps the same box.
        match (&self.title_trailing, &element.title_mark) {
            (Some(next), Some(mark)) if mark.icon.same(next) => {}
            (Some(next), Some(_)) => {
                element.title_mark = Some(TitleMark::new(next));
                flags |= ChangeFlags::PAINT;
            }
            (None, None) => {}
            (next, _) => {
                element.title_mark = next.as_ref().map(TitleMark::new);
                flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
            }
        }

        // Subtitle reconcile.
        if prev.subtitle != self.subtitle {
            element.subtitle = self.subtitle.as_ref().map(ShapedRun::new);
            element.subtitle_text = self.subtitle.clone();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }

        // Selection count reconcile.
        let count = self.selection.as_ref().map_or(0, |s| s.count);
        if prev.selection.as_ref().map_or(0, |s| s.count) != count {
            element.count = ShapedRun::new(count_text(count));
            element.count_value = count;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }

        // Elevation target.
        if prev.elevated != self.elevated {
            element.elevated_target = self.elevated;
            flags |= ChangeFlags::PAINT;
        }

        if prev.fill != self.fill {
            element.fill = self.fill;
            flags |= ChangeFlags::PAINT;
        }

        if prev.corner_shift != self.corner_shift {
            element.corner_shift_enabled = self.corner_shift;
            flags |= ChangeFlags::LAYOUT;
        }

        // Face reconcile. A selection-presence toggle is a full face swap: tear
        // down the old face's children and build the new face's set (the two
        // faces are disjoint view sets, so positional reconciliation would
        // mismatch). Clear any in-flight close-button capture at the same time.
        let selection_present = self.selection.is_some();
        if prev.selection.is_some() != selection_present {
            for (view, pod) in face_views(prev)
                .into_iter()
                .zip(element.interactive.iter_mut())
            {
                frust::authoring::teardown_child(view, pod, ctx);
            }
            element.interactive = face_views(self)
                .iter()
                .map(|v| frust::authoring::build_child(*v, ctx))
                .collect();
            element.selection_present = selection_present;
            element.has_leading = !selection_present && self.leading.is_some();
            element.close_pressed = false;
            element.close_captured = false;
            element.on_close = self
                .selection
                .as_ref()
                .map(|s| frust::authoring::erase_callback(&s.on_close));
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        } else {
            // Same face: reconcile children in place, refresh the close adapter.
            let prev_views = face_views(prev);
            let next_views = face_views(self);
            flags |= frust::authoring::rebuild_children(
                &prev_views,
                &next_views,
                &mut element.interactive,
                ctx,
                |v: &&AnyView<State>| *v,
                |_| None,
            );
            if !selection_present && element.has_leading != self.leading.is_some() {
                element.has_leading = self.leading.is_some();
                flags |= ChangeFlags::LAYOUT;
            }
            element.on_close = self
                .selection
                .as_ref()
                .map(|s| frust::authoring::erase_callback(&s.on_close));
        }

        // Large variant reconcile. Collapse is input-driven — a progress
        // change relayouts via dirty flags (no internal animation controller),
        // so mark LAYOUT here rather than driving a paint-time timeline.
        element.collapse_progress = self.collapse_progress;
        if prev.collapse_progress != self.collapse_progress {
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        match (&prev.large, &self.large) {
            (Some(prev_l), Some(next_l)) => {
                if prev_l.big_title != next_l.big_title {
                    element.big_title = ShapedRun::new(next_l.big_title.clone());
                    element.big_title_text = next_l.big_title.clone();
                    flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
                }
                if let Some(pod) = element.meta.as_mut() {
                    flags |= frust::authoring::rebuild_child(&prev_l.meta, &next_l.meta, pod, ctx);
                }
            }
            (None, Some(next_l)) => {
                element.big_title = ShapedRun::new(next_l.big_title.clone());
                element.big_title_text = next_l.big_title.clone();
                element.meta = Some(frust::authoring::build_child(&next_l.meta, ctx));
                flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
            }
            (Some(prev_l), None) => {
                if let Some(pod) = element.meta.as_mut() {
                    frust::authoring::teardown_child(&prev_l.meta, pod, ctx);
                }
                element.meta = None;
                flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
            }
            (None, None) => {}
        }
        element.large_present = self.large.is_some();

        // Connection banner reconcile. A spec change (presence or
        // text/variant) restages the show/hide animation; banner height is
        // layout-bound, so its in-flight animation calls `request_layout` from
        // paint (see `AppBarWidget::advance`/`paint`). Clearing to `None` keeps
        // the last run/variant so the close animation fades the content out.
        if prev.banner != self.banner {
            element.banner_present = self.banner.is_some();
            if let Some(b) = &self.banner {
                element.banner_variant = b.variant;
                element.banner_text = Some(b.text.clone());
                element.banner_run = ShapedRun::new(b.text.clone());
            }
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }

        // Banner action: the label reshapes (and the banner text re-cuts) on a
        // change; the callback is refreshed every rebuild. Clearing the banner
        // keeps the last label for the close fade, but the action is inert.
        let prev_label = prev.live_banner_action().map(|a| a.label.as_str());
        match self.live_banner_action() {
            Some(a) => {
                if prev_label != Some(a.label.as_str()) || element.banner_action_run.is_none() {
                    element.banner_action_run = Some(ShapedRun::new(a.label.clone()));
                    flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
                }
            }
            None => {
                element.banner_action_pressed = false;
                element.banner_action_captured = false;
                if self.banner.is_some() && element.banner_action_run.is_some() {
                    element.banner_action_run = None;
                    flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
                }
            }
        }
        element.banner_action_cb = self
            .live_banner_action()
            .map(|a| erase_callback(&a.on_press));

        flags
    }

    fn teardown(&self, element: &mut AppBarWidget, ctx: &mut BuildCtx<'_>) {
        for (view, pod) in face_views(self)
            .into_iter()
            .zip(element.interactive.iter_mut())
        {
            frust::authoring::teardown_child(view, pod, ctx);
        }
        if let (Some(large), Some(pod)) = (&self.large, element.meta.as_mut()) {
            frust::authoring::teardown_child(&large.meta, pod, ctx);
        }
    }
}

/// Move `cur` linearly toward `target` by `dt / dur`, returning whether it is
/// still short of the target afterward. The elevation/selection morphs use this
/// (a reversible retarget the bounded `TransitionDriver` can't express); the
/// title crossfade uses a real driver instead.
fn step(cur: &mut f64, target: f64, dt: Duration, dur: Duration) -> bool {
    if (*cur - target).abs() < 1e-6 {
        *cur = target;
        return false;
    }
    let delta = dt.as_secs_f64() / dur.as_secs_f64();
    if *cur < target {
        *cur = (*cur + delta).min(target);
    } else {
        *cur = (*cur - delta).max(target);
    }
    (*cur - target).abs() >= 1e-6
}

impl AppBarWidget {
    /// Advance every animation to frame time `now`, returning whether any is
    /// still in flight (the caller requests another frame). Factored out of
    /// `paint` so the timelines are drivable with synthetic [`FrameTime`]s in a
    /// unit test (the toast/dialog `advance` precedent).
    fn advance(&mut self, now: FrameTime, reduce_motion: bool) -> bool {
        let dt = self
            .last_time
            .map(|t| now.saturating_sub(t))
            .unwrap_or(Duration::ZERO);
        self.last_time = Some(now);

        let mut animating = false;
        let elev_target = if self.elevated_target { 1.0 } else { 0.0 };
        let sel_target = if self.selection_present { 1.0 } else { 0.0 };
        let banner_target = if self.banner_present { 1.0 } else { 0.0 };
        if reduce_motion {
            self.elev_progress = elev_target;
            self.sel_progress = sel_target;
            self.banner_progress = banner_target;
            self.banner_animating = false;
        } else {
            animating |= step(&mut self.elev_progress, elev_target, dt, ELEVATION_DURATION);
            animating |= step(&mut self.sel_progress, sel_target, dt, SELECTION_DURATION);
            // The banner is height-animated (layout-bound): track its in-flight
            // state separately so `paint` can `request_layout` rather than a
            // plain `request_frame`. `BANNER_CURVE`'s spring overshoot is folded
            // into the eased height/fade at paint time, not the linear driver
            // here (the driver stays monotone so height never rewinds).
            self.banner_animating = step(
                &mut self.banner_progress,
                banner_target,
                dt,
                BANNER_DURATION,
            );
            animating |= self.banner_animating;
        }

        if let Some(stage) = &mut self.title_stage {
            let adv = stage
                .driver
                .get_or_insert_with(|| make_driver(title_timing(reduce_motion)).0)
                .advance(now);
            stage.progress = adv.value.clamp(0.0, 1.0);
            if adv.done {
                self.title_stage = None;
            } else {
                animating = true;
            }
        }
        animating
    }

    /// The `(new_dx, old_dx)` title-crossfade x-offsets for progress `p` under
    /// the widget's [`TitleDirection`]: the new run slides in, the old slides
    /// out the opposite way.
    fn title_shift(&self, p: f64) -> (f64, f64) {
        let sign = match self.title_direction {
            TitleDirection::Forward => 1.0,
            TitleDirection::Back => -1.0,
        };
        let new_dx = sign * (1.0 - p) * TITLE_SHIFT;
        let old_dx = -sign * p * TITLE_SHIFT;
        (new_dx, old_dx)
    }
}

impl Widget for AppBarWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Resolve every color and family to an owned value up front so the
        // immutable theme borrow ends before the `&mut ctx` child-layout calls
        // below.
        let theme = Theme::from_layout_ctx(ctx);
        let colors = resolve_colors(theme);
        let families = resolve_families(theme);
        let banner_style = banner_style(
            &families.banner,
            resolve_banner_colors(theme, self.banner_variant).2,
        );

        let width = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            0.0
        };
        let padding = ctx.window_insets().padding();
        let top_inset = padding.top;
        self.top_inset = top_inset;
        self.side_insets = (padding.left.max(0.0), padding.right.max(0.0));
        self.corner_shift = if self.corner_shift_enabled {
            let corners = ctx.window_insets().corner_insets;
            (
                if corners.top_left.height > 0.0 {
                    corners.top_left.width
                } else {
                    0.0
                },
                if corners.top_right.height > 0.0 {
                    corners.top_right.width
                } else {
                    0.0
                },
            )
        } else {
            (0.0, 0.0)
        };

        // The bar's own height, laid out either as the large scroll-collapse
        // variant or the compact three-zone bar. Selection mode
        // takes precedence over `large`.
        let large_active = self.large_present && !self.selection_present;
        let bar_height = if large_active {
            self.layout_large(ctx, &colors, &families, width, top_inset)
        } else {
            self.layout_compact(ctx, &colors, &families, width, top_inset)
        };
        self.bar_height = bar_height;

        // Connection banner strip beneath the bar. Its height tracks the
        // eased open/close progress — layout-bound, so paint requests relayout
        // while it animates.
        let banner_height = self.layout_banner(ctx, &banner_style, width, bar_height);

        let total = bc.constrain(Size::new(width, bar_height + banner_height));
        self.total_size = total;
        total
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.paint_impl(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        self.event_impl(ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.semantics_impl(ctx);
    }

    /// One Tab stop, on the title, while it is a button. The children keep
    /// their own stops.
    fn is_focusable(&self) -> bool {
        self.title_pressable()
    }

    frust::authoring::visit_children!(interactive, meta);
}

impl AppBarWidget {
    /// Slot edge shifts: side window inset plus corner shift, per side.
    fn slot_shift(&self) -> (f64, f64) {
        (
            self.side_insets.0 + self.corner_shift.0,
            self.side_insets.1 + self.corner_shift.1,
        )
    }

    /// Whether the title is a button on the current face.
    fn title_pressable(&self) -> bool {
        self.on_title_press.is_some() && !self.selection_present
    }

    /// Whether a child holds the live focus session. The bar's own focus (the
    /// title button's) is the bar holding focus while this is false.
    fn child_holds_focus(&self) -> bool {
        self.interactive
            .iter()
            .chain(self.meta.iter())
            .any(ChildPod::holds_live_focus)
    }

    /// Fire the title press.
    fn press_title(&mut self, ctx: &mut EventCtx) {
        if let Some(on_press) = &mut self.on_title_press {
            on_press(ctx);
        }
        ctx.request_redraw();
    }

    /// Settle the trailing mark's edge for a title of `font_size` in a
    /// `zone_w`-wide zone, returning the width the mark and its gap take from
    /// the title: zero with no mark, or no room for one.
    fn reserve_title_mark(&mut self, font_size: f32, zone_w: f64) -> f64 {
        let edge = TITLE_MARK_SIZE * f64::from(font_size / TITLE_SIZE);
        let taken = edge + TITLE_MARK_GAP;
        if self.title_mark.is_some() && taken <= zone_w {
            self.title_mark_edge = edge;
            taken
        } else {
            self.title_mark_edge = 0.0;
            0.0
        }
    }

    /// Lay out the compact three-zone bar, returning its total height
    /// (`top_inset + BAR_HEIGHT`). Unchanged from the original bar — factored
    /// out of `Widget::layout` so the large variant can slot in beside it.
    fn layout_compact(
        &mut self,
        ctx: &mut LayoutCtx,
        colors: &BarColors,
        families: &BarFamilies,
        width: f64,
        top_inset: f64,
    ) -> f64 {
        let content_top = top_inset;
        let icon_y = content_top + (BAR_HEIGHT - ICON_SIZE) / 2.0;
        let slot_bc = BoxConstraints::loose(Size::new(f64::INFINITY, BAR_HEIGHT));

        // Leading edge: the selection close button (owned) or the normal-face
        // leading child, whichever this face uses.
        let (shift_l, shift_r) = self.slot_shift();
        let lead_x = PAD_X + shift_l;
        let mut left = lead_x;
        let action_start;
        if self.selection_present {
            self.close_rect =
                Rect::from_origin_size(Point::new(lead_x, icon_y), Size::new(ICON_SIZE, ICON_SIZE));
            left = lead_x + ICON_SIZE + SLOT_GAP;
            action_start = 0;
        } else {
            self.close_rect = Rect::ZERO;
            if self.has_leading {
                let size = self.interactive[0].layout_child(ctx, &slot_bc);
                self.interactive[0].set_origin(Point::new(
                    left,
                    content_top + (BAR_HEIGHT - size.height) / 2.0,
                ));
                left += size.width + SLOT_GAP;
                action_start = 1;
            } else {
                action_start = 0;
            }
        }

        // Trailing actions, laid out right-to-left so the last lands flush
        // against the trailing edge (reading order preserved).
        let mut right = width - PAD_X - shift_r;
        for pod in self.interactive[action_start..].iter_mut().rev() {
            let size = pod.layout_child(ctx, &slot_bc);
            right -= size.width;
            pod.set_origin(Point::new(
                right,
                content_top + (BAR_HEIGHT - size.height) / 2.0,
            ));
            right -= SLOT_GAP;
        }

        // Title zone fills the middle; its runs are ellipsized to the
        // available width (`zone_w`) regardless of `title_position` — only
        // the horizontal anchor within the bar changes. `zone_x` (always
        // leading-aligned) anchors the selection face's count run; the
        // title/subtitle anchor is resolved separately below, since
        // selection mode ignores `title_position` (its own face — see
        // `Self::resolve_title_x`).
        let zone_x = left;
        let zone_w = (right - left).max(0.0);
        let title_style = title_style(&families.title, colors.title_ink);
        // A trailing mark takes its width out of the title's, which is then one
        // ellipsized line.
        let mark_w = self.reserve_title_mark(TITLE_SIZE, zone_w);
        let title_max = Some((zone_w - mark_w) as f32);
        let ellipsize = self.title_mark.is_some();
        let title_size = self
            .title
            .layout_hugged(ctx, &title_style, title_max, ellipsize);
        if let Some(stage) = &mut self.title_stage {
            stage
                .old
                .layout_hugged(ctx, &title_style, title_max, ellipsize);
        }
        let subtitle_style = subtitle_style(&families.subtitle, colors.subtitle_ink);
        let subtitle_size = self
            .subtitle
            .as_mut()
            .map(|s| s.layout_hugged(ctx, &subtitle_style, Some(zone_w as f32), false));
        self.count.layout(
            ctx,
            &count_style(&families.count, colors.accent),
            Some(zone_w as f32),
        );

        // Vertically center the title (+subtitle) stack inside the content
        // band; horizontally, resolve the shared title/subtitle anchor per
        // `title_position` — both share `title_x` (they move together).
        let run_width = (title_size.width + mark_w).max(subtitle_size.map_or(0.0, |s| s.width));
        let title_x = self.resolve_title_x(width, left, right, run_width);
        let stack_h = title_size.height + subtitle_size.map_or(0.0, |s| SUBTITLE_GAP + s.height);
        let title_y = content_top + (BAR_HEIGHT - stack_h) / 2.0;
        self.title_pos = Point::new(title_x, title_y);
        self.subtitle_pos = Point::new(title_x, title_y + title_size.height + SUBTITLE_GAP);
        // The slots end a gap short of the zone; with no slot the edge padding
        // is free too.
        let free_l = left - if self.has_leading { SLOT_GAP } else { PAD_X };
        let free_r = right
            + if self.interactive.len() > action_start {
                SLOT_GAP
            } else {
                PAD_X
            };
        self.title_rect = title_target(
            Rect::new(title_x, title_y, title_x + run_width, title_y + stack_h),
            Rect::new(free_l, content_top, free_r, content_top + BAR_HEIGHT),
        );
        let count_h = self.count.size().height;
        self.count_pos = Point::new(zone_x, content_top + (BAR_HEIGHT - count_h) / 2.0);

        top_inset + BAR_HEIGHT
    }

    /// Resolve the compact title (+subtitle) run's horizontal anchor per
    /// [`TitlePosition`], given the bar's own `width`, the free title zone's
    /// `left`/`right` edges (the leading/trailing slot boxes end/start
    /// there, including their gap), and `run_width` (the wider of the title
    /// and subtitle runs, already ellipsis-constrained to the free span).
    ///
    /// [`TitlePosition::Leading`] always returns `left` — byte-identical to
    /// the bar's original, only-ever layout.
    ///
    /// [`TitlePosition::Center`] optically centers the run over the bar's
    /// **safe span** `[side_left, width - side_right]` (the standard mobile
    /// convention, so `0..width` when the side insets are zero — not just the
    /// free span between the slots; the window-control corner shift does not
    /// move this centre). **Collision clamp:** if that safe-span-centered box
    /// (`[x, x + run_width]`) would overlap either slot's own box (i.e. `x < left` or `x + run_width > right`), the run
    /// instead centers within the free span `[left, right]` alone, so it
    /// never overlaps a leading/trailing slot regardless of how much either
    /// occupies.
    fn resolve_title_x(&self, width: f64, left: f64, right: f64, run_width: f64) -> f64 {
        match self.title_position {
            TitlePosition::Leading => left,
            TitlePosition::Center => {
                let (side_l, side_r) = self.side_insets;
                let safe_span = (width - side_l - side_r).max(0.0);
                let span_centered = side_l + (safe_span - run_width) / 2.0;
                if span_centered >= left && span_centered + run_width <= right {
                    span_centered
                } else {
                    let free_span = (right - left).max(0.0);
                    left + ((free_span - run_width) / 2.0).max(0.0)
                }
            }
        }
    }

    /// Lay out the large scroll-collapse variant, returning its total
    /// height. Geometry interpolates on `collapse_progress`: paddings `6→0` /
    /// `10→0`, big-title size `19→13`, big-title bottom padding `2→0`, meta-row
    /// height `20→0` + fade. Row 1 (leading + trailing actions) reuses the
    /// compact slot geometry; the compact title/subtitle/count are unused here.
    fn layout_large(
        &mut self,
        ctx: &mut LayoutCtx,
        colors: &BarColors,
        families: &BarFamilies,
        width: f64,
        top_inset: f64,
    ) -> f64 {
        let p = self.collapse_progress;
        let pad_top = LARGE_PAD_TOP * (1.0 - p);
        let pad_bottom = LARGE_PAD_BOTTOM * (1.0 - p);
        let row1_top = top_inset + pad_top;

        // Row 1: leading + trailing actions, laid within an ICON_SIZE band. The
        // big title (below) is the title zone, so row 1 carries no compact title.
        self.close_rect = Rect::ZERO;
        let slot_bc = BoxConstraints::loose(Size::new(f64::INFINITY, ICON_SIZE));
        let (shift_l, shift_r) = self.slot_shift();
        let action_start = if self.has_leading {
            let size = self.interactive[0].layout_child(ctx, &slot_bc);
            self.interactive[0].set_origin(Point::new(
                PAD_X + shift_l,
                row1_top + (ICON_SIZE - size.height) / 2.0,
            ));
            1
        } else {
            0
        };
        let mut right = width - PAD_X - shift_r;
        for pod in self.interactive[action_start..].iter_mut().rev() {
            let size = pod.layout_child(ctx, &slot_bc);
            right -= size.width;
            pod.set_origin(Point::new(
                right,
                row1_top + (ICON_SIZE - size.height) / 2.0,
            ));
            right -= SLOT_GAP;
        }
        let row1_bottom = row1_top + ICON_SIZE;

        // Big title (display font, interpolated size).
        let size_px = BIG_TITLE_SIZE_MAX - BIG_TITLE_SIZE_SPAN * p as f32;
        self.big_title_size_px = size_px;
        let (side_l, side_r) = self.side_insets;
        let bt_max_w = (width - 2.0 * BIG_TITLE_PAD_X - side_l - side_r).max(0.0);
        let mark_w = self.reserve_title_mark(size_px, bt_max_w);
        let bt_size = self.big_title.layout_hugged(
            ctx,
            &big_title_style(&families.big_title, size_px, colors.title_ink),
            Some((bt_max_w - mark_w) as f32),
            self.title_mark.is_some(),
        );
        let bt_top = row1_bottom + BIG_TITLE_PAD_TOP;
        self.big_title_pos = Point::new(side_l + BIG_TITLE_PAD_X, bt_top);
        let bt_pad_bottom = BIG_TITLE_PAD_BOTTOM * (1.0 - p);
        let bt_bottom = bt_top + bt_size.height + bt_pad_bottom;

        // Meta row: collapses `20→0` with a `1-progress` fade.
        self.meta_alpha = (1.0 - p) as f32;
        let meta_h = META_HEIGHT * (1.0 - p);
        self.meta_pos = Point::new(side_l + META_PAD_X, bt_bottom);
        if let Some(pod) = self.meta.as_mut() {
            let meta_bc = BoxConstraints::loose(Size::new(
                (width - 2.0 * META_PAD_X - side_l - side_r).max(0.0),
                META_HEIGHT,
            ));
            let msize = pod.layout_child(ctx, &meta_bc);
            pod.set_origin(Point::new(
                side_l + META_PAD_X,
                bt_bottom + (meta_h - msize.height).max(0.0) / 2.0,
            ));
        }

        let bar_height = bt_bottom + meta_h + pad_bottom;
        // Below row 1, so the target never reaches under a leading or action
        // slot.
        self.title_rect = title_target(
            Rect::from_origin_size(
                self.big_title_pos,
                Size::new(bt_size.width + mark_w, bt_size.height),
            ),
            Rect::new(side_l, row1_bottom, width - side_r, bar_height),
        );
        bar_height
    }

    /// Lay out the connection banner strip beneath the bar, returning its
    /// eased height (`0` when fully closed and absent). The strip's box and the
    /// centered text position are cached in local coordinates.
    fn layout_banner(
        &mut self,
        ctx: &mut LayoutCtx,
        style: &TextStyle,
        width: f64,
        bar_bottom: f64,
    ) -> f64 {
        if !self.banner_present && self.banner_progress <= 0.0 {
            self.banner_rect = Rect::ZERO;
            self.banner_action_rect = Rect::ZERO;
            return 0.0;
        }
        let eased = BANNER_CURVE.transform(self.banner_progress).max(0.0);
        let banner_h = BANNER_HEIGHT * eased;
        self.banner_rect =
            Rect::from_origin_size(Point::new(0.0, bar_bottom), Size::new(width, banner_h));
        let (side_l, side_r) = self.side_insets;
        let mut max_w = (width - 2.0 * BANNER_PAD_X - side_l - side_r).max(0.0);
        // A trailing action takes the strip's end; the text is cut to one
        // ellipsized line before it.
        let ellipsize = self.banner_action_run.is_some();
        if let Some(run) = self.banner_action_run.as_mut() {
            let action_style = style.clone().with_weight(FontWeight::MEDIUM);
            let asize = run.layout(ctx, &action_style, None);
            let right = width - side_r - BANNER_PAD_X;
            let x = (right - asize.width).max(side_l + BANNER_PAD_X);
            self.banner_action_pos = Point::new(x, bar_bottom + (banner_h - asize.height) / 2.0);
            self.banner_action_rect = Rect::new(
                (x - BANNER_ACTION_HIT_PAD).max(0.0),
                bar_bottom,
                (x + asize.width + BANNER_ACTION_HIT_PAD).min(width),
                bar_bottom + banner_h,
            );
            max_w = (x - BANNER_ACTION_GAP - side_l - BANNER_PAD_X).max(0.0);
        } else {
            self.banner_action_rect = Rect::ZERO;
        }
        let tsize = self
            .banner_run
            .layout_with(ctx, style, Some(max_w as f32), ellipsize);
        self.banner_text_pos = Point::new(
            side_l + BANNER_PAD_X,
            bar_bottom + (banner_h - tsize.height) / 2.0,
        );
        banner_h
    }

    fn paint_impl(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let reduce_motion = theme.map(|t| t.motion.reduce_motion).unwrap_or(false);
        let colors = resolve_colors(theme);
        // `banner_progress` is layout-bound (`layout_banner` reads it), so a
        // before/after comparison is what actually catches every case that
        // needs a relayout — `self.banner_animating` (set inside `advance`,
        // below) reports whether the hand-rolled `step()` helper was still
        // short of its target, which mirrors `AnimationController::advance`'s
        // own landing-frame gap: `step` reports "done" on the very call that
        // snaps `banner_progress` onto its target, so gating solely on it
        // would leave the last banner height `layout` ever saw a hair short
        // of rest.
        let banner_before = self.banner_progress;
        let animating = self.advance(ctx.frame_time(), reduce_motion);

        let banner_colors = resolve_banner_colors(theme, self.banner_variant);

        let origin = ctx.origin();
        let size = ctx.size();
        // The surface/shadow/elevation border paint to the bar's own height so
        // the banner strip below stays uncovered; `push_layer` bounds still use
        // the full size (they are only alpha-clip bounds).
        let bar_size = Size::new(size.width, self.bar_height);
        let large_active = self.large_present && !self.selection_present;
        let title_ring =
            self.title_pressable() && ctx.is_focused_for_ring() && !self.child_holds_focus();
        let title_radius = theme.map_or(TITLE_RADIUS, |t| t.shape.small);

        // Elevated drop shadow, beneath the surface fill so the surface covers
        // the shadow's near edge.
        if self.elev_progress > 0.0 {
            scene.draw_shadow(
                Point::new(origin.x, origin.y + SHADOW_Y),
                bar_size,
                0.0,
                SHADOW_BLUR,
                with_alpha(colors.shadow, SHADOW_ALPHA * self.elev_progress as f32),
            );
        }

        // Surface: fills the bar's extended height (running under the status
        // bar), plus the selection wash overlay.
        scene.fill_rect(origin, bar_size, self.fill.unwrap_or(colors.surface));
        if self.sel_progress > 0.0 {
            scene.fill_rect(
                origin,
                bar_size,
                with_alpha(colors.wash, SELECTION_WASH_ALPHA * self.sel_progress as f32),
            );
        }

        // Elevated bottom hairline border.
        if self.elev_progress > 0.0 {
            scene.fill_rect(
                Point::new(origin.x, origin.y + bar_size.height - 1.0),
                Size::new(bar_size.width, 1.0),
                with_alpha(colors.border, self.elev_progress as f32),
            );
        }

        if large_active {
            // Large variant: row-1 children (no selection morph fade), the
            // big display title, and the collapse-faded meta row.
            for pod in &mut self.interactive {
                pod.paint_child(ctx, scene);
            }
            self.paint_title_target(origin, &colors, title_radius, title_ring, scene);
            let big_title_at = Point::new(
                origin.x + self.big_title_pos.x,
                origin.y + self.big_title_pos.y,
            );
            self.paint_marked_run(&self.big_title, big_title_at, colors.title_ink, scene);
            if self.meta_alpha > 0.0
                && let Some(pod) = self.meta.as_mut()
            {
                let layered = self.meta_alpha < 1.0;
                if layered {
                    scene.push_layer(origin, size, self.meta_alpha);
                }
                pod.paint_child(ctx, scene);
                if layered {
                    scene.pop_layer();
                }
            }
        } else {
            // Compact face.
            // Interactive children (current face), faded by the morph progress.
            let child_alpha = if self.selection_present {
                self.sel_progress
            } else {
                1.0 - self.sel_progress
            } as f32;
            if child_alpha > 0.0 {
                let layered = child_alpha < 1.0;
                if layered {
                    scene.push_layer(origin, size, child_alpha);
                }
                for pod in &mut self.interactive {
                    pod.paint_child(ctx, scene);
                }
                if layered {
                    scene.pop_layer();
                }
            }

            // Selection close button (owned), fading in with the morph.
            if self.sel_progress > 0.0 {
                self.paint_close(origin, colors.accent, self.sel_progress as f32, scene);
            }

            // Normal title-zone content (title + subtitle), fading/sliding out
            // under the selection morph.
            let normal_alpha = (1.0 - self.sel_progress) as f32;
            if normal_alpha > 0.0 {
                let dy = -SELECTION_SHIFT * self.sel_progress;
                scene.push_transform(Affine::translate((0.0, dy)));
                let layered = normal_alpha < 1.0;
                if layered {
                    scene.push_layer(origin, size, normal_alpha);
                }
                self.paint_title_target(origin, &colors, title_radius, title_ring, scene);
                self.paint_title(origin, colors.title_ink, scene);
                if let Some(subtitle) = &self.subtitle {
                    subtitle.paint(
                        Point::new(
                            origin.x + self.subtitle_pos.x,
                            origin.y + self.subtitle_pos.y,
                        ),
                        scene,
                    );
                }
                if layered {
                    scene.pop_layer();
                }
                scene.pop_transform();
            }

            // Selection count content, fading/sliding in.
            if self.sel_progress > 0.0 {
                let dy = SELECTION_SHIFT * (1.0 - self.sel_progress);
                scene.push_transform(Affine::translate((0.0, dy)));
                let alpha = self.sel_progress as f32;
                let layered = alpha < 1.0;
                if layered {
                    scene.push_layer(origin, size, alpha);
                }
                self.count.paint(
                    Point::new(origin.x + self.count_pos.x, origin.y + self.count_pos.y),
                    scene,
                );
                if layered {
                    scene.pop_layer();
                }
                scene.pop_transform();
            }
        }

        // Connection banner strip beneath the bar.
        self.paint_banner(origin, banner_colors, scene);

        // The banner is height-animated (layout-bound): while it animates, ask
        // for a relayout (which implies another frame); otherwise a plain frame
        // request covers the paint-only elevation/selection/title timelines.
        // The before/after comparison also catches `step`'s landing frame
        // (see this function's opening comment) — a case `banner_animating`
        // alone reports `false` for.
        if self.banner_animating || self.banner_progress != banner_before {
            ctx.request_layout();
        } else if animating {
            ctx.request_frame();
        }
    }

    /// Paint the connection banner strip: a `variant`-tinted fill, a bottom
    /// hairline border, and the app-supplied text, all faded together by
    /// `banner_progress`. No-op when the strip is fully closed.
    fn paint_banner(
        &self,
        origin: Point,
        colors: (Color, Color, Color),
        scene: &mut dyn PaintScene,
    ) {
        let h = self.banner_rect.height();
        if h <= 0.0 {
            return;
        }
        let (bg, border, _ink) = colors;
        let alpha = self.banner_progress.clamp(0.0, 1.0) as f32;
        let bo = Point::new(
            origin.x + self.banner_rect.x0,
            origin.y + self.banner_rect.y0,
        );
        let bsize = Size::new(self.banner_rect.width(), h);
        let layered = alpha < 1.0;
        if layered {
            scene.push_layer(bo, bsize, alpha);
        }
        scene.fill_rect(bo, bsize, bg);
        scene.fill_rect(
            Point::new(bo.x, bo.y + h - 1.0),
            Size::new(bsize.width, 1.0),
            border,
        );
        self.banner_run.paint(
            Point::new(
                origin.x + self.banner_text_pos.x,
                origin.y + self.banner_text_pos.y,
            ),
            scene,
        );
        if let Some(run) = &self.banner_action_run {
            if self.banner_action_pressed {
                scene.fill_rect(
                    Point::new(
                        origin.x + self.banner_action_rect.x0,
                        origin.y + self.banner_action_rect.y0,
                    ),
                    Size::new(
                        self.banner_action_rect.width(),
                        self.banner_action_rect.height(),
                    ),
                    with_alpha(colors.2, BANNER_ACTION_PRESSED_ALPHA),
                );
            }
            run.paint(
                Point::new(
                    origin.x + self.banner_action_pos.x,
                    origin.y + self.banner_action_pos.y,
                ),
                scene,
            );
        }
        if layered {
            scene.pop_layer();
        }
    }

    fn event_impl(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // The banner action: a widget-owned press target, live only while a
        // banner carries it.
        if self.banner_action_cb.is_some()
            && let InputEvent::Pointer(p) = event
        {
            if self.banner_action_captured {
                let Some(phase) = held_phase(p) else {
                    return EventResult::Ignored;
                };
                match phase {
                    PointerPhase::Move => {
                        self.banner_action_pressed = self.banner_action_rect.contains(p.position);
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                    PointerPhase::Up => {
                        if self.banner_action_rect.contains(p.position)
                            && let Some(on_press) = &mut self.banner_action_cb
                        {
                            on_press(ctx);
                        }
                        self.banner_action_pressed = false;
                        self.banner_action_captured = false;
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                    PointerPhase::Cancel => {
                        self.banner_action_pressed = false;
                        self.banner_action_captured = false;
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                    PointerPhase::Down => {}
                }
            } else if p.phase == PointerPhase::Down
                && presses(p)
                && self.banner_action_rect.contains(p.position)
            {
                self.banner_action_pressed = true;
                self.banner_action_captured = true;
                ctx.capture_pointer();
                ctx.request_redraw();
                return EventResult::Handled;
            }
        }
        // The widget-owned selection close button takes precedence over the
        // child action pods (it occupies the leading slot in selection mode).
        if self.selection_present
            && let InputEvent::Pointer(p) = event
        {
            if self.close_captured {
                let Some(phase) = held_phase(p) else {
                    return EventResult::Ignored;
                };
                match phase {
                    PointerPhase::Move => {
                        self.close_pressed = self.close_rect.contains(p.position);
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                    PointerPhase::Up => {
                        if self.close_rect.contains(p.position)
                            && let Some(on_close) = &mut self.on_close
                        {
                            on_close(ctx);
                        }
                        self.close_pressed = false;
                        self.close_captured = false;
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                    PointerPhase::Cancel => {
                        // Cancel never touches state — clear the flags only.
                        self.close_pressed = false;
                        self.close_captured = false;
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                    PointerPhase::Down => {}
                }
            } else if p.phase == PointerPhase::Down
                && presses(p)
                && self.close_rect.contains(p.position)
            {
                self.close_pressed = true;
                self.close_captured = true;
                ctx.capture_pointer();
                ctx.request_redraw();
                return EventResult::Handled;
            }
        }
        // A press the title holds: every phase is its own until the press ends.
        if self.title_captured
            && let InputEvent::Pointer(p) = event
            && (p.phase != PointerPhase::Down || !presses(p))
        {
            let Some(phase) = held_phase(p) else {
                return EventResult::Ignored;
            };
            let inside = self.title_rect.contains(p.position);
            match phase {
                PointerPhase::Up => {
                    self.title_pressed = false;
                    self.title_captured = false;
                    if inside {
                        self.press_title(ctx);
                    }
                }
                PointerPhase::Cancel => {
                    self.title_pressed = false;
                    self.title_captured = false;
                }
                _ => self.title_pressed = inside,
            }
            ctx.request_redraw();
            return EventResult::Handled;
        }
        // Read before the children see the event: one may give focus up on it.
        let child_focused = self.child_holds_focus();
        // Row-1 / face children first, then the large variant's meta row (which
        // may itself hold interactive views).
        let result = frust::authoring::route_event(&mut self.interactive, ctx, event);
        if result == EventResult::Handled {
            return result;
        }
        if let Some(pod) = self.meta.as_mut() {
            let meta_result = frust::authoring::route_event_single(pod, ctx, event);
            if meta_result == EventResult::Handled {
                return meta_result;
            }
        }
        // What no child took may be the title's.
        if !self.title_pressable() {
            return result;
        }
        match event {
            InputEvent::Pointer(p)
                if p.phase == PointerPhase::Down
                    && presses(p)
                    && self.title_rect.contains(p.position) =>
            {
                // A mouse press takes focus; a touch tap leaves a focused field
                // its session.
                if ctx.pointer_id().source == PointerSource::Mouse {
                    ctx.request_focus();
                }
                self.title_pressed = true;
                self.title_captured = true;
                ctx.capture_pointer();
                ctx.request_redraw();
                EventResult::Handled
            }
            InputEvent::Key(key) if ctx.has_focus() && !child_focused && key.is_activation() => {
                self.press_title(ctx);
                EventResult::Handled
            }
            InputEvent::Semantics(routed)
                if routed.action == Action::Click
                    && ctx.semantics_slot() == Some(TITLE_SEMANTICS_SLOT) =>
            {
                self.press_title(ctx);
                EventResult::Handled
            }
            _ => result,
        }
    }

    fn semantics_impl(&self, ctx: &mut SemanticsCtx) {
        let label = if self.selection_present {
            count_text(self.count_value)
        } else if let Some(label) = &self.title_semantics_label {
            label.clone()
        } else if self.large_present {
            self.big_title_text.clone()
        } else {
            self.title_text.clone()
        };
        let selection_present = self.selection_present;
        let title_button = self.title_pressable().then_some(self.title_rect);
        let title_focused = ctx.has_focus() && !self.child_holds_focus();
        let has_leading = self.has_leading;
        let interactive = &self.interactive;
        let meta = self.meta.as_ref();
        let banner_text = self.banner_text.clone();
        let banner_present = self.banner_present;
        let banner_action = self
            .banner_action_cb
            .as_ref()
            .and(self.banner_action_run.as_ref())
            .map(|r| r.content.clone());
        let banner_action_rect = self.banner_action_rect;
        ctx.push_container(
            Role::TitleBar,
            |node| node.set_label(label.as_str()),
            |ctx| {
                // First, where the container's own label announces the title;
                // `TITLE_SEMANTICS_SLOT` relies on it.
                if let Some(r) = title_button {
                    let o = ctx.origin();
                    let id = ctx.push_node(Role::Button, |node| {
                        node.set_label(label.as_str());
                        node.add_action(Action::Click);
                        node.set_bounds(frust::accesskit::Rect {
                            x0: o.x + r.x0,
                            y0: o.y + r.y0,
                            x1: o.x + r.x1,
                            y1: o.y + r.y1,
                        });
                    });
                    if title_focused {
                        ctx.set_focused(id);
                    }
                }
                if selection_present {
                    // Leading close button (owned) first, then bulk actions.
                    ctx.push_node(Role::Button, |node| node.set_label("Cancel selection"));
                    for pod in interactive {
                        pod.semantics_child(ctx);
                    }
                } else {
                    if has_leading {
                        interactive[0].semantics_child(ctx);
                    }
                    for pod in &interactive[if has_leading { 1 } else { 0 }..] {
                        pod.semantics_child(ctx);
                    }
                    // The large variant's meta row joins the container's children.
                    if let Some(pod) = meta {
                        pod.semantics_child(ctx);
                    }
                }
                // The connection banner text joins the container's children while
                // shown.
                if banner_present && let Some(text) = &banner_text {
                    ctx.push_node(Role::Label, |node| node.set_label(text.as_str()));
                    if let Some(label) = &banner_action {
                        // Bounds on the hit box, so an accessibility Click
                        // taps the action and not the bar's centre.
                        let (o, r) = (ctx.origin(), banner_action_rect);
                        ctx.push_node(Role::Button, |node| {
                            node.set_label(label.as_str());
                            node.add_action(Action::Click);
                            node.set_bounds(frust::accesskit::Rect {
                                x0: o.x + r.x0,
                                y0: o.y + r.y0,
                                x1: o.x + r.x1,
                                y1: o.y + r.y1,
                            });
                        });
                    }
                }
            },
        );
    }
}

impl AppBarWidget {
    /// Paint the title zone's normal-face content: either the resting title run
    /// or the staged old/new crossfade pair, each with the trailing mark.
    fn paint_title(&self, origin: Point, ink: Color, scene: &mut dyn PaintScene) {
        let base = Point::new(origin.x + self.title_pos.x, origin.y + self.title_pos.y);
        match &self.title_stage {
            Some(stage) => {
                let p = stage.progress;
                let (new_dx, old_dx) = self.title_shift(p);
                let full = self.total_size;
                // Old run fades/slides out.
                scene.push_transform(Affine::translate((old_dx, 0.0)));
                scene.push_layer(origin, full, (1.0 - p) as f32);
                self.paint_marked_run(&stage.old, base, ink, scene);
                scene.pop_layer();
                scene.pop_transform();
                // New (resting) run fades/slides in.
                scene.push_transform(Affine::translate((new_dx, 0.0)));
                scene.push_layer(origin, full, p as f32);
                self.paint_marked_run(&self.title, base, ink, scene);
                scene.pop_layer();
                scene.pop_transform();
            }
            None => self.paint_marked_run(&self.title, base, ink, scene),
        }
    }

    /// Paint a title `run` at `at` with the trailing mark on its right, centred
    /// on the run's height. The run is laid out hugged, so its text ends at its
    /// width in either direction.
    fn paint_marked_run(&self, run: &ShapedRun, at: Point, ink: Color, scene: &mut dyn PaintScene) {
        run.paint(at, scene);
        if let Some(mark) = &self.title_mark
            && self.title_mark_edge > 0.0
        {
            let size = run.size();
            let edge = self.title_mark_edge;
            let mark_at = Point::new(
                at.x + size.width + TITLE_MARK_GAP,
                at.y + (size.height - edge) / 2.0,
            );
            mark.paint(mark_at, edge, ink, scene);
        }
    }

    /// Paint the title button's pressed wash and focus ring, beneath the title.
    fn paint_title_target(
        &self,
        origin: Point,
        colors: &BarColors,
        radius: f64,
        ring: bool,
        scene: &mut dyn PaintScene,
    ) {
        let rect = self.title_rect;
        let radius = radius.min(rect.height().min(rect.width()) / 2.0);
        if self.title_pressed {
            scene.fill_rounded_rect(
                origin + rect.origin().to_vec2(),
                rect.size(),
                radius,
                with_alpha(colors.title_ink, TITLE_PRESSED_ALPHA),
            );
        }
        if ring {
            let half = FOCUS_RING_W / 2.0;
            let outline =
                RoundedRect::from_rect(rect.inflate(-half, -half), (radius - half).max(0.0));
            scene.stroke_path(
                origin,
                &outline.to_path(PATH_TOLERANCE),
                FOCUS_RING_W,
                &Brush::Solid(colors.accent),
            );
        }
    }

    /// Paint the widget-owned selection `×`-close button as two diagonal strokes
    /// centered in [`close_rect`](Self::close_rect), tinted `accent` at `alpha`
    /// (platform-deterministic — no font-fallback dependency for the glyph).
    fn paint_close(&self, origin: Point, accent: Color, alpha: f32, scene: &mut dyn PaintScene) {
        // A 12px arm span centered in the 40px box.
        const ARM: f64 = 6.0;
        const STROKE_W: f64 = 1.5;
        let cx = origin.x + self.close_rect.center().x;
        let cy = origin.y + self.close_rect.center().y;
        let color = with_alpha(accent, alpha);
        let mut a = kurbo::BezPath::new();
        a.move_to((cx - ARM, cy - ARM));
        a.line_to((cx + ARM, cy + ARM));
        let mut b = kurbo::BezPath::new();
        b.move_to((cx + ARM, cy - ARM));
        b.line_to((cx - ARM, cy + ARM));
        scene.stroke_path(Point::ZERO, &a, STROKE_W, &Brush::Solid(color));
        scene.stroke_path(Point::ZERO, &b, STROKE_W, &Brush::Solid(color));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::authoring::text::TextContext;
    use frust::authoring::{BuildCtx, PointerButton, PointerEvent, WindowEdgeInsets, WindowInsets};
    use frust_core::RenderRoot;
    use frust_widgets::test_support::LocaleSlotGuard;
    use frust_widgets::test_support::leaf_any;
    use std::any::Any;
    use std::cell::Cell;

    /// Total shaping-cache lookups so far: unchanged while a cached layout is
    /// reused, advanced by every rebuild.
    fn lookups(tcx: &TextContext) -> u64 {
        let s = tcx.shape_cache_stats();
        s.shapes + s.line_breaks + s.hits
    }

    #[test]
    fn cached_layout_follows_the_app_locale_generation() {
        let _locale = LocaleSlotGuard::set(None);
        let mut tcx = TextContext::new();
        let mut run = ShapedRun::new("Title");
        let style = TextStyle::default();
        let width = Some(200.0);

        let pass = |run: &mut ShapedRun, style: &TextStyle, tcx: &mut TextContext| {
            let mut lctx = LayoutCtx::with_text_context(tcx as &mut dyn std::any::Any);
            run.layout(&mut lctx, style, width);
        };

        pass(&mut run, &style, &mut tcx);
        let built = lookups(&tcx);
        assert!(built > 0);

        // Same style, width and generation: the cached layout is reused.
        pass(&mut run, &style, &mut tcx);
        assert_eq!(lookups(&tcx), built);

        // A locale switch advances the generation: the next pass rebuilds.
        frust::authoring::text::set_default_locale(Some("ja"));
        pass(&mut run, &style, &mut tcx);
        let rebuilt = lookups(&tcx);
        assert!(rebuilt > built);

        // ...and is then cached again at the new generation.
        pass(&mut run, &style, &mut tcx);
        assert_eq!(lookups(&tcx), rebuilt);

        // An explicit-locale style does not follow the generation.
        let tagged = style.clone().with_locale(Some("de"));
        pass(&mut run, &tagged, &mut tcx);
        let tagged_built = lookups(&tcx);
        frust::authoring::text::set_default_locale(Some("ko"));
        pass(&mut run, &tagged, &mut tcx);
        assert_eq!(lookups(&tcx), tagged_built);
    }

    fn ft_ms(ms: f64) -> FrameTime {
        FrameTime::from_nanos((ms * 1_000_000.0) as u64)
    }

    fn build(view: &AppBarView<()>) -> AppBarWidget {
        let mut counter = 0u64;
        View::<()>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn rebuild(prev: &AppBarView<()>, next: &AppBarView<()>, w: &mut AppBarWidget) -> ChangeFlags {
        let mut counter = 0u64;
        View::<()>::rebuild(next, prev, w, &mut BuildCtx::new(&mut counter))
    }

    /// A layout pass with a real `TextContext` (the title/subtitle/count are
    /// shaped runs, which panic without one) and an optional theme.
    fn layout(w: &mut AppBarWidget, size: Size, theme: Option<&Theme>) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        w.layout(&mut lctx, &BoxConstraints::loose(size))
    }

    #[derive(Default)]
    struct Recorder {
        rects: Vec<(Point, Size, Color)>,
        shadows: usize,
        strokes: usize,
        glyph_runs: usize,
        transforms: usize,
        transform_pops: usize,
        layers: usize,
        layer_pops: usize,
    }
    impl PaintScene for Recorder {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.rects.push((o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn draw_shadow(&mut self, _o: Point, _s: Size, _r: f64, _b: f64, _c: Color) {
            self.shadows += 1;
        }
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, _brush: &Brush) {
            self.strokes += 1;
        }
        fn draw_glyph_run(&mut self, _run: frust::authoring::scene::GlyphRun) {
            self.glyph_runs += 1;
        }
        fn push_transform(&mut self, _t: Affine) {
            self.transforms += 1;
        }
        fn pop_transform(&mut self) {
            self.transform_pops += 1;
        }
        fn push_layer(&mut self, _o: Point, _s: Size, _a: f32) {
            self.layers += 1;
        }
        fn pop_layer(&mut self) {
            self.layer_pops += 1;
        }
    }

    fn paint(w: &mut AppBarWidget, now: FrameTime, theme: Option<&Theme>) -> (Recorder, bool) {
        let mut rec = Recorder::default();
        let size = w.total_size;
        let mut pctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        // The frame time is threaded via `RenderRoot::paint`; a bare `PaintCtx`
        // can't be seeded at an arbitrary time, so drive `advance` directly.
        let reduce = theme.map(|t| t.motion.reduce_motion).unwrap_or(false);
        let animating = w.advance(now, reduce);
        w.paint(&mut pctx, &mut rec);
        (rec, animating)
    }

    /// Like [`paint`] but also reports the `PaintCtx::needs_layout` flag the
    /// widget raised — the banner's layout-bound animation is asserted through
    /// this (a bare `advance` returns `needs_frame`, not `needs_layout`).
    fn paint_nl(
        w: &mut AppBarWidget,
        now: FrameTime,
        theme: Option<&Theme>,
    ) -> (Recorder, bool, bool) {
        let mut rec = Recorder::default();
        let size = w.total_size;
        let mut pctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        let reduce = theme.map(|t| t.motion.reduce_motion).unwrap_or(false);
        let animating = w.advance(now, reduce);
        w.paint(&mut pctx, &mut rec);
        (rec, animating, pctx.needs_layout())
    }

    // -- Top-inset consumption (Flutter parity) -----------------------------

    #[test]
    fn layout_consumes_top_inset_and_offsets_content_below_it() {
        fn logic(_: &mut ()) -> AppBarView<()> {
            app_bar("Home").leading(leaf_any(40.0, 40.0))
        }
        let mut root: RenderRoot<(), AppBarView<()>> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        root.set_insets(WindowInsets::new(
            WindowEdgeInsets::new(0.0, 24.0, 0.0, 0.0),
            WindowEdgeInsets::ZERO,
        ));
        let mut tcx = TextContext::new();
        let size = root.layout_with_text(Size::new(400.0, 200.0), &mut tcx as &mut dyn Any);
        // 52px bar + 24px top inset = 76px.
        assert_eq!(size.height, BAR_HEIGHT + 24.0);

        let id = root.root_id().expect("root built");
        let w = (root.tree().pod(id).expect("pod").widget() as &dyn Any)
            .downcast_ref::<AppBarWidget>()
            .expect("root is an AppBarWidget");
        assert_eq!(w.top_inset, 24.0);
        // The leading child and the title both sit below the 24px inset.
        assert!(
            w.interactive[0].origin().y >= 24.0,
            "leading below the inset"
        );
        assert!(w.title_pos.y >= 24.0, "title below the inset");
    }

    // -- Window-control corners (iPadOS 26+) ---------------------------------

    use frust::authoring::{CornerInset, CornerInsets};

    /// Lay `view` out through a `RenderRoot` under `insets`, returning the
    /// laid-out size and the root widget for inspection.
    fn laid_out_with_insets(
        view: AppBarView<()>,
        insets: WindowInsets,
        width: f64,
    ) -> (Size, RenderRoot<(), AppBarView<()>>) {
        let mut tcx = TextContext::new();
        laid_out_with_insets_in(view, insets, width, &mut tcx)
    }

    /// Like [`laid_out_with_insets`] but shaping through the caller's
    /// `TextContext`. A byte-identical comparison of two layouts must share one
    /// context: sibling tests in this binary register the Glyph faces
    /// process-wide, and a `TextContext` picks those fonts up only when it is
    /// constructed, so two contexts created on either side of that registration
    /// shape the title with different metrics (observed: title y 38.0 vs 34.55).
    fn laid_out_with_insets_in(
        view: AppBarView<()>,
        insets: WindowInsets,
        width: f64,
        tcx: &mut TextContext,
    ) -> (Size, RenderRoot<(), AppBarView<()>>) {
        let mut view = Some(view);
        let mut logic = move |_: &mut ()| view.take().expect("built once");
        let mut root: RenderRoot<(), AppBarView<()>> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        root.set_insets(insets);
        let size = root.layout_with_text(Size::new(width, 300.0), tcx as &mut dyn Any);
        (size, root)
    }

    fn root_bar(root: &RenderRoot<(), AppBarView<()>>) -> &AppBarWidget {
        let id = root.root_id().expect("root built");
        (root.tree().pod(id).expect("pod").widget() as &dyn Any)
            .downcast_ref::<AppBarWidget>()
            .expect("root is an AppBarWidget")
    }

    fn corners(tl: (f64, f64), tr: (f64, f64)) -> CornerInsets {
        CornerInsets::new(
            CornerInset::new(tl.0, tl.1),
            CornerInset::new(tr.0, tr.1),
            CornerInset::ZERO,
            CornerInset::ZERO,
        )
    }

    fn top_padding(top: f64) -> WindowEdgeInsets {
        WindowEdgeInsets::new(0.0, top, 0.0, 0.0)
    }

    #[test]
    fn corner_shift_moves_leading_and_trailing_slots_out_from_under_the_control() {
        let view: AppBarView<()> = app_bar("Home")
            .leading(leaf_any(40.0, 40.0))
            .actions(vec![leaf_any(40.0, 40.0), leaf_any(40.0, 40.0)]);
        let insets = WindowInsets::new(top_padding(0.0), WindowEdgeInsets::ZERO)
            .with_corner_insets(corners((44.0, 30.0), (52.0, 30.0)));
        let (size, root) = laid_out_with_insets(view, insets, 400.0);
        let w = root_bar(&root);
        assert_eq!(size.height, BAR_HEIGHT);
        assert_eq!(w.interactive[0].origin().x, PAD_X + 44.0);
        let last = w.interactive.last().expect("trailing action");
        let right_edge = last.origin().x + 40.0;
        assert_eq!(right_edge, 400.0 - PAD_X - 52.0);
    }

    fn side_padding(left: f64, right: f64) -> WindowEdgeInsets {
        WindowEdgeInsets::new(left, 0.0, right, 0.0)
    }

    /// Lay a bare widget out under `insets` (the helper `layout` lends none).
    fn layout_with_window_insets(w: &mut AppBarWidget, insets: WindowInsets, width: f64) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        lctx.with_window_insets(insets, |c| {
            w.layout(c, &BoxConstraints::loose(Size::new(width, 300.0)))
        })
    }

    #[test]
    fn left_side_insets_moves_slots_in_while_the_fill_spans_the_full_width() {
        let view: AppBarView<()> = app_bar("Home").leading(leaf_any(40.0, 40.0));
        let mut w = build(&view);
        let insets = WindowInsets::new(side_padding(84.0, 0.0), WindowEdgeInsets::ZERO);
        let size = layout_with_window_insets(&mut w, insets, 400.0);
        assert_eq!(size.width, 400.0);
        assert_eq!(w.interactive[0].origin().x, 84.0 + PAD_X);
        assert!(w.title_pos.x >= 84.0 + PAD_X + 40.0);
        let (rec, _) = paint(&mut w, FrameTime::default(), None);
        let (o, s, _) = rec.rects.first().expect("surface fill");
        assert_eq!((o.x, s.width), (0.0, 400.0));
    }

    #[test]
    fn right_side_insets_keeps_the_last_action_inside_the_safe_area() {
        let view: AppBarView<()> =
            app_bar("Home").actions(vec![leaf_any(40.0, 40.0), leaf_any(40.0, 40.0)]);
        let insets = WindowInsets::new(side_padding(0.0, 84.0), WindowEdgeInsets::ZERO);
        let (_, root) = laid_out_with_insets(view, insets, 400.0);
        let last = root_bar(&root).interactive.last().expect("action");
        assert!(last.origin().x + 40.0 <= 400.0 - 84.0);
        assert_eq!(last.origin().x + 40.0, 400.0 - 84.0 - PAD_X);
    }

    #[test]
    fn side_insets_and_corner_shift_add() {
        let view: AppBarView<()> = app_bar("Home").leading(leaf_any(40.0, 40.0));
        let insets = WindowInsets::new(side_padding(84.0, 0.0), WindowEdgeInsets::ZERO)
            .with_corner_insets(corners((44.0, 30.0), (0.0, 0.0)));
        let (_, root) = laid_out_with_insets(view, insets, 400.0);
        assert_eq!(
            root_bar(&root).interactive[0].origin().x,
            84.0 + PAD_X + 44.0
        );
    }

    #[test]
    fn sides_consumed_by_a_real_safe_area_leave_slots_at_full_width() {
        let bar: AppBarView<()> = app_bar("Home")
            .leading(leaf_any(40.0, 40.0))
            .actions(vec![leaf_any(40.0, 40.0)]);
        let mut view = Some(frust::safe_area(bar).top(false).bottom(false));
        let mut logic = move |_: &mut ()| view.take().expect("built once");
        let mut root: RenderRoot<(), frust_widgets::SafeAreaView<()>> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        root.set_insets(WindowInsets::new(
            side_padding(84.0, 84.0),
            WindowEdgeInsets::ZERO,
        ));
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 300.0), &mut tcx as &mut dyn Any);

        let area = root.root_id().expect("root built");
        let area_widget = root.tree().pod(area).expect("root pod").widget();
        // The safe area holds its child as an erased `Box<dyn Widget>`.
        let mut found = 0;
        area_widget.visit_children(&mut |pod| {
            let erased = (pod.widget() as &dyn Any)
                .downcast_ref::<Box<dyn Widget>>()
                .expect("the child is an erased widget");
            let w = (&**erased as &dyn Any)
                .downcast_ref::<AppBarWidget>()
                .expect("the safe area's child is the bar");
            found += 1;
            assert_eq!(pod.origin().x, 84.0, "the safe area padded the bar in");
            assert_eq!(w.side_insets, (0.0, 0.0), "and the bar read nothing more");
            assert_eq!(w.interactive[0].origin().x, PAD_X);
            let last = w.interactive.last().expect("action");
            assert_eq!(last.origin().x + 40.0, pod.size().width - PAD_X);
        });
        assert_eq!(found, 1);
    }

    #[test]
    fn sides_consumed_by_a_parent_leave_slots_at_full_width() {
        let view: AppBarView<()> = app_bar("Home")
            .leading(leaf_any(40.0, 40.0))
            .actions(vec![leaf_any(40.0, 40.0)]);
        let mut w = build(&view);
        let consumed = WindowInsets::new(side_padding(84.0, 84.0), WindowEdgeInsets::ZERO)
            .consuming(true, false, true, false);
        layout_with_window_insets(&mut w, consumed, 400.0);
        assert_eq!(w.interactive[0].origin().x, PAD_X);
        let last = w.interactive.last().expect("action");
        assert_eq!(last.origin().x + 40.0, 400.0 - PAD_X);
    }

    /// The side-inset cases: a strip on either side, and both sides at once.
    const SIDE_CASES: [(f64, f64); 3] = [(84.0, 0.0), (0.0, 84.0), (84.0, 84.0)];

    #[test]
    fn a_centered_title_centers_in_the_safe_span_under_a_side_inset() {
        for (left, right) in SIDE_CASES {
            let view: AppBarView<()> = app_bar("Hi").title_position(TitlePosition::Center);
            let mut w = build(&view);
            let insets = WindowInsets::new(side_padding(left, right), WindowEdgeInsets::ZERO);
            layout_with_window_insets(&mut w, insets, 400.0);
            let run = w.title.size().width;
            let gap_l = w.title_pos.x - left;
            let gap_r = (400.0 - right) - (w.title_pos.x + run);
            assert!(gap_l >= 0.0 && gap_r >= 0.0, "title inside the span");
            assert!(
                (gap_l - gap_r).abs() < 0.5,
                "left {left} right {right}: gaps {gap_l} vs {gap_r}"
            );
        }
    }

    #[test]
    fn the_slot_clamp_still_wins_under_a_side_inset() {
        // A leading child wide enough that the safe-span centre crosses it.
        let view: AppBarView<()> = app_bar("Hi")
            .title_position(TitlePosition::Center)
            .leading(leaf_any(260.0, 40.0));
        let mut w = build(&view);
        let insets = WindowInsets::new(side_padding(0.0, 84.0), WindowEdgeInsets::ZERO);
        layout_with_window_insets(&mut w, insets, 400.0);
        let left = PAD_X + 260.0 + SLOT_GAP;
        let right = 400.0 - 84.0 - PAD_X;
        let run = w.title.size().width;
        assert!(
            (400.0 - 84.0 - run) / 2.0 < left,
            "test setup: the span centre would collide"
        );
        let expected = left + (right - left - run).max(0.0) / 2.0;
        assert!((w.title_pos.x - expected).abs() < 0.5);
        assert!(w.title_pos.x >= left);
    }

    #[test]
    fn the_banner_text_stays_inside_the_side_insets_while_its_fill_spans_the_width() {
        let theme = crate::baseline();
        for (left, right) in SIDE_CASES {
            let prev = app_bar("terminal");
            let mut w = build(&prev);
            let next = app_bar("terminal")
                .banner(Some(banner_spec("connection lost", BannerVariant::Warning)));
            rebuild(&prev, &next, &mut w);
            w.banner_progress = 1.0;
            let insets = WindowInsets::new(side_padding(left, right), WindowEdgeInsets::ZERO);
            let mut tcx = TextContext::new();
            let mut lctx =
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(&theme as &dyn Any));
            lctx.with_window_insets(insets, |c| {
                w.layout(c, &BoxConstraints::loose(Size::new(400.0, 300.0)))
            });
            let x = w.banner_text_pos.x;
            let text_w = w.banner_run.size().width;
            assert!(x >= left, "banner text starts left of {left}");
            assert!(x + text_w <= 400.0 - right, "banner text crosses the right");
            assert_eq!(
                (w.banner_rect.x0, w.banner_rect.x1),
                (0.0, 400.0),
                "banner fill spans the full width"
            );
        }
    }

    #[test]
    fn the_large_variant_stays_inside_the_side_insets() {
        for (left, right) in SIDE_CASES {
            let view: AppBarView<()> = app_bar("host")
                .large(large_config("203.0.113.57", leaf_any(120.0, 12.0)))
                .leading(leaf_any(40.0, 40.0))
                .actions(vec![leaf_any(40.0, 40.0)]);
            let insets = WindowInsets::new(side_padding(left, right), WindowEdgeInsets::ZERO);
            let (_, root) = laid_out_with_insets(view, insets, 400.0);
            let w = root_bar(&root);
            let hi = 400.0 - right;
            let title_w = w.big_title.size().width;
            assert!(w.big_title_pos.x >= left, "big title starts left of {left}");
            assert!(w.big_title_pos.x + title_w <= hi, "big title crosses {hi}");
            let meta = w.meta.as_ref().expect("meta row");
            assert!(meta.origin().x >= left, "meta row starts left of {left}");
            assert!(meta.origin().x + meta.size().width <= hi);
        }
    }

    #[test]
    fn the_selection_face_stays_inside_the_side_insets() {
        for (left, right) in SIDE_CASES {
            let view: AppBarView<()> = app_bar("Home").selection(Some(
                selection_bar(3, |_| {}).actions(vec![leaf_any(40.0, 40.0)]),
            ));
            let insets = WindowInsets::new(side_padding(left, right), WindowEdgeInsets::ZERO);
            let (_, root) = laid_out_with_insets(view, insets, 400.0);
            let w = root_bar(&root);
            let hi = 400.0 - right;
            assert!(w.close_rect.x0 >= left, "close starts left of {left}");
            assert!(w.count_pos.x >= left, "count starts left of {left}");
            assert!(w.count_pos.x + w.count.size().width <= hi, "count crosses");
            let last = w.interactive.last().expect("bulk action");
            assert!(last.origin().x + last.size().width <= hi, "action crosses");
        }
    }

    #[test]
    fn corner_with_zero_height_shifts_nothing() {
        let view: AppBarView<()> = app_bar("Home").leading(leaf_any(40.0, 40.0));
        let insets = WindowInsets::new(top_padding(0.0), WindowEdgeInsets::ZERO)
            .with_corner_insets(corners((44.0, 0.0), (52.0, 0.0)));
        let (_, root) = laid_out_with_insets(view, insets, 400.0);
        assert_eq!(root_bar(&root).interactive[0].origin().x, PAD_X);
    }

    #[test]
    fn corner_shift_stacks_with_the_top_inset() {
        let view: AppBarView<()> = app_bar("Home").leading(leaf_any(40.0, 40.0));
        let insets = WindowInsets::new(top_padding(24.0), WindowEdgeInsets::ZERO)
            .with_corner_insets(corners((44.0, 30.0), (0.0, 0.0)));
        let (_, root) = laid_out_with_insets(view, insets, 400.0);
        let w = root_bar(&root);
        assert_eq!(w.interactive[0].origin().x, PAD_X + 44.0);
        assert!(w.interactive[0].origin().y >= 24.0);
    }

    #[test]
    fn corner_shift_moves_the_selection_close_button() {
        let view: AppBarView<()> = app_bar("Home").selection(Some(selection_bar(3, |_| {})));
        let insets = WindowInsets::new(top_padding(0.0), WindowEdgeInsets::ZERO)
            .with_corner_insets(corners((44.0, 30.0), (0.0, 0.0)));
        let (_, root) = laid_out_with_insets(view, insets, 400.0);
        assert_eq!(root_bar(&root).close_rect.x0, PAD_X + 44.0);
    }

    #[test]
    fn corner_shift_moves_the_large_variants_row_one() {
        let view: AppBarView<()> = app_bar("host")
            .large(large_config("203.0.113.57", leaf_any(120.0, 12.0)))
            .leading(leaf_any(40.0, 40.0));
        let insets = WindowInsets::new(top_padding(0.0), WindowEdgeInsets::ZERO)
            .with_corner_insets(corners((44.0, 30.0), (0.0, 0.0)));
        let (_, root) = laid_out_with_insets(view, insets, 400.0);
        assert_eq!(root_bar(&root).interactive[0].origin().x, PAD_X + 44.0);
    }

    #[test]
    fn centered_title_stays_centered_on_the_full_width_when_it_fits_beside_shifted_slots() {
        let view: AppBarView<()> = app_bar("Hi").title_position(TitlePosition::Center);
        let insets = WindowInsets::new(top_padding(0.0), WindowEdgeInsets::ZERO)
            .with_corner_insets(corners((44.0, 30.0), (44.0, 30.0)));
        let (_, root) = laid_out_with_insets(view, insets, 600.0);
        let w = root_bar(&root);
        let run_width = w.title.size().width;
        let expected = (600.0 - run_width) / 2.0;
        assert!(
            (w.title_pos.x - expected).abs() < 0.5,
            "expected {expected}, got {}",
            w.title_pos.x
        );
    }

    #[test]
    fn zero_corners_are_byte_identical_to_todays_layout() {
        let build_view = || -> AppBarView<()> {
            app_bar("Home")
                .subtitle("sub")
                .leading(leaf_any(40.0, 40.0))
                .actions(vec![leaf_any(40.0, 40.0), leaf_any(30.0, 30.0)])
        };
        let plain = WindowInsets::new(top_padding(24.0), WindowEdgeInsets::ZERO);
        let zeroed = plain.with_corner_insets(CornerInsets::ZERO);
        let mut tcx = TextContext::new();
        let (sa, ra) = laid_out_with_insets_in(build_view(), plain, 400.0, &mut tcx);
        let (sb, rb) = laid_out_with_insets_in(build_view(), zeroed, 400.0, &mut tcx);
        let (a, b) = (root_bar(&ra), root_bar(&rb));
        assert_eq!(sa, sb);
        assert_eq!(a.interactive.len(), b.interactive.len());
        for (pa, pb) in a.interactive.iter().zip(b.interactive.iter()) {
            assert_eq!(pa.origin(), pb.origin());
            assert_eq!(pa.size(), pb.size());
        }
        assert_eq!(a.close_rect, b.close_rect);
        assert_eq!(a.title_pos, b.title_pos);
    }

    #[test]
    fn corner_shift_opt_out_is_byte_identical_with_nonzero_corners() {
        let build_view = |shift: bool| -> AppBarView<()> {
            app_bar("Home")
                .subtitle("sub")
                .corner_shift(shift)
                .leading(leaf_any(40.0, 40.0))
                .actions(vec![leaf_any(40.0, 40.0), leaf_any(30.0, 30.0)])
        };
        let plain = WindowInsets::new(top_padding(24.0), WindowEdgeInsets::ZERO);
        let cornered = plain.with_corner_insets(corners((44.0, 30.0), (52.0, 30.0)));
        let mut tcx = TextContext::new();
        let (sa, ra) = laid_out_with_insets_in(build_view(true), plain, 400.0, &mut tcx);
        let (sb, rb) = laid_out_with_insets_in(build_view(false), cornered, 400.0, &mut tcx);
        let (a, b) = (root_bar(&ra), root_bar(&rb));
        assert_eq!(sa, sb);
        assert_eq!(a.interactive.len(), b.interactive.len());
        for (pa, pb) in a.interactive.iter().zip(b.interactive.iter()) {
            assert_eq!(pa.origin(), pb.origin());
            assert_eq!(pa.size(), pb.size());
        }
        assert_eq!(a.close_rect, b.close_rect);
        assert_eq!(a.title_pos, b.title_pos);
    }

    #[test]
    fn corner_shift_defaults_on() {
        let view: AppBarView<()> = app_bar("Home").leading(leaf_any(40.0, 40.0));
        let insets = WindowInsets::new(top_padding(0.0), WindowEdgeInsets::ZERO)
            .with_corner_insets(corners((44.0, 30.0), (52.0, 30.0)));
        let (_, root) = laid_out_with_insets(view, insets, 400.0);
        let w = root_bar(&root);
        assert!(w.corner_shift_enabled);
        assert_eq!(w.interactive[0].origin().x, PAD_X + 44.0);
    }

    #[test]
    fn corner_shift_prop_change_marks_layout() {
        let prev = app_bar("Home");
        let mut w = build(&prev);
        assert!(w.corner_shift_enabled);
        let next = app_bar("Home").corner_shift(false);
        let flags = rebuild(&prev, &next, &mut w);
        assert!(!w.corner_shift_enabled);
        assert!(flags.contains(ChangeFlags::LAYOUT));
    }

    // -- Title crossfade staging ---------------------------------------------

    #[test]
    fn title_change_stages_a_crossfade_and_requests_frames_while_animating() {
        let prev = app_bar("Sessions");
        let mut w = build(&prev);
        layout(&mut w, Size::new(360.0, 100.0), None);

        let next = app_bar("Settings");
        let flags = rebuild(&prev, &next, &mut w);
        assert!(flags.needs_layout());
        assert!(w.title_stage.is_some(), "a title change stages a crossfade");
        assert_eq!(w.title_text, "Settings");
        layout(&mut w, Size::new(360.0, 100.0), None);

        // Seed the driver clock: still staging, another frame requested.
        let (_, animating0) = paint(&mut w, ft_ms(0.0), None);
        assert!(animating0);
        assert!(w.title_stage.is_some());

        // Past the 220ms crossfade: staging clears.
        let (_, animating1) = paint(&mut w, ft_ms(400.0), None);
        assert!(!animating1);
        assert!(w.title_stage.is_none(), "the crossfade settled");
    }

    #[test]
    fn title_direction_flips_the_crossfade_shift_sign() {
        let mut fwd = build(&app_bar("A"));
        fwd.title_direction = TitleDirection::Forward;
        let (fwd_new, fwd_old) = fwd.title_shift(0.0);
        // Forward: the new run enters from the right (+), old exits left (0 at p=0).
        assert!(fwd_new > 0.0);
        assert!(fwd_old.abs() < 1e-9);

        let mut back = build(&app_bar("A"));
        back.title_direction = TitleDirection::Back;
        let (back_new, _) = back.title_shift(0.0);
        assert!(back_new < 0.0, "back-nav enters from the left");
    }

    // -- Title position (leading default / center + collision clamp) --------

    #[test]
    fn title_position_defaults_to_leading_and_is_byte_identical_to_todays_layout() {
        let view: AppBarView<()> = app_bar("Sessions");
        assert_eq!(view.title_position, TitlePosition::Leading);
        let mut w = build(&view);
        layout(&mut w, Size::new(360.0, 100.0), None);
        // No leading child: the pre-`title_position` bar always put the
        // title flush against the leading edge (`left == PAD_X`) — pinned
        // here unchanged.
        assert_eq!(w.title_pos.x, PAD_X);
    }

    #[test]
    fn title_position_center_optically_centers_over_the_full_bar_width_when_it_fits() {
        // A leading child narrow enough that a full-width-centered title
        // still clears both slot boxes — Center should center over the
        // bar's full width, not just the free span between the slots (which
        // would land at a different x here, since the leading slot isn't
        // symmetric with the trailing edge).
        let view: AppBarView<()> = app_bar("Hi")
            .title_position(TitlePosition::Center)
            .leading(leaf_any(40.0, 40.0));
        let mut w = build(&view);
        layout(&mut w, Size::new(400.0, 100.0), None);

        let left = PAD_X + 40.0 + SLOT_GAP;
        let right = 400.0 - PAD_X;
        let run_width = w.title.size().width;
        let full_width_centered = (400.0 - run_width) / 2.0;
        assert!(
            full_width_centered >= left && full_width_centered + run_width <= right,
            "test setup: the centered title must not collide with either slot"
        );
        assert!(
            (w.title_pos.x - full_width_centered).abs() < 0.5,
            "expected {full_width_centered}, got {}",
            w.title_pos.x
        );
    }

    #[test]
    fn title_position_center_clamps_to_the_free_span_on_collision() {
        // A wide leading child pushes the free span far enough right that
        // centering over the bar's full width would land inside the
        // leading slot's own box — the clamp falls back to centering within
        // the free span between the slots instead.
        let view: AppBarView<()> = app_bar("Hi")
            .title_position(TitlePosition::Center)
            .leading(leaf_any(320.0, 40.0));
        let mut w = build(&view);
        layout(&mut w, Size::new(400.0, 100.0), None);

        let left = PAD_X + 320.0 + SLOT_GAP;
        let right = 400.0 - PAD_X;
        let run_width = w.title.size().width;
        let full_width_centered = (400.0 - run_width) / 2.0;
        assert!(
            full_width_centered < left,
            "test setup: an uncollided center would defeat the clamp assertion"
        );
        let expected = left + ((right - left - run_width).max(0.0)) / 2.0;
        assert!(
            (w.title_pos.x - expected).abs() < 0.5,
            "expected {expected}, got {}",
            w.title_pos.x
        );
        assert!(
            w.title_pos.x >= left,
            "the clamped title never overlaps the leading slot"
        );
    }

    #[test]
    fn title_position_center_crossfade_still_stages_both_runs() {
        let prev = app_bar("Sessions").title_position(TitlePosition::Center);
        let mut w = build(&prev);
        layout(&mut w, Size::new(360.0, 100.0), None);

        let next = app_bar("Settings").title_position(TitlePosition::Center);
        let flags = rebuild(&prev, &next, &mut w);
        assert!(flags.needs_layout());
        assert!(
            w.title_stage.is_some(),
            "a title change still stages a crossfade under Center"
        );
        layout(&mut w, Size::new(360.0, 100.0), None);

        // Seed the driver clock: still staging, another frame requested.
        let (_, animating0) = paint(&mut w, ft_ms(0.0), None);
        assert!(animating0);
        assert!(w.title_stage.is_some());

        // Past the 220ms crossfade: staging clears, same as under Leading.
        let (_, animating1) = paint(&mut w, ft_ms(400.0), None);
        assert!(!animating1);
        assert!(
            w.title_stage.is_none(),
            "the crossfade settled under Center too"
        );
    }

    // -- Selection mode morph + close ----------------------------------------

    #[test]
    fn selection_swaps_the_face_and_close_fires_on_up_inside_only() {
        let prev: AppBarView<()> = app_bar("Tokens").actions(vec![leaf_any(24.0, 24.0)]);
        let mut w = build(&prev);
        assert!(!w.selection_present);
        assert_eq!(w.interactive.len(), 1, "normal face: one action");

        // The close callback bumps a captured counter (State stays `()`), so the
        // controlled-component contract is visible without a typed state.
        let closes = Rc::new(Cell::new(0u32));
        let c = closes.clone();
        let next: AppBarView<()> = app_bar("Tokens").selection(Some(
            selection_bar(3, move |_: &mut ()| c.set(c.get() + 1))
                .actions(vec![leaf_any(24.0, 24.0), leaf_any(24.0, 24.0)]),
        ));
        let flags = rebuild(&prev, &next, &mut w);
        assert!(flags.needs_layout());
        assert!(w.selection_present, "selection face active");
        assert_eq!(w.count_value, 3);
        assert_eq!(w.interactive.len(), 2, "selection face: two bulk actions");

        // Lay out so the close_rect is populated.
        layout(&mut w, Size::new(360.0, 100.0), None);
        assert!(w.close_rect.width() > 0.0, "close button laid out");

        let (cx, cy) = (w.close_rect.center().x, w.close_rect.center().y);
        let ev = |phase, x, y| {
            InputEvent::Pointer(PointerEvent {
                phase,
                position: Point::new(x, y),
                button: PointerButton::Primary,
            })
        };

        // Down inside, up outside: no fire (up must land inside).
        {
            let mut dummy = ();
            let state: &mut dyn Any = &mut dummy;
            let mut ctx = EventCtx::new(state, Point::ZERO, w.total_size);
            w.event(&mut ctx, &ev(PointerPhase::Down, cx, cy));
            w.event(&mut ctx, &ev(PointerPhase::Up, 300.0, 20.0));
        }
        assert_eq!(closes.get(), 0, "up outside the close box does not fire");

        // Down + up inside: fires once.
        {
            let mut dummy = ();
            let state: &mut dyn Any = &mut dummy;
            let mut ctx = EventCtx::new(state, Point::ZERO, w.total_size);
            w.event(&mut ctx, &ev(PointerPhase::Down, cx, cy));
            w.event(&mut ctx, &ev(PointerPhase::Up, cx, cy));
        }
        assert_eq!(closes.get(), 1, "up-inside fires on_close exactly once");
    }

    #[test]
    fn selection_tint_animates_in_and_count_reads_n_selected() {
        let prev = app_bar("Tokens");
        let mut w = build(&prev);
        let next = app_bar("Tokens").selection(Some(selection_bar(5, |_: &mut ()| {})));
        rebuild(&prev, &next, &mut w);
        assert_eq!(w.count.content, "5 selected");
        layout(&mut w, Size::new(360.0, 100.0), None);

        // Seeded start: no wash yet (progress 0). It rises across frames.
        paint(&mut w, ft_ms(0.0), None);
        assert!(w.sel_progress < 1.0);
        paint(&mut w, ft_ms(400.0), None);
        assert!(
            (w.sel_progress - 1.0).abs() < 1e-6,
            "morph settles fully in"
        );
    }

    // -- Elevation animation + reduce_motion ----------------------------------

    #[test]
    fn elevation_animates_border_and_shadow_over_time() {
        let prev = app_bar("Home");
        let mut w = build(&prev);
        assert_eq!(w.elev_progress, 0.0);
        let next = app_bar("Home").elevated(true);
        rebuild(&prev, &next, &mut w);
        assert!(w.elevated_target);
        layout(&mut w, Size::new(360.0, 100.0), None);

        // Seed the clock: progress still ~0, no shadow yet, animation in flight.
        let (rec0, animating0) = paint(&mut w, ft_ms(0.0), None);
        assert!(animating0);
        assert_eq!(rec0.shadows, 0, "no shadow at progress 0");

        // Past the 250ms elevation: fully elevated, shadow + border drawn.
        let (rec1, _) = paint(&mut w, ft_ms(500.0), None);
        assert!((w.elev_progress - 1.0).abs() < 1e-6);
        assert_eq!(rec1.shadows, 1, "elevated shadow drawn");
    }

    #[test]
    fn reduce_motion_collapses_the_elevation_animation() {
        let mut theme = crate::baseline();
        theme.motion.reduce_motion = true;
        let prev = app_bar("Home");
        let mut w = build(&prev);
        let next = app_bar("Home").elevated(true);
        rebuild(&prev, &next, &mut w);
        layout(&mut w, Size::new(360.0, 100.0), Some(&theme));
        // One paint snaps straight to fully elevated under reduce_motion.
        let (rec, animating) = paint(&mut w, ft_ms(0.0), Some(&theme));
        assert!(!animating, "reduce_motion snaps, no follow-up frame");
        assert!((w.elev_progress - 1.0).abs() < 1e-6);
        assert_eq!(rec.shadows, 1);
    }

    // -- Themed color resolution -------------------------------------------

    #[test]
    fn glyph_dark_and_light_resolve_surface_and_accent() {
        let dark = crate::baseline();
        let light = dark.clone().with_brightness(frust::Brightness::Light);
        for theme in [&dark, &light] {
            let c = resolve_colors(Some(theme));
            assert_eq!(c.surface, theme.scheme().surface_container);
            assert_eq!(c.title_ink, theme.scheme().on_surface);
            assert_eq!(c.accent, theme.scheme().primary);
            assert_eq!(c.wash, theme.scheme().primary_container);
        }
        // Accent-role split: primary (ink) and primary_container (fill) differ
        // in Glyph light mode.
        let lc = resolve_colors(Some(&light));
        assert_ne!(lc.accent, lc.wash, "accent ink != container fill in light");
    }

    #[test]
    fn unthemed_paint_uses_fallback_surface() {
        let mut w = build(&app_bar("Home"));
        layout(&mut w, Size::new(300.0, 100.0), None);
        let (rec, _) = paint(&mut w, ft_ms(0.0), None);
        assert_eq!(
            rec.rects[0].2, FALLBACK_SURFACE,
            "surface fill is the fallback"
        );
    }

    // -- Base fill override ------------------------------------------------

    /// A fill no Glyph role or fallback constant uses.
    const CUSTOM_FILL: Color = Color::from_rgb8(0x12, 0x34, 0x56);

    /// Lay `view` out under a 47 px status bar and paint it, returning the
    /// widget and what it recorded.
    fn painted_under_status_bar(
        view: &AppBarView<()>,
        theme: Option<&Theme>,
    ) -> (AppBarWidget, Recorder) {
        let mut w = build(view);
        let insets = WindowInsets::new(top_padding(47.0), WindowEdgeInsets::ZERO);
        layout_with_window_insets(&mut w, insets, 360.0);
        let (rec, _) = paint(&mut w, ft_ms(0.0), theme);
        (w, rec)
    }

    #[test]
    fn a_fill_paints_the_bar_and_its_status_bar_inset_themed_and_unthemed() {
        let theme = crate::baseline();
        for theme in [Some(&theme), None] {
            let view = app_bar("Home").fill(CUSTOM_FILL);
            let (w, rec) = painted_under_status_bar(&view, theme);
            let (origin, size, color) = rec.rects[0];
            assert_eq!(color, CUSTOM_FILL);
            // One rect from the window's top edge covers the inset and the bar.
            assert_eq!(origin, Point::ZERO);
            assert_eq!(size, Size::new(360.0, w.bar_height));
            assert!(w.bar_height > 47.0);
            assert_eq!(rec.rects.len(), 1, "no other base fill");
        }
    }

    #[test]
    fn without_a_fill_the_base_is_the_default_surface() {
        let theme = crate::baseline();
        let (_, rec) = painted_under_status_bar(&app_bar("Home"), Some(&theme));
        assert_eq!(rec.rects[0].2, theme.scheme().surface_container);
        let (_, rec) = painted_under_status_bar(&app_bar("Home"), None);
        assert_eq!(rec.rects[0].2, FALLBACK_SURFACE);
    }

    #[test]
    fn the_selection_wash_composites_over_a_fill() {
        let theme = crate::baseline();
        let view = app_bar("Home")
            .fill(CUSTOM_FILL)
            .selection(Some(selection_bar(2, |_: &mut ()| {})));
        let (_, rec) = painted_under_status_bar(&view, Some(&theme));
        assert_eq!(rec.rects[0].2, CUSTOM_FILL);
        assert_eq!(
            rec.rects[1].2,
            with_alpha(theme.scheme().primary_container, SELECTION_WASH_ALPHA),
            "the wash is painted over the fill"
        );
        assert_eq!(rec.rects[1].1, rec.rects[0].1);
    }

    #[test]
    fn a_fill_leaves_the_banner_tint_unchanged() {
        let theme = crate::baseline();
        let plain = app_bar("Home").banner(Some(banner_spec("lost", BannerVariant::Warning)));
        let filled = app_bar("Home")
            .fill(CUSTOM_FILL)
            .banner(Some(banner_spec("lost", BannerVariant::Warning)));
        let (_, plain) = painted_under_status_bar(&plain, Some(&theme));
        let (_, filled) = painted_under_status_bar(&filled, Some(&theme));
        assert_eq!(filled.rects[0].2, CUSTOM_FILL);
        // Everything above the base: the banner's tint and hairline.
        assert!(plain.rects.len() > 1);
        assert_eq!(filled.rects[1..], plain.rects[1..]);
    }

    #[test]
    fn a_rebuild_changing_only_the_fill_repaints_without_a_relayout() {
        let prev = app_bar("Home");
        let mut w = build(&prev);
        layout(&mut w, Size::new(360.0, 100.0), None);

        let next = app_bar("Home").fill(CUSTOM_FILL);
        let flags = rebuild(&prev, &next, &mut w);
        assert!(flags.needs_paint());
        assert!(!flags.needs_layout());
        let (rec, _) = paint(&mut w, ft_ms(0.0), None);
        assert_eq!(rec.rects[0].2, CUSTOM_FILL);

        // Dropping it restores the default surface.
        let flags = rebuild(&next, &prev, &mut w);
        assert!(flags.needs_paint());
        assert!(!flags.needs_layout());
        let (rec, _) = paint(&mut w, ft_ms(16.0), None);
        assert_eq!(rec.rects[0].2, FALLBACK_SURFACE);
    }

    // -- Semantics -------------------------------------------------------------

    #[test]
    fn semantics_is_a_titlebar_labelled_with_the_title_and_ordered_children() {
        fn logic(_: &mut ()) -> AppBarView<()> {
            app_bar("Inbox")
                .leading(leaf_any(40.0, 40.0))
                .actions(vec![leaf_any(24.0, 24.0)])
        }
        let mut root: RenderRoot<(), AppBarView<()>> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(360.0, 60.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TitleBar)
            .expect("a TitleBar container node");
        assert_eq!(node.label(), Some("Inbox"));
        // The leading/action pods are forwarded via `semantics_child` in
        // leading→actions order (the test-fixture leaves emit no node of their
        // own, so only the container itself is asserted here).
    }

    #[test]
    fn selection_semantics_labels_the_count_and_lists_the_close_button() {
        fn logic(_: &mut ()) -> AppBarView<()> {
            app_bar("Tokens").selection(Some(
                selection_bar(2, |_: &mut ()| {}).actions(vec![leaf_any(24.0, 24.0)]),
            ))
        }
        let mut root: RenderRoot<(), AppBarView<()>> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(360.0, 60.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TitleBar)
            .expect("a TitleBar container node");
        assert_eq!(node.label(), Some("2 selected"));
        // The owned close button contributes a Button node (the bulk-action
        // leaf emits none of its own).
        assert_eq!(node.children().len(), 1, "the close Button node");
        assert!(
            update.nodes.iter().any(|(_, n)| n.role() == Role::Button),
            "the close button contributes a Button node"
        );
    }

    // -- Large scroll-collapse variant ---------------------------------------

    fn large_view(progress: f64) -> AppBarView<()> {
        app_bar("host")
            .large(large_config("203.0.113.57", leaf_any(120.0, 12.0)))
            .collapse_progress(progress)
    }

    #[test]
    fn large_collapse_interpolates_height_and_title_size_to_match_the_html_states() {
        // Expanded (progress 0): 19px big title, full-opacity meta, tall bar.
        let v0 = large_view(0.0);
        let mut w = build(&v0);
        assert!(w.large_present);
        assert!(w.meta.is_some(), "meta child built with the large config");
        layout(&mut w, Size::new(360.0, 400.0), None);
        let h0 = w.bar_height;
        assert_eq!(w.big_title_size_px, BIG_TITLE_SIZE_MAX);
        assert_eq!(w.meta_alpha, 1.0);

        // Half-collapsed: font-size interpolates `19 - 6*0.5 = 16` (the HTML's
        // `fontSize = 19 - 6*progress`).
        let v_half = large_view(0.5);
        rebuild(&v0, &v_half, &mut w);
        layout(&mut w, Size::new(360.0, 400.0), None);
        assert!(
            (w.big_title_size_px - 16.0).abs() < 1e-4,
            "title size at 0.5 is 16px, got {}",
            w.big_title_size_px
        );
        assert!((w.meta_alpha - 0.5).abs() < 1e-6);

        // Fully collapsed (progress 1): 13px big title (== compact TITLE_SIZE),
        // meta faded out, and a strictly shorter bar than the expanded state.
        let v1 = large_view(1.0);
        rebuild(&v_half, &v1, &mut w);
        layout(&mut w, Size::new(360.0, 400.0), None);
        let h1 = w.bar_height;
        assert_eq!(w.big_title_size_px, TITLE_SIZE);
        assert_eq!(w.meta_alpha, 0.0);
        assert!(
            h0 > h1,
            "expanded large bar ({h0}) is taller than collapsed ({h1})"
        );
    }

    #[test]
    fn selection_takes_precedence_over_the_large_variant() {
        // A bar that is both `large` and in `selection` renders the compact
        // selection face (its owned close button is laid out).
        let v = app_bar("host")
            .large(large_config("203.0.113.57", leaf_any(120.0, 12.0)))
            .selection(Some(selection_bar(2, |_: &mut ()| {})));
        let mut w = build(&v);
        assert!(w.selection_present);
        layout(&mut w, Size::new(360.0, 400.0), None);
        assert!(
            w.close_rect.width() > 0.0,
            "selection close button laid out, not the large row"
        );
        // Bar height is the compact bar, not the tall large layout.
        assert_eq!(w.bar_height, BAR_HEIGHT);
    }

    // -- Connection banner open/close ----------------------------------------

    #[test]
    fn banner_none_to_some_animates_open_requesting_layout_while_in_flight() {
        let prev = app_bar("terminal — dev");
        let mut w = build(&prev);
        assert!(!w.banner_present);
        assert_eq!(w.banner_progress, 0.0);

        let next = app_bar("terminal — dev").banner(Some(banner_spec(
            "connection lost — retrying in 3s",
            BannerVariant::Warning,
        )));
        let flags = rebuild(&prev, &next, &mut w);
        assert!(flags.needs_layout());
        assert!(w.banner_present);
        assert_eq!(
            w.banner_text.as_deref(),
            Some("connection lost — retrying in 3s")
        );

        // First advance seeds the clock (dt 0), leaving the strip mid-open.
        assert!(w.advance(ft_ms(0.0), false), "banner still animating");
        assert!(w.banner_animating);
        // A step forward opens it partway.
        w.advance(ft_ms(100.0), false);
        assert!(
            w.banner_progress > 0.0 && w.banner_progress < 1.0,
            "banner opening mid-flight, got {}",
            w.banner_progress
        );
        assert!(w.banner_animating);

        // Paint mid-open raises needs_layout (banner height is layout-bound).
        layout(&mut w, Size::new(360.0, 120.0), None);
        let (_, _, needs_layout) = paint_nl(&mut w, ft_ms(100.0), None);
        assert!(needs_layout, "an in-flight banner requests relayout");

        // It settles fully open.
        w.advance(ft_ms(1000.0), false);
        assert!((w.banner_progress - 1.0).abs() < 1e-6);
        assert!(!w.banner_animating);
    }

    #[test]
    fn banner_reveal_requests_layout_through_the_settle_frame() {
        // The landing-frame relayout guard: `step` (this widget's hand-rolled
        // `AnimationController::advance` analogue) reports "done" on the very
        // call that snaps `banner_progress` onto its target, so gating solely
        // on `banner_animating` would leave the last banner height `layout`
        // ever saw a hair short of rest. Driven through `RenderRoot` (not the
        // `paint`/`paint_nl` helpers above, which each call `advance` twice
        // per simulated frame — once directly, once again inside `Widget::paint`
        // — collapsing the very landing transition this guard needs to observe).
        // See docs/REVIEW_FOCUS.md's layout-skip section.
        fn closed(_: &mut ()) -> AppBarView<()> {
            app_bar("terminal — dev")
        }
        fn open(_: &mut ()) -> AppBarView<()> {
            app_bar("terminal — dev").banner(Some(banner_spec(
                "connection lost — retrying in 3s",
                BannerVariant::Warning,
            )))
        }
        let mut state = ();
        let mut root: RenderRoot<(), AppBarView<()>> = RenderRoot::new();
        root.rebuild(&mut closed, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(360.0, 200.0), &mut tcx as &mut dyn Any);
        let mut scene = Recorder::default();
        let settled_closed = root.paint(&mut scene, FrameTime::ZERO);
        assert!(
            !settled_closed.needs_layout,
            "already-settled bannerless bar requests no layout"
        );

        root.rebuild(&mut open, &mut state);
        let mut t_ns = 0u64;
        let mut saw_animating_frame = false;
        let mut last_size =
            root.layout_with_text(Size::new(360.0, 200.0), &mut tcx as &mut dyn Any);
        loop {
            let mut scene = Recorder::default();
            let outcome = root.paint(&mut scene, FrameTime::from_nanos(t_ns));
            if outcome.needs_layout {
                saw_animating_frame = true;
                assert!(outcome.needs_frame, "request_layout implies needs_frame");
                last_size =
                    root.layout_with_text(Size::new(360.0, 200.0), &mut tcx as &mut dyn Any);
            } else {
                break;
            }
            t_ns += 16_000_000; // ~16ms per simulated frame
            assert!(
                t_ns < 2_000_000_000,
                "banner reveal should settle well under 2s of simulated frames"
            );
        }
        assert!(
            saw_animating_frame,
            "at least one paint during the reveal reported needs_layout"
        );

        // The settle-frame guarantee: the *last* layout this shell-honest
        // loop ever runs matches a freshly-built already-open bar (which
        // starts fully revealed with no animation at all, per `build`'s
        // seed) — never a hair short of it.
        let mut root_ref: RenderRoot<(), AppBarView<()>> = RenderRoot::new();
        root_ref.rebuild(&mut open, &mut state);
        let target = root_ref.layout_with_text(Size::new(360.0, 200.0), &mut tcx as &mut dyn Any);
        assert_eq!(
            last_size.height, target.height,
            "the last layout a shell-honest driver runs lands exactly on the target height"
        );

        // One more settled paint reports no further layout request.
        let mut scene = Recorder::default();
        let settled_open = root.paint(&mut scene, FrameTime::from_nanos(t_ns));
        assert!(
            !settled_open.needs_layout,
            "settled: no more layout requests"
        );
    }

    #[test]
    fn banner_some_to_none_animates_closed() {
        let prev = app_bar("terminal — dev")
            .banner(Some(banner_spec("connection lost", BannerVariant::Warning)));
        let mut w = build(&prev);
        assert!(w.banner_present);
        assert_eq!(w.banner_progress, 1.0, "starts fully open");

        let next = app_bar("terminal — dev");
        let flags = rebuild(&prev, &next, &mut w);
        assert!(flags.needs_layout());
        assert!(!w.banner_present);

        assert!(
            w.advance(ft_ms(0.0), false),
            "banner still animating closed"
        );
        assert!(w.banner_animating);
        w.advance(ft_ms(100.0), false);
        assert!(
            w.banner_progress > 0.0 && w.banner_progress < 1.0,
            "banner closing mid-flight, got {}",
            w.banner_progress
        );
        w.advance(ft_ms(1000.0), false);
        assert!(w.banner_progress.abs() < 1e-6, "banner fully closed");
        assert!(!w.banner_animating);
    }

    #[test]
    fn banner_warning_and_success_variants_resolve_distinct_status_colors() {
        let theme = crate::baseline();
        let status = theme
            .extension::<frust::StatusPalette>()
            .expect("glyph baseline attaches a StatusPalette");
        let c = status.colors(theme.brightness);

        let (w_bg, _w_border, w_ink) = resolve_banner_colors(Some(&theme), BannerVariant::Warning);
        let (s_bg, _s_border, s_ink) = resolve_banner_colors(Some(&theme), BannerVariant::Success);
        assert_eq!(
            w_ink, c.warning,
            "warning ink resolves StatusPalette warning"
        );
        assert_eq!(
            s_ink, c.success,
            "success ink resolves StatusPalette success"
        );
        assert_ne!(w_ink, s_ink, "warning and success tints are distinct");
        assert_eq!(w_bg, with_alpha(c.warning, BANNER_WARNING_BG_ALPHA));
        assert_eq!(s_bg, with_alpha(c.success, BANNER_SUCCESS_BG_ALPHA));
    }

    #[test]
    fn paletteless_theme_banner_ink_is_scheme_primary() {
        let mut theme = crate::baseline().with_brightness(frust::Brightness::Light);
        theme.extensions = frust::ThemeExtensions::new();
        assert!(theme.extension::<frust::StatusPalette>().is_none());
        let primary = theme.scheme().primary;
        for (variant, alpha, literal) in [
            (
                BannerVariant::Warning,
                BANNER_WARNING_BG_ALPHA,
                FALLBACK_BANNER_WARNING,
            ),
            (
                BannerVariant::Success,
                BANNER_SUCCESS_BG_ALPHA,
                FALLBACK_BANNER_SUCCESS,
            ),
        ] {
            let (bg, border, ink) = resolve_banner_colors(Some(&theme), variant);
            assert_eq!(ink, primary);
            assert_eq!(bg, with_alpha(primary, alpha));
            assert_eq!(border, with_alpha(primary, BANNER_BORDER_ALPHA));
            assert_eq!(resolve_banner_colors(None, variant).2, literal);
        }
    }

    #[test]
    fn banner_paints_its_variant_tint_fill() {
        let theme = crate::baseline();
        let warn_ink = theme
            .extension::<frust::StatusPalette>()
            .unwrap()
            .colors(theme.brightness)
            .warning;

        let prev = app_bar("terminal — dev");
        let mut w = build(&prev);
        let next = app_bar("terminal — dev")
            .banner(Some(banner_spec("connection lost", BannerVariant::Warning)));
        rebuild(&prev, &next, &mut w);
        // Force a mid-open progress so the strip has height at layout time.
        w.banner_progress = 0.5;
        layout(&mut w, Size::new(360.0, 120.0), Some(&theme));
        assert!(
            w.banner_rect.height() > 0.0,
            "banner strip has height mid-open"
        );

        let (rec, _, _) = paint_nl(&mut w, ft_ms(0.0), Some(&theme));
        let want = with_alpha(warn_ink, BANNER_WARNING_BG_ALPHA);
        assert!(
            rec.rects.iter().any(|(_, _, c)| *c == want),
            "the warning-tint banner fill is recorded"
        );
    }

    // -- reduce_motion collapses the banner ----------------------------------

    #[test]
    fn reduce_motion_snaps_the_banner_open() {
        let mut theme = crate::baseline();
        theme.motion.reduce_motion = true;
        let prev = app_bar("terminal — dev");
        let mut w = build(&prev);
        let next = app_bar("terminal — dev")
            .banner(Some(banner_spec("connection lost", BannerVariant::Warning)));
        rebuild(&prev, &next, &mut w);
        layout(&mut w, Size::new(360.0, 120.0), Some(&theme));
        // One advance snaps straight to fully open under reduce_motion.
        let animating = w.advance(ft_ms(0.0), true);
        assert!(!animating, "reduce_motion snaps, no follow-up frame");
        assert!((w.banner_progress - 1.0).abs() < 1e-6);
        assert!(!w.banner_animating);
    }

    // -- Semantics: meta row + banner join the container ---------------------

    #[test]
    fn large_and_banner_semantics_join_the_titlebar_children() {
        fn logic(_: &mut ()) -> AppBarView<()> {
            app_bar("terminal — dev")
                .large(large_config("203.0.113.57", leaf_any(120.0, 12.0)))
                .banner(Some(banner_spec("connection lost", BannerVariant::Warning)))
        }
        let mut root: RenderRoot<(), AppBarView<()>> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(360.0, 200.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TitleBar)
            .expect("a TitleBar container node");
        // The large variant labels the bar with its big title.
        assert_eq!(node.label(), Some("203.0.113.57"));
        // The banner text joins the container as a Label node.
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, n)| n.role() == Role::Label && n.label() == Some("connection lost")),
            "the banner text contributes a Label node"
        );
    }

    // -- Banner action and the Info variant ----------------------------------

    /// A one-line banner text and a long one, for the ellipsis comparison.
    const SHORT_BANNER: &str = "offline";
    const LONG_BANNER: &str =
        "connection lost, retrying the primary host in a few seconds (attempt 14 of 20)";

    fn banner_bar(text: &str) -> AppBarView<()> {
        app_bar("terminal").banner(Some(banner_spec(text, BannerVariant::Warning)))
    }

    fn deliver_banner(w: &mut AppBarWidget, events: &[InputEvent]) {
        let mut state = ();
        let state: &mut dyn Any = &mut state;
        let mut ctx = EventCtx::new(state, Point::ZERO, w.total_size);
        for e in events {
            w.event(&mut ctx, e);
        }
    }

    fn pointer(phase: PointerPhase, p: Point) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: p,
            button: PointerButton::Primary,
        })
    }

    #[test]
    fn a_banner_without_an_action_is_unchanged() {
        let mut w = build(&banner_bar(LONG_BANNER));
        let size = layout(&mut w, Size::new(360.0, 300.0), None);
        assert_eq!(size, Size::new(360.0, BAR_HEIGHT + BANNER_HEIGHT));
        assert_eq!(w.banner_rect.height(), BANNER_HEIGHT);
        assert_eq!(w.banner_text_pos.x, BANNER_PAD_X);
        assert_eq!(w.banner_action_rect, Rect::ZERO);
        assert!(w.banner_action_run.is_none() && w.banner_action_cb.is_none());
        assert!(!w.banner_run.ellipsized, "the text keeps wrapping");
    }

    #[test]
    fn a_banner_action_lays_out_trailing_and_ellipsizes_the_text_before_it() {
        let presses = Rc::new(Cell::new(0u32));
        let p = presses.clone();
        let view =
            banner_bar(LONG_BANNER).banner_action("Retry", move |_: &mut ()| p.set(p.get() + 1));
        let mut w = build(&view);
        let size = layout(&mut w, Size::new(360.0, 300.0), None);
        assert_eq!(size.height, BAR_HEIGHT + BANNER_HEIGHT, "same strip height");

        let rect = w.banner_action_rect;
        assert!(rect.width() > 0.0 && rect.x1 <= 360.0);
        let label_right =
            w.banner_action_pos.x + w.banner_action_run.as_ref().unwrap().size().width;
        assert_eq!(
            label_right,
            360.0 - BANNER_PAD_X,
            "flush to the trailing padding"
        );

        // One ellipsized line that ends before the action.
        assert!(w.banner_run.ellipsized);
        let mut short = build(&banner_bar(SHORT_BANNER).banner_action("Retry", |_: &mut ()| {}));
        layout(&mut short, Size::new(360.0, 300.0), None);
        assert_eq!(
            w.banner_run.size().height,
            short.banner_run.size().height,
            "a long text is one line, like a short one"
        );
        assert!(
            w.banner_text_pos.x + w.banner_run.size().width + BANNER_ACTION_GAP
                <= w.banner_action_pos.x + 0.5,
            "the text ends before the action"
        );

        // Up outside the hit box does not fire; a completed press fires once.
        let inside = rect.center();
        deliver_banner(
            &mut w,
            &[
                pointer(PointerPhase::Down, inside),
                pointer(PointerPhase::Up, Point::new(5.0, 5.0)),
            ],
        );
        assert_eq!(presses.get(), 0);
        deliver_banner(
            &mut w,
            &[
                pointer(PointerPhase::Down, inside),
                pointer(PointerPhase::Up, inside),
            ],
        );
        assert_eq!(presses.get(), 1);
    }

    #[test]
    fn the_banner_action_exists_only_while_a_banner_is_set() {
        // No banner: the action is ignored entirely.
        let orphan = app_bar::<()>("terminal").banner_action("Retry", |_: &mut ()| {});
        let w = build(&orphan);
        assert!(w.banner_action_run.is_none() && w.banner_action_cb.is_none());

        // Banner and action, then the action alone goes: reshaped and inert.
        let with = banner_bar(SHORT_BANNER).banner_action("Retry", |_: &mut ()| {});
        let without = banner_bar(SHORT_BANNER);
        let mut w = build(&with);
        assert!(w.banner_action_cb.is_some());
        let flags = rebuild(&with, &without, &mut w);
        assert!(flags.needs_layout());
        assert!(w.banner_action_run.is_none() && w.banner_action_cb.is_none());
        layout(&mut w, Size::new(360.0, 300.0), None);
        assert_eq!(w.banner_action_rect, Rect::ZERO);

        // The banner clears while the action stays set: inert, label kept for
        // the close fade.
        let mut w = build(&with);
        let cleared = app_bar::<()>("terminal").banner_action("Retry", |_: &mut ()| {});
        rebuild(&with, &cleared, &mut w);
        assert!(w.banner_action_cb.is_none(), "no press while closing");
        assert!(w.banner_action_run.is_some(), "label fades with the strip");
    }

    #[test]
    fn a_banner_action_label_change_relayouts() {
        let a = banner_bar(SHORT_BANNER).banner_action("Retry", |_: &mut ()| {});
        let b = banner_bar(SHORT_BANNER).banner_action("Details", |_: &mut ()| {});
        let mut w = build(&a);
        assert!(rebuild(&a, &b, &mut w).needs_layout());
        assert_eq!(w.banner_action_run.as_ref().unwrap().content, "Details");
        assert!(!rebuild(&b, &b, &mut w).needs_layout());
    }

    #[test]
    fn the_info_banner_variant_resolves_the_info_tone() {
        let theme = crate::baseline();
        let c = theme
            .extension::<frust::StatusPalette>()
            .unwrap()
            .colors(theme.brightness);
        let (bg, border, ink) = resolve_banner_colors(Some(&theme), BannerVariant::Info);
        assert_eq!(ink, c.info);
        assert_eq!(bg, with_alpha(c.info, BANNER_INFO_BG_ALPHA));
        assert_eq!(border, with_alpha(c.info, BANNER_BORDER_ALPHA));
        assert_ne!(
            ink,
            resolve_banner_colors(Some(&theme), BannerVariant::Warning).2
        );
        assert_ne!(
            ink,
            resolve_banner_colors(Some(&theme), BannerVariant::Success).2
        );

        let mut bare = crate::baseline().with_brightness(frust::Brightness::Light);
        bare.extensions = frust::ThemeExtensions::new();
        assert_eq!(
            resolve_banner_colors(Some(&bare), BannerVariant::Info).2,
            bare.scheme().tertiary
        );
        assert_eq!(
            resolve_banner_colors(None, BannerVariant::Info).2,
            FALLBACK_BANNER_INFO
        );

        // The strip paints that tint.
        let mut w = build(
            &app_bar::<()>("terminal").banner(Some(banner_spec("note", BannerVariant::Info))),
        );
        layout(&mut w, Size::new(360.0, 120.0), Some(&theme));
        let (rec, _, _) = paint_nl(&mut w, ft_ms(0.0), Some(&theme));
        assert!(rec.rects.iter().any(|(_, _, col)| *col == bg));
    }

    #[test]
    fn a_banner_action_joins_the_semantics_as_a_button() {
        fn logic(_: &mut ()) -> AppBarView<()> {
            app_bar("terminal")
                .banner(Some(banner_spec("connection lost", BannerVariant::Warning)))
                .banner_action("Retry", |_: &mut ()| {})
        }
        let mut root: RenderRoot<(), AppBarView<()>> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(360.0, 200.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, n)| n.role() == Role::Button && n.label() == Some("Retry")),
            "the action is a labelled button"
        );
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, n)| n.role() == Role::Label && n.label() == Some("connection lost")),
            "the banner text is still a label"
        );
    }

    #[derive(Default)]
    struct BannerPresses {
        retry: u32,
        other: u32,
    }

    #[test]
    fn an_accessibility_click_on_the_banner_action_fires_it_once() {
        fn logic(_: &mut BannerPresses) -> AppBarView<BannerPresses> {
            app_bar("terminal")
                .actions(frust::button("Menu", |s: &mut BannerPresses| s.other += 1))
                .banner(Some(banner_spec("connection lost", BannerVariant::Warning)))
                .banner_action("Retry", |s: &mut BannerPresses| s.retry += 1)
        }
        let mut root: RenderRoot<BannerPresses, AppBarView<BannerPresses>> = RenderRoot::new();
        let mut state = BannerPresses::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(360.0, 200.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (id, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Retry"))
            .map(|(id, n)| (*id, n.clone()))
            .expect("the banner action node");
        assert!(node.supports_action(Action::Click));
        let b = node.bounds().expect("the node has bounds");
        assert!(
            b.y0 >= BAR_HEIGHT && b.y1 - b.y0 <= BANNER_HEIGHT,
            "bounded by the banner action's hit box, not the whole bar"
        );

        root.perform_accessibility_action(&mut state, id, Action::Click);
        assert_eq!(state.retry, 1, "the Click fires the action once");
        assert_eq!(state.other, 0, "and presses nothing else");
    }

    #[test]
    fn a_non_baseline_theme_changes_the_info_banner_colors() {
        let dark = crate::baseline();
        let light = crate::baseline().with_brightness(frust::Brightness::Light);
        let d = resolve_banner_colors(Some(&dark), BannerVariant::Info);
        let l = resolve_banner_colors(Some(&light), BannerVariant::Info);
        assert_ne!(d, l);
    }

    // ---- The title as a button --------------------------------------------

    /// A down-pointing triangle in a 10-unit box.
    fn mark_icon() -> IconData {
        let mut p = BezPath::new();
        p.move_to((1.0, 3.0));
        p.line_to((9.0, 3.0));
        p.line_to((5.0, 8.0));
        p.close_path();
        IconData::from_path(p, 10.0)
    }

    const LONG_TITLE: &str = "a-very-long-host-name.with-several.labels.in-the.example.internal";

    #[derive(Default)]
    struct TitlePresses {
        title: u32,
        leading: u32,
        action: u32,
    }

    type TitleRoot = RenderRoot<TitlePresses, AppBarView<TitlePresses>>;

    /// A pressable title between a leading and an action button.
    fn title_bar(_: &mut TitlePresses) -> AppBarView<TitlePresses> {
        app_bar("edge-1")
            .title_trailing(frust::icons::CHEVRON_RIGHT)
            .leading(frust::button("Back", |s: &mut TitlePresses| s.leading += 1))
            .actions(frust::button("Menu", |s: &mut TitlePresses| s.action += 1))
            .on_title_press(|s: &mut TitlePresses| s.title += 1)
    }

    fn title_root(
        mut logic: impl FnMut(&mut TitlePresses) -> AppBarView<TitlePresses>,
    ) -> (TitleRoot, TitlePresses) {
        let mut root: TitleRoot = RenderRoot::new();
        let mut state = TitlePresses::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(360.0, 200.0), &mut tcx as &mut dyn Any);
        (root, state)
    }

    fn root_title(root: &TitleRoot) -> &AppBarWidget {
        let id = root.root_id().expect("root built");
        let widget: &dyn Any = root.tree().pod(id).expect("root pod").widget();
        widget.downcast_ref().expect("the root is the app bar")
    }

    fn send(root: &mut TitleRoot, state: &mut TitlePresses, phase: PointerPhase, p: Point) {
        root.event(state, &pointer(phase, p));
    }

    fn named_key(named: frust::authoring::NamedKey) -> InputEvent {
        InputEvent::Key(frust::authoring::KeyEvent {
            key: frust::authoring::Key::Named(named),
            modifiers: Default::default(),
            repeat: false,
        })
    }

    #[test]
    fn a_press_released_on_the_title_fires_once_and_one_released_outside_does_not() {
        let (mut root, mut state) = title_root(title_bar);
        let rect = root_title(&root).title_rect;
        let inside = rect.center();
        send(&mut root, &mut state, PointerPhase::Down, inside);
        assert!(root_title(&root).title_pressed);
        assert_eq!(state.title, 0, "nothing on the Down");
        send(&mut root, &mut state, PointerPhase::Up, inside);
        assert_eq!(state.title, 1);
        assert!(!root_title(&root).title_pressed);

        let outside = Point::new(rect.x1 + 20.0, 150.0);
        send(&mut root, &mut state, PointerPhase::Down, inside);
        send(&mut root, &mut state, PointerPhase::Move, outside);
        assert!(!root_title(&root).title_pressed, "the feedback follows");
        send(&mut root, &mut state, PointerPhase::Up, outside);
        assert_eq!(state.title, 1);

        send(&mut root, &mut state, PointerPhase::Down, inside);
        send(&mut root, &mut state, PointerPhase::Cancel, inside);
        send(&mut root, &mut state, PointerPhase::Up, inside);
        assert_eq!(state.title, 1, "a cancelled press fires nothing");
    }

    #[test]
    fn a_secondary_press_on_the_title_does_nothing() {
        let (mut root, mut state) = title_root(title_bar);
        let at = root_title(&root).title_rect.center();
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            root.event(
                &mut state,
                &InputEvent::Pointer(PointerEvent {
                    phase,
                    position: at,
                    button: PointerButton::Secondary,
                }),
            );
        }
        assert_eq!(state.title, 0);
    }

    #[test]
    fn a_press_on_a_leading_or_action_control_is_not_a_title_press() {
        let (mut root, mut state) = title_root(title_bar);
        let bar = root_title(&root);
        let centres: Vec<Point> = bar
            .interactive
            .iter()
            .map(|pod| Rect::from_origin_size(pod.origin(), pod.size()).center())
            .collect();
        for pod in &bar.interactive {
            let slot = Rect::from_origin_size(pod.origin(), pod.size());
            assert!(slot.intersect(bar.title_rect).area() <= 0.0, "disjoint");
        }
        for at in centres {
            send(&mut root, &mut state, PointerPhase::Down, at);
            send(&mut root, &mut state, PointerPhase::Up, at);
        }
        assert_eq!((state.leading, state.action, state.title), (1, 1, 0));
    }

    #[test]
    fn a_press_on_the_mark_or_the_subtitle_counts_as_the_title() {
        let (mut root, mut state) = title_root(|s| title_bar(s).subtitle("a longer subtitle"));
        let bar = root_title(&root);
        let title = bar.title.size();
        let mark = Point::new(
            bar.title_pos.x + title.width + TITLE_MARK_GAP + bar.title_mark_edge / 2.0,
            bar.title_pos.y + title.height / 2.0,
        );
        let sub = bar.subtitle.as_ref().unwrap().size();
        let sub_end = bar.subtitle_pos + kurbo::Vec2::new(sub.width - 1.0, sub.height / 2.0);
        for at in [mark, sub_end] {
            send(&mut root, &mut state, PointerPhase::Down, at);
            send(&mut root, &mut state, PointerPhase::Up, at);
        }
        assert_eq!(state.title, 2);
    }

    #[test]
    fn enter_and_space_on_the_focused_title_fire_it() {
        use frust::authoring::{Key, KeyEvent, NamedKey};
        let (mut root, mut state) = title_root(title_bar);
        root.event(&mut state, &named_key(NamedKey::Enter));
        assert_eq!(state.title, 0, "nothing without focus");
        root.event(&mut state, &named_key(NamedKey::Tab));
        assert!(root.is_focus_active(), "the title is a Tab stop");
        root.event(&mut state, &named_key(NamedKey::Enter));
        assert_eq!(state.title, 1);
        root.event(
            &mut state,
            &InputEvent::Key(KeyEvent {
                key: Key::Character(" ".into()),
                modifiers: Default::default(),
                repeat: false,
            }),
        );
        assert_eq!(state.title, 2);

        // The next stop is the leading button, and its keys are its own.
        root.event(&mut state, &named_key(NamedKey::Tab));
        root.event(&mut state, &named_key(NamedKey::Enter));
        assert_eq!((state.leading, state.title), (1, 2));
    }

    #[test]
    fn the_focus_ring_is_drawn_round_a_focused_title_only() {
        use frust::authoring::NamedKey;
        fn strokes(root: &mut TitleRoot) -> usize {
            let mut rec = Recorder::default();
            root.paint(&mut rec, FrameTime::ZERO);
            rec.strokes
        }
        // No children, so every stroke is the title's.
        let (mut root, mut state) =
            title_root(|_| app_bar("edge-1").on_title_press(|s: &mut TitlePresses| s.title += 1));
        assert_eq!(strokes(&mut root), 0);
        root.event(&mut state, &named_key(NamedKey::Tab));
        assert_eq!(strokes(&mut root), 1);
        let update = root.semantics();
        let focus = update.focus.expect("the title is the focused node");
        let (_, node) = update.nodes.iter().find(|(id, _)| *id == focus).unwrap();
        assert_eq!((node.role(), node.label()), (Role::Button, Some("edge-1")));
    }

    #[test]
    fn an_accessibility_click_on_the_title_button_fires_it_once() {
        let (mut root, mut state) =
            title_root(|s| title_bar(s).title_semantics_label("Current host, edge-1"));
        let update = root.semantics();
        let (id, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Current host, edge-1"))
            .map(|(id, n)| (*id, n.clone()))
            .expect("the button carries the override");
        assert!(node.supports_action(Action::Click));
        let (_, bar) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TitleBar)
            .unwrap();
        assert_eq!(bar.children().first(), Some(&id), "first in the bar");
        assert_eq!(bar.label(), Some("Current host, edge-1"));
        root.perform_accessibility_action(&mut state, id, Action::Click);
        assert_eq!((state.title, state.leading, state.action), (1, 0, 0));
    }

    /// The routed Click itself is answered, not only the tap a declined one
    /// falls back to, and only at the title's own slot.
    #[test]
    fn a_routed_click_is_answered_at_the_title_slot_only() {
        let hits = Rc::new(Cell::new(0u32));
        let h = hits.clone();
        let view = app_bar("edge-1").on_title_press(move |_: &mut ()| h.set(h.get() + 1));
        let mut w = build(&view);
        layout(&mut w, Size::new(360.0, 200.0), None);
        let click = InputEvent::Semantics(frust::authoring::SemanticsAction {
            target: frust::accesskit::NodeId(0),
            action: Action::Click,
            data: None,
        });
        let mut state = ();
        for (slot, answer) in [
            (0, EventResult::Ignored),
            (TITLE_SEMANTICS_SLOT, EventResult::Handled),
            (2, EventResult::Ignored),
        ] {
            let mut ctx = EventCtx::new(&mut state as &mut dyn Any, Point::ZERO, w.total_size)
                .with_semantics_slot(slot);
            assert_eq!(w.event(&mut ctx, &click), answer, "slot {slot}");
        }
        assert_eq!(hits.get(), 1);
    }

    #[test]
    fn a_label_override_names_a_title_that_is_not_pressable() {
        let (root, _) =
            title_root(|_| app_bar("edge-1").title_semantics_label("Current host, edge-1"));
        let update = root.semantics();
        let (_, bar) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TitleBar)
            .unwrap();
        assert_eq!(bar.label(), Some("Current host, edge-1"));
        assert!(bar.children().is_empty(), "no button");
        assert!(!root_title(&root).is_focusable());
    }

    #[test]
    fn a_long_title_and_its_mark_fit_between_the_slots() {
        for position in [TitlePosition::Leading, TitlePosition::Center] {
            let view = app_bar::<()>(LONG_TITLE)
                .title_position(position)
                .title_trailing(mark_icon())
                .leading(leaf_any(40.0, 40.0))
                .actions(vec![leaf_any(40.0, 40.0)]);
            let mut w = build(&view);
            layout(&mut w, Size::new(360.0, 200.0), None);
            let left = w.interactive[0].origin().x + 40.0;
            let right = w.interactive[1].origin().x;
            let end = w.title_pos.x + w.title.size().width + TITLE_MARK_GAP + w.title_mark_edge;
            assert_eq!(w.title_mark_edge, TITLE_MARK_SIZE);
            assert!(w.title.ellipsized && w.title.size().width > 100.0);
            assert!(w.title_pos.x >= left, "{position:?}");
            assert!(end <= right, "{position:?}: {end} past {right}");
            assert!(w.title_rect.x0 >= left && w.title_rect.x1 <= right);

            let mut short = build(&app_bar::<()>("a").title_trailing(mark_icon()));
            layout(&mut short, Size::new(360.0, 200.0), None);
            assert_eq!(
                w.title.size().height,
                short.title.size().height,
                "one line, not a wrapped title"
            );
        }
    }

    #[test]
    fn a_centred_title_and_its_mark_are_centred_as_a_group() {
        let view = app_bar::<()>("edge-1")
            .title_position(TitlePosition::Center)
            .title_trailing(mark_icon());
        let mut w = build(&view);
        layout(&mut w, Size::new(360.0, 200.0), None);
        let end = w.title_pos.x + w.title.size().width + TITLE_MARK_GAP + w.title_mark_edge;
        assert!(((w.title_pos.x + end) / 2.0 - 180.0).abs() < 0.01);
    }

    #[test]
    fn the_title_target_is_tall_enough_and_moves_nothing() {
        let plain = app_bar::<()>("edge-1").subtitle("dev");
        let pressable = app_bar::<()>("edge-1")
            .subtitle("dev")
            .on_title_press(|_: &mut ()| {});
        let (mut a, mut b) = (build(&plain), build(&pressable));
        let size = layout(&mut a, Size::new(360.0, 200.0), None);
        assert_eq!(layout(&mut b, Size::new(360.0, 200.0), None), size);
        assert_eq!((a.title_pos, a.subtitle_pos), (b.title_pos, b.subtitle_pos));
        assert_eq!(b.title_rect.height(), TITLE_MIN_HIT);
        assert!(b.title_rect.y0 >= 0.0 && b.title_rect.y1 <= BAR_HEIGHT);
    }

    #[test]
    fn a_bar_too_narrow_for_the_mark_leaves_it_out() {
        let mut w = build(&app_bar::<()>("edge-1").title_trailing(mark_icon()));
        layout(&mut w, Size::new(24.0, 200.0), None);
        assert_eq!(w.title_mark_edge, 0.0);
        assert!(w.title_rect.width() >= 0.0);
    }

    #[test]
    fn the_large_title_is_the_button_through_its_collapse() {
        for progress in [0.0, 0.5, 1.0] {
            let (mut root, mut state) = title_root(move |s| {
                title_bar(s)
                    .large(large_config(
                        LONG_TITLE,
                        frust::SizedBox::<TitlePresses>(Some(120.0), Some(12.0)),
                    ))
                    .collapse_progress(progress)
            });
            let bar = root_title(&root);
            let rect = bar.title_rect;
            for pod in &bar.interactive {
                let slot = Rect::from_origin_size(pod.origin(), pod.size());
                assert!(slot.intersect(rect).area() <= 0.0, "clear of row 1");
            }
            assert!(rect.y1 <= bar.bar_height);
            let end = bar.big_title_pos.x
                + bar.big_title.size().width
                + TITLE_MARK_GAP
                + bar.title_mark_edge;
            assert!(end <= 360.0 - BIG_TITLE_PAD_X);
            let on_mark = Point::new(
                end - bar.title_mark_edge / 2.0,
                bar.big_title_pos.y + bar.big_title.size().height / 2.0,
            );
            send(&mut root, &mut state, PointerPhase::Down, on_mark);
            send(&mut root, &mut state, PointerPhase::Up, on_mark);
            assert_eq!(state.title, 1, "at {progress}");
            assert!(
                root.semantics()
                    .nodes
                    .iter()
                    .any(|(_, n)| n.role() == Role::Button && n.label() == Some(LONG_TITLE)),
                "named by the big title"
            );
        }
    }

    // ---- Right-to-left titles ----------------------------------------------

    const RTL_TITLE: &str = "שלום עולם";
    const LONG_RTL: &str = "שלום עולם זהו טקסט ארוך מאוד שלא נכנס בשורה אחת של הסרגל הזה";

    /// Where the bar's glyphs and marks (vector fills) land.
    #[derive(Default)]
    struct TitleInk {
        glyphs: Vec<Point>,
        marks: Vec<Point>,
    }
    impl PaintScene for TitleInk {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            for g in &run.glyphs {
                let at = Point::new(f64::from(g.x), f64::from(g.y));
                self.glyphs.push(run.transform * at);
            }
        }
        fn fill_path(&mut self, o: Point, _p: &BezPath, _b: &Brush) {
            self.marks.push(o);
        }
    }
    impl TitleInk {
        /// The first and last glyph origins across the bar.
        fn span(&self) -> (f64, f64) {
            assert!(!self.glyphs.is_empty(), "the title painted");
            self.glyphs
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), g| {
                    (a.min(g.x), b.max(g.x))
                })
        }
    }

    /// A pressable, marked `title` with no slots, compact or large.
    fn wide_title(title: &'static str, large: bool) -> AppBarView<TitlePresses> {
        let view = app_bar(title)
            .title_trailing(frust::icons::CHEVRON_RIGHT)
            .on_title_press(|s: &mut TitlePresses| s.title += 1);
        if large {
            view.large(large_config(
                title,
                frust::SizedBox::<TitlePresses>(Some(120.0), Some(12.0)),
            ))
        } else {
            view
        }
    }

    fn title_ink(root: &mut TitleRoot) -> TitleInk {
        let mut ink = TitleInk::default();
        root.paint(&mut ink, FrameTime::ZERO);
        ink
    }

    #[test]
    fn a_right_to_left_title_is_pressed_where_it_paints() {
        for large in [false, true] {
            let (mut root, mut state) = title_root(move |_| wide_title(RTL_TITLE, large));
            let ink = title_ink(&mut root);
            let (first, last) = ink.span();
            let bar = root_title(&root);
            let rect = bar.title_rect;
            let (run, at) = if large {
                (&bar.big_title, bar.big_title_pos)
            } else {
                (&bar.title, bar.title_pos)
            };
            let end = at.x + run.size().width;
            assert!(rect.width() < 200.0, "a short title in a wide zone");
            assert!(
                (first - at.x).abs() < 0.01,
                "large {large}: {first} at {}",
                at.x
            );
            assert!(last < end && rect.x0 <= first && end <= rect.x1);

            // The mark follows the painted text.
            let [mark] = ink.marks[..] else {
                panic!("one mark: {:?}", ink.marks)
            };
            assert!((mark.x - (end + TITLE_MARK_GAP)).abs() < 0.01);
            assert!(mark.x + bar.title_mark_edge <= rect.x1);

            let update = root.semantics();
            let bounds = update
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Button)
                .and_then(|(_, n)| n.bounds())
                .expect("the title button has bounds");
            assert!(bounds.x0 <= first && end <= bounds.x1);

            let on_text = Point::new((first + last) / 2.0, rect.center().y);
            send(&mut root, &mut state, PointerPhase::Down, on_text);
            send(&mut root, &mut state, PointerPhase::Up, on_text);
            assert_eq!(state.title, 1, "large {large}: the visible title");
            let empty = Point::new(320.0, rect.center().y);
            send(&mut root, &mut state, PointerPhase::Down, empty);
            send(&mut root, &mut state, PointerPhase::Up, empty);
            assert_eq!(state.title, 1, "large {large}: the empty side");
        }
    }

    /// Cut, on two lines, centred, and in the subtitle. The two lines come from
    /// a newline: a soft wrap hangs its invisible space off the line's edge,
    /// which the probe would count as ink.
    #[test]
    fn every_right_to_left_title_row_paints_inside_the_target() {
        let unmarked = |title| app_bar(title).on_title_press(|s: &mut TitlePresses| s.title += 1);
        let views: [&dyn Fn() -> AppBarView<TitlePresses>; 5] = [
            &|| wide_title(LONG_RTL, false),
            &|| wide_title(LONG_RTL, true),
            &|| unmarked("שלום\nשלום עולם"),
            &|| wide_title(RTL_TITLE, false).title_position(TitlePosition::Center),
            &|| unmarked("edge-1").subtitle(RTL_TITLE),
        ];
        for (i, view) in views.into_iter().enumerate() {
            let (mut root, _) = title_root(|_| view());
            let (first, last) = title_ink(&mut root).span();
            let rect = root_title(&root).title_rect;
            assert!(
                rect.x0 <= first && last <= rect.x1,
                "view {i}: {first}..{last} in {rect:?}"
            );
        }
    }

    #[test]
    fn an_outgoing_right_to_left_title_paints_inside_its_own_width() {
        /// The glyphs of the first layer: the outgoing run's.
        #[derive(Default)]
        struct Outgoing {
            ink: TitleInk,
            done: bool,
        }
        impl PaintScene for Outgoing {
            fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
            fn draw_text(&mut self, _o: Point, _t: &str) {}
            fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
                if !self.done {
                    self.ink.draw_glyph_run(run);
                }
            }
            fn pop_layer(&mut self) {
                self.done = true;
            }
        }
        let marked = |title: &str| app_bar::<()>(title).title_trailing(mark_icon());
        let (old, new) = (marked(RTL_TITLE), marked("edge-1"));
        let mut w = build(&old);
        layout(&mut w, Size::new(360.0, 200.0), None);
        rebuild(&old, &new, &mut w);
        layout(&mut w, Size::new(360.0, 200.0), None);

        let stage = w.title_stage.as_ref().expect("a staged crossfade");
        assert_eq!(stage.progress, 0.0);
        let (start, width) = (w.title_pos.x, stage.old.size().width);
        let mut scene = Outgoing::default();
        w.paint(&mut PaintCtx::new(Point::ZERO, w.total_size), &mut scene);
        assert!(scene.done, "the outgoing title has its own layer");
        let (first, last) = scene.ink.span();
        assert!(
            start <= first && last <= start + width,
            "{first}..{last} in {start}..{}",
            start + width
        );
    }

    // ---- Buttons and focus on the title ------------------------------------

    fn secondary_at(phase: PointerPhase, position: Point) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase,
            position,
            button: PointerButton::Secondary,
        })
    }

    #[test]
    fn a_secondary_release_does_not_complete_a_held_title_press() {
        let (mut root, mut state) = title_root(title_bar);
        let at = root_title(&root).title_rect.center();
        send(&mut root, &mut state, PointerPhase::Down, at);
        root.event(&mut state, &secondary_at(PointerPhase::Down, at));
        root.event(&mut state, &secondary_at(PointerPhase::Up, at));
        assert_eq!(state.title, 0);
        let bar = root_title(&root);
        assert!(!bar.title_pressed && !bar.title_captured, "the press ended");
        send(&mut root, &mut state, PointerPhase::Up, at);
        assert_eq!(state.title, 0, "its own release completes nothing");
    }

    #[test]
    fn a_secondary_release_does_not_complete_a_held_banner_action_or_close() {
        let hits = Rc::new(Cell::new(0u32));
        let h = hits.clone();
        let banner = banner_bar("connection lost").banner_action("Retry", move |_: &mut ()| {
            h.set(h.get() + 1);
        });
        let h = hits.clone();
        let selecting = app_bar::<()>("t").selection(Some(selection_bar(1, move |_: &mut ()| {
            h.set(h.get() + 1);
        })));
        for (view, close) in [(banner, false), (selecting, true)] {
            hits.set(0);
            let mut w = build(&view);
            w.banner_progress = 1.0;
            layout(&mut w, Size::new(360.0, 200.0), None);
            let at = if close {
                w.close_rect.center()
            } else {
                w.banner_action_rect.center()
            };
            deliver_banner(
                &mut w,
                &[
                    pointer(PointerPhase::Down, at),
                    secondary_at(PointerPhase::Down, at),
                    secondary_at(PointerPhase::Up, at),
                ],
            );
            assert_eq!(hits.get(), 0, "close {close}");
            assert!(!w.banner_action_pressed && !w.banner_action_captured);
            assert!(!w.close_pressed && !w.close_captured);
            deliver_banner(&mut w, &[pointer(PointerPhase::Up, at)]);
            assert_eq!(hits.get(), 0, "close {close}");
        }
    }

    /// The filled boxes of a paint: a pressed wash is one more of them.
    #[derive(Default, PartialEq, Debug)]
    struct Fills(Vec<(Point, Size, Color)>);
    impl PaintScene for Fills {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.0.push((o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, _r: f64, c: Color) {
            self.0.push((o, s, c));
        }
    }

    #[test]
    fn a_press_ended_by_another_button_leaves_nothing_held() {
        // In a column, so a release outside the bar never reaches it. The bar
        // draws no wash for its close control.
        type Case = (
            &'static str,
            fn(&mut TitlePresses) -> AppBarView<TitlePresses>,
            fn(&AppBarWidget) -> Rect,
            bool,
        );
        let cases: [Case; 3] = [
            ("title", title_bar, |w| w.title_rect, true),
            (
                "banner action",
                |s| {
                    title_bar(s)
                        .banner(Some(banner_spec("offline", BannerVariant::Warning)))
                        .banner_action("Retry", |s: &mut TitlePresses| s.title += 1)
                },
                |w| w.banner_action_rect,
                true,
            ),
            (
                "close",
                |s| {
                    title_bar(s).selection(Some(
                        selection_bar(1, |s: &mut TitlePresses| s.title += 1)
                            .actions(frust::button("Menu", |s: &mut TitlePresses| s.action += 1)),
                    ))
                },
                |w| w.close_rect,
                false,
            ),
        ];
        for (name, view, target, washes) in cases {
            for button in [PointerButton::Secondary, PointerButton::Middle] {
                let (flat, mut state) = title_root(view);
                let bar = root_title(&flat);
                let at = target(bar).center();
                let action = bar.interactive.last().expect("the bar action");
                let action = Rect::from_origin_size(action.origin(), action.size()).center();
                let outside = Point::new(at.x, 180.0);

                let mut root = RenderRoot::new();
                root.rebuild(
                    &mut |s: &mut TitlePresses| frust::column().child(view(s)),
                    &mut state,
                );
                let mut tcx = TextContext::new();
                root.layout_with_text(Size::new(360.0, 200.0), &mut tcx as &mut dyn Any);
                let fills = |root: &mut RenderRoot<_, _>| {
                    let mut fills = Fills::default();
                    root.paint(&mut fills, FrameTime::ZERO);
                    fills
                };
                let other = |phase| {
                    InputEvent::Pointer(PointerEvent {
                        phase,
                        position: at,
                        button,
                    })
                };

                let rest = fills(&mut root);
                root.event(&mut state, &pointer(PointerPhase::Down, at));
                assert_eq!(fills(&mut root) != rest, washes, "{name}: the wash");
                root.event(&mut state, &other(PointerPhase::Down));
                root.event(&mut state, &other(PointerPhase::Up));
                assert_eq!(fills(&mut root), rest, "{name}: ended by {button:?}");
                root.event(&mut state, &pointer(PointerPhase::Move, outside));
                root.event(&mut state, &pointer(PointerPhase::Up, outside));
                root.event(&mut state, &pointer(PointerPhase::Move, at));
                assert_eq!(fills(&mut root), rest, "{name}: a hover lights nothing");
                assert_eq!((state.title, state.action), (0, 0), "{name}");

                for (spot, counts) in [(action, (0, 1)), (at, (1, 1))] {
                    root.event(&mut state, &pointer(PointerPhase::Down, spot));
                    root.event(&mut state, &pointer(PointerPhase::Up, spot));
                    assert_eq!((state.title, state.action), counts, "{name}, {button:?}");
                }
            }
        }
    }

    #[test]
    fn a_mouse_press_on_the_title_takes_focus_and_a_touch_press_does_not() {
        use frust::authoring::NamedKey;
        let (mut root, mut state) = title_root(title_bar);
        let at = root_title(&root).title_rect.center();
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            let InputEvent::Pointer(event) = pointer(phase, at) else {
                unreachable!()
            };
            root.event(
                &mut state,
                &InputEvent::PointerContact {
                    pointer_id: frust::authoring::PointerId::touch(0),
                    event,
                },
            );
        }
        assert_eq!(state.title, 1);
        assert!(!root.is_focus_active(), "a touch press takes no focus");
        root.event(&mut state, &named_key(NamedKey::Enter));
        assert_eq!(state.title, 1);

        // From a focused child, so the title has to win the focus over.
        root.event(&mut state, &named_key(NamedKey::Tab));
        root.event(&mut state, &named_key(NamedKey::Tab));
        send(&mut root, &mut state, PointerPhase::Down, at);
        send(&mut root, &mut state, PointerPhase::Up, at);
        assert_eq!(state.title, 2);
        assert!(root.is_focus_active(), "a mouse press takes focus");
        root.event(&mut state, &named_key(NamedKey::Enter));
        assert_eq!((state.title, state.leading), (3, 0));
    }

    #[test]
    fn selection_mode_has_no_title_button() {
        let pressable = || {
            app_bar::<()>("edge-1")
                .title_semantics_label("Current host")
                .on_title_press(|_: &mut ()| panic!("inert"))
        };
        let selecting = || pressable().selection(Some(selection_bar(2, |_: &mut ()| {})));
        let mut w = build(&pressable());
        layout(&mut w, Size::new(360.0, 200.0), None);
        let at = w.title_rect.center();
        deliver_banner(&mut w, &[pointer(PointerPhase::Down, at)]);
        assert!(w.title_captured);
        rebuild(&pressable(), &selecting(), &mut w);
        assert!(!w.title_pressed && !w.title_captured && !w.is_focusable());
        layout(&mut w, Size::new(360.0, 200.0), None);
        deliver_banner(
            &mut w,
            &[
                pointer(PointerPhase::Up, at),
                pointer(PointerPhase::Down, at),
                pointer(PointerPhase::Up, at),
            ],
        );
    }

    #[test]
    fn title_button_props_take_part_in_the_rebuild_comparison() {
        let icon = mark_icon();
        let plain = || app_bar::<()>("edge-1");
        let marked = || plain().title_trailing(icon.clone());
        let mut w = build(&plain());
        assert_eq!(rebuild(&plain(), &plain(), &mut w), ChangeFlags::NONE);
        assert!(rebuild(&plain(), &marked(), &mut w).needs_layout());
        assert_eq!(rebuild(&marked(), &marked(), &mut w), ChangeFlags::NONE);
        let other = plain().title_trailing(mark_icon());
        assert_eq!(rebuild(&marked(), &other, &mut w), ChangeFlags::PAINT);
        assert!(rebuild(&other, &plain(), &mut w).needs_layout());
        assert!(w.title_mark.is_none());

        let named = || plain().title_semantics_label("Current host");
        assert!(rebuild(&plain(), &named(), &mut w).needs_paint());
        assert_eq!(w.title_semantics_label.as_deref(), Some("Current host"));
        assert_eq!(rebuild(&named(), &named(), &mut w), ChangeFlags::NONE);

        let pressable = plain().on_title_press(|_: &mut ()| {});
        assert!(rebuild(&named(), &pressable, &mut w).needs_paint());
        assert!(w.is_focusable() && w.title_semantics_label.is_none());
        assert!(rebuild(&pressable, &plain(), &mut w).needs_paint());
        assert!(!w.is_focusable());
    }

    #[test]
    fn a_pressed_title_paints_its_wash_and_the_mark_in_the_title_ink() {
        #[derive(Default)]
        struct Probe {
            washes: Vec<(Point, Size, Color)>,
            fills: Vec<Color>,
        }
        impl PaintScene for Probe {
            fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
            fn draw_text(&mut self, _o: Point, _t: &str) {}
            fn fill_rounded_rect(&mut self, o: Point, s: Size, _r: f64, c: Color) {
                self.washes.push((o, s, c));
            }
            fn fill_path(&mut self, _o: Point, _p: &BezPath, brush: &Brush) {
                if let Brush::Solid(c) = brush {
                    self.fills.push(*c);
                }
            }
        }
        let theme = crate::baseline().with_brightness(frust::Brightness::Light);
        let ink = theme.scheme().on_surface;
        let view = app_bar::<()>("edge-1")
            .title_trailing(mark_icon())
            .on_title_press(|_: &mut ()| {});
        let mut w = build(&view);
        layout(&mut w, Size::new(360.0, 200.0), Some(&theme));
        let paint = |w: &mut AppBarWidget| {
            let mut probe = Probe::default();
            let mut ctx = PaintCtx::new(Point::ZERO, w.total_size).with_theme(&theme);
            w.paint(&mut ctx, &mut probe);
            probe
        };
        let rest = paint(&mut w);
        assert!(rest.washes.is_empty());
        assert_eq!(rest.fills, [ink]);
        let at = w.title_rect.center();
        deliver_banner(&mut w, &[pointer(PointerPhase::Down, at)]);
        assert_eq!(
            paint(&mut w).washes,
            [(
                w.title_rect.origin(),
                w.title_rect.size(),
                with_alpha(ink, TITLE_PRESSED_ALPHA)
            )]
        );
    }

    // ---- Typeface: every run's family follows its type-scale role ---------

    /// The compact face: title and subtitle.
    #[cfg(feature = "bundled-fonts")]
    fn compact(_: &mut ()) -> AppBarView<()> {
        app_bar("shell").subtitle("dev")
    }

    /// The large variant with an open connection banner: big title, banner.
    #[cfg(feature = "bundled-fonts")]
    fn large_with_banner(_: &mut ()) -> AppBarView<()> {
        app_bar("shell")
            .large(large_config("dev host", leaf_any(120.0, 12.0)))
            .banner(Some(banner_spec("connection lost", BannerVariant::Warning)))
    }

    /// Selection mode: the count face.
    #[cfg(feature = "bundled-fonts")]
    fn selecting(_: &mut ()) -> AppBarView<()> {
        app_bar("shell").selection(Some(selection_bar(3, |_: &mut ()| {})))
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn runs_paint_in_their_role_faces_under_the_glyph_theme() {
        use crate::badge::typeface_probe::{Face, painted_faces};
        let window = Size::new(360.0, 200.0);
        assert_eq!(
            painted_faces(compact, crate::baseline(), window),
            [Face::PlexMono, Face::PlexMono],
            "title, subtitle"
        );
        assert_eq!(
            painted_faces(large_with_banner, crate::baseline(), window),
            [Face::SpaceMono, Face::PlexMono],
            "big title, banner"
        );
        assert_eq!(
            painted_faces(selecting, crate::baseline(), window),
            [Face::PlexMono],
            "selection count"
        );
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn runs_follow_a_live_theme_family_swap() {
        use crate::badge::typeface_probe::{Face, faces_across_a_live_swap};
        let window = Size::new(360.0, 200.0);
        assert_eq!(
            faces_across_a_live_swap(compact, window).1,
            [Face::SpaceMono, Face::SpaceMono],
            "title, subtitle"
        );
        assert_eq!(
            faces_across_a_live_swap(large_with_banner, window).1,
            [Face::PlexMono, Face::SpaceMono],
            "big title, banner"
        );
        assert_eq!(
            faces_across_a_live_swap(selecting, window).1,
            [Face::SpaceMono],
            "selection count"
        );
    }
}
