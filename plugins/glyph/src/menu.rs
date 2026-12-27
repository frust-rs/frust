//! Glyph anchored dropdown menu: a small chooser that scales in from an
//! anchor's own corner rather than the screen center, the Glyph recipe over the
//! existing navigator transparent-push modal plumbing. The Glyph design system's
//! "overflow menu" section (retrieved 2026-07-23) is the primary source; the
//! AppBar's overflow kebab is its first consumer, but the API is anchor-agnostic
//! — any widget that can report its own painted window-coordinate rect can open
//! one.
//!
//! # Navigator-modal architecture (reuse, don't fork)
//!
//! Like [`crate::dialog`]/[`crate::command_palette`], a
//! [`GlyphMenuView`] is pushed as a **transparent navigator page** via
//! [`NavigatorController::push_with_options`] — the page below stays visible
//! under a fully transparent scrim: nothing is painted for it, and only the
//! event pass treats "outside the panel" as a dismiss gesture (a dropdown does
//! not dim the screen behind it, unlike a dialog's opaque barrier).
//! [`show_glyph_menu`] wraps the push and wires dismissal/selection to
//! `controller.pop()`/`controller.pop_with_result(..)`, consuming nav read-only.
//!
//! # Anchoring (v1: caller-supplied window-coordinate rect)
//!
//! [`GlyphMenuView::anchor`] takes a `kurbo::Rect` **in window coordinates** —
//! the absolute space `ctx.origin()`/`ctx.size()` describe for a transparent
//! full-page widget, so no conversion is needed at the push site. The caller
//! captures that rect itself (an `AppBar`'s trailing icon records its own
//! painted bounds during `paint`): the layout protocol gives a widget no
//! visibility upward, so there is no ancestor-bounds query to make mid-layout.
//!
//! The menu positions **below-trailing** the anchor by default — its trailing
//! edge aligned with the anchor's, its top just below the anchor's bottom (the
//! "kebab in the corner" shape the design system depicts) — then clamps the
//! panel inside the window bounds with an 8px margin on every side, so an anchor
//! flush against a window edge still paints fully on-window. The scale
//! transform-origin is pinned to the panel's own top-right corner
//! (`transform-origin:top right` in the design system's CSS), a v1
//! simplification matching that fixed shape; a bottom/leading anchor would want
//! a dynamically-chosen corner.
//!
//! # Enter/exit staging + item stagger (widget-internal, not a navigator transition)
//!
//! Like [`crate::dialog`], the panel drives its own enter/exit animation
//! from `PaintCtx::frame_time` rather than riding a whole-page
//! [`PageTransition`](frust::PageTransition), and is pushed with
//! [`TransitionSpec::NONE`] — the navigator gives the modal contract, the widget
//! gives the motion. The panel **scales** `0.85 → 1.0` about its top-right corner
//! while sliding down from `-8px` to `0px` (the design system:
//! `transform:scale(0.85) translateY(-8px)` → `scale(1) translateY(0)`); its own
//! fill/border/shadow are **never alpha-faded** — only geometry animates, like
//! the dialog/palette panels. Exit reverses over a faster duration ("exits
//! always faster than entrances"). A close mid-enter ramps down from the
//! enter's current progress rather than from full size, and a close before the
//! first frame paints removes the menu with no animation (still dismissing once).
//!
//! Independently, each **item** fades/slides in on its own staggered sub-timeline
//! ("items stagger in over ~90ms rather than appearing all at once") — a
//! [`GlyphStagger`] (`per_item_delay: 90ms`) driven by its own dedicated
//! `frust_core::AnimationController`, sized to
//! `GlyphStagger::glyph().total_duration(n)` and armed once per item-list change
//! (`crate::term_block`'s one-shot stagger-reveal idiom). It is
//! **decoupled** from the panel's own enter/exit driver, so the literal per-item
//! millisecond spacing stays meaningful regardless of the panel's duration.
//! `reduce_motion` collapses the per-item windows to one synchronized reveal
//! (`item_progress`'s reduced variant) and the panel's own timing to a fast
//! linear crossfade (dialog/palette's `resolve_timings` shape).
//!
//! # Selection rides the same animated-exit + page-result path as cancel
//!
//! **Every** menu dismissal — a scrim tap, `Escape`, a routed back press, *and*
//! an item up-inside selection — stages the identical animated exit and only then
//! delivers its outcome through the pushed page's `on_result` (a selection pops
//! with `PopResult::of(index)`; every other path pops empty). A menu item is a
//! transient chooser, not an action button with its own identity, so it gets no
//! bypass (unlike [`crate::dialog`]'s actions, which pop immediately) —
//! the panel always visibly collapses back toward its anchor first, which is
//! also *why* this widget carries no `on_select` of its own: [`show_glyph_menu`]'s
//! `on_result` is the only selection channel.
//!
//! # Always dismissable (no `dismissable(bool)`)
//!
//! Unlike the dialog/palette's barrier flag, a `GlyphMenuView` has none — a menu
//! is a transient chooser the user can always back out of with no answer
//! required, never a modal gate guarding an unavoidable decision.
//! [`show_glyph_menu`] always pushes with [`BackPolicy::DismissAnimated`]: a
//! routed back press bumps the shared dismiss-signal cell the widget's `paint`
//! pass observes (`observe_dismiss_signal`, dialog/palette's identical back-press
//! handling) and stages the same animated exit a scrim tap or `Escape` does.
//!
//! # Focus on appear
//!
//! The menu takes the focus session as it appears (an [`AppearFocus`]), so
//! Escape cancels it with no press first; it still re-claims focus on every
//! `Down`. Until its exit lands it registers a [`FocusScopeKey`], so focus goes
//! back to the control that held it as the menu opened — the trigger, or for a
//! trigger that takes focus on a press without being a traversal stop, the last
//! stop before it.
//!
//! # Leading icon slot
//!
//! Glyph's overflow-menu design draws a leading icon per row: [`MenuItem::icon`]
//! (equivalently [`MenuEntry::icon`], chained straight off
//! [`menu_item`]/[`menu_item_danger`]) attaches an [`frust::IconData`],
//! painted at [`ITEM_ICON_SIZE`] just inside the row's leading padding, tinted the
//! item's own normal/danger ink (the color the label resolves), with
//! [`ITEM_ICON_GAP`] before the label. A [`MenuEntry::Separator`] has no icon slot
//! — chaining `.icon(..)` onto one is a silent no-op, not a panic (this catalog's
//! drop-on-inapplicable-slot precedent, not a fallible chainable builder). No
//! `&str`-vs-icon precedence rule is needed, unlike
//! [`crate::empty_state::EmptyStateView`]'s single contested glyph slot:
//! `label` and `icon` are independent slots that always render *together* when
//! both are set, so the icon never replaces or hides the label.
//!
//! # Disabled, checked and trailing text
//!
//! [`MenuItem::enabled`] (`false`) keeps a row on screen but inert: its parts
//! paint at [`DISABLED_ALPHA`], a press on it neither selects nor dismisses, and
//! its semantics node is disabled and offers no [`Action::Click`].
//! [`MenuItem::checked`] with `Some(..)` on any item gives every row one leading
//! check column, so labels stay aligned; `Some(true)` draws the mark in the
//! row's ink, and the state is published as toggled.
//! [`MenuItem::trailing_text`] is dim text right-aligned in the row, before the
//! shortcut caps when the item has both.
//!
//! # Typeface
//!
//! Every item label reads its family at layout from the live theme's
//! `labelLarge` type-scale role (IBM Plex Mono under Glyph's own scale),
//! falling back to Glyph's IBM Plex Mono stack unthemed, so a theme swap
//! reshapes the labels (see [`crate::badge`]'s Typeface section).
//!
//! # Semantics
//!
//! The whole menu contributes one [`Role::Menu`] container node with the accesskit
//! **modal** flag set; each non-separator item contributes a [`Role::Button`]
//! child node (`Action::Click` unless disabled), and a separator contributes nothing (it carries
//! no interactive meaning). Per-item bounds would need `SemanticsCtx::descend`,
//! crate-private to `frust-core` (there is no `ChildPod` here to descend through —
//! items are painted internally, not built as real child widgets), so every button
//! node shares the whole menu's bounds — the same v1 limitation
//! [`crate::list`]'s `Role::ListItem` rows already accept.

use crate::badge::LayoutGuard;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use frust::Theme;
use frust::authoring::text::{
    FontFamily, FontWeight, GenericSlot, LineHeight, TextContext, TextLayout, TextOverflow,
    TextStyle,
};
use frust::authoring::{Action, Role};
use frust::authoring::{
    AppearFocus, BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, FocusScopeKey,
    InputEvent, Key, LayoutCtx, NamedKey, PaintCtx, PaintScene, PointerPhase, SemanticsCtx,
    Toggled, View, Widget, any,
};
use frust::{AnimationController, Curve, FrameTime};
use kurbo::{Affine, Point, Rect, RoundedRect, Shape, Size, Vec2};
use peniko::{Brush, Color};

use crate::motion::GlyphStagger;
use frust::IconData;
use frust::Timing;
use frust::{BackPolicy, NavigatorController, PopResult, PushOptions};
use frust::{TransitionDriver, TransitionSpec, make_driver};

use crate::kbd::{GlyphKbdSize, KbdCaps};
use crate::list::with_alpha;
use crate::press::presses;
use crate::surface_common::{self, DurationToken, TimingFallback, reduce_motion};

/// The window-edge clamp margin, in logical px (an original, hand-picked value, kept
/// aligned with the dialog/palette catalog's typical panel gutter).
const WINDOW_MARGIN: f64 = 8.0;
/// Panel padding on all four edges (the design system: `.dropdown{padding:6px}`).
const PANEL_PAD: f64 = 6.0;
/// Horizontal padding inside an item row (the design system: `.dd-item{padding:9px 11px}`).
const ITEM_PAD_X: f64 = 11.0;
/// An item row's height, in logical px (an original, hand-picked value, sized off
/// `.dd-item`'s `9px` vertical padding plus its `11.5px` label at a `1.4`
/// line height).
const ITEM_ROW_H: f64 = 34.0;
/// A separator's total vertical footprint, in logical px (the design system:
/// `.dd-sep{height:1px;margin:5px 4px}` — `1px` line plus `5px` margin above
/// and below).
const SEP_TOTAL_H: f64 = 11.0;
/// A [`MenuEntry::Header`] row's height — a little under [`ITEM_ROW_H`]
/// since it carries a single line of caption-size text.
const HEADER_ROW_H: f64 = 28.0;
/// A header title's font size (the `label_small` caption scale).
const HEADER_FONT_SIZE: f32 = 10.0;
/// A separator's horizontal inset from the panel's padded edges (the design
/// system: `.dd-sep{margin:5px 4px}`'s `4px`).
const SEP_INSET_X: f64 = 4.0;
/// An item's leading icon side length, in logical px (an original,
/// hand-picked value — the design system's own overflow-menu reference
/// doesn't specify a pixel size for its leading-icon rows, so this is sized
/// down from the catalog's default 24px icon box to sit comfortably inside
/// [`ITEM_ROW_H`] alongside the `11.5px` label — see the module docs'
/// Leading icon slot section).
const ITEM_ICON_SIZE: f64 = 16.0;
/// Gap between an item's leading icon and its label, in logical px (an
/// original, hand-picked value, matching this catalog's typical icon/label
/// gap — e.g. `crate::navbar`'s `NAV_ITEM_GAP`-scale spacing).
const ITEM_ICON_GAP: f64 = 8.0;
/// Minimum panel width (the design system: `.dropdown{min-width:170px}`).
const MIN_WIDTH: f64 = 170.0;
/// Maximum panel width (an original, hand-picked value — the design system leaves it
/// unbounded, but an anchored popup needs a cap to stay a "small chooser").
const MAX_WIDTH: f64 = 280.0;
/// Gap between an item's label and its trailing shortcut caps, in logical px.
const SHORTCUT_GAP: f64 = 12.0;
/// The check column's box side, in logical px (the list rows' selected mark).
const CHECK_BOX: f64 = 12.0;
/// The check mark's stroke width, in logical px.
const CHECK_WIDTH: f64 = 1.5;
/// Opacity of a disabled row's parts (the baseline button's disabled content
/// alpha).
const DISABLED_ALPHA: f32 = 0.38;

/// Item label font size (the design system: `.dd-item{font-size:11.5px}`).
const ITEM_FONT_SIZE: f32 = 11.5;
const ITEM_LINE_HEIGHT: f32 = 1.4;

/// Unthemed-fallback panel surface fill (Glyph dark `bg-overlay` `#272d3d` —
/// matches `crate::command_palette`'s identical `CONTAINER` mapping).
const CONTAINER: Color = Color::from_rgb8(0x27, 0x2d, 0x3d);
/// Unthemed-fallback panel border (Glyph dark `border-bright`).
const BORDER: Color = Color::from_rgb8(0x3e, 0x3f, 0x44);
/// Unthemed-fallback normal-item label ink (Glyph dark `fg` `#f2ead9`).
const LABEL_INK: Color = Color::from_rgb8(0xf2, 0xea, 0xd9);
/// Unthemed-fallback danger-item label ink (Glyph dark `error` `#ff6b6b`).
const DANGER_INK: Color = Color::from_rgb8(0xff, 0x6b, 0x6b);
/// Unthemed-fallback separator line (Glyph dark `border`, the fainter of the
/// two border tokens).
const SEP_INK: Color = Color::from_rgb8(0x2a, 0x2f, 0x3a);
/// Unthemed-fallback header caption ink (Glyph dark `fg-muted`).
const MUTED_INK: Color = Color::from_rgb8(0xa3, 0x9c, 0x88);
/// Unthemed-fallback pressed-row hover wash (Glyph dark `bg-hover`).
const HOVER: Color = Color::from_rgb8(0x22, 0x28, 0x35);
/// Unthemed-fallback danger pressed-row wash alpha over the error color
/// (the design system: `--error-faint: rgba(255,107,107,0.13)`).
const DANGER_HOVER_ALPHA: f32 = 0.13;
/// Panel corner radius (the design system: `.dropdown{border-radius:var(--radius-md)}`, 10px).
const RADIUS: f64 = 10.0;
/// Item corner radius (the design system: `.dd-item{border-radius:var(--radius-sm)}`, 6px).
const ITEM_RADIUS: f64 = 6.0;
const BORDER_WIDTH: f64 = 1.0;
/// Corner-rounding tolerance for border strokes (mirrors
/// `crate::dialog`'s constant of the same name).
const PATH_TOLERANCE: f64 = 0.1;

/// Chrome-level shadow fallback (the design system: `.dropdown{box-shadow:0 16px 40px rgba(0,0,0,0.45)}`).
const SHADOW_Y: f64 = 16.0;
const SHADOW_BLUR: f64 = 40.0;
const SHADOW_ALPHA: f32 = 0.45;
const SHADOW_BASE: Color = Color::from_rgb8(0x00, 0x00, 0x00);

/// Panel enter scale start (the design system: `transform:scale(0.85)`).
const ENTER_SCALE_START: f64 = 0.85;
/// Panel enter slide-in start, in logical px (the design system: `translateY(-8px)`).
const ENTER_SLIDE_START: f64 = -8.0;
/// Per-item slide-in start, in logical px (the design system:
/// `.dd-item{transform:translateY(-4px)}`).
const ITEM_SLIDE_START: f64 = -4.0;

/// Enter duration fallback (the design system's own `.dropdown` transition:
/// `.2s var(--ease-spring)`).
const ENTER_DURATION: Duration = Duration::from_millis(200);
/// Enter easing fallback — the design system's own `--ease-spring` literal
/// (`cubic-bezier(0.34,1.4,0.55,1)`), a slightly different overshoot than
/// the dialog/palette's own spring constant (each catalog widget cites its
/// own primary source rather than sharing one blended value).
const ENTER_CURVE: Curve = Curve::Cubic(0.34, 1.4, 0.55, 1.0);
/// Exit duration fallback — faster than the enter, per the design system's
/// "exits always faster than entrances" rule (the design system's own
/// isolated demo does not differentiate open/close timing, so this widget
/// applies the site-wide rule directly, mirroring dialog/palette's identical
/// override).
const EXIT_DURATION: Duration = Duration::from_millis(120);
/// Exit easing fallback — the design system's own `--ease-exit` literal
/// (`cubic-bezier(0.4,0,1,1)`).
const EXIT_CURVE: Curve = Curve::Cubic(0.4, 0.0, 1.0, 1.0);
/// `reduce_motion`'s collapsed crossfade duration (mirrors
/// `crate::command_palette::REDUCE_MOTION_DURATION`).
const REDUCE_MOTION_DURATION: Duration = Duration::from_millis(100);

/// The `(enter, exit)` [`Timing`]s for the current `reduce_motion` state.
fn resolve_timings(theme: Option<&Theme>) -> (Timing, Timing) {
    surface_common::resolve_timings(
        theme,
        REDUCE_MOTION_DURATION,
        DurationToken::Fast,
        DurationToken::Instant,
        TimingFallback {
            duration: ENTER_DURATION,
            curve: ENTER_CURVE,
        },
        TimingFallback {
            duration: EXIT_DURATION,
            curve: EXIT_CURVE,
        },
    )
}

fn resolve_container(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().surface_container_highest,
        None => CONTAINER,
    }
}

fn resolve_border(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().outline,
        None => BORDER,
    }
}

fn resolve_separator(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().outline_variant,
        None => SEP_INK,
    }
}

fn resolve_label(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().on_surface,
        None => LABEL_INK,
    }
}

/// Danger-item ink: the `error` role directly ("Danger uses
/// the error role").
fn resolve_danger(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().error,
        None => DANGER_INK,
    }
}

fn resolve_muted(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().on_surface_variant,
        None => MUTED_INK,
    }
}

fn resolve_hover(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().surface_container_high,
        None => HOVER,
    }
}

/// The danger pressed-row wash: a soft error-tinted background (no
/// `ColorScheme` field for an "error faint" role exists, so this resolves
/// the `error` role itself down to the design system's own literal alpha — a
/// genuine token-scale gap, documented per the Theming Conventions).
fn resolve_danger_hover(theme: Option<&Theme>) -> Color {
    with_alpha(resolve_danger(theme), DANGER_HOVER_ALPHA)
}

fn resolve_radius(theme: Option<&Theme>) -> f64 {
    match theme {
        Some(t) => t.shape.medium,
        None => RADIUS,
    }
}

fn resolve_item_radius(theme: Option<&Theme>) -> f64 {
    match theme {
        Some(t) => t.shape.small,
        None => ITEM_RADIUS,
    }
}

fn resolve_shadow(theme: Option<&Theme>) -> (f64, f64, Color) {
    match theme {
        Some(t) => {
            let s = t.elevation.level5.shadow(t.brightness);
            (
                s.y_offset,
                s.blur_std_dev,
                with_alpha(t.scheme().shadow, s.color_alpha),
            )
        }
        None => (SHADOW_Y, SHADOW_BLUR, with_alpha(SHADOW_BASE, SHADOW_ALPHA)),
    }
}

fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// Clamp a floating panel's origin along one axis into
/// `[WINDOW_MARGIN, area − size − WINDOW_MARGIN]`, collapsing to
/// `WINDOW_MARGIN` when the panel doesn't fit with the margin on both sides
/// (a tiny window/huge panel).
fn clamp_axis(pref: f64, size: f64, area: f64) -> f64 {
    let max = (area - size - WINDOW_MARGIN).max(WINDOW_MARGIN);
    pref.clamp(WINDOW_MARGIN, max)
}

/// Glyph's UI face stack (IBM Plex Mono): the item labels' unthemed family.
fn ui_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// An item label's style; family from the theme's `labelLarge` role.
fn item_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    TextStyle::new(ITEM_FONT_SIZE, color)
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.label_large.family.clone()))
        .with_weight(FontWeight::REGULAR)
        .with_line_height(LineHeight::FontSizeRelative(ITEM_LINE_HEIGHT))
}

/// The horizontal space an item's leading icon slot reserves before its
/// label — [`ITEM_ICON_SIZE`] plus [`ITEM_ICON_GAP`] when the item carries
/// an icon, `0.0` otherwise (no icon, no reserved space).
fn icon_reserve(item: &MenuItem) -> f64 {
    if item.icon.is_some() {
        ITEM_ICON_SIZE + ITEM_ICON_GAP
    } else {
        0.0
    }
}

/// The leading space every row reserves for the check column: none unless
/// some item opted into [`MenuItem::checked`].
fn check_reserve(rows: &[Row]) -> f64 {
    let checkable = rows
        .iter()
        .any(|r| matches!(&r.entry, MenuEntry::Item(item) if item.checked.is_some()));
    if checkable {
        CHECK_BOX + ITEM_ICON_GAP
    } else {
        0.0
    }
}

/// Stroke a check mark filling a [`CHECK_BOX`] square centred at `center`.
fn draw_check(scene: &mut dyn PaintScene, center: Point, color: Color) {
    let half = CHECK_BOX / 2.0;
    let start = Point::new(center.x - half, center.y);
    let knee = Point::new(center.x - half / 3.0, center.y + half * 2.0 / 3.0);
    let end = Point::new(center.x + half, center.y - half * 2.0 / 3.0);
    scene.stroke_line(start, knee, CHECK_WIDTH, color);
    scene.stroke_line(knee, end, CHECK_WIDTH, color);
}

/// A header title's style: the muted caption ink at `label_small`.
fn header_style(theme: Option<&Theme>) -> TextStyle {
    TextStyle::new(HEADER_FONT_SIZE, resolve_muted(theme))
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.label_small.family.clone()))
        .with_weight(FontWeight::REGULAR)
        .with_line_height(LineHeight::FontSizeRelative(ITEM_LINE_HEIGHT))
}

/// A selectable menu item's visual emphasis — `Danger` for a destructive
/// action ("Danger uses the error role").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItemVariant {
    Normal,
    Danger,
}

/// One selectable menu item: a label, its [`MenuItemVariant`], and the
/// optional parts of its row: a leading icon (see the module docs' Leading icon
/// slot section), a check state, trailing text and shortcut caps.
///
/// `icon` is compared via [`IconData::same`] rather than derived
/// `PartialEq` (which [`IconData`] doesn't implement — a generated
/// [`frust::icons`] source has no natural structural equality beyond its
/// `d`/`design` pair, which `same` already checks), so `MenuItem`/
/// [`MenuEntry`] implement `PartialEq`/`Eq` by hand below instead of via
/// `#[derive]`.
#[derive(Clone, Debug)]
pub struct MenuItem {
    pub label: String,
    pub variant: MenuItemVariant,
    pub icon: Option<IconData>,
    /// Trailing shortcut caps, one per part (see [`MenuItem::shortcut`]).
    pub shortcut: Option<Vec<String>>,
    /// Whether the row can be selected (see [`MenuItem::enabled`]).
    pub enabled: bool,
    /// The check state, for an item that has one (see [`MenuItem::checked`]).
    pub checked: Option<bool>,
    /// Dim trailing text (see [`MenuItem::trailing_text`]).
    pub trailing_text: Option<String>,
}

impl PartialEq for MenuItem {
    fn eq(&self, other: &Self) -> bool {
        self.label == other.label
            && self.variant == other.variant
            && self.shortcut == other.shortcut
            && self.enabled == other.enabled
            && self.checked == other.checked
            && self.trailing_text == other.trailing_text
            && match (&self.icon, &other.icon) {
                (Some(a), Some(b)) => a.same(b),
                (None, None) => true,
                _ => false,
            }
    }
}

impl Eq for MenuItem {}

impl MenuItem {
    /// A normal-emphasis item.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            variant: MenuItemVariant::Normal,
            icon: None,
            shortcut: None,
            enabled: true,
            checked: None,
            trailing_text: None,
        }
    }

    /// A danger-emphasis item (a destructive action — e.g. "Kill session").
    pub fn danger(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            variant: MenuItemVariant::Danger,
            icon: None,
            shortcut: None,
            enabled: true,
            checked: None,
            trailing_text: None,
        }
    }

    /// Attach a leading vector icon to this item (see the module docs'
    /// Leading icon slot section).
    pub fn icon(mut self, icon: impl Into<IconData>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Show `keys` as one key cap, right-aligned in the row (for example
    /// `"⌘K"`).
    pub fn shortcut(mut self, keys: impl Into<String>) -> Self {
        self.shortcut = Some(vec![keys.into()]);
        self
    }

    /// Show one key cap per part, right-aligned in the row (for example
    /// `["Cmd", "K"]`).
    pub fn shortcut_parts(mut self, parts: Vec<String>) -> Self {
        self.shortcut = Some(parts);
        self
    }

    /// Whether the item can be selected (default `true`). A disabled item
    /// stays visible, dimmed, and ignores presses.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Give the item an on/off state (default `None`). `Some(true)` draws a
    /// check mark in the leading check column; any `Some(..)` in a menu
    /// reserves that column on every row.
    pub fn checked(mut self, checked: impl Into<Option<bool>>) -> Self {
        self.checked = checked.into();
        self
    }

    /// Show `text` dimmed and right-aligned in the row, before any shortcut
    /// caps.
    pub fn trailing_text(mut self, text: impl Into<String>) -> Self {
        self.trailing_text = Some(text.into());
        self
    }
}

/// One row of a [`GlyphMenuView`]: a selectable [`MenuItem`], or a
/// non-selectable [`MenuEntry::Separator`] (the design system's `.dd-sep`) or
/// [`MenuEntry::Header`] title row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Item(MenuItem),
    Separator,
    /// A non-interactive title row (see [`menu_header`]).
    Header(String),
}

impl MenuEntry {
    /// Attach a leading vector icon to this entry — a no-op on
    /// [`MenuEntry::Separator`] (see the module docs' Leading icon slot
    /// section). Chainable straight off [`menu_item`]/[`menu_item_danger`],
    /// e.g. `menu_item("Rename").icon(icons::EDIT)`.
    pub fn icon(mut self, icon: impl Into<IconData>) -> Self {
        if let MenuEntry::Item(item) = &mut self {
            item.icon = Some(icon.into());
        }
        self
    }
}

impl MenuEntry {
    /// Attach one trailing key cap — a no-op on [`MenuEntry::Separator`].
    pub fn shortcut(mut self, keys: impl Into<String>) -> Self {
        if let MenuEntry::Item(item) = &mut self {
            item.shortcut = Some(vec![keys.into()]);
        }
        self
    }

    /// Attach one trailing key cap per part — a no-op on
    /// [`MenuEntry::Separator`].
    pub fn shortcut_parts(mut self, parts: Vec<String>) -> Self {
        if let MenuEntry::Item(item) = &mut self {
            item.shortcut = Some(parts);
        }
        self
    }

    /// Set whether the item can be selected (see [`MenuItem::enabled`]) — a
    /// no-op on a separator or header.
    pub fn enabled(mut self, enabled: bool) -> Self {
        if let MenuEntry::Item(item) = &mut self {
            item.enabled = enabled;
        }
        self
    }

    /// Set the item's check state (see [`MenuItem::checked`]) — a no-op on a
    /// separator or header.
    pub fn checked(mut self, checked: impl Into<Option<bool>>) -> Self {
        if let MenuEntry::Item(item) = &mut self {
            item.checked = checked.into();
        }
        self
    }

    /// Attach dim trailing text (see [`MenuItem::trailing_text`]) — a no-op on
    /// a separator or header.
    pub fn trailing_text(mut self, text: impl Into<String>) -> Self {
        if let MenuEntry::Item(item) = &mut self {
            item.trailing_text = Some(text.into());
        }
        self
    }
}

impl From<MenuItem> for MenuEntry {
    fn from(item: MenuItem) -> Self {
        MenuEntry::Item(item)
    }
}

/// Convenience constructor for a normal-emphasis [`MenuEntry::Item`].
pub fn menu_item(label: impl Into<String>) -> MenuEntry {
    MenuEntry::Item(MenuItem::new(label))
}

/// Convenience constructor for a danger-emphasis [`MenuEntry::Item`].
pub fn menu_item_danger(label: impl Into<String>) -> MenuEntry {
    MenuEntry::Item(MenuItem::danger(label))
}

/// Convenience constructor for a [`MenuEntry::Separator`].
pub fn menu_separator() -> MenuEntry {
    MenuEntry::Separator
}

/// Convenience constructor for a [`MenuEntry::Header`]: a non-selectable
/// title row (for example `"pane 2 · vim"`) in the muted caption style,
/// single line and ellipsised at the panel width. It has no hover or
/// pressed state and a press on it does nothing (the menu stays open).
///
/// A header occupies its own index in the entries list, so the indices
/// that `on_dismiss` reports (and `show_glyph_menu`'s result carries) count
/// headers and separators: they are positions in the list you passed.
pub fn menu_header(title: impl Into<String>) -> MenuEntry {
    MenuEntry::Header(title.into())
}

/// A state-free dismissal callback carrying the selected entry index (`None`
/// for every non-selection dismissal: scrim tap, Escape, back) — see the
/// [module docs](self)'s "Selection rides the same animated-exit" section.
///
/// The index is the selected entry's position in the entries list, so a
/// [`MenuEntry::Header`] or [`MenuEntry::Separator`] before it still counts.
type OnDismiss = Rc<dyn Fn(Option<usize>)>;

/// A declarative Glyph anchored dropdown menu. See the [module docs](self).
/// Not generic over an app `State` — it carries no app-supplied child views
/// (mirrors [`crate::toast::ToastView`]'s state-free shape); selection
/// rides [`show_glyph_menu`]'s `on_result` instead of a builder-held callback.
pub struct GlyphMenuView {
    anchor: Rect,
    entries: Vec<MenuEntry>,
    on_dismiss: Option<OnDismiss>,
    /// The shared back-press dismiss-signal cell (the `DismissAnimated`
    /// seam) — wired internally by [`show_glyph_menu`].
    dismiss_signal: Option<Rc<Cell<u64>>>,
    max_width: f64,
}

/// Create a menu anchored to `anchor` (a window-coordinate rect — see the
/// [module docs](self)'s Anchoring section) over `entries`. Chain
/// [`on_dismiss`](GlyphMenuView::on_dismiss) to wire dismissal/selection —
/// [`show_glyph_menu`] does this for you.
pub fn glyph_menu(anchor: Rect, entries: Vec<MenuEntry>) -> GlyphMenuView {
    GlyphMenuView {
        anchor,
        entries,
        on_dismiss: None,
        dismiss_signal: None,
        max_width: MAX_WIDTH,
    }
}

/// PascalCase alias for [`glyph_menu`], matching the widget-fn vocabulary.
#[allow(non_snake_case)]
pub fn GlyphMenu(anchor: Rect, entries: Vec<MenuEntry>) -> GlyphMenuView {
    glyph_menu(anchor, entries)
}

impl GlyphMenuView {
    /// Set the state-free dismissal callback — invoked once, from paint,
    /// when the exit animation completes (see the [module docs](self)).
    /// [`show_glyph_menu`] wires this to `controller.pop()`/
    /// `controller.pop_with_result(..)` automatically.
    pub fn on_dismiss<F: Fn(Option<usize>) + 'static>(mut self, on_dismiss: F) -> Self {
        self.on_dismiss = Some(Rc::new(on_dismiss));
        self
    }

    /// Cap the panel width (default 280 logical px); raise it for a wide
    /// command menu.
    pub fn max_width(mut self, max_width: f64) -> Self {
        self.max_width = max_width;
        self
    }
}

/// Push `build`'s menu as a transparent navigator page (see the
/// [module docs](self)) and register `on_result` for the value it pops with
/// — `Some(index)` (into the built menu's `entries`) on an item selection,
/// `None` on every other dismissal. Always pushes with
/// [`BackPolicy::DismissAnimated`] (a menu is always dismissable — see the
/// [module docs](self)'s "Always dismissable" section).
///
/// ```ignore
/// show_glyph_menu(
///     &state.nav,
///     anchor_rect,
///     || vec![menu_item("Rename"), menu_separator(), menu_item_danger("Kill")],
///     |state: &mut State, result: PopResult| {
///         if let Some(i) = result.take::<usize>() { /* entries[i] chosen */ }
///     },
/// );
/// ```
pub fn show_glyph_menu<State, B, R>(
    controller: &NavigatorController<State>,
    anchor: Rect,
    entries: B,
    on_result: R,
) where
    State: 'static,
    B: Fn() -> Vec<MenuEntry> + 'static,
    R: Fn(&mut State, PopResult) + 'static,
{
    show_glyph_menu_with(controller, anchor, entries, |menu| menu, on_result);
}

/// [`show_glyph_menu`] with a hook to adjust the built [`GlyphMenuView`]
/// before it is pushed, for the settings the plain helper does not take, such
/// as [`GlyphMenuView::max_width`]. `configure` runs each time the page is
/// built, on the view [`glyph_menu`] returns for `anchor` and `entries()`.
///
/// The helper attaches its own dismissal (the result pop and the back-press
/// signal) after `configure` returns, so it always wins: an `on_dismiss`
/// that `configure` sets is replaced, and the menu still closes with its
/// result.
///
/// ```ignore
/// show_glyph_menu_with(
///     &state.nav,
///     anchor_rect,
///     || vec![menu_item("A long command name")],
///     |menu| menu.max_width(420.0),
///     |state: &mut State, result: PopResult| { /* ... */ },
/// );
/// ```
pub fn show_glyph_menu_with<State, B, C, R>(
    controller: &NavigatorController<State>,
    anchor: Rect,
    entries: B,
    configure: C,
    on_result: R,
) where
    State: 'static,
    B: Fn() -> Vec<MenuEntry> + 'static,
    C: Fn(GlyphMenuView) -> GlyphMenuView + 'static,
    R: Fn(&mut State, PopResult) + 'static,
{
    let close_ctrl = controller.clone();
    let signal = Rc::new(Cell::new(0u64));
    let widget_signal = signal.clone();
    let options = PushOptions::transparent()
        .transition(TransitionSpec::NONE)
        .back(BackPolicy::DismissAnimated)
        .dismiss_signal(signal)
        .on_result(on_result);
    controller.push_with_options(
        move || {
            let ctrl = close_ctrl.clone();
            let mut view =
                configure(glyph_menu(anchor, entries())).on_dismiss(move |result| match result {
                    Some(i) => ctrl.pop_with_result(PopResult::of(i)),
                    None => ctrl.pop(),
                });
            view.dismiss_signal = Some(widget_signal.clone());
            any::<State, _>(view)
        },
        options,
    );
}

/// A minimal retained text run (mirrors `crate::command_palette`'s
/// `GlyphLabel` — each catalog module duplicates this small helper rather
/// than sharing one, the existing per-module precedent).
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

    /// Shape the label; with `max_width` it keeps to one line and ends in `…`
    /// when it overflows.
    fn layout(&mut self, ctx: &mut LayoutCtx, style: &TextStyle, max_width: Option<f32>) -> Size {
        if let Some(cached) = &self.layout
            && self.guard.matches(style, max_width)
        {
            return cached.size();
        }
        let stamp = LayoutGuard::stamp(style);
        let text_ctx = ctx.text_context::<TextContext>();
        let laid = match max_width {
            None => text_ctx.layout(&self.content, style, None),
            Some(_) => text_ctx.layout_bounded(
                &self.content,
                style,
                max_width,
                Some(1),
                TextOverflow::Ellipsis,
            ),
        };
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

/// One shaped row: its entry data plus a lazily-shaped label (separators
/// carry no label).
struct Row {
    entry: MenuEntry,
    label: Option<GlyphLabel>,
    label_size: Size,
    /// The trailing shortcut caps, when the item has a shortcut.
    kbd: Option<KbdCaps>,
    /// The dim trailing text, when the item has some.
    trailing: Option<GlyphLabel>,
    trailing_size: Size,
}

fn make_rows(entries: &[MenuEntry]) -> Vec<Row> {
    entries
        .iter()
        .map(|e| Row {
            entry: e.clone(),
            label: match e {
                MenuEntry::Item(item) => Some(GlyphLabel::new(item.label.clone())),
                MenuEntry::Header(title) => Some(GlyphLabel::new(title.clone())),
                MenuEntry::Separator => None,
            },
            label_size: Size::ZERO,
            kbd: match e {
                MenuEntry::Item(MenuItem {
                    shortcut: Some(parts),
                    ..
                }) if !parts.is_empty() => {
                    Some(KbdCaps::new(parts.clone(), GlyphKbdSize::Small, true))
                }
                _ => None,
            },
            trailing: match e {
                MenuEntry::Item(MenuItem {
                    trailing_text: Some(text),
                    ..
                }) => Some(GlyphLabel::new(text.clone())),
                _ => None,
            },
            trailing_size: Size::ZERO,
        })
        .collect()
}

/// The item-count-sized stagger controller (see the [module docs](self)) —
/// mirrors `crate::term_block::build_controller` exactly, sized off
/// the count of `MenuEntry::Item` entries only (a separator never reveals).
fn build_stagger(item_count: usize) -> AnimationController {
    let total_ms = GlyphStagger::glyph().total_duration(item_count);
    let mut c = AnimationController::new(Duration::from_millis(total_ms.round().max(0.0) as u64))
        .with_curve(Curve::Linear);
    c.forward();
    c
}

/// The menu's enter/exit lifecycle phase (mirrors
/// `crate::dialog::Phase`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Enter,
    Shown,
    Exit,
    Dismissed,
}

/// The retained widget for a [`GlyphMenuView`]. See the [module docs](self).
pub struct GlyphMenuWidget {
    anchor: Rect,
    max_width: f64,
    rows: Vec<Row>,
    on_dismiss: Option<OnDismiss>,
    dismiss_signal: Option<Rc<Cell<u64>>>,
    last_seen_dismiss: u64,
    /// The panel rect in the widget's own local coordinate space.
    panel: Rect,
    /// Each row's rect (local space), parallel to `rows`.
    row_rects: Vec<Rect>,
    phase: Phase,
    driver: Option<TransitionDriver>,
    /// The progress the exit ramps down from: the enter progress at the
    /// close. `None` once exiting means the close came before any enter frame
    /// painted, so the menu leaves without animation.
    exit_from: Option<f64>,
    /// The per-item stagger reveal — armed once per item-list change (see
    /// [`build_stagger`]).
    stagger: AnimationController,
    /// The result to deliver once the exit animation completes: `Some(i)`
    /// for an item selection (index into `rows`/`entries`), `None` for a
    /// scrim/Escape/back dismissal.
    pending_result: Option<usize>,
    /// The row a press is in flight on (fires on up-inside).
    pressed_row: Option<usize>,
    /// A scrim (outside-panel) press is in flight.
    scrim_captured: bool,
    /// Takes the focus session as the menu appears (see the [module
    /// docs](self)'s "Focus on appear"); every pushed menu is a fresh widget.
    appear: AppearFocus,
    /// The focus-return scope registered every paint until the exit lands.
    focus_scope: FocusScopeKey,
}

impl GlyphMenuWidget {
    /// Start the exit from wherever the enter is, so a close mid-enter never
    /// jumps to full size first. Idempotent once exiting.
    fn begin_exit(&mut self, result: Option<usize>) {
        self.exit_from = match self.phase {
            // No enter driver yet: no enter frame has painted.
            Phase::Enter => self.driver.as_ref().map(|d| d.value().clamp(0.0, 1.0)),
            Phase::Shown => Some(1.0),
            Phase::Exit | Phase::Dismissed => return,
        };
        self.pending_result = result;
        self.phase = Phase::Exit;
        self.driver = None;
    }

    /// The exit landed before the menu ever painted, so nothing is drawn.
    fn closed_unseen(&self) -> bool {
        self.phase == Phase::Dismissed && self.exit_from.is_none()
    }

    fn observe_dismiss_signal(&mut self) {
        if let Some(signal) = &self.dismiss_signal {
            let current = signal.get();
            if current != self.last_seen_dismiss {
                self.last_seen_dismiss = current;
                self.begin_exit(None);
            }
        }
    }

    /// Advance the enter/exit phase machine to frame time `now`, returning
    /// `(scale, progress, animating)` — `progress` in `[0, 1]` drives both
    /// the slide offset and (while entering) the item stagger's `overall`
    /// input. Mirrors `crate::dialog::GlyphDialogWidget::advance`'s
    /// shape (the panel here never fades opacity — see the
    /// [module docs](self)).
    fn advance(&mut self, now: FrameTime, enter: Timing, exit: Timing) -> (f64, f64, bool) {
        match self.phase {
            Phase::Enter => {
                let adv = self
                    .driver
                    .get_or_insert_with(|| make_driver(enter).0)
                    .advance(now);
                if adv.done {
                    self.phase = Phase::Shown;
                    self.driver = None;
                }
                let p = adv.value.clamp(0.0, 1.0);
                let scale = ENTER_SCALE_START + (1.0 - ENTER_SCALE_START) * p;
                (scale, p, !adv.done)
            }
            Phase::Shown => (1.0, 1.0, false),
            Phase::Exit => {
                let (q, done) = match self.exit_from {
                    Some(_) => {
                        let adv = self
                            .driver
                            .get_or_insert_with(|| make_driver(exit).0)
                            .advance(now);
                        (adv.value.clamp(0.0, 1.0), adv.done)
                    }
                    None => (1.0, true),
                };
                let p = self.exit_from.unwrap_or(0.0) * (1.0 - q);
                let scale = ENTER_SCALE_START + (1.0 - ENTER_SCALE_START) * p;
                if done {
                    self.phase = Phase::Dismissed;
                    self.driver = None;
                    if let Some(on_dismiss) = &self.on_dismiss {
                        on_dismiss(self.pending_result);
                    }
                }
                (scale, p, !done)
            }
            Phase::Dismissed => (ENTER_SCALE_START, 0.0, false),
        }
    }

    /// The enabled item row index (into `rows`/`entries`) containing `pos`
    /// (local space) — `None` for a disabled item, a header, a separator or
    /// outside every row.
    fn item_at(&self, pos: Point) -> Option<usize> {
        self.row_rects.iter().enumerate().find_map(|(i, r)| {
            if r.contains(pos)
                && matches!(&self.rows[i].entry, MenuEntry::Item(item) if item.enabled)
            {
                Some(i)
            } else {
                None
            }
        })
    }

    /// Whether `pos` (local space) is on a disabled item's row.
    fn on_disabled_item(&self, pos: Point) -> bool {
        self.row_rects.iter().zip(&self.rows).any(|(r, row)| {
            r.contains(pos) && matches!(&row.entry, MenuEntry::Item(item) if !item.enabled)
        })
    }
}

impl<State: 'static> View<State> for GlyphMenuView {
    type Element = GlyphMenuWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> GlyphMenuWidget {
        let rows = make_rows(&self.entries);
        let item_count = rows
            .iter()
            .filter(|r| matches!(r.entry, MenuEntry::Item(_)))
            .count();
        GlyphMenuWidget {
            anchor: self.anchor,
            max_width: self.max_width,
            rows,
            on_dismiss: self.on_dismiss.clone(),
            dismiss_signal: self.dismiss_signal.clone(),
            last_seen_dismiss: self.dismiss_signal.as_ref().map(|s| s.get()).unwrap_or(0),
            panel: Rect::ZERO,
            row_rects: Vec::new(),
            phase: Phase::Enter,
            driver: None,
            exit_from: None,
            stagger: build_stagger(item_count),
            pending_result: None,
            pressed_row: None,
            scrim_captured: false,
            appear: AppearFocus::new(),
            focus_scope: FocusScopeKey::new(),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphMenuWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        element.anchor = self.anchor;
        if prev.max_width != self.max_width {
            element.max_width = self.max_width;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.anchor != self.anchor {
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.entries != self.entries {
            element.rows = make_rows(&self.entries);
            let item_count = element
                .rows
                .iter()
                .filter(|r| matches!(r.entry, MenuEntry::Item(_)))
                .count();
            element.stagger = build_stagger(item_count);
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        // Closures aren't comparable; reinstall the dismiss adapter unconditionally.
        element.on_dismiss = self.on_dismiss.clone();
        let signal_changed = self.dismiss_signal.as_ref().map(Rc::as_ptr)
            != element.dismiss_signal.as_ref().map(Rc::as_ptr);
        if signal_changed {
            element.last_seen_dismiss = self.dismiss_signal.as_ref().map(|s| s.get()).unwrap_or(0);
        }
        element.dismiss_signal = self.dismiss_signal.clone();
        flags
    }

    fn teardown(&self, _element: &mut GlyphMenuWidget, _ctx: &mut BuildCtx<'_>) {}
}

impl Widget for GlyphMenuWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let area_w = finite_or_zero(bc.max().width);
        let area_h = finite_or_zero(bc.max().height);

        let (label_style, danger_style) = {
            let theme = Theme::from_layout_ctx(ctx);
            (
                item_style(theme, resolve_label(theme)),
                item_style(theme, resolve_danger(theme)),
            )
        };

        let head_style = header_style(Theme::from_layout_ctx(ctx));
        let trailing_style = {
            let theme = Theme::from_layout_ctx(ctx);
            item_style(theme, resolve_muted(theme))
        };
        let check_w = check_reserve(&self.rows);
        let mut content_w: f64 = 0.0;
        for row in &mut self.rows {
            if let (Some(label), MenuEntry::Header(_)) = (&mut row.label, &row.entry) {
                row.label_size = label.layout(ctx, &head_style, None);
                content_w = content_w.max(check_w + row.label_size.width + 2.0 * PANEL_PAD);
            }
            if let (Some(label), MenuEntry::Item(item)) = (&mut row.label, &row.entry) {
                let style = match item.variant {
                    MenuItemVariant::Normal => &label_style,
                    MenuItemVariant::Danger => &danger_style,
                };
                row.label_size = label.layout(ctx, style, None);
                let mut need = check_w + icon_reserve(item) + row.label_size.width;
                let mut trailing_w = 0.0;
                if let Some(trailing) = &mut row.trailing {
                    row.trailing_size = trailing.layout(ctx, &trailing_style, None);
                    trailing_w += SHORTCUT_GAP + row.trailing_size.width;
                }
                if let Some(kbd) = &mut row.kbd {
                    trailing_w += SHORTCUT_GAP + kbd.measure(ctx).width;
                }
                if trailing_w > 0.0 {
                    // Trailing parts sit inside the row (panel padding on
                    // both sides), so such a row also needs that padding.
                    need += trailing_w + 2.0 * PANEL_PAD;
                }
                content_w = content_w.max(need);
            }
        }

        let panel_max_w = area_w.min(self.max_width);
        let lower = MIN_WIDTH.min(area_w);
        let panel_w = (content_w + 2.0 * ITEM_PAD_X).clamp(lower, panel_max_w.max(lower));

        // A row with trailing parts gives the label what they leave; a longer
        // label ends in an ellipsis. Trailing text too long for the row is
        // ellipsised as well, keeping at least half of the room it shares
        // with the label.
        for row in &mut self.rows {
            let (Some(label), MenuEntry::Item(item)) = (&mut row.label, &row.entry) else {
                continue;
            };
            if row.kbd.is_none() && row.trailing.is_none() {
                continue;
            }
            let style = match item.variant {
                MenuItemVariant::Normal => &label_style,
                MenuItemVariant::Danger => &danger_style,
            };
            let mut avail =
                panel_w - 2.0 * PANEL_PAD - 2.0 * ITEM_PAD_X - check_w - icon_reserve(item);
            if let Some(kbd) = &row.kbd {
                avail -= SHORTCUT_GAP + kbd.size_measured().width;
            }
            if let Some(trailing) = &mut row.trailing {
                avail -= SHORTCUT_GAP;
                let cap = (avail - row.label_size.width).max(avail / 2.0).max(0.0);
                if row.trailing_size.width > cap {
                    row.trailing_size = trailing.layout(ctx, &trailing_style, Some(cap as f32));
                }
                avail -= row.trailing_size.width;
            }
            let max_w = (row.label_size.width > avail).then(|| avail.max(0.0) as f32);
            row.label_size = label.layout(ctx, style, max_w);
        }

        // A header title ellipsises at the panel width. The sizing pass
        // reserved `2 * PANEL_PAD` beside the title, so a title that set
        // the panel width gets exactly its own width back here.
        let head_avail = (panel_w - 2.0 * PANEL_PAD - 2.0 * ITEM_PAD_X - check_w).max(0.0);
        for row in &mut self.rows {
            if let (Some(label), MenuEntry::Header(_)) = (&mut row.label, &row.entry)
                && row.label_size.width > head_avail
            {
                row.label_size = label.layout(ctx, &head_style, Some(head_avail as f32));
            }
        }

        let mut rows_h = 0.0;
        for row in &self.rows {
            rows_h += match row.entry {
                MenuEntry::Item(_) => ITEM_ROW_H,
                MenuEntry::Header(_) => HEADER_ROW_H,
                MenuEntry::Separator => SEP_TOTAL_H,
            };
        }
        let panel_h = PANEL_PAD * 2.0 + rows_h;

        let pref_x = self.anchor.x1 - panel_w;
        let pref_y = self.anchor.y1;
        let panel_x = clamp_axis(pref_x, panel_w, area_w);
        let panel_y = clamp_axis(pref_y, panel_h, area_h);
        self.panel = Rect::new(panel_x, panel_y, panel_x + panel_w, panel_y + panel_h);

        self.row_rects.clear();
        let mut ry = panel_y + PANEL_PAD;
        for row in &self.rows {
            let h = match row.entry {
                MenuEntry::Item(_) => ITEM_ROW_H,
                MenuEntry::Header(_) => HEADER_ROW_H,
                MenuEntry::Separator => SEP_TOTAL_H,
            };
            self.row_rects.push(match row.entry {
                MenuEntry::Item(_) | MenuEntry::Header(_) => Rect::new(
                    panel_x + PANEL_PAD,
                    ry,
                    panel_x + panel_w - PANEL_PAD,
                    ry + h,
                ),
                MenuEntry::Separator => Rect::new(
                    panel_x + PANEL_PAD + SEP_INSET_X,
                    ry + (SEP_TOTAL_H - 1.0) / 2.0,
                    panel_x + panel_w - PANEL_PAD - SEP_INSET_X,
                    ry + (SEP_TOTAL_H - 1.0) / 2.0 + 1.0,
                ),
            });
            ry += h;
        }

        bc.constrain(Size::new(area_w, area_h))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.observe_dismiss_signal();
        // Read before the exit can land below, so the scope is held through
        // the paint that fires the close and ends on the next one.
        let scope_open = self.phase != Phase::Dismissed;
        let (enter, exit) = resolve_timings(Theme::from_paint_ctx(ctx));
        let (scale, progress, panel_animating) = self.advance(ctx.frame_time(), enter, exit);
        // The scope first, so it records the opener, then the host's bind.
        if scope_open {
            ctx.register_focus_scope(self.focus_scope);
        }
        let appearing = matches!(self.phase, Phase::Enter | Phase::Shown);
        self.appear.paint(ctx, appearing);
        if self.closed_unseen() {
            // One more frame, so the rebuild that applies the pop runs.
            ctx.request_frame();
            return;
        }
        let theme = Theme::from_paint_ctx(ctx);
        let reduce_motion = reduce_motion(theme);

        // The stagger is a decoupled timeline (see the module docs): a
        // 3+-item cascade (90ms/item) outlives the panel's enter phase, so it
        // keeps advancing through `Shown` until it self-completes — items
        // whose reveal windows open after the panel settles still have to
        // reveal. An early exit just leaves unrevealed items hidden.
        let stagger_animating = matches!(self.phase, Phase::Enter | Phase::Shown)
            && self.stagger.advance(ctx.frame_time());
        let stagger_overall = self.stagger.value_clamped();
        let item_count = self
            .rows
            .iter()
            .filter(|r| matches!(r.entry, MenuEntry::Item(_)))
            .count();
        let stagger_spec = GlyphStagger::glyph();

        let slide = ENTER_SLIDE_START * (1.0 - progress);
        let panel_origin = Point::new(
            ctx.origin().x + self.panel.x0,
            ctx.origin().y + self.panel.y0 + slide,
        );
        let panel_size = self.panel.size();
        // Scale about the panel's own top-right corner (the design system:
        // `transform-origin:top right` — see the module docs' Anchoring note).
        let pivot = Point::new(panel_origin.x + panel_size.width, panel_origin.y);
        let transform = Affine::translate(pivot.to_vec2())
            * Affine::scale(scale)
            * Affine::translate(-pivot.to_vec2());
        scene.push_transform(transform);

        let radius = resolve_radius(theme);
        let (shadow_y, shadow_blur, shadow_color) = resolve_shadow(theme);
        scene.draw_shadow(
            Point::new(panel_origin.x, panel_origin.y + shadow_y),
            panel_size,
            radius,
            shadow_blur,
            shadow_color,
        );
        scene.fill_rounded_rect(panel_origin, panel_size, radius, resolve_container(theme));
        let rr = RoundedRect::from_rect(Rect::from_origin_size(Point::ORIGIN, panel_size), radius);
        let path = rr.to_path(PATH_TOLERANCE);
        scene.stroke_path(
            panel_origin,
            &path,
            BORDER_WIDTH,
            &Brush::Solid(resolve_border(theme)),
        );

        let item_radius = resolve_item_radius(theme);
        // Per-item ink for the leading icon slot — the same normal/danger
        // resolution `layout`'s label shaping already applied (see the
        // module docs' Leading icon slot section).
        let (label_c, danger_c) = (resolve_label(theme), resolve_danger(theme));
        let check_w = check_reserve(&self.rows);
        let mut item_idx = 0usize;
        for (i, row) in self.rows.iter().enumerate() {
            let Some(r) = self.row_rects.get(i) else {
                continue;
            };
            let r_origin = panel_origin - self.panel.origin().to_vec2()
                + r.origin().to_vec2()
                + Vec2::new(0.0, slide);
            match &row.entry {
                MenuEntry::Separator => {
                    scene.fill_rect(r_origin, r.size(), resolve_separator(theme));
                }
                MenuEntry::Header(_) => {
                    if let Some(label) = &row.label {
                        label.paint(
                            Point::new(
                                r_origin.x + ITEM_PAD_X + check_w,
                                r_origin.y + (r.size().height - row.label_size.height) / 2.0,
                            ),
                            scene,
                        );
                    }
                }
                MenuEntry::Item(item) => {
                    let alpha = stagger_spec.item_progress(
                        stagger_overall,
                        item_idx,
                        item_count,
                        reduce_motion,
                    ) as f32;
                    item_idx += 1;
                    if alpha <= 0.0 {
                        continue;
                    }
                    let item_dy = ITEM_SLIDE_START * (1.0 - alpha as f64);
                    let row_origin = r_origin + Vec2::new(0.0, item_dy);
                    let dim = if item.enabled { 1.0 } else { DISABLED_ALPHA };
                    scene.push_layer(row_origin, r.size(), alpha * dim);
                    if item.enabled && self.pressed_row == Some(i) {
                        let wash = match item.variant {
                            MenuItemVariant::Normal => resolve_hover(theme),
                            MenuItemVariant::Danger => resolve_danger_hover(theme),
                        };
                        scene.fill_rounded_rect(row_origin, r.size(), item_radius, wash);
                    }
                    let ink = match item.variant {
                        MenuItemVariant::Normal => label_c,
                        MenuItemVariant::Danger => danger_c,
                    };
                    if item.checked == Some(true) {
                        draw_check(
                            scene,
                            Point::new(
                                row_origin.x + ITEM_PAD_X + CHECK_BOX / 2.0,
                                row_origin.y + r.size().height / 2.0,
                            ),
                            ink,
                        );
                    }
                    if let Some(icon_data) = &item.icon {
                        let (path, design) = icon_data.resolve();
                        let scale = if design > 0.0 {
                            ITEM_ICON_SIZE / design
                        } else {
                            1.0
                        };
                        let scaled = Affine::scale(scale) * path;
                        let icon_origin = Point::new(
                            row_origin.x + ITEM_PAD_X + check_w,
                            row_origin.y + (r.size().height - ITEM_ICON_SIZE) / 2.0,
                        );
                        scene.fill_path(icon_origin, &scaled, &Brush::Solid(ink));
                    }
                    if let Some(label) = &row.label {
                        let label_origin = Point::new(
                            row_origin.x + ITEM_PAD_X + check_w + icon_reserve(item),
                            row_origin.y + (r.size().height - row.label_size.height) / 2.0,
                        );
                        label.paint(label_origin, scene);
                    }
                    if let Some(trailing) = &row.trailing {
                        let caps_w = row
                            .kbd
                            .as_ref()
                            .map_or(0.0, |kbd| SHORTCUT_GAP + kbd.size_measured().width);
                        trailing.paint(
                            Point::new(
                                row_origin.x + r.size().width
                                    - ITEM_PAD_X
                                    - caps_w
                                    - row.trailing_size.width,
                                row_origin.y + (r.size().height - row.trailing_size.height) / 2.0,
                            ),
                            scene,
                        );
                    }
                    if let Some(kbd) = &row.kbd {
                        let kbd_size = kbd.size_measured();
                        kbd.paint(
                            Point::new(
                                row_origin.x + r.size().width - ITEM_PAD_X - kbd_size.width,
                                row_origin.y + (r.size().height - kbd_size.height) / 2.0,
                            ),
                            theme,
                            scene,
                        );
                    }
                    scene.pop_layer();
                }
            }
        }

        scene.pop_transform();

        if panel_animating || stagger_animating || self.phase == Phase::Dismissed {
            ctx.request_frame();
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // Claim focus on every Down, on top of the focus the menu took as it
        // appeared. Load-bearing: the root treats a Down that bubbles no claim
        // as a blur (`release_focus_session` drops
        // focus + IME state), so the re-claim is what keeps the session alive
        // while this menu is up. Re-claiming while already focused is a
        // change-guarded no-op (no generation bump) — do not add a
        // claim-once guard, it kills the session on the second tap.
        if matches!(event, InputEvent::Pointer(p) if p.phase == PointerPhase::Down) {
            ctx.request_focus();
        }
        if let InputEvent::Key(key_event) = event {
            if key_event.key == Key::Named(NamedKey::Escape) {
                self.begin_exit(None);
                return EventResult::Handled;
            }
            return EventResult::Ignored;
        }
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        match p.phase {
            PointerPhase::Down => {
                // The menu is modal: it swallows a secondary press like every
                // other one, but arms neither an item nor the scrim dismiss
                // from it. (The focus re-claim above stays button-agnostic:
                // any `Down` bubbling no claim is a blur at the root.)
                if !presses(p) {
                    return EventResult::Handled;
                }
                // A disabled row swallows the press and arms nothing, so the
                // release can neither select nor dismiss.
                if self.on_disabled_item(p.position) {
                    return EventResult::Handled;
                }
                if let Some(i) = self.item_at(p.position) {
                    self.pressed_row = Some(i);
                    ctx.capture_pointer();
                    ctx.request_redraw();
                    return EventResult::Handled;
                }
                self.scrim_captured = true;
                ctx.capture_pointer();
                EventResult::Handled
            }
            PointerPhase::Move => {
                if self.pressed_row.is_some() || self.scrim_captured {
                    EventResult::Handled
                } else {
                    EventResult::Ignored
                }
            }
            PointerPhase::Up => {
                if let Some(i) = self.pressed_row.take() {
                    if self.item_at(p.position) == Some(i) {
                        self.begin_exit(Some(i));
                    }
                    ctx.request_redraw();
                    return EventResult::Handled;
                }
                if self.scrim_captured {
                    let outside = !self.panel.contains(p.position);
                    if outside {
                        self.begin_exit(None);
                    }
                    self.scrim_captured = false;
                    return EventResult::Handled;
                }
                EventResult::Ignored
            }
            PointerPhase::Cancel => {
                // Cancel never touches state — just clear the in-flight flags.
                self.pressed_row = None;
                self.scrim_captured = false;
                EventResult::Handled
            }
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // Per-row bounds would need `SemanticsCtx::descend`, which is
        // crate-private to `frust-core` (no `ChildPod` exists here to
        // descend through — items are painted internally, not built as real
        // child widgets); every `Role::Button` node below shares the whole
        // menu's bounds instead, the same v1 limitation
        // `crate::list`'s `Role::ListItem` rows accept.
        let rows = &self.rows;
        ctx.push_container(
            Role::Menu,
            |node| node.set_modal(),
            |ctx| {
                for row in rows.iter() {
                    if let MenuEntry::Header(title) = &row.entry {
                        ctx.push_node(Role::Heading, |node| {
                            node.set_label(title.as_str());
                        });
                    }
                    if let MenuEntry::Item(item) = &row.entry {
                        ctx.push_node(Role::Button, |node| {
                            let mut text = item.label.clone();
                            if let Some(trailing) = &item.trailing_text {
                                text = format!("{text}, {trailing}");
                            }
                            if let Some(parts) = &item.shortcut
                                && !parts.is_empty()
                            {
                                text = format!("{text}, {}", parts.join(" "));
                            }
                            node.set_label(text.as_str());
                            if let Some(checked) = item.checked {
                                node.set_toggled(Toggled::from(checked));
                            }
                            if item.enabled {
                                node.add_action(Action::Click);
                            } else {
                                node.set_disabled();
                            }
                        });
                    }
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::NavigatorView;
    use frust::authoring::text::TextContext;
    use frust::authoring::{
        BuildCtx, KeyEvent, Modifiers, PointerButton, PointerEvent, any as core_any,
    };
    use frust_core::RenderRoot;
    use frust_widgets::navigator;
    use std::any::Any;

    fn ft_ms(ms: f64) -> FrameTime {
        FrameTime::from_nanos((ms * 1_000_000.0) as u64)
    }

    fn ev(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: Point::new(x, y),
            button: PointerButton::Primary,
        })
    }

    fn escape_event() -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    fn build(view: &GlyphMenuView) -> GlyphMenuWidget {
        let mut counter = 0u64;
        View::<()>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn layout(w: &mut GlyphMenuWidget, area: Size) {
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::tight(area));
    }

    fn dispatch(w: &mut GlyphMenuWidget, event: &InputEvent, area: Size) -> EventResult {
        let mut dummy = ();
        let s: &mut dyn Any = &mut dummy;
        let mut ctx = EventCtx::new(s, Point::ZERO, area);
        w.event(&mut ctx, event)
    }

    #[derive(Default)]
    struct Recorder {
        rects: Vec<(Point, Size, Color)>,
        rrects: Vec<(Point, Size, f64, Color)>,
        shadows: usize,
        strokes: Vec<Color>,
        stroke_origins: Vec<Point>,
        path_fills: Vec<(Point, Rect, Color)>,
        transforms: Vec<Affine>,
        transform_pops: u32,
        layers: Vec<(Point, Size, f32)>,
        layer_pops: u32,
        glyph_colors: Vec<Color>,
        /// Each glyph run's first glyph position and ink.
        glyph_starts: Vec<(Point, Color)>,
        lines: Vec<(Point, Point, Color)>,
    }
    impl PaintScene for Recorder {
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            if let Brush::Solid(c) = run.brush {
                self.glyph_colors.push(c);
                if let Some(g) = run.glyphs.first() {
                    let at = run.transform * Point::new(f64::from(g.x), f64::from(g.y));
                    self.glyph_starts.push((at, c));
                }
            }
        }
        fn stroke_line(&mut self, p0: Point, p1: Point, _w: f64, color: Color) {
            self.lines.push((p0, p1, color));
        }
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.rects.push((o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, radius: f64, color: Color) {
            self.rrects.push((o, s, radius, color));
        }
        fn draw_shadow(&mut self, _o: Point, _s: Size, _r: f64, _b: f64, _c: Color) {
            self.shadows += 1;
        }
        fn stroke_path(&mut self, o: Point, _p: &kurbo::BezPath, _w: f64, brush: &Brush) {
            if let Brush::Solid(c) = brush {
                self.strokes.push(*c);
                self.stroke_origins.push(o);
            }
        }
        fn fill_path(&mut self, origin: Point, path: &kurbo::BezPath, brush: &Brush) {
            if let Brush::Solid(c) = brush {
                self.path_fills.push((origin, path.bounding_box(), *c));
            }
        }
        fn push_transform(&mut self, t: Affine) {
            self.transforms.push(t);
        }
        fn pop_transform(&mut self) {
            self.transform_pops += 1;
        }
        fn push_layer(&mut self, o: Point, s: Size, alpha: f32) {
            self.layers.push((o, s, alpha));
        }
        fn pop_layer(&mut self) {
            self.layer_pops += 1;
        }
    }

    fn three_items() -> Vec<MenuEntry> {
        vec![
            menu_item("Rename session"),
            menu_item("Duplicate layout"),
            menu_separator(),
            menu_item_danger("Kill session"),
        ]
    }

    // -- Positioning: clamps inside window bounds (anchor near right edge) --

    #[test]
    fn anchor_near_right_edge_clamps_panel_inside_window_bounds() {
        // A 20px-wide trailing icon flush against the window's right edge —
        // right-aligning the panel to its trailing edge would otherwise hang
        // the panel past the window (170 min-width panel from x=280 would
        // reach x=450, and even from x=130 reaches x=300, exactly the edge
        // with no margin).
        let area = Size::new(300.0, 600.0);
        let anchor = Rect::new(280.0, 10.0, 300.0, 50.0);
        let view = glyph_menu(anchor, three_items());
        let mut w = build(&view);
        layout(&mut w, area);

        assert!(
            w.panel.x0 >= WINDOW_MARGIN - 1e-9,
            "panel left edge stays inside the margin: {}",
            w.panel.x0
        );
        assert!(
            w.panel.x1 <= area.width - WINDOW_MARGIN + 1e-9,
            "panel right edge stays inside the margin: {}",
            w.panel.x1
        );
    }

    #[test]
    fn anchor_well_inside_window_positions_below_trailing_with_no_clamp() {
        let area = Size::new(800.0, 600.0);
        let anchor = Rect::new(700.0, 40.0, 740.0, 80.0);
        let view = glyph_menu(anchor, three_items());
        let mut w = build(&view);
        layout(&mut w, area);

        // Trailing-aligned: the panel's right edge matches the anchor's.
        assert!((w.panel.x1 - anchor.x1).abs() < 1e-6);
        // Below the anchor.
        assert!((w.panel.y0 - anchor.y1).abs() < 1e-6);
    }

    // -- Enter/exit staging (advance table) -----------------------------

    #[test]
    fn enter_staging_scales_panel_085_to_1() {
        let view = glyph_menu(Rect::ZERO, three_items());
        let mut w = build(&view);
        let (enter, exit) = resolve_timings(None);

        let (scale0, progress0, animating0) = w.advance(ft_ms(0.0), enter, exit);
        assert!((scale0 - ENTER_SCALE_START).abs() < 1e-6);
        assert!(progress0.abs() < 1e-6);
        assert!(animating0);
        assert_eq!(w.phase, Phase::Enter);

        let (scale1, progress1, animating1) = w.advance(ft_ms(400.0), enter, exit);
        assert!((scale1 - 1.0).abs() < 1e-6);
        assert!((progress1 - 1.0).abs() < 1e-6);
        assert!(!animating1);
        assert_eq!(w.phase, Phase::Shown);
    }

    #[test]
    fn exit_is_faster_than_enter() {
        let view = glyph_menu(Rect::ZERO, three_items());
        let mut w = build(&view);
        let (enter, exit) = resolve_timings(None);

        w.advance(ft_ms(0.0), enter, exit);
        w.advance(ft_ms(400.0), enter, exit); // -> Shown
        w.begin_exit(None);
        assert_eq!(w.phase, Phase::Exit);

        w.advance(ft_ms(400.0), enter, exit); // seed exit clock
        let (_, _, animating_mid) = w.advance(ft_ms(400.0 + 119.0), enter, exit);
        assert!(animating_mid, "still exiting just under 120ms");
        let (scale_end, progress_end, animating_end) = w.advance(ft_ms(400.0 + 200.0), enter, exit);
        assert!((scale_end - ENTER_SCALE_START).abs() < 1e-6);
        assert!(progress_end.abs() < 1e-6);
        assert!(!animating_end);
        assert_eq!(w.phase, Phase::Dismissed);
    }

    // -- Close during enter ------------------------------------------------

    /// The panel transform and the panel fill's origin painted at `ms`.
    fn panel_at(w: &mut GlyphMenuWidget, area: Size, ms: f64) -> (Affine, Point) {
        let mut rec = Recorder::default();
        w.paint(
            &mut PaintCtx::for_test(Point::ZERO, area, ft_ms(ms)),
            &mut rec,
        );
        (rec.transforms[0], rec.rrects[0].0)
    }

    #[test]
    fn a_close_mid_enter_exits_from_the_enter_progress_without_a_jump() {
        let area = Size::new(800.0, 600.0);
        // A quarter in (progress about 0.78) and two thirds in (the curve's
        // overshoot, clamped to 1).
        for close_ms in [50.0, 133.0] {
            let mut w = build(&glyph_menu(
                Rect::new(700.0, 40.0, 740.0, 80.0),
                three_items(),
            ));
            layout(&mut w, area);
            panel_at(&mut w, area, 0.0);
            let (enter_t, enter_o) = panel_at(&mut w, area, close_ms);
            assert_eq!(w.phase, Phase::Enter, "mid-enter at {close_ms} ms");
            w.begin_exit(None);
            let (exit_t, exit_o) = panel_at(&mut w, area, close_ms + 16.0);
            for (a, b) in enter_t.as_coeffs().iter().zip(exit_t.as_coeffs().iter()) {
                assert!((a - b).abs() < 1e-9, "{enter_t:?} != {exit_t:?}");
            }
            assert!((enter_o - exit_o).hypot() < 1e-9, "same slide");

            let mut prev = exit_t.as_coeffs()[0];
            let mut ms = close_ms + 16.0;
            while w.phase == Phase::Exit {
                ms += 16.0;
                let scale = panel_at(&mut w, area, ms).0.as_coeffs()[0];
                assert!(scale < prev, "the exit shrinks every frame");
                prev = scale;
            }
            assert_eq!(w.phase, Phase::Dismissed);
            assert!((prev - ENTER_SCALE_START).abs() < 1e-9);
        }
    }

    #[test]
    fn a_close_before_the_first_paint_draws_nothing_and_dismisses_once() {
        let area = Size::new(800.0, 600.0);
        let dismissals = Rc::new(Cell::new(0u32));
        let counter = dismissals.clone();
        let signal = Rc::new(Cell::new(0u64));
        let mut view = glyph_menu(Rect::new(700.0, 40.0, 740.0, 80.0), three_items())
            .on_dismiss(move |_| counter.set(counter.get() + 1));
        view.dismiss_signal = Some(signal.clone());
        let mut w = build(&view);
        layout(&mut w, area);
        signal.set(1);
        for ms in [0.0, 16.0, 500.0] {
            let mut rec = Recorder::default();
            w.paint(
                &mut PaintCtx::for_test(Point::ZERO, area, ft_ms(ms)),
                &mut rec,
            );
            assert!(rec.rrects.is_empty() && rec.transforms.is_empty());
            assert_eq!(w.phase, Phase::Dismissed);
            assert_eq!(dismissals.get(), 1);
        }
    }

    // -- Item stagger progresses per item; reduce_motion collapses ------

    #[test]
    fn stagger_reveals_items_progressively() {
        let spec = GlyphStagger::glyph();
        let n = 3; // three MenuEntry::Item rows in `three_items()`.
        let total = spec.total_duration(n);
        // Item 0 starts immediately; item 2 (last) starts at 2*90=180ms.
        assert!(spec.item_progress(0.0, 0, n, false) < 1e-9);
        let mid = (90.0 / total).clamp(0.0, 1.0); // just past item 0's window start
        assert!(spec.item_progress(mid, 0, n, false) > spec.item_progress(mid, 2, n, false));
        assert!((spec.item_progress(1.0, 2, n, false) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn reduce_motion_collapses_stagger_to_one_synchronized_reveal() {
        let spec = GlyphStagger::glyph();
        let n = 3;
        // Under reduce_motion every item tracks `overall` directly (no
        // per-item window offset).
        for i in 0..n {
            assert_eq!(spec.item_progress(0.4, i, n, true), 0.4);
        }
    }

    // -- Paint: nested transform + per-item layers -----------------------

    #[test]
    fn paint_emits_one_panel_transform_and_a_layer_per_item() {
        let view = glyph_menu(Rect::new(700.0, 40.0, 740.0, 80.0), three_items());
        let mut w = build(&view);
        let area = Size::new(800.0, 600.0);
        layout(&mut w, area);
        w.phase = Phase::Shown;
        w.stagger = build_stagger(3);
        // Fully settle the stagger: the first `advance` only seeds the clock
        // (zero delta — `AnimationController::advance`'s documented
        // contract), so a second call at a far-future time is required to
        // actually reach full progress.
        w.stagger.advance(ft_ms(0.0));
        w.stagger.advance(ft_ms(10_000.0));

        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, area);
        w.paint(&mut pctx, &mut rec);

        assert_eq!(rec.transforms.len(), 1, "one panel scale transform");
        assert_eq!(rec.transform_pops, 1);
        assert_eq!(rec.shadows, 1);
        assert_eq!(rec.rrects[0].3, resolve_container(None), "panel fill");
        // Three MenuEntry::Item rows -> three layers (one separator, no layer).
        assert_eq!(rec.layers.len(), 3);
        assert_eq!(rec.layer_pops, 3);
        for (_, _, alpha) in &rec.layers {
            assert!((*alpha - 1.0).abs() < 1e-3, "fully settled stagger");
        }
    }

    /// Regression guard: the 3-item cascade (330ms) outlives the panel's
    /// enter phase (200ms theme-less), so the tail item's reveal window opens
    /// only once the panel is already `Shown` — the stagger must keep
    /// advancing there or the item stays invisible forever.
    #[test]
    fn stagger_completes_after_panel_enter_ends() {
        let view = glyph_menu(Rect::new(700.0, 40.0, 740.0, 80.0), three_items());
        let mut w = build(&view);
        let area = Size::new(800.0, 600.0);
        layout(&mut w, area);

        // Seed both clocks, then step past the panel's enter but short of
        // the stagger's 330ms total.
        let mut rec = Recorder::default();
        w.paint(
            &mut PaintCtx::for_test(Point::ZERO, area, ft_ms(0.0)),
            &mut rec,
        );
        w.paint(
            &mut PaintCtx::for_test(Point::ZERO, area, ft_ms(250.0)),
            &mut rec,
        );
        assert_eq!(w.phase, Phase::Shown, "panel enter is over at 250ms");

        // Far past the stagger total: every item must be fully revealed.
        let mut rec = Recorder::default();
        w.paint(
            &mut PaintCtx::for_test(Point::ZERO, area, ft_ms(1_000.0)),
            &mut rec,
        );
        assert_eq!(rec.layers.len(), 3, "all three items paint");
        for (_, _, alpha) in &rec.layers {
            assert!((*alpha - 1.0).abs() < 1e-3, "stagger fully settled");
        }
    }

    // -- Leading icon slot -----------------------------------------------

    /// A 10×10-design filled diamond, mirroring
    /// `crate::navbar::tests::diamond_icon` — a known bounding box so
    /// the icon-fill assertions below are deterministic.
    fn diamond_icon() -> IconData {
        let mut p = kurbo::BezPath::new();
        p.move_to((5.0, 0.0));
        p.line_to((10.0, 5.0));
        p.line_to((5.0, 10.0));
        p.line_to((0.0, 5.0));
        p.close_path();
        IconData::from_path(p, 10.0)
    }

    #[test]
    fn icon_item_paints_a_filled_path_leading_the_label() {
        let entries = vec![
            menu_item("Rename session").icon(diamond_icon()),
            menu_item_danger("Kill session").icon(diamond_icon()),
        ];
        let view = glyph_menu(Rect::new(700.0, 40.0, 740.0, 80.0), entries);
        let mut w = build(&view);
        let area = Size::new(800.0, 600.0);
        layout(&mut w, area);
        w.phase = Phase::Shown;
        w.stagger = build_stagger(2);
        w.stagger.advance(ft_ms(0.0));
        w.stagger.advance(ft_ms(10_000.0));

        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, area);
        w.paint(&mut pctx, &mut rec);

        // The vector path is actually painted — a real fill_path call with a
        // non-degenerate bounding box scaled into the icon box, not merely
        // that the builder accepted a value.
        assert_eq!(rec.path_fills.len(), 2, "one fill_path per icon item");
        let (_, normal_bbox, normal_color) = rec.path_fills[0];
        assert!(
            (normal_bbox.width() - ITEM_ICON_SIZE).abs() < 1e-6,
            "icon scaled to ITEM_ICON_SIZE"
        );
        assert!((normal_bbox.height() - ITEM_ICON_SIZE).abs() < 1e-6);
        assert_eq!(normal_color, resolve_label(None), "normal item icon tint");
        let (_, _, danger_color) = rec.path_fills[1];
        assert_eq!(danger_color, resolve_danger(None), "danger item icon tint");
    }

    #[test]
    fn icon_on_separator_is_a_no_op() {
        let entry = menu_separator().icon(diamond_icon());
        assert_eq!(
            entry,
            MenuEntry::Separator,
            "icon is dropped on a separator"
        );
    }

    #[test]
    fn structural_diff_treats_a_same_source_icon_as_unchanged() {
        // Two `MenuItem`s built from the same generated `IconSource` compare
        // equal (same `d`/`design` pair) even though each `.into()` call
        // produces a fresh `IconData` handle — mirrors
        // `IconData::same`'s "generated source" branch.
        let a = MenuItem::new("Rename").icon(frust::icons::EDIT);
        let b = MenuItem::new("Rename").icon(frust::icons::EDIT);
        assert_eq!(a, b);
    }

    // -- Navigator integration: selection pops with Some(index) ---------

    #[derive(Default)]
    struct NavState {
        results: Vec<Option<usize>>,
    }

    fn app_page(
        controller: &NavigatorController<NavState>,
    ) -> impl FnMut(&mut NavState) -> NavigatorView<NavState> {
        let ctrl = controller.clone();
        move |_: &mut NavState| navigator(&ctrl, || core_any::<NavState, _>(sized(400.0, 600.0)))
    }

    struct Sized {
        size: Size,
    }
    struct SizedW {
        size: Size,
    }
    impl View<NavState> for Sized {
        type Element = SizedW;
        fn build(&self, _c: &mut BuildCtx<'_>) -> SizedW {
            SizedW { size: self.size }
        }
        fn rebuild(&self, _p: &Self, _e: &mut SizedW, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }
    impl Widget for SizedW {
        fn layout(&mut self, _c: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(self.size)
        }
        fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
            scene.fill_rect(ctx.origin(), ctx.size(), Color::BLACK);
        }
    }
    fn sized(w: f64, h: f64) -> Sized {
        Sized {
            size: Size::new(w, h),
        }
    }

    #[test]
    fn item_up_inside_animates_exit_then_pops_with_selected_index() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(400.0, 600.0);

        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        let anchor = Rect::new(360.0, 10.0, 392.0, 42.0);
        show_glyph_menu(
            &controller,
            anchor,
            three_items,
            |state: &mut NavState, result: PopResult| {
                state.results.push(result.take::<usize>());
            },
        );
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0));

        // Tap item 1 ("Duplicate layout") — press+release inside its row.
        let target_row = {
            // Recover the widget's row rect via a probe paint-free layout call
            // is awkward through RenderRoot, so hit near the panel's second row
            // using the same geometry the widget's own layout would produce:
            // panel trailing-aligned to the anchor, below it, item rows stacked
            // from `PANEL_PAD` at `ITEM_ROW_H` each.
            let panel_x1 = anchor.x1;
            let panel_y0 = anchor.y1;
            Point::new(
                panel_x1 - 20.0,
                panel_y0 + PANEL_PAD + ITEM_ROW_H + ITEM_ROW_H / 2.0,
            )
        };
        root.event(
            &mut state,
            &ev(PointerPhase::Down, target_row.x, target_row.y),
        );
        root.event(
            &mut state,
            &ev(PointerPhase::Up, target_row.x, target_row.y),
        );
        assert!(
            state.results.is_empty(),
            "the exit animation has not finished yet"
        );

        root.paint(&mut Recorder::default(), ft_ms(500.0));
        root.paint(&mut Recorder::default(), ft_ms(800.0));
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.event(
            &mut state,
            &ev(PointerPhase::Move, target_row.x, target_row.y),
        );

        assert_eq!(state.results, vec![Some(1)], "index 1 was selected");
    }

    #[test]
    fn scrim_tap_animates_then_pops_with_no_selection() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(400.0, 600.0);

        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        show_glyph_menu(
            &controller,
            Rect::new(360.0, 10.0, 392.0, 42.0),
            three_items,
            |state: &mut NavState, result: PopResult| {
                state.results.push(result.take::<usize>());
            },
        );
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0));

        // Tap far outside the panel.
        root.event(&mut state, &ev(PointerPhase::Down, 5.0, 300.0));
        root.event(&mut state, &ev(PointerPhase::Up, 5.0, 300.0));

        root.paint(&mut Recorder::default(), ft_ms(500.0));
        root.paint(&mut Recorder::default(), ft_ms(800.0));
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.event(&mut state, &ev(PointerPhase::Move, 5.0, 300.0));

        assert_eq!(
            state.results,
            vec![None],
            "scrim tap cancels with no selection"
        );
    }

    #[test]
    fn back_request_dismiss_animated_animates_then_pops() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(400.0, 600.0);

        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        show_glyph_menu(
            &controller,
            Rect::new(360.0, 10.0, 392.0, 42.0),
            three_items,
            |state: &mut NavState, result: PopResult| {
                state.results.push(result.take::<usize>());
            },
        );
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0));

        controller.request_back();
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(400.0)); // observes the bump, begins exit

        root.paint(&mut Recorder::default(), ft_ms(500.0));
        root.paint(&mut Recorder::default(), ft_ms(800.0));
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.event(&mut state, &ev(PointerPhase::Move, 5.0, 5.0));

        assert_eq!(
            state.results,
            vec![None],
            "back request dismisses with no selection"
        );
    }

    /// Show a menu with a label wider than the default cap through `show`,
    /// and return the widest painted rounded rect (the panel) and the state
    /// after a scrim tap closes it.
    fn shown_panel_width(
        show: impl FnOnce(&NavigatorController<NavState>, Rect),
    ) -> (f64, Vec<Option<usize>>) {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(400.0, 600.0);
        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        show(&controller, Rect::new(360.0, 10.0, 392.0, 42.0));
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        let mut rec = Recorder::default();
        root.paint(&mut rec, ft_ms(400.0));
        let width = rec
            .rrects
            .iter()
            .map(|(_, s, _, _)| s.width)
            .fold(0.0, f64::max);

        root.event(&mut state, &ev(PointerPhase::Down, 5.0, 300.0));
        root.event(&mut state, &ev(PointerPhase::Up, 5.0, 300.0));
        root.paint(&mut Recorder::default(), ft_ms(500.0));
        root.paint(&mut Recorder::default(), ft_ms(800.0));
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.event(&mut state, &ev(PointerPhase::Move, 5.0, 300.0));
        (width, state.results)
    }

    fn wide_items() -> Vec<MenuEntry> {
        vec![menu_item(
            "A command label that is much longer than the default panel cap allows",
        )]
    }

    #[test]
    fn show_glyph_menu_keeps_the_default_width_cap() {
        let (width, _) = shown_panel_width(|c, anchor| {
            show_glyph_menu(c, anchor, wide_items, |s: &mut NavState, r: PopResult| {
                s.results.push(r.take::<usize>())
            });
        });
        assert!(width <= MAX_WIDTH + 1e-6, "capped: {width}");
    }

    #[test]
    fn show_glyph_menu_with_lays_out_wider_and_still_closes_with_its_result() {
        let (width, results) = shown_panel_width(|c, anchor| {
            show_glyph_menu_with(
                c,
                anchor,
                wide_items,
                // A dismissal set here must lose to the helper's own.
                |menu| menu.max_width(380.0).on_dismiss(|_| {}),
                |s: &mut NavState, r: PopResult| s.results.push(r.take::<usize>()),
            );
        });
        assert!(width > MAX_WIDTH, "wider than the default cap: {width}");
        assert_eq!(results, vec![None], "the helper's dismissal still pops");
    }

    // -- Focus on appear: no press needed --

    /// A full-page focusable leaf bound to `handle`: the control the menu is
    /// opened over. A press claims focus.
    struct Opener(frust::FocusHandle);
    struct OpenerW(frust::FocusHandle);
    impl View<NavState> for Opener {
        type Element = OpenerW;
        fn build(&self, _c: &mut BuildCtx<'_>) -> OpenerW {
            OpenerW(self.0.clone())
        }
        fn rebuild(&self, _p: &Self, _e: &mut OpenerW, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }
    impl Widget for OpenerW {
        fn layout(&mut self, _c: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
            ctx.bind_focus_handle(&self.0);
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            if matches!(event, InputEvent::Pointer(p) if p.phase == PointerPhase::Down) {
                ctx.request_focus();
                return EventResult::Handled;
            }
            EventResult::Ignored
        }
        fn is_focusable(&self) -> bool {
            true
        }
    }

    /// A navigator rooted on one full-page [`Opener`], driven frame by frame.
    struct FocusFixture {
        controller: NavigatorController<NavState>,
        root: RenderRoot<NavState, NavigatorView<NavState>>,
        state: NavState,
        tcx: TextContext,
        opener: frust::FocusHandle,
        clock_ms: f64,
    }

    impl FocusFixture {
        fn new() -> Self {
            let mut f = FocusFixture {
                controller: NavigatorController::new(),
                root: RenderRoot::new(),
                state: NavState::default(),
                tcx: TextContext::new(),
                opener: frust::FocusHandle::new(),
                clock_ms: 0.0,
            };
            f.settle();
            f
        }

        /// A second of frames: past every ramp, and past the rebuild a grant
        /// or a focus return is owed to.
        fn settle(&mut self) {
            for _ in 0..10 {
                let ctrl = self.controller.clone();
                let opener = self.opener.clone();
                let mut app = move |_: &mut NavState| {
                    let opener = opener.clone();
                    navigator(&ctrl, move || {
                        core_any::<NavState, _>(Opener(opener.clone()))
                    })
                };
                self.root.rebuild(&mut app, &mut self.state);
                self.root
                    .layout_with_text(Size::new(400.0, 600.0), &mut self.tcx as &mut dyn Any);
                self.clock_ms += 100.0;
                self.root
                    .paint(&mut Recorder::default(), ft_ms(self.clock_ms));
                self.root
                    .event(&mut self.state, &ev(PointerPhase::Move, 5.0, 5.0));
            }
        }

        fn focus_the_opener(&mut self) {
            let (x, y) = (5.0, 300.0);
            self.root
                .event(&mut self.state, &ev(PointerPhase::Down, x, y));
            self.root
                .event(&mut self.state, &ev(PointerPhase::Up, x, y));
            self.settle();
            assert!(self.opener.is_focused(), "the opener holds the session");
        }

        fn show(&mut self) {
            show_glyph_menu(
                &self.controller,
                Rect::new(360.0, 10.0, 392.0, 42.0),
                three_items,
                |state: &mut NavState, result: PopResult| {
                    state.results.push(result.take::<usize>());
                },
            );
            self.settle();
        }

        fn escape(&mut self) {
            self.root.event(&mut self.state, &escape_event());
            self.settle();
        }

        fn tab(&mut self) {
            let tab = InputEvent::Key(KeyEvent {
                key: Key::Named(NamedKey::Tab),
                modifiers: Modifiers::default(),
                repeat: false,
            });
            self.root.event(&mut self.state, &tab);
            self.settle();
        }
    }

    /// The menu's items are painted, not child widgets, so a Tab finds no
    /// control inside to land on: the session stays on the menu, and Escape
    /// still dismisses it.
    #[test]
    fn escape_dismisses_glyph_menu_after_a_tab() {
        let mut f = FocusFixture::new();
        f.focus_the_opener();
        f.show();
        f.tab();
        assert!(f.root.is_focus_active(), "the session stayed inside");
        assert!(!f.opener.is_focused(), "and never reached the page behind");
        f.escape();
        assert_eq!(f.controller.depth(), 1, "one Escape after the Tab");
        assert_eq!(f.state.results, vec![None]);
    }

    #[test]
    fn escape_dismisses_glyph_menu_with_no_pointer_interaction() {
        let mut f = FocusFixture::new();
        f.show();
        assert_eq!(f.controller.depth(), 2, "the menu is up");
        assert!(f.root.is_focus_active(), "the menu took the session");
        f.escape();
        assert_eq!(f.controller.depth(), 1, "one Escape, no press");
        assert_eq!(f.state.results, vec![None]);

        // A second menu is a fresh widget, and takes the session again.
        f.show();
        f.escape();
        assert_eq!(f.state.results, vec![None, None]);
    }

    #[test]
    fn focus_returns_to_the_opener_when_glyph_menu_closes() {
        let mut f = FocusFixture::new();
        f.focus_the_opener();
        f.show();
        assert!(!f.opener.is_focused(), "the menu took the session");
        f.escape();
        assert_eq!(f.controller.depth(), 1);
        assert!(f.opener.is_focused(), "and handed it back as it left");
    }

    // -- Escape (once focused) begins the exit -------------------------

    #[test]
    fn escape_begins_exit_with_no_selection() {
        let view = glyph_menu(Rect::new(360.0, 10.0, 392.0, 42.0), three_items());
        let mut w = build(&view);
        let area = Size::new(400.0, 600.0);
        layout(&mut w, area);

        dispatch(&mut w, &ev(PointerPhase::Down, 5.0, 5.0), area);
        dispatch(&mut w, &ev(PointerPhase::Up, 5.0, 5.0), area);
        dispatch(&mut w, &escape_event(), area);
        assert_eq!(w.phase, Phase::Exit);
        assert_eq!(w.pending_result, None);
    }

    // -- Every Down re-claims focus, self-healing an external blur --------

    #[test]
    fn a_down_reclaims_focus_after_an_external_blur() {
        use frust::authoring::ChildPod;

        let view = glyph_menu(Rect::new(360.0, 10.0, 392.0, 42.0), three_items());
        let area = Size::new(400.0, 600.0);
        let w = build(&view);
        let mut pod = ChildPod::new(Box::new(w));
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        pod.layout_child(&mut lctx, &BoxConstraints::tight(area));

        let mut dummy = ();
        {
            let s: &mut dyn Any = &mut dummy;
            let mut ctx = EventCtx::new(s, Point::ZERO, area);
            pod.event_child(&mut ctx, &ev(PointerPhase::Down, 5.0, 5.0));
        }
        assert!(pod.is_focused(), "the first Down claims focus");
        {
            let s: &mut dyn Any = &mut dummy;
            let mut ctx = EventCtx::new(s, Point::ZERO, area);
            pod.event_child(&mut ctx, &ev(PointerPhase::Up, 5.0, 5.0));
        }

        // Simulate an external blur (mirrors the root's own `Down`-with-no-
        // claim release path) so the second Down's own re-claim is what's
        // under test, not a leftover flag.
        pod.set_focused(false);
        {
            let s: &mut dyn Any = &mut dummy;
            let mut ctx = EventCtx::new(s, Point::ZERO, area);
            pod.event_child(&mut ctx, &ev(PointerPhase::Down, 5.0, 5.0));
        }
        assert!(
            pod.is_focused(),
            "a second Down must re-claim focus after an external blur — this is what \
             keeps the root's focus/IME session alive while the menu is up"
        );
    }

    // -- Semantics: modal Menu container + Button items ------------------

    #[test]
    fn render_root_semantics_reports_modal_menu_and_button_items() {
        // Built directly (not through a `Navigator`, which has no `semantics`
        // forwarding of its own yet — mirrors `crate::dialog`'s
        // identical `semantics_is_a_modal_dialog_labelled_by_title` test).
        fn logic(_s: &mut ()) -> GlyphMenuView {
            glyph_menu(Rect::new(360.0, 10.0, 392.0, 42.0), three_items())
        }
        let mut root: RenderRoot<(), GlyphMenuView> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 600.0), &mut tcx as &mut dyn Any);

        let update = root.semantics();
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, n)| n.role() == Role::Menu && n.is_modal()),
            "a modal Role::Menu node is contributed"
        );
        let button_count = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Button)
            .count();
        assert_eq!(button_count, 3, "one Button node per MenuEntry::Item");
    }

    // -- Header rows ---------------------------------------------------

    fn headed_items() -> Vec<MenuEntry> {
        let mut v = vec![menu_header("pane 2 · vim")];
        v.extend(three_items());
        v
    }

    fn laid_out(entries: Vec<MenuEntry>, area: Size) -> GlyphMenuWidget {
        let view = glyph_menu(Rect::new(700.0, 40.0, 740.0, 80.0), entries);
        let mut w = build(&view);
        layout(&mut w, area);
        w
    }

    #[test]
    fn a_header_adds_one_header_row_of_height_and_paints_its_title() {
        let area = Size::new(800.0, 600.0);
        let plain = laid_out(three_items(), area);
        let mut w = laid_out(headed_items(), area);
        assert!(
            (w.panel.height() - plain.panel.height() - HEADER_ROW_H).abs() < 1e-9,
            "taller by exactly the header row"
        );
        assert!(
            (w.row_rects[0].height() - HEADER_ROW_H).abs() < 1e-9,
            "the header row rect"
        );

        w.phase = Phase::Shown;
        w.stagger = build_stagger(3);
        w.stagger.advance(ft_ms(0.0));
        w.stagger.advance(ft_ms(10_000.0));
        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, area);
        w.paint(&mut pctx, &mut rec);
        assert!(
            rec.glyph_colors.contains(&resolve_muted(None)),
            "the title is painted in the muted caption ink"
        );
    }

    #[test]
    fn a_long_header_ellipsises_inside_the_panel() {
        let area = Size::new(800.0, 600.0);
        let long = "a very long pane title that cannot possibly fit in the panel width".repeat(3);
        let w = laid_out(vec![menu_header(long), menu_item("Open")], area);
        assert!(
            w.rows[0].label_size.width
                <= w.panel.width() - 2.0 * PANEL_PAD - 2.0 * ITEM_PAD_X + 1e-6,
            "title fits the row: {}",
            w.rows[0].label_size.width
        );
    }

    const MODERATE_TITLE: &str = "a moderately long pane title here";

    /// The unconstrained single-line width of `MODERATE_TITLE` as a header.
    fn moderate_title_width() -> f64 {
        let view = glyph_menu(
            Rect::new(700.0, 40.0, 740.0, 80.0),
            vec![menu_header(MODERATE_TITLE)],
        )
        .max_width(8000.0);
        let mut w = build(&view);
        layout(&mut w, Size::new(8000.0, 600.0));
        w.rows[0].label_size.width
    }

    #[test]
    fn a_moderate_header_that_is_the_widest_row_is_not_ellipsised() {
        let full = moderate_title_width();
        assert!(full > MIN_WIDTH && full + 2.0 * (PANEL_PAD + ITEM_PAD_X) < MAX_WIDTH);
        let w = laid_out(
            vec![menu_header(MODERATE_TITLE), menu_item("Open")],
            Size::new(800.0, 600.0),
        );
        assert!(
            (w.rows[0].label_size.width - full).abs() < 1e-6,
            "no ellipsis"
        );
        assert!(
            (w.panel.width() - (full + 2.0 * (PANEL_PAD + ITEM_PAD_X))).abs() < 1e-6,
            "panel hugs the header"
        );
    }

    #[test]
    fn a_header_within_the_padding_of_the_widest_item_is_not_ellipsised() {
        let full = moderate_title_width();
        // An item a few pixels narrower than the header: the header sets
        // the panel width and must keep its whole title.
        let narrower = &MODERATE_TITLE[..MODERATE_TITLE.len() - 1];
        let w = laid_out(
            vec![menu_header(MODERATE_TITLE), menu_item(narrower)],
            Size::new(800.0, 600.0),
        );
        assert!(
            w.rows[1].label_size.width + 12.0 > full,
            "item is within 12 px"
        );
        assert!(
            (w.rows[0].label_size.width - full).abs() < 1e-6,
            "no ellipsis"
        );
    }

    #[test]
    fn pressing_a_header_or_separator_neither_dismisses_nor_selects() {
        let area = Size::new(800.0, 600.0);
        let mut entries = headed_items();
        entries.push(menu_separator());
        let mut w = laid_out(entries, area);
        let header = w.row_rects[0];
        let sep = w.row_rects[3];
        assert_eq!(w.item_at(header.center()), None, "header is not an item");
        assert_eq!(w.item_at(sep.center()), None, "separator is not an item");

        // Inside the panel: the press is swallowed but arms nothing.
        for r in [header, sep] {
            let c = r.center();
            dispatch(&mut w, &ev(PointerPhase::Down, c.x, c.y), area);
            assert_eq!(w.pressed_row, None);
            dispatch(&mut w, &ev(PointerPhase::Up, c.x, c.y), area);
            assert_eq!(w.phase, Phase::Enter, "the menu stays open");
            assert_eq!(w.pending_result, None);
        }
    }

    #[test]
    fn selecting_the_item_after_a_header_reports_its_entry_index() {
        let area = Size::new(800.0, 600.0);
        let mut w = laid_out(headed_items(), area);
        let c = w.row_rects[1].center();
        dispatch(&mut w, &ev(PointerPhase::Down, c.x, c.y), area);
        assert_eq!(w.pressed_row, Some(1));
        dispatch(&mut w, &ev(PointerPhase::Up, c.x, c.y), area);
        assert_eq!(w.phase, Phase::Exit);
        assert_eq!(w.pending_result, Some(1), "index counts the header");
    }

    #[test]
    fn a_header_adds_one_heading_node_and_no_button() {
        fn logic(_s: &mut ()) -> GlyphMenuView {
            glyph_menu(Rect::new(360.0, 10.0, 392.0, 42.0), headed_items())
        }
        let mut root: RenderRoot<(), GlyphMenuView> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 600.0), &mut tcx as &mut dyn Any);

        let update = root.semantics();
        let headings: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Heading)
            .collect();
        assert_eq!(headings.len(), 1, "one heading node");
        assert_eq!(headings[0].1.label(), Some("pane 2 · vim"));
        let buttons = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Button)
            .count();
        assert_eq!(buttons, 3, "the header is not a button");
    }

    #[test]
    fn a_menu_without_headers_keeps_its_geometry() {
        let area = Size::new(800.0, 600.0);
        let w = laid_out(three_items(), area);
        assert!(
            (w.panel.height() - (3.0 * ITEM_ROW_H + SEP_TOTAL_H + 2.0 * PANEL_PAD)).abs() < 1e-9
        );
    }

    // -- Trailing shortcut --------------------------------------------------

    fn shortcut_items() -> Vec<MenuEntry> {
        vec![
            menu_item("Open").shortcut("K"),
            menu_item("Save as a longer label").shortcut_parts(vec![
                "Ctrl".into(),
                "Shift".into(),
                "S".into(),
            ]),
            menu_separator(),
            menu_item("Plain"),
        ]
    }

    fn panel_width(entries: Vec<MenuEntry>, max_width: Option<f64>, area: Size) -> f64 {
        let mut view = glyph_menu(Rect::new(700.0, 40.0, 740.0, 80.0), entries);
        if let Some(m) = max_width {
            view = view.max_width(m);
        }
        let mut w = build(&view);
        layout(&mut w, area);
        w.panel.width()
    }

    #[test]
    fn shortcuts_align_on_one_trailing_edge() {
        let view = glyph_menu(Rect::new(1100.0, 40.0, 1140.0, 80.0), shortcut_items());
        let mut w = build(&view);
        let area = Size::new(1200.0, 600.0);
        layout(&mut w, area);
        w.phase = Phase::Shown;
        w.stagger = build_stagger(3);
        w.stagger.advance(ft_ms(0.0));
        w.stagger.advance(ft_ms(10_000.0));

        let mut rec = Recorder::default();
        w.paint(&mut PaintCtx::new(Point::ZERO, area), &mut rec);

        // Stroke 0 is the panel border; then one outline per cap in row order
        // (1 cap, then 3 caps for the second row).
        assert_eq!(rec.stroke_origins.len(), 1 + 1 + 3);
        let edge = |i: usize| w.row_rects[i].x1 - ITEM_PAD_X;
        let first_cap_right =
            rec.stroke_origins[1].x + w.rows[0].kbd.as_ref().unwrap().size_measured().width;
        assert!((first_cap_right - edge(0)).abs() < 1e-6);
        let k1 = w.rows[1].kbd.as_ref().unwrap().size_measured();
        let last_cap = rec.stroke_origins[4];
        let last_cap_w = k1.width - (last_cap.x - rec.stroke_origins[2].x);
        assert!((last_cap.x + last_cap_w - edge(1)).abs() < 1e-6);
        assert!((edge(0) - edge(1)).abs() < 1e-9, "one shared trailing edge");
    }

    #[test]
    fn a_shortcut_row_widens_the_panel() {
        let area = Size::new(1200.0, 600.0);
        let plain = panel_width(vec![menu_item("A fairly long label for width")], None, area);
        let with = panel_width(
            vec![menu_item("A fairly long label for width").shortcut("Ctrl+Shift+P")],
            None,
            area,
        );
        assert!(with > plain, "{with} > {plain}");
    }

    #[test]
    fn width_grows_up_to_the_max_and_the_setter_raises_it() {
        let area = Size::new(1200.0, 600.0);
        let long =
            "An extremely long menu label that keeps going and going well past the default cap";
        let entries = || vec![menu_item(long).shortcut("Ctrl+Shift+P")];
        let default = panel_width(entries(), None, area);
        assert!((default - MAX_WIDTH).abs() < 1e-9, "default cap: {default}");
        let wide = panel_width(entries(), Some(600.0), area);
        assert!(wide > MAX_WIDTH && wide <= 600.0, "{wide}");
        let narrow = panel_width(entries(), Some(200.0), area);
        assert!((narrow - 200.0).abs() < 1e-9, "{narrow}");
    }

    #[test]
    fn an_overlong_label_ellipsizes_beside_its_shortcut() {
        let long =
            "An extremely long menu label that keeps going and going well past the default cap";
        let view = glyph_menu(
            Rect::new(700.0, 40.0, 740.0, 80.0),
            vec![menu_item(long).shortcut("K")],
        );
        let mut w = build(&view);
        layout(&mut w, Size::new(1200.0, 600.0));
        let kbd_w = w.rows[0].kbd.as_ref().unwrap().size_measured().width;
        let label_w = w.rows[0].label_size.width;
        let room = w.panel.width() - 2.0 * (PANEL_PAD + ITEM_PAD_X) - SHORTCUT_GAP - kbd_w;
        assert!(label_w <= room + 1e-6, "{label_w} fits in {room}");
    }

    #[test]
    fn an_item_without_a_shortcut_keeps_todays_size() {
        let area = Size::new(1200.0, 600.0);
        let view = glyph_menu(Rect::new(700.0, 40.0, 740.0, 80.0), three_items());
        let mut w = build(&view);
        layout(&mut w, area);
        assert!(w.rows.iter().all(|r| r.kbd.is_none()));
        let content = w
            .rows
            .iter()
            .map(|r| r.label_size.width)
            .fold(0.0, f64::max);
        let expect = (content + 2.0 * ITEM_PAD_X).clamp(MIN_WIDTH, MAX_WIDTH);
        assert!((w.panel.width() - expect).abs() < 1e-9);
        // Items 34 + 34 + separator 11 + item 34, plus padding.
        assert!(
            (w.panel.height() - (3.0 * ITEM_ROW_H + SEP_TOTAL_H + 2.0 * PANEL_PAD)).abs() < 1e-9
        );
    }

    #[test]
    fn equality_sees_the_shortcut() {
        assert_ne!(MenuItem::new("Open"), MenuItem::new("Open").shortcut("K"));
        assert_eq!(
            MenuItem::new("Open").shortcut("K"),
            MenuItem::new("Open").shortcut_parts(vec!["K".into()])
        );
        assert_ne!(
            MenuItem::danger("Open").shortcut("K"),
            MenuItem::danger("Open").shortcut("J")
        );
        assert_eq!(
            menu_item("Open").shortcut("K"),
            MenuEntry::Item(MenuItem::new("Open").shortcut("K"))
        );
    }

    #[test]
    fn semantics_label_gains_the_shortcut_text() {
        fn logic(_s: &mut ()) -> GlyphMenuView {
            glyph_menu(Rect::new(360.0, 10.0, 392.0, 42.0), shortcut_items())
        }
        let mut root: RenderRoot<(), GlyphMenuView> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 600.0), &mut tcx as &mut dyn Any);
        let labels: Vec<String> = root
            .semantics()
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Button)
            .filter_map(|(_, n)| n.label().map(str::to_owned))
            .collect();
        assert!(labels.contains(&"Open, K".to_string()), "{labels:?}");
        assert!(
            labels.contains(&"Save as a longer label, Ctrl Shift S".to_string()),
            "{labels:?}"
        );
        assert!(labels.contains(&"Plain".to_string()), "{labels:?}");
    }

    #[test]
    fn shortcut_caps_use_the_muted_ink_under_a_theme() {
        let theme = Theme::neutral();
        let view = glyph_menu(
            Rect::new(700.0, 40.0, 740.0, 80.0),
            vec![menu_item("Open").shortcut("K")],
        );
        let mut w = build(&view);
        let area = Size::new(800.0, 600.0);
        let mut tcx = TextContext::new();
        let mut lctx =
            LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(&theme as &dyn Any));
        w.layout(&mut lctx, &BoxConstraints::tight(area));
        w.phase = Phase::Shown;
        w.stagger = build_stagger(1);
        w.stagger.advance(ft_ms(0.0));
        w.stagger.advance(ft_ms(10_000.0));
        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, area).with_theme(&theme);
        w.paint(&mut pctx, &mut rec);
        assert_eq!(
            *rec.strokes.last().unwrap(),
            with_alpha(theme.scheme().on_surface_variant, 0.18)
        );
    }

    // -- Typeface: item labels follow their type-scale role ---------------

    #[cfg(feature = "bundled-fonts")]
    fn menu_of_three(_: &mut ()) -> GlyphMenuView {
        glyph_menu(Rect::new(360.0, 10.0, 392.0, 42.0), three_items())
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn labels_paint_in_their_role_face_under_the_glyph_theme() {
        use crate::badge::typeface_probe::{Face, painted_faces};
        let faces = painted_faces(menu_of_three, crate::baseline(), Size::new(400.0, 600.0));
        // Two normal items and the danger item (the separator shapes no text).
        assert_eq!(faces, [Face::PlexMono; 3]);
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn labels_follow_a_live_theme_family_swap() {
        use crate::badge::typeface_probe::{Face, faces_across_a_live_swap};
        let (before, after) = faces_across_a_live_swap(menu_of_three, Size::new(400.0, 600.0));
        assert_eq!(before, [Face::PlexMono; 3]);
        assert_eq!(after, [Face::SpaceMono; 3]);
    }

    // -- Disabled, checked and trailing text --------------------------------

    /// Lay out `entries` under `theme` and paint them with the reveal settled.
    fn painted(entries: Vec<MenuEntry>, theme: Option<&Theme>) -> (GlyphMenuWidget, Recorder) {
        let area = Size::new(800.0, 600.0);
        let items = entries
            .iter()
            .filter(|e| matches!(e, MenuEntry::Item(_)))
            .count();
        let view = glyph_menu(Rect::new(700.0, 40.0, 740.0, 80.0), entries);
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx =
            LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), theme.map(|t| t as &dyn Any));
        w.layout(&mut lctx, &BoxConstraints::tight(area));
        w.phase = Phase::Shown;
        w.stagger = build_stagger(items);
        w.stagger.advance(ft_ms(0.0));
        w.stagger.advance(ft_ms(10_000.0));
        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, area);
        if let Some(t) = theme {
            pctx = pctx.with_theme(t);
        }
        w.paint(&mut pctx, &mut rec);
        (w, rec)
    }

    fn mixed_items() -> Vec<MenuEntry> {
        vec![menu_item("Paste").enabled(false), menu_item("Copy")]
    }

    #[test]
    fn a_press_on_a_disabled_row_does_nothing_and_an_enabled_row_still_selects() {
        let area = Size::new(800.0, 600.0);
        let mut w = laid_out(mixed_items(), area);
        let off = w.row_rects[0].center();
        assert_eq!(w.item_at(off), None);

        dispatch(&mut w, &ev(PointerPhase::Down, off.x, off.y), area);
        assert_eq!(w.pressed_row, None);
        assert!(!w.scrim_captured);
        dispatch(&mut w, &ev(PointerPhase::Up, off.x, off.y), area);
        assert_eq!(w.phase, Phase::Enter, "the menu stays open");

        // Nor does a press that leaves the panel before it lifts.
        dispatch(&mut w, &ev(PointerPhase::Down, off.x, off.y), area);
        dispatch(&mut w, &ev(PointerPhase::Up, 5.0, 500.0), area);
        assert_eq!(w.phase, Phase::Enter, "the menu stays open");

        let on = w.row_rects[1].center();
        dispatch(&mut w, &ev(PointerPhase::Down, on.x, on.y), area);
        dispatch(&mut w, &ev(PointerPhase::Up, on.x, on.y), area);
        assert_eq!(w.phase, Phase::Exit);
        assert_eq!(w.pending_result, Some(1));
    }

    #[test]
    fn a_disabled_row_paints_dimmed_and_shows_no_pressed_wash() {
        let (mut w, rec) = painted(mixed_items(), None);
        assert!((rec.layers[0].2 - DISABLED_ALPHA).abs() < 1e-3);
        assert!((rec.layers[1].2 - 1.0).abs() < 1e-3);

        // A row disabled while it was held loses its wash.
        w.pressed_row = Some(0);
        let mut rec = Recorder::default();
        w.paint(
            &mut PaintCtx::new(Point::ZERO, Size::new(800.0, 600.0)),
            &mut rec,
        );
        assert_eq!(rec.rrects.len(), 1, "only the panel fill");
    }

    #[test]
    fn disabled_and_checked_rows_report_their_state() {
        fn logic(_s: &mut ()) -> GlyphMenuView {
            glyph_menu(
                Rect::new(360.0, 10.0, 392.0, 42.0),
                vec![
                    menu_item("Paste").enabled(false),
                    menu_item("Wrap").checked(true),
                    menu_item("Ruler").checked(false),
                    menu_item("Zoom").trailing_text("100%"),
                ],
            )
        }
        let mut root: RenderRoot<(), GlyphMenuView> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 600.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let find = |label: &str| {
            update
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .map(|(_, n)| n)
                .expect("node")
        };
        let paste = find("Paste");
        assert!(paste.is_disabled());
        assert!(!paste.supports_action(Action::Click));
        assert_eq!(paste.toggled(), None);
        let wrap = find("Wrap");
        assert!(!wrap.is_disabled());
        assert!(wrap.supports_action(Action::Click));
        assert_eq!(wrap.toggled(), Some(Toggled::True));
        assert_eq!(find("Ruler").toggled(), Some(Toggled::False));
        assert_eq!(find("Zoom, 100%").toggled(), None);
    }

    #[test]
    fn one_checkable_item_shifts_every_label_by_the_check_column() {
        let entries = |checked: Option<bool>| {
            vec![
                menu_item("Alpha").checked(checked),
                menu_item("Beta"),
                menu_item_danger("Gamma"),
            ]
        };
        let (plain_w, plain) = painted(entries(None), None);
        let (w, rec) = painted(entries(Some(true)), None);
        assert!(plain.lines.is_empty());

        // Offsets from each panel's left edge, which moves with its width.
        let xs = |rec: &Recorder, w: &GlyphMenuWidget| -> Vec<f64> {
            rec.glyph_starts
                .iter()
                .map(|(p, _)| p.x - w.panel.x0)
                .collect()
        };
        let (before, after) = (xs(&plain, &plain_w), xs(&rec, &w));
        assert_eq!(after.len(), 3);
        for (a, b) in after.iter().zip(&before) {
            assert!((a - b - CHECK_BOX - ITEM_ICON_GAP).abs() < 1e-3, "{a} {b}");
            assert!((a - after[0]).abs() < 1e-3, "labels share one x");
        }

        // Two strokes, both inside the first row, in the row's ink.
        assert_eq!(rec.lines.len(), 2);
        for (p0, p1, color) in &rec.lines {
            assert!(w.row_rects[0].contains(*p0) && w.row_rects[0].contains(*p1));
            assert_eq!(*color, resolve_label(None));
        }
    }

    #[test]
    fn an_unchecked_item_reserves_the_column_and_draws_nothing() {
        let (w, rec) = painted(vec![menu_item("Alpha").checked(false)], None);
        assert!(rec.lines.is_empty());
        assert!(check_reserve(&w.rows) > 0.0);
    }

    #[test]
    fn trailing_text_is_right_aligned_muted_and_sits_before_the_caps() {
        let theme = Theme::neutral();
        let (w, rec) = painted(
            vec![
                menu_item("Zoom").trailing_text("100%"),
                menu_item("Find").trailing_text("all").shortcut("K"),
            ],
            Some(&theme),
        );
        let muted = theme.scheme().on_surface_variant;
        // Runs in row order: label, trailing text, then any cap.
        let (zoom, find) = (rec.glyph_starts[1], rec.glyph_starts[3]);
        assert_eq!(zoom.1, muted);
        assert_eq!(find.1, muted);
        let right = |row: usize| w.row_rects[row].x1 - ITEM_PAD_X;
        assert!((zoom.0.x + w.rows[0].trailing_size.width - right(0)).abs() < 1e-3);
        let caps = w.rows[1].kbd.as_ref().unwrap().size_measured().width;
        assert!(
            (find.0.x + w.rows[1].trailing_size.width - (right(1) - caps - SHORTCUT_GAP)).abs()
                < 1e-3
        );
    }

    #[test]
    fn a_long_label_ellipsises_before_the_trailing_text() {
        let long = "An extremely long menu label that keeps going and going past the cap";
        let w = laid_out(
            vec![menu_item(long).trailing_text("on")],
            Size::new(1200.0, 600.0),
        );
        let room = w.panel.width() - 2.0 * (PANEL_PAD + ITEM_PAD_X) - SHORTCUT_GAP;
        let (label, trailing) = (w.rows[0].label_size.width, w.rows[0].trailing_size.width);
        assert!(
            label + trailing <= room + 1e-6,
            "{label} + {trailing} <= {room}"
        );
    }

    #[test]
    fn overlong_trailing_text_stays_inside_the_row() {
        let long = "a value far too long to fit beside any label in a menu".repeat(2);
        let w = laid_out(
            vec![menu_item("Branch").trailing_text(long)],
            Size::new(1200.0, 600.0),
        );
        let room = w.panel.width() - 2.0 * (PANEL_PAD + ITEM_PAD_X) - SHORTCUT_GAP;
        let (label, trailing) = (w.rows[0].label_size.width, w.rows[0].trailing_size.width);
        assert!(label > 0.0);
        assert!(
            label + trailing <= room + 1e-6,
            "{label} + {trailing} <= {room}"
        );
    }

    #[test]
    fn a_disabled_item_still_counts_in_the_reveal_stagger() {
        let mut w = build(&glyph_menu(Rect::ZERO, mixed_items()));
        let one_item = GlyphStagger::glyph().total_duration(1);
        w.stagger.advance(ft_ms(0.0));
        w.stagger.advance(ft_ms(one_item));
        assert!(
            w.stagger.value_clamped() < 1.0,
            "the cascade is sized for both items"
        );
    }

    #[test]
    fn equality_sees_the_state_and_trailing_text() {
        let base = MenuItem::new("Open");
        assert_ne!(base, base.clone().enabled(false));
        assert_ne!(base, base.clone().checked(false));
        assert_ne!(base, base.clone().trailing_text("x"));
        assert_eq!(base, base.clone().enabled(true).checked(None));
        assert_eq!(menu_separator().enabled(false), MenuEntry::Separator);
        assert_eq!(menu_header("h").checked(true), menu_header("h"));
    }
}
